# mirui-app（retained）IRAM 分档实测：core 优化方案在保留式应用上的尝试

> 适用范围：`targets/esp32s3` + `app/`（mirui 保留式组件树应用，区别于单视图的 `targets/esp32s3-mirui-core` + `app-mirui-core`）。本文记录把 mirui-core 已验证的优化方案移植到 retained app 的尝试与板上结果，核心项为 `mirui-iram*` 代码位置分档（方案背景见 [mirui-frame-timing.md](mirui-frame-timing.md)「BAR 分档实测」）。结论：**retained 是三栈中 IRAM 收益最大的一档——diag 口径壁钟 10.07 ms → 4.17 ms（−59%）**，且最初推迟做 IRAM 的理由（内部堆 99/100 KiB 已满）经核实是误判：堆为静态池，IRAM 占用冲的是 `.stack` 缺口。

## 尝试清单与结果

| core 方案 | retained/app 尝试 | 结果 |
| --- | --- | --- |
| BAR 移植配方（paint-only poke、permille、每 16 帧 yield、opt-level s、关 diag、DIO80） | 已移植并保留（`app/src/ui.rs` 的 `BarProgress` + `set_bar_anim` 直 poke） | 44–46 → 77–78 FPS（干净版）；归因 opt-s +18、关 diag +13、poke/permille/yield 仅 +3（retained 的 input 段由框架扫描主导） |
| IRAM 分档 `mirui-iram*`（24/64/104 KiB） | 本轮新落（见下） | diag 壁钟 10.070 → 6.137（frame） → 4.174 ms（fast）；MON 85.4 → 132.7 → 190.7 FPS |
| 派生信号绑定税修复（`bind_anim`） | 未移植：`app/src/ui.rs` 7 处 `visible:` 站点仍未审计 | core 记载修复值约 input −0.39 ms；retained 大树预计更大，未实测 |
| 同步 DMA flush（`SpiDmaBus`） | 未实施（GDMA 异步列为 deferred） | core 实测 bar 无收益、ring −1.1 ms；retained flush 大头预计同为 surface 影子扫描+拷贝 |
| D2 存储句柄提升（mirui 库内） | 自动生效：两 app 共用同一 mirui 库（现已提交于 mirui HEAD `195a401fa`） | core 上仅 −69 µs（噪声级）；在大树上的放大效应未单独在 retained 上实测 |
| epoch 大改 / F1–F6 系列 | 未在 retained 重试 | core 小树上全负已回滚；文档称翻盘点在 retained 大树，属未证假设，不作本轮目标 |

## 本轮落点（4 文件，default 全关）

| 文件 | 改动 |
| --- | --- |
| `targets/esp32s3/Cargo.toml` | 新增 `[features]`：`mirui-iram` / `mirui-iram-frame` / `mirui-iram-fast`（累计，24/64/104 KiB 预算）、`boot-bar`、`phase-log` |
| `targets/esp32s3/build.rs` | 自 mirui-core 移植 `write_rwtext_hook()`/`place()` 与 BASE（20）/FRAME（10）/FAST（16）pattern，仅 FAST 的两条 surface pattern 换成 retained crate 实测名：`_ZN82_$LT$wsesp32_esp32s3..surface..BoardSurface*` 与 `_ZN15wsesp32_esp32s37surface*` |
| `targets/esp32s3/.cargo/config.toml` | `ESP_HAL_CONFIG_USE_RWTEXT_LD_HOOK = "true"` |
| `targets/esp32s3/src/main.rs` | `phase-log` 门控 PerfReport/PhaseLog 插件（替换原注释行，默认仍关）；`boot-bar` 时 `anim_handle.toggle_test_mode()` 直启 BAR 页（handle 已暴露该方法，`app/` 未改） |

段大小（PowerShell 进 `targets/esp32s3` 构建，payload 为 `__mirui_iram_end - __mirui_iram_start`）：

| 配置 | payload | `.rwtext` | Flash `.text` | `.stack` 预留 |
| --- | ---: | ---: | ---: | ---: |
| 默认 | — | 0x4000（16,384 B） | 0x10d8a5 | 0x422b8（271,288 B） |
| `mirui-iram`（base） | 20,414 B | 0x8fc0 | 0x108a59 | 0x3d2f8 |
| `mirui-iram-frame` | 60,045 B | 0x12a90 | 0xff3cd | 0x33828 |
| `mirui-iram-fast` | 97,133 B | 0x1bb70 | 0xf61e5 | 0x2a748（173,640 B） |

base payload 与 core 逐字节同值（20,414 B，同库同符号）；frame/fast 总量与 core 同量级。`.stack` 在 fast 档仍为 96 KiB 断言下限的 1.7 倍以上；板上 fast 干净版 MON 堆读数仍为 99/100 KiB，与 plain 一致，证实 IRAM 占用不冲堆。

## 板上 A/B（2026-12-20，DIO80，16 s/臂）

口径：三臂均为 `--features boot-bar,phase-log[,mirui-iram-frame|mirui-iram-fast]`（diag 双臂同开，避免干净版 MON 整数粒度）。`[PHASE]` 30-op 窗口去首 2 后按 wall 排序取底部 75% 均值（剔除 1 Hz 指标刷新窗）；MON FPS 为去首样本均值（含刷新、含 diag 开销，与 PHASE wall 不同口径，互为交叉验证）。独立复算（verifier）与本文数值逐项一致；三臂日志零 `PANIC/STEP_ERR/APP_BUILD_ERR`。BAR 页证据为代码路径推断（`toggle_test_mode` 清全部测试标志即 BAR 页）加壁钟/FPS 签名，日志内无页面标记。

| 臂 | PHASE 窗数 | wall（稳态） | MON FPS（周期） | input / systems | layout | render | flush | seed |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| plain（boot-bar,phase-log） | 47 | 10,070 µs | 85.43（11.71 ms） | 2299 / 617 µs | 1607 µs | 2565 µs | 1099 µs | 416 µs |
| `mirui-iram-frame` | 72 | 6,137 µs（−39.1%） | 132.71（7.54 ms） | 1208 / 432 µs | 803 µs | 1626 µs | 997 µs | 238 µs |
| `mirui-iram-fast` | 102 | 4,174 µs（−58.6%） | 190.71（5.24 ms） | 712 / 215 µs | 483 µs | 1399 µs | 830 µs | 114 µs |

phase-log 构建含诊断开销（历史对照约 +0.5 ms 量级），干净版数值会更低 [INFERENCE]；臂间差值在同口径下成立。base 档仅构建未烧板（与 core 结论一致：frame 档已含主要调度热点）。

## 与 core 对比

| | mirui-core（单视图） | mirui-app（retained 大树） |
| --- | ---: | ---: |
| plain 周期 | 5.942 ms（干净版主机口径） | 10.070 ms（diag 壁钟稳态）/ MON 11.71 ms |
| frame 档 | 2.845 ms（−52.1%） | 6.137 ms（−39.1%） |
| fast 档 | 1.320 ms（−77.8%） | 4.174 ms（−58.6%） |
| fast payload | 99,705 B | 97,133 B |
| 每 KiB 收益（plain→fast） | 约 47 µs/KiB | 约 62 µs/KiB |

- retained 的初始壁钟约为 core 的 1.7 倍（diag 同口径对照历史值 13.4 ms 已含旧树状态，此处以同轮 A/B 为准），但 IRAM 的每 KiB 收益反而更高：大树每帧执行的 mirui 库代码足迹更大，`input`/`layout`/`seed` 三段降幅均在 68–73%，与 core 的取指归因一致；`flush` 降幅最小（1099→830 µs），因 surface 影子扫描/拷贝在数据侧。
- 终点差距仍在：retained fast 4.17 ms（diag 开）对 core fast 1.32 ms（干净）。剩余差在框架固定成本（retained 的 collect/seed/layout 结构性工作量），不在代码位置。
- 堆不是约束、栈缺口才是：retained `.stack` 由 271 KiB 降至 174 KiB（fast 档）仍远离风险区；但单步栈高水位未测，fast 档长期运行前建议补 sentinel 水位测量（core 已有方法）。

## 复现命令

```powershell
Set-Location targets/esp32s3
cargo build --release --locked --features boot-bar,phase-log,mirui-iram-fast
espflash flash -p COM3 --flash-size 16mb --flash-mode dio --flash-freq 80mhz ..\..\target\xtensa-esp32s3-none-elf\release\wsesp32-esp32s3
```

采样用 `.omc/scripts/readport.ps1 -Seconds 16` 并重定向进程 stdout（其 `[Console]::Out` 直写，PowerShell 管道 `Out-File` 会得到空日志）；烧录用 espflash 直调并核对退出码（flash-switch 在 PS 5.1 下会被 espflash stderr 打断）。

本机记录：`.omc/logs/retiram-{plain,frame,fast}-bootbar.log` 与同前缀 flash 日志。板上现为干净版 `mirui-iram-fast`（无 boot-bar/phase-log，默认开机页）；仓内 target 产物已恢复默认构建。未决项：绑定税派生信号移植、栈高水位测量、干净版（diag 关）三档复测以与 core 干净口径严格对照。其余三页（ring/complex/image）的 app 侧 plain/fast 实测与 core 四页完整对比见 [core-vs-app-four-page-benchmark.md](core-vs-app-four-page-benchmark.md)（该轮新增 `boot-ring`/`boot-complex` feature 支持开机直达）。
