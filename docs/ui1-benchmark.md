# ui1（core-only mirui）四页复测基准

> 适用范围：`wsesp32-rs` 的 ui1 固件（`targets/esp32s3-ui1` + `app-ui1`：单个 paint-only `CoreDemo` 组件复刻看板/bar/ring/complex/image 五页），作为后续 **ui1 vs embedded-graphics** 对比的事实源。
> 事实出处：2026-12-19 同板（COM3）release 实测，原始日志在 `.omc/logs/bench-ui1re-{bar,ring,complex,image}-20261219.log`；干净构建锚点日志 `.omc/logs/bench-ui1-fpsfix-20261219.log`。eg 对照数字引自 [条形页基准](three-ui-bar-benchmark.md)、[复杂页基准](three-ui-complex-benchmark.md)、[图片帧循环页基准](three-ui-image-benchmark.md)（同板 2026-12-19，非本轮复测）。

## 测量方法

- diag 构建：临时装入 `board::PhaseLogPlugin` + `PerfReportPlugin`（40 KiB trace budget，sink 打印 `[PERF]` span 均值），逐页用编译期开机页常量（`model.rs` 的 `page:` 初值）选择页面后烧录，16 s 串口捕获；采完恢复干净构建（看板开机）重新烧录。
- 稳态统计：丢弃前 2 个 `[PHASE]` 窗口（每窗 30 ops），其余算术均值；FPS 取 `[UI1]` 尾部窗口值。
- diag 呈现率系统性低于 clean：bar 页 diag 87 FPS vs clean 111–113 FPS（PhaseLog-only 口径 111–112），约 −22%；diag heap 75–77 KiB 含 40 KiB trace 缓冲，clean 为 33–34 KiB。跨页比较统一用 diag 口径；与 eg 对比时须注意 eg 基线为 phase-only diag（额外开销约 2%），两边 diag 开销不对等（见局限）。

## 四页结果（diag 口径，ms/帧）

| 页 | diag FPS | wall | input | systems | layout | render | flush | seed | flush chunks（推/扫） |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| BAR | 87 | 10.10 | 0.73 | 0.49 | 2.28 | 3.32 | 1.01 | 0.81 | 28 / 112（clean 14 / 112） |
| RING | 16 | 59.83 | 1.76 | 0.51 | 2.23 | 40.34 | 12.62 | 0.87 | 528 / 1840 |
| COMPLEX | 15 | 64.79 | 1.75 | 0.51 | 2.21 | 31.73 | 26.25 | 0.83 | 1360 / 1840 |
| IMAGE | 18 | 54.68 | 1.73 | 0.52 | 2.23 | 19.43 | 28.42 | 0.85 | 1840 / 1840 |

每页 PSRAM 1168 KiB（两构建一致）；heap diag 75–77 KiB / clean 33–34 KiB。bar 稳态窗口 42 个，ring/complex 5 个，image 7 个；全程零 APP_BUILD_ERR/STEP_ERR/PANIC。

各页热点 span（均值）：

- **BAR**：`frame.render_region` 3.00ms、`frame.collect_dirty` 2.21ms、`render.draw_tree` 2.14ms、`dirty.walk` 0.90ms、`frame.seed_prev` 0.78ms；`draw.entity` 630µs×8/帧。
- **RING**：`render.draw_tree` 36.0ms、`draw.entity` 32.3ms×4/帧、`draw.view_dispatch` 17.6ms×2 —— 环形分段绘制本体即大头（`sw.fill_path` 3.65ms×约 6/帧、`sw.fill` 64µs×约 152/帧）；flush span 12.5ms。
- **COMPLEX**：`draw.view_dispatch` 4.09ms×1（单组件分发不贵），`sw.fill` 55µs×约 211/帧为绘制主体；`frame.collect_dirty` 2.13ms、input span 1.34ms。
- **IMAGE**：`frame.flush` 28.2ms、`render.draw_tree` 15.1ms、`draw.entity` 11.5ms×4/帧、`draw.view_dispatch` 7.14ms×2（CoreDemo 每帧 2 次调用点：主页体 + 帧号角标所在层）。

## 结构性观察

- **框架固定成本与页面无关**：layout ≈2.2–2.3ms、systems ≈0.5ms、seed ≈0.8–0.9ms 在四页恒定（单视图树每帧遍历/collect/ack 的固定开销），这部分是 ui1 相对 eg 的先天差（eg 无此层）。
- **input 相位在低帧率页升至约 1.75ms**（bar 0.73ms），与帧周期正相关，疑与事件排空/轮询等待有关，成因未定，记为待查项。
- **flush**：bar 页 S3 跳块有效（clean 14/112 chunks）；整页变化的 ring/complex/image 基本全推或大半推（528–1840 chunks），跳块无收益、符合预期。image flush 28.4ms 与 eg 的 23.6ms（1800 chunks）同量级，单 chunk 成本略高。
- **render 本体差异**：ring 40.3ms 与 complex 31.7ms 的主体是页面绘制图元数量（fill_path/段填充），非框架分发；image render 19.4ms 中 `draw_tree` 占 15.1ms，为走树+blit 路径成本。

## clean 锚点

- BAR clean（无诊断插件）：**111–113 FPS**，flush 14/112 chunks，heap 33 KiB（`bench-ui1-fpsfix-20261219.log`）；仅 PhaseLogPlugin 时 111–112 FPS。

## eg 对照基线（引用，非本轮复测）

同板 2026-12-19 专项基准（retained mirui 时期同轮采集；eg 为 phase-only diag，额外开销约 2%）：

| 页 | eg FPS | 周期/ms | eg flush | eg 框架成本构成 |
|---|---:|---:|---|---|
| BAR | 136.9 | 7.30 | 1.50ms（112 chunks） | render 4.35ms，其中约 3.9ms 为 clip 外文本字形重放浪费，可见绘制仅约 0.41ms |
| COMPLEX | 22.0 | 约 45 | 26.6ms（1840 chunks） | 框架 17.1ms（render 直绘图元，无布局/绑定层） |
| IMAGE | 29.0 | 约 34.5 | 23.6ms（1800 chunks） | 框架 8.8ms（PSRAM FrameCache 行拷贝） |
| RING | 无同轮基线 | — | — | 见 [综合对比报告](three-ui-framework-comparison-report.md) §7：RING 未做三套同轮对比 |

## 初步差距（diag 口径，待正式对比轮确认）

- **BAR**：ui1 clean 111–113 vs eg 约 137 → 约 −20%；ui1 diag 87 与 eg diag 136.9 不可直接比（span 埋点开销不对等）。差距主体是框架固定层（layout+seed+systems ≈3.9ms）对冲 eg 的字形重放浪费（约 3.9ms）。
- **COMPLEX**：ui1 wall 64.8ms（render 31.7 + flush 26.3）vs eg 约 45ms（框架 17.1 + flush 26.6）：flush 同级，差距几乎全在 render 本体（CoreDemo 单组件内约 211 fill/帧 vs eg 图元直绘线性成本）。
- **IMAGE**：ui1 wall 54.7ms（render 19.4 + flush 28.4）vs eg 约 34.5ms（8.8 + 23.6）：render 差约 10.6ms（draw_tree 走树 + blit 路径），flush 差约 4.8ms。
- **RING**：eg 无基线，ui1 diag 16 FPS / render 40.3ms 为当前唯一记录；后续对比需先给 eg 补测 ring 页。

## 测量局限

- diag 构建呈现率系统性低于 clean（bar 页约 −22%），ring/complex/image 无 clean 锚点，本表 FPS 为 diag 呈现值、阶段值为 diag 相位值。
- 每页仅一轮 16s 捕获（ring/complex 稳态窗口各 5 个）。
- eg 数字引自专项文档（不同 diag 口径、retained 时期批次），未与 ui1 diag 构建同轮复测；正式 ui1 vs eg 对比轮应统一口径（双方 phase-only 或双方 clean FPS + flush chunks）。
