# mirui / Slint 帧率优化过程与结果（条形基准）

> 后续变更说明（2026-12-19）：三套固件之后默认启动到新增的 image 帧循环测试页，测试页顺序改为 bar → ring → complex → image → bar（见根目录 README）。下文数据与“开机直达条形页”的表述保留当时实测语境；若用当前固件复现，需先按左按钮切到 bar 页，或暂时将各框架 `test_image` 默认值改回 `false`。

> 适用范围：本仓双固件（`targets/esp32s3` = mirui 版、`targets/esp32s3-slint` = Slint 版）在 Waveshare ESP32-S3-Touch-LCD-1.85C 上的帧耗时分析与优化记录。
> 事实出处：板上实测日志（`FrameTimings`/自加插桩输出）与代码现状，测试于 2026-12-18。每项结论标注验证状态：**已验证** = 板上实测；`[待验证]` = 推算或未实测。
> 基准决策（用户指示）：**以条形进度条测试页为基准**，环形测试页搁置（环形数据仅作记录，不作优化目标）。
> 硬件与驱动背景见 [ESP32-S3-Touch-LCD-1.85C-hardware.md](ESP32-S3-Touch-LCD-1.85C-hardware.md)；mirui 用法见 [mirui-guide.md](mirui-guide.md)。

## 测试装置

- FPS 测试页：底部 `BAR TEST` / `RING TEST` 双按钮；条形页为 256×14 条带 + FPS 数字自绘更新，动画相位由应用层 prop 驱动（`anim_pct` 0→1 锯齿往返）。
- 烧录切换：`scripts/flash-switch.ps1 mirui|slint`；串口捕获：`.omc/scripts/readport.ps1 -Seconds <N>`，日志落 `.omc/logs/`。
- 仪表：mirui 侧用内置 `FrameTimings`（`PhaseLogPlugin` 每 30 presented-op 打印 `[PHASE]` 行：input/systems/layout/render/flush/seed/wall）；Slint 侧无内置分阶段计时，在 `process_line` 与主循环加计数器（`[SPHASE]` 每 60 帧一行）。**两处诊断插桩均未移除，属收尾待办（见文末）。**

## 增量推送（两版共用结论，已验证）

两边面板侧都是按脏区推送，不是整屏推送：

- mirui 版：`BoardSurface::flush(area)` → `display.write_window(area)`，用 CASET/RASET 把 ST77916 写窗口设到脏矩形后流式写入（`targets/esp32s3/src/surface.rs`、`targets/esp32s3/src/display.rs:write_window`）。实测推送量（64B 分块计数，整屏 = 4320）：仪表盘小更新 17–252、条形测试 112（2.6%）、环形测试 1840（42.6%）。矩形窗口内的未变化像素也会一起推——面板 GRAM 只接受矩形窗口写，这是粒度下限。
- Slint 版：行缓冲逐行推送，条形页实测 14–15 行/帧（`lines=` 计数）。

共同限制：esp-hal SPI 同步路径无 DMA 时每事务上限 64B（half-duplex），两边驱动同此限制；DMA 推送两边均**未实施**。

## mirui 版优化过程

初始条形基线（宽度绑定）：wall 24.5ms，FPS 36；其中 layout 阶段 9.7ms/帧为主瓶颈——条带填充宽度绑定 prop，每次变化触发整树 `reconcile_layout_snapshot`（dirty layout span 触发布局失效）。

| 步骤 | 措施 | 实测结果 | 状态 |
| --- | --- | --- | --- |
| 1 | 条形填充改自定义 paint 组件 `BarProgress`（`#[property] frac`，固定几何、只失效绘制；`app/src/ui.rs`） | wall 24.5→17.8–19.8ms，FPS 36→44–48；layout 9.7→3.4–4.3ms（余为 presented-op 固定成本：dirty walk + 文本准备）；render 4.8–5.6ms、flush 1.7–1.9ms 基本不变 | 已验证 |
| 2 | TP_INT 电平门控触摸轮询（`Cst816Touch::interrupt_asserted()` + 每 16 次空闲 drain 兜底；`targets/esp32s3/src/touch.rs`、`surface.rs:poll_event`） | 空闲 op 的 input 1.95→1.24ms（I2C 读仅占 0.75ms）；presented 帧 input 纹丝不动 3.3ms → 该阶段成本在 mirui 输入处理而非硬件读；tap 手感实测正常，门控保留 | 已验证 |
| 3 | 环形拆 4 象限 `QuadrantRing`（象限角域 × 动画角域交集 prop，仅交界象限随旋转重绘） | 代码完成并随固件烧入；条形基准指示下**未做干净的环形前后对比** | 已实现，收益 `[待验证]` |
| — | GDMA 异步推送 | 条形模式下 flush 1.7–1.9ms → ~0.4ms，wall 仅再省 ~1.3ms | 未实施（搁置） |

mirui 条形现状构成（wall 17.8–19.8ms）：input 3.3 + systems 1.0 + layout 3.4–4.3 + render 4.8–5.6 + flush 1.7–1.9 + seed 1.07 + 间隙 ≈ 固定成本合计 ~11ms（layout/render/input/seed/systems 皆为 mirui presented-op 内部固定遍历，应用层无开关）。现实上限约 15ms（FPS ~60，仅轮询/mirui 内部优化时）；当前 44–48 FPS 已接近该上限。

附带事实（已验证）：单 PSRAM 帧缓冲（`buffer_count=1`）下 mirui 版稳态内堆占用 78KiB，Slint 版 13KiB——差距主因是 mirui 帧缓冲与渲染期分配，详见代码注释与历史决策记录；不影响本优化条线结论。

## Slint 版耗时分布（已验证）

条形模式：FPS 128–138，帧周期 ~7.3ms。`slint-phase.log` 实测（每行 60 帧均值）：

| 环节 | µs/帧 | 说明 |
| --- | --- | --- |
| `draw_if_needed` 总计 | 4800–5900 | |
| └ Slint 内部（布局/场景准备/脏区解析） | ~3470–3580（恒定） | 总计减 render_fn、write 逐块相减得到；含 `anim-pct` 布局绑定求解 |
| └ `write_line`（QSPI 推送 14 行） | 850–1650 | 随填充宽度相位变化；逐行窗口 + 64B 分块（同 mirui 驱动限制） |
| └ `render_fn`（行光栅） | 510–690 | ~43µs/行，SRAM 行缓冲直写 |
| `touch.read()` | 475（恒定） | 主循环每轮 I2C 读，Slint 侧未加门控 |
| yield 1ms + 循环间隙 | ~1400 | 高刷让出，保 sampler/touch 存活 |

环形模式：FPS 20–21（帧周期 ~50ms，仅帧率实测，无纯环形分阶段块）。

Slint 条形远快于 mirui（137 vs 45 FPS）的主因：行缓冲直推（无 PSRAM 帧缓冲写、无每帧全屏 clear）、布局求解器轻、无 dirty-walk/seed_prev 固定成本。

## 对比总表（条形基准）

| 指标 | mirui 版 | Slint 版 |
| --- | --- | --- |
| FPS（条形，release） | ~62（wall 14.1ms；dev 定制档 ~50） | ~165（帧周期 ~6ms；dev 128–138） |
| wall（release） | 14.1ms（稳态）/ 15.7ms（尖峰） | ~6ms |
| 推送增量 | 脏矩形窗口，112 chunks（2.6%） | 逐行，14–15 行/帧 |
| 最大单项 | render ~4.0ms + layout ~3.5ms（皆 mirui 固定成本，见下深挖） | Slint 内部 ~3.5ms（布局绑定） |
| 触摸轮询 | TP_INT 门控已实施 | 未门控（恒定 475µs/帧） |

## mirui render 阶段深挖（2026-12-19，已验证）

背景：条形模式 render 4.8–5.5ms/op 一直未降，曾怀疑自定义 `DrawCommand::Fill` 走逐像素四边形填充。实测推翻该归因：

| 实验 | 结果 |
| --- | --- |
| 填充计数器：`fill_rect_inner` 各分支命中 | calls ≈120/30op，全部走对齐 memcpy 快路径，generic_px=0 |
| panic 路由探针（`dispatch_fill_quad` / `fill_rect_transformed` 入口） | 均未触发；填充实际经 `dispatch_fill → fill_rect_inner` |
| paint 函数计时（应用侧） | 函数总时 ≈300µs/op（draw 两次 ≈297µs），仅占 render 的 ~7% |
| 分段计时（render 主路径） | prep_req ≈0.10ms、make ≈0.30ms、regions ≈3.8ms（其中 clear ≈0.23ms、output_prepare ≈0.18ms、**draw_prepared_region ≈3.2ms**）、after ≈0.05ms |
| 区域内分段 | transforms ≈0.12ms、visibility/coverage ≈1.1ms、render_views ≈1.4–2.0ms（view.paint 调用 4 次/op，其中偶发单次 11.3ms 尖峰，与帧率数值变化时 72px 字形光栅化时点吻合） |

结论：render 成本在 mirui 树遍历/覆盖计算/逐节点 paint 分发机制（`draw_prepared_region` 占 ~75%），不在像素光栅化；与 layout 同属 presented-op 框架固定成本，应用层无开关。曾试给 mirui 打两版填充快路径补丁（`quad.rs` 内芯覆盖、`transformed.rs` 平移跨行覆盖），实测均未命中实际路径且无收益，已全部回退、无保留。另：条带圆角（radius 7）会使填充改走 SDF 角覆盖路径，render 升至 12–14ms，已确认保持 radius 0。
后续压缩（2026-12-19，已验证，补丁保留在 mirui 仓）：给 `PreparedPaint` 的覆盖与仿射缓存加跨帧持久化——逐节点印章由布局矩形、仿射、输出缩放、几何纪元（快照字体/文本输入或本地布局变化时递增）、核心组件类型修订（Style/Transform/Transform3D/BackgroundBlur/Scroll*）与该节点匹配 view 的过滤类型修订混合而成；印章一致直接命中，任一修订变化（如帧率文本改内容）只使相关节点回退重算。涉及 `ecs/world.rs`（按 key 修订查询/注册）、`ui/render_system/{prepared_paint,damage,layout_snapshot}.rs`。实测条形模式 render 4.65→3.97ms（尖峰帧 5.37→4.80ms），wall 17.9→17.5ms，FPS ~47→49–50。剩余 render 约 4.0ms 中 `render_views` 的 paint 分发与文本绘制（1.4–2.0ms）为下一杠杆，需文本绘制布局缓存层面的单独调查，本轮未动。
本轮深挖（2026-12-19，条形模式分段计时，临时探针已全清除）：layout 阶段构成 = 头部（`reset_paint_preparation`/`invalidate_queries`）~0.39ms + dirty 预检双行走 ~0.74ms + 快照协调 ~0.66ms（文本布局行走 0.27ms、local 快路 ~0、最终求解从不触发——帧率文本宽度变化被单调 intrinsic 吸收）+ `collect_dirty_walk` ~1.44–1.71ms + hit 几何更新 ~1.05ms，其余杂项小计 <0.2ms。input 阶段 3.3ms 主体是 `lifecycle::prepare` 内的绑定刷新：真实 demand-flush 1 次/帧约 2.2ms（effect 求值与标脏插入），其余 ~11 次空转 prepare 约 0.35ms；`sync_platform_input` 的 `native_state` 原每帧多次全量 prepare，已加无服务快路径（总量中性，避免重复）。**已保留补丁**：hit 几何更新门控（布局矩形哈希 + HitTarget/IgnoreHitTest 成员修订 + Scroll/Transform/Hidden 修订，命中跳过全树采集；hit 段 1.05→0.53ms，layout 稳态 4.05→3.55ms）、文本几何 publish 门控（仅 text 变化或布局重算时发布）。**已回退**：prepare 跨调用备忘（迭代 360→90/30op，但印章计算成本抵消，净时长不变）。剩余大项：`collect_dirty_walk` 全树行走（需子树脏标记剪枝，风险中）、绑定刷新真实求值 ~2.2ms（信号 churn + effect 机制）、seed 行走 1.15ms、render 内 paint 分发 1.4–2.0ms。
release 复测（2026-12-19）：`scripts/flash-switch.ps1` 默认已切 `--release`（fat LTO + opt-z + 关 debug assertions/溢出检查）。mirui 各 CPU 阶段普遍 −15~22%（layout 3.55→2.78ms、render 3.97→3.53ms、input 3.2→2.5ms、seed 1.15→0.91ms；flush 硬件段 ~1.6ms 不变），wall 17.3→14.1ms、FPS ~50→~62，固件 bin 3.69MB→1.76MB。Slint 同步受益：draw_if_needed 4.8–5.9→3.4–4.4ms/帧，FPS ~128–138→~165。此后全部性能数字以 release 为准。
官方 `ProgressBar` 替换自绘条实测（2026-12-19）：删除自绘 `BarProgress` 组件与 paint（~48 行），改用内置 catalog 的 `ProgressBar`（同为 track+fill 双 Fill、默认圆角 0、默认主题色一致，且白带 tap/drag 交互）。release 稳态：layout 2.78→2.92ms（+0.14ms，交互回调注册参与遍历）、render 3.53→3.40ms（−0.13ms）、wall 14.09→14.14ms，基本中性；保留官方组件（代码更简、语义一致）。
印章补丁回退与 flush 备忘（2026-12-19）：上文「后续压缩」段的覆盖/仿射跨帧印章经 mirui 测试套件验证不健全（seed 行走直取缓存绕过校验、affine 单一全局 epoch 被首节点回写污染、印章键漏 WidgetTransform 修订与外部状态测量），健全化后的校验成本（seed +0.56ms、render +0.25ms）超过收益，已全部回退至上游形态（`prepared_paint`/`damage`/`layout_snapshot`/`world` 印章代码清零，prepared_paint 测试 17/17 绿）。A/B 实测：无印章 render 3.39ms 与有印章版 3.40ms 无差异，原「4.65→3.97ms」归因不成立（与 release 与官方 ProgressBar 替换混杂）。Slint 式写侧 epoch 改为只备忘 `flush_bindings`（reactive epoch + PaintWake ready + classes/anim pending 布尔键控，不跳过 reconcile 心跳——`lifecycle::prepare` 整段备忘因违反 reconcile 活跃契约被测试拒绝）：input 2580→~2550µs，空转 prepare 的大头在 plan 计算与 reconcile 行走。最终稳态（release）：input ~2.55ms、systems ~0.66ms、layout ~2.79ms、render ~3.39ms、flush ~1.59ms、seed ~0.89ms、wall ~13.73ms。

附带变更（已验证）：两版固件开机默认直达条形测试页（mirui `model.rs` 的 `high_refresh: true, test_ring: false`；Slint `dashboard.slint` 同款默认值），免手动点击；仪表盘仍可由测试页按钮切回。

## 未实施候选（估算，`[待验证]`）

| 对象 | 措施 | 预期收益 | 风险/备注 |
| --- | --- | --- | --- |
| Slint | TP_INT 门控 `touch.read()`（mirui 已验证同款） | −0.43ms（FPS →~145） | 低 |
| Slint | 条带填充改 clip + transform 位移，免 `anim-pct` 布局绑定 | internal −1.5~2ms（FPS →~170） | 中，需以 `[SPHASE]` 复测确认内部段下降 |
| Slint / mirui | GDMA 异步推送（行/矩形级 DMA + SRAM bounce） | write/flush −~1ms（Slint FPS →~160 单独计） | 高，两板级驱动同此改造 |
| mirui | 环形象限拆分收益验证 | — | 等环形重启时再测，当前搁置 |

## 收尾待办

1. 移除诊断插桩：mirui 侧 `board::PhaseLogPlugin` 与 `PerfReportPlugin` 注册（`targets/esp32s3/src/main.rs`），Slint 侧 `[SPHASE]` 计数器（`targets/esp32s3-slint/src/platform.rs` 的 `RENDER_US/WRITE_US/LINE_COUNT` 与主循环输出）——正式固件不应带每 30/60 帧日志。
2. 重启环形优化时补测：mirui 象限拆分前后对比、Slint 环形分阶段分布。

## 复现

```powershell
powershell -File scripts/flash-switch.ps1 mirui   # 或 slint
powershell -File .omc/scripts/readport.ps1 -Seconds 16
# 开机已直达条形测试页（2026-12-19 起），无需触摸；读 [PHASE]（mirui）/ [SPHASE]（Slint）行
```

关键日志（`.omc/logs/`）：`mirui-opt1.log`（paint-only 后）、`mirui-barint.log`（触摸门控后）、`slint-phase.log`（Slint 分布）。
