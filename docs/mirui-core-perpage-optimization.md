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
- 内部堆：优化版各页 `heap_used=98 KiB`，较基线 81–83 KiB 升约 17 KiB（新增常驻组件注册）。无堆上限指标，记录备查。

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
