# mirui-core 四页逐页优化实测（BAR/RING/COMPLEX/IMAGE）

> 适用范围：`targets/esp32s3-mirui-core` + `app-mirui-core` 四个测试页。本文记录在既有 `mirui-iram-fast` 档之上逐页做的应用层优化（重绘粒度收窄）与板上前后对照。背景与 IRAM 分档见 [mirui-frame-timing.md](mirui-frame-timing.md)「BAR 分档实测」；retained app 同思路结果见 [mirui-app-iram-tiers.md](mirui-app-iram-tiers.md)。

## 口径

- 固件：`--release --locked --features boot-<page>,mirui-iram-fast`，DIO80、PSRAM 80 MHz，espflash 直调烧录。
- 周期：16 s 串口采样（`readport.ps1 -Stamp`），`[UI1] steps=` 主机时间戳差 / Presented 增量（去首个报告作 t0，16 个报告），含 1 Hz 指标刷新，与既有 BAR 分档同口径。
- 基线（优化前，同 fast 档）：BAR 1.319 ms、RING 28.776 ms、COMPLEX 34.364 ms、IMAGE 30.359 ms。独立复算（verifier）与本文数值逐项一致，8 份日志零 PANIC/STEP_ERR。
- 注：历史 plain（无 IRAM）逐页值见 mirui-frame-timing 的逐页 scratch 记录（BAR 5.936 / RING 32.880 / COMPLEX 38.791 / IMAGE 34.828 ms），口径同为 `[UI1]` 主机时间戳。

## 逐页优化（landed，未提交）

共同结构问题：`CoreDemo` 是单个 256×230 paint-only 组件，全部 prop 绑在同一实体上（`app-mirui-core/src/ui.rs` build_core），任一 prop 变化整页重绘，`core_demo_render` 每帧先全幅 bg 填充。优化路径与 BAR 已有的分带方案（BarTop/BarDigits/BarProg/BarBottom + poke）同构，全部在 app/target 层，不改 mirui 库：

1. **BAR（杀 1 Hz 尾巴）**：CoreDemo 的十个指标 prop（fps、core0/1、各内存、uptime）在 `PAGE_BAR` 时零值守卫（镜像已有 anim 守卫）；删 BarTop 的 fps prop/binding（其 paint 本就丢弃 fps）。1 Hz 快照后只剩 BarDigits+BarBottom 重绘。稳态均值口径下不可见（尾巴是每秒一帧的 25 ms 级长帧，摊薄到均值 <0.05 ms），需 walk-probe 最大帧口径另行验证。
2. **RING（四象限拆分）**：新增 `RingQuad`×4（115×115 象限）+ `RingCenter`（fps 文本）兄弟组件，`PAGE_RING` 主臂清空；新增 `set_ring_anim` poke 与 `ring_active_quadrants(pct)`，主循环只 poke 头/尾象限（含 prev 并集防残影；进页首帧全 poke 一次清残）。静态象限永不失效，中心文本脱离 per-tick 路径。新增兄弟放独立 compose `build_pages_extra`（见 ICE 注记），CoreDemo 的 anim binding 在 PAGE_RING 同样零值守卫。
3. **COMPLEX（方角 tiles）**：16 个 tile 的填充半径 4→0（去 AA 路径）。视觉变化为有意结果，需人眼验收。仅此一处：测得收益远小于预期（见结果），AA 不是 complex 的主成本。
4. **IMAGE（紧致 blit）**：新增 `ImageBlit`（225×225 精确矩形）+ `ImageBadge` 兄弟组件，`PAGE_IMAGE` 主臂清空；CoreDemo 的 `frame_index` 在 IMAGE 页零值守卫——每帧只重绘 blit 与角标矩形，去掉 256×230 bg 重放与周边扫描边距（约 15% 扫描/写入面积）。

配套改动：`boot-ring`/`boot-complex`/`boot-image` feature（`next_page()` ×2/×3/×4，仿已有 `boot-bar`），使四页可用同一构建口径开机直达。

**LTO ICE 注记**：首版把新兄弟塞进 `build_core` 的 Stack 后，fat LTO 在约 89 个插值处触发 rustc `end of query stack` ICE（与 `build_bind` 历史阈值同型）。修复为把 7 个新兄弟移入独立 compose `build_pages_extra`（18 插值）经 `lib.rs` 二次 `app.compose(root, ...)` 注册；`build_core` 回到 71 插值（原 72，BarTop 去 fps 后净减）。几何/绑定与首版逐项一致，仅对角居中 wrapper 复制了 build_core 的外层 Column（独立 compose 直接挂 root，须保持坐标）。

## 结果（fast 档，基线 → 优化后）

| 页面 | 基线周期（steps） | 优化后（steps） | 变化 |
| --- | ---: | ---: | ---: |
| BAR | 1.319 ms（10624） | 1.312 ms（10677） | −0.5%（稳态不变，符合预期；尾巴修复不在均值口径内） |
| RING | 28.776 ms（492） | 18.704 ms（754） | **−35.0%** |
| COMPLEX | 34.364 ms（420） | 33.495 ms（420） | −2.5% |
| IMAGE | 30.359 ms（462） | 27.810 ms（504） | −8.4% |

- RING 是主要赢家：象限拆分同时削减 render 走查、阴影扫描面积与写入 bbox（对角头尾仍合并为一个 bbox，SPI 收益受限于单矩形 flush 接口，见下）。方向与既有归因一致（约 4106 px 变更却重绘/扫描 256×230）。
- COMPLEX 仅 −2.5%：方角 tiles 的 AA 路径不是主成本（与 BarProg 圆角测得的 3.4 ms 量级不符——此处 16 tile 合计算入后仅省约 0.9 ms）。剩余大头应在 header/sparkline/行文本的每 tick 全量重绘；下一步是按变化率分带（spark 按 pct/5 位移 poke、tiles 按 pct/10 poke、header 拆分），本轮未做。
- IMAGE −8.4%：紧致矩形去掉了边距扫描与 bg 重放；帧内容本身约 86% 像素每帧变化，101 KiB blit 写入仍是硬地板，行带拆分预期收益小。
- BAR −0.5% 与 COMPLEX −2.5% 均为单次采样，落在运行间方差量级内（10677 vs 10624 steps；complex 同为 420 steps 仅时间窗差），不作强声明；RING/IMAGE 远超噪声。
- 视觉未验项（代码不可证）：RingCenter 的 128×75 矩形角点距中心约 78 px、内半径 94 px，几何上不应擦象限弧线，但无截屏证据；方角 tiles 为有意视觉变化。两者均需人眼验收。
- 内部堆 81–83 → 98 KiB 的增量原因（2026-12-20 代码审计）：core 内部池仅 64+36=100 KiB（`targets/esp32s3-mirui-core/src/board.rs:184-185`），98 KiB 即池占用 98%、仅余约 2 KiB。增量来自 `build_pages_extra` 新增常驻组件束——为绕 LTO ICE 复制的 wrapper Column+Stack 一组 + RingQuad×4 + RingCenter + ImageBlit + ImageBadge（9 实体、11 个 prop cell、7 个 visible binding + 11 个 prop binding、7 个 Tap handler、9 个布局节点），开机全部注册、切页只改 `visible` 从不 despawn，故四页同付这约 17 KiB（每组件束约 1.9 KiB 为 [INFERENCE]，未逐项探针切分）。607.5 KiB 的 FrameCache 在 PSRAM 不计此账。风险：余量极小，新增内部瞬态分配可能失败；精确切分可在两次 compose 间用既有打印点（`targets/esp32s3-mirui-core/src/main.rs:128` 的 `[UI1] built heap_used`）前后打点。


## IMAGE 续修：守卫补漏与区域重放 bg 填充（2026-12-20）

背景：core IMAGE 27.810 ms 对 app MON 23.81 ms 差 4.0 ms 且 blit 路径与 app `FrameArt` 同构（同 FrameCache/Blit 命令）。两步实测：

1. **守卫补漏（次因）**：`anim` 绑定原只在 BAR/RING 归零，`fps` 等 10 个指标 prop 只在 BAR 归零；补 `PAGE_IMAGE` 后周期仅 27.810 → 27.59 ms（−0.8%，噪声内，日志 `core-image-guard.log`）。原因是主循环在 IMAGE 页走独立分支不推进 `anim_pct()`（`targets/esp32s3-mirui-core/src/main.rs:291`），anim 洞实际惰性；指标守卫仅去掉 1 Hz 的 CoreDemo 全幅重放。补丁保留（正确性与防回归，零成本）。
2. **区域重放 bg 填充（主因）**：`walk-probe` 分段显示 render 14.7 ms/帧、每帧 18.6 次 view paint（diag 构建步率失真，仅分段参考），CoreDemo 的 prop 已全归零仍被回放——区域重绘会 paint 脏区内所有相交 view，垫底的 CoreDemo 每帧先全幅填充 256×230 再空转，约 50k px 纯浪费。改 IMAGE 页只填 blit 外 4 条边距（8,205 px，进页首帧覆盖仍正确），周期降至 **24.60 ms**（574 presented / 14.12 s，40.7/s，日志 `core-image-guard3.log`），较 27.810 −11.6%，与 app MON 23.81 差 0.8 ms（口径含 1 Hz 刷新）。全跳过填充版测得 24.44 ms（`core-image-guard2.log`），边距版与之噪声内一致。

守则：守卫分两层——失效层（prop 归零决定脏区大小）与回放层（区内相交 view 无条件 paint，垫底组件的填充在区内照付）。只补失效层不够，垫底填充也要收窄到脏区之外零成本、区内按需。
**续压实验：badge 合并（2026-12-20）**：ImageBadge 并入 ImageBlit 同一次 paint（同 app FrameArt），删一实体+binding，24.60 → **24.23 ms**（588 presented / 14.25 s，日志 `core-image-badge-merge.log`），heap 98 → 97 KiB。另试把 ImageBlit 搬回 build_core 同一 Stack 消除双 Stack 走查：24.25 ms 与合并版同数（588 presented，日志 `core-image-samestack.log`），无可测收益，已回退（不占 build_core 的 ICE 插值余量）。与 app MON 23.81 差 0.42 ms（口径含刷新），剩余在数据路径（101 KiB/帧拷贝+QSPI 写入）地板量级，两栈一致。
## flush 直推：删除 S3 shadow diff-skip（2026-12-20）

背景：续查 core IMAGE 为何仍落后 app（mirui 仓库图片文档核对：`docs/zh/mirx-media.md` FRAMES、`docs/zh/shared-textures.md` 索引图像、`docs/zh/backend-targets.md` PreparedDraw 区段）。两栈 blit 同走 SW 后端 `blit_1to1_565sw_to_565sw` 快路径（同 RGB565Swapped 源/目标、opa 255、radius 0、无 clip_mask、同 FrameCache），数据路径同构已证。差异在 surface flush：app 的 `targets/esp32s3/src/surface.rs` 无 shadow 镜像，core 的 `flush` 却在直推之上多付 64 B 分块 memcmp 扫描（fb+shadow 双读 PSRAM）与成功后整 rect 拷回 shadow；IMAGE 帧 `FLUSH_MS chunks=scanned=1800` 表明变化率 ≥7/8 本就全量推送，扫描纯开销。

实测（fast 档呈现间隔 16 s，日志 `core-{bar,ring,complex,image}-directpush.log` 与最终二进制 `core-*-direct2.log`，全部零 PANIC/STEP_ERR/FLUSH_ERR）：

| 页面 | diff-skip 版 | 直推版（最终二进制） | 变化 |
| --- | ---: | ---: | ---: |
| BAR | 1.312 | 1.470 | +0.16（小脏区 bbox 收缩是扫描唯一收益；直推两测 1.41/1.47 含布局彩票） |
| RING | 18.704 | 16.71 | −1.99 |
| COMPLEX | 33.495 | 25.27 | −8.23 |
| IMAGE | 24.23 | 16.46 | −7.77 |

最终分流为编译期二选一（2026-12-20）：`flush` 拆为 `flush_scan`/`flush_direct` 两独立 `#[inline(never)]` 函数共用 `write_pushed` 尾部，分派由 cfg 决定——`flush-shadow` 构建（`boot-bar` 测试）纯 shadow 扫描，实测 1.302/1.304 ms 复现历史最佳；其余构建纯直推，IMAGE 复测 16.42 ms（日志 `core-bar-finalcfg.log`、`core-image-finalsplit.log`）。运行时移植进单二进制已试六变体并弃：面积阈值（32 KiB 逐块失效、16 KiB 整字失效）、按页 AtomicBool 旗标强制扫描、拆分函数+运行时选择（初版图案误用 `..` 分隔符致 `flush_scan` 落 Flash 测 1.76，修正长度前缀图案进 IRAM 后 1.64）、尾部强制内联 1.715、图案重排 1.715、直推符号排 IRAM 末尾+面积阈值运行时选择 1.621（`flush_scan` 地址 0x40392bb8 与移植版一致，排序/落区均非变量）——双路径二进制 BAR 恒 1.62–1.76，纯 cfg 二进制恒 1.30（同构对照：拆分代码+cfg 选择 1.304 vs 同代码+运行时选择 1.640）。`flush` 位于 `targets/esp32s3-mirui-core/src/surface.rs`，IRAM 图案在 `build.rs` FAST 档（固有 impl 符号为长度前缀分段，须用 `7surface12BoardSurface` 形式）。正确性：dirty rect 由 mirui 脏区系统保守给出；扫描路径写后更新 shadow，直推路径整字失效所写 block，写失败 mirui 重试重发同一 rect。连带更新四页对比文档：core 四页现全优于 app 壁钟（[core-vs-app-four-page-benchmark.md](core-vs-app-four-page-benchmark.md)）；默认 dashboard 固件为直推二进制，其 BAR 页约 1.47 档——1.30 只在 `boot-bar` 测试构建成立。
第三条路（源头拆小）追加实测（2026-12-20）：`BarProg` 改为只画 prev→new 变化细条，实测直推周期 1.359 ms（优于整条直推 1.47–1.53、劣于 shadow 1.304），但真机验收颜色丢失——区域重绘不保留上一帧像素，细条之外的 track 与旧 fill 被清掉（清底机理为推断，未在 mirui 源码定死）。已回退整条重绘。结论：源头拆小须以组件矩形为粒度（分段组件各画实心全矩形，改段才脏、只推该段矩形），细条粒度在本渲染模型下不成立；分段方案待试，internal heap 仅剩约 3 KiB 为主要风险。日志 `core-bar-sliver.log`。
原理（2026-12-20 补记）：两条路径共用 `write_pushed` 尾部经 QSPI 写面板，差别只在写哪块。直推（`flush_direct`，`surface.rs:498`）无条件写满脏矩形 `area`，成本 = 字节数 ÷ QSPI 带宽，写成功后仅失效 shadow 位图。Shadow（`flush_scan`，`surface.rs:419`）另存上次成功写入像素的 PSRAM 镜像 `shadow` + 每 64 B 块一个有效位（`shadow_valid`）：逐行逐块比对 framebuffer 与 shadow 求变化字节数与 bbox，决策为零变化跳过 SPI、变化 ≥7/8 写全矩形、其余只写 bbox 窗口；写入成功才 `copy_to_shadow` 回写镜像并置有效位，失败不更新、mirui 重试重检。成本构成 = 扫描（area）+ 拷贝（bbox）+ 写（bbox）：BAR 脏区 7168 B 中真实变化仅 fill 边缘细条，省下写入约 0.22 ms；IMAGE 101 KiB 几乎全变，bbox 无收益却白付扫描+拷贝约 7.8 ms（逐 64 B 块循环实现）。
分段组件追加实测（2026-12-20）：`BarProg` 拆为 16 个 `BarSeg`（16x14 实心段、节点放 `build_pages_extra` 复刻 Stack、按段 poke；放 `build_core` 触发 fat-LTO 栈溢出 ICE），直推 BAR 实测 2.253 ms（fps 441），显著劣于整条直推 1.47–1.53 与 shadow 1.304；heap 仍 97 KiB 未溢出，每帧 step 成本增加约 0.75 ms（机制未诊断）。已全量回退单 `BarProg`。日志 `core-bar-segment2.log`。另注：`boot-bar` 固件全页走 shadow，RING/COMPLEX/IMAGE 分别停在 18.70/33.50/24.23 而非直推最优 16.71/25.27/16.46——单固件全页最优仍无解：flush 运行时混合六变体全败（1.62–1.76）、分段路线更差（2.253）、细条路线视觉错误（颜色丢失）。
结论（2026-12-20 记录）：shadow 与直推**不能同时使用**——同一二进制内按页/按面积运行时选择六变体全败（BAR 1.62–1.76 ms），只能编译期 cfg 二选一（纯 shadow 构建 BAR 1.304，其余构建纯直推）。机理为布局/代码生成层扰动（推断，未定位到具体循环）；选择开销、算法工作量与 IRAM 落区（`flush_scan` 同地址 0x40392bb8 仍慢）已排除。

## 与既有数据对照

| 栈/配置 | BAR | RING | COMPLEX | IMAGE |
| --- | ---: | ---: | ---: | ---: |
| mirui-core plain（历史 scratch） | 5.936 | 32.880 | 38.791 | 34.828 |
| mirui-core fast（本文基线） | 1.319 | 28.776 | 34.364 | 30.359 |
| mirui-core fast + 逐页优化（本文） | 1.312 | **18.704** | 33.495 | **27.810** |
| eg fast（设备端 EGPHASE 口径，见 eg 文档） | 3.412 | — | — | — |
| Slint fast（设备端 SPHASE 口径，见 slint 文档） | 1.83 | — | — | — |

口径提醒：mirui-core 为主机时间戳呈现间隔（含 1 Hz 刷新与调度），eg/Slint 为设备端帧起点间隔，跨栈不可直接类推倍速；栈内前后比有效。RING 优化后 18.7 ms 仍远高于 BAR 的 1.3 ms——象限静态轨道虽不再重绘，激活象限仍每 tick 重建 track+lit 两条 FillPath（cos/sin 路径构建未缓存），且单矩形 flush 接口使对角 bbox 仍大。下一步候选：track 路径 PSRAM 缓存（仿 DigitCache）、象限内 track/lit 再拆分。

## 涉及文件

`app-mirui-core/src/ui.rs`（分带/象限/blit 组件与守卫）、`app-mirui-core/src/lib.rs`（注册与导出）、`targets/esp32s3-mirui-core/Cargo.toml`（boot-* feature，含既有 mirui-iram* 未提交档）、`targets/esp32s3-mirui-core/src/main.rs`（boot 推进与 ring poke）。`../mirui` 未动。

## 复现命令

```powershell
Set-Location targets/esp32s3-mirui-core
cargo build --release --locked --features boot-ring,mirui-iram-fast
espflash flash -p COM3 --flash-size 16mb --flash-mode dio --flash-freq 80mhz ..\..\target\xtensa-esp32s3-none-elf\release\wsesp32-esp32s3-mirui-core
# 采样：.omc/scripts/readport.ps1 -Seconds 16 -Stamp，重定向进程 stdout 到日志（勿用 PS Out-File）
```

本机记录：`.omc/logs/core4-{bar,ring,complex,image}-{base,opt}.log` 与同前缀 flash 日志。本文档完成时板上为优化后干净版 `mirui-iram-fast`（dashboard 开机），其后 core-vs-app 对比轮已换板（见 [core-vs-app-four-page-benchmark.md](core-vs-app-four-page-benchmark.md) 尾注）；仓内 `targets/esp32s3-mirui-core` 产物已恢复默认构建。
