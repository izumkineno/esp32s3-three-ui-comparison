# Slint 栈 IRAM 分档实测（mirui-iram 同思路移植）

> 适用范围：`targets/esp32s3-slint`（Slint + MinimalSoftwareWindow 行缓冲渲染栈）BAR 页帧周期。本文记录把 mirui-core 的 `mirui-iram*` 代码位置优化（见 [mirui-frame-timing.md](mirui-frame-timing.md)「BAR 分档实测」）移植到 Slint 侧的落点、分档与板上 A/B 结果。结论与 eg 侧相反：**Slint 稳态帧周期约腰斩（3.483 ms → 1.83 ms）**，内部遍历 `internal` 项从 1.70 ms 降至 0.57 ms，瓶颈确为取指。eg 侧同法无收益的对照见 [eg-iram-tiers.md](eg-iram-tiers.md)。

## 方案与结构差异

预算分档与放置机制与 mirui-core/eg 相同（24/64/104 KiB 累计档、esp-hal rwtext hook、字面量池成对、组非空与预算断言、frame 起栈预留 ≥96 KiB），不改 `app-slint` 与 `../mirui` 源码。

Slint 的热点分布经基线 nm 实测与 eg、mirui 都不同：

- Flash `.text` 总量 462,577 B（Slint 运行时 + 生成代码），远大于 eg（80 KiB）与 mirui-core。
- 主循环体被 LTO 内联进 embassy 主任务的 `__embassy_main_task_inner_function` 闭包（42,309 B，含行渲染、`display.write_line`、触摸投递），platform 的 `process_line` 无独立符号。
- 每帧渲染叶在 `i_slint_renderer_software`：`process_rectangle_impl`（5,410 B）、`RenderToBuffer::foreach_ranges`（5,376 B）等；场景遍历 `visit_item` 系列（约 13.9 KiB）、文本布局 `layout_lines` 系列（约 10.2 KiB）每帧在脏项上重跑。
- 生成代码 `InnerComponent::new` 系列合计约 40 KiB，但只在构造时运行，属冷代码，故意不搬。

分档内容：

| 档 | 内容 | 实际 payload |
| --- | --- | ---: |
| `slint-iram`（base） | 渲染叶：`process_rectangle_impl`、`RenderToBuffer*`、`display::*` | 11,278 B |
| `slint-iram-frame` | + 主任务闭包（`__main*`，含行渲染/write_line 内联体）、`esp_hal::spi::master::*`、`board_uptime_ns` | frame 组 46,756 B（累计 58,034 B） |
| `slint-iram-fast` | + `i_slint_core::item_tree*`（`visit_item` 遍历）、`i_slint_core::textlayout*`（`layout_lines`）、目标 crate 其余叶 | fast 组 37,951 B（累计 95,985 B） |

曾试纳入 `i_slint_core::window*`（输入分发 `process_mouse_input` 等）：链接期触发 104 KiB 预算断言失败。输入分发只在触摸事件时运行、非 BAR 稳态热点，已摘除（fast 组注释有记）。

## 涉及文件

| 文件 | 改动 |
| --- | --- |
| `targets/esp32s3-slint/Cargo.toml` | `slint-iram` / `slint-iram-frame` / `slint-iram-fast` 累计 feature；`boot-bar` |
| `targets/esp32s3-slint/build.rs` | `write_rwtext_hook()` + `place()` 分组放置（`__slint_base/frame/fast/iram_start/end`） |
| `targets/esp32s3-slint/.cargo/config.toml` | `ESP_HAL_CONFIG_USE_RWTEXT_LD_HOOK = "true"` |
| `targets/esp32s3-slint/src/main.rs` | `boot-bar` 时 `ui.set_test_image(false)` 直启 BAR 页；默认仍为开机 IMAGE 页 |

## 段大小实测（PowerShell 进 `targets/esp32s3-slint`，`cargo build --release --locked`）

| 配置 | `.rwtext` | Flash `.text` | `.stack` 预留 |
| --- | ---: | ---: | ---: |
| 默认（feature 关） | 0x4004（16,388 B） | 0x70ef1（462,577 B） | 0x43a18 |
| `slint-iram` | 0x6c14 | 0x6e439 | 0x40e08 |
| `slint-iram-frame` | 0x122b8 | 0x63029 | 0x35768 |
| `slint-iram-fast` | 0x1b6f8 | 0x59fd9 | 0x2c328 |

默认档与改动前基线逐字节同值（空 hook）；迁移符号位置经 nm 确认在 IRAM 段。fast 档总 `.rwtext` 112,376 B 中含 esp-hal 原有驻留约 16.4 KiB，新增 payload 95,985 B，距 104 KiB 预算余约 8 KiB——再加任何模块组前先算账，预算断言会在链接期拦下。

## 板上 A/B 实测（2026-12-20，DIO80，16 s 采样）

口径：`[SPHASE]` 60 帧窗口的 `period`（设备端帧起点间隔，与 eg `[EGPHASE] period` 同口径），排除首窗（开机满帧与 `fps=0` 位数效应），其余窗口等权平均。plain 77 窗，fast 145 窗 ×2 次复采。

| 固件 | period | draw | render_fn | write | internal | lines |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| plain（`boot-bar`） | 3483 µs | 3014 µs | 411 µs | 905 µs | 1698 µs | 14.2/fr |
| `boot-bar,slint-iram-fast`（采1） | 1834 µs | 1605 µs | 286 µs | 753 µs | 566 µs | 14.1/fr |
| `boot-bar,slint-iram-fast`（采2） | 1829 µs | 1601 µs | 285 µs | 748 µs | 569 µs | 14.1/fr |

- period 3.483 ms → 1.83 ms（−47%），两轮复采差 5 µs，可重复；与历史 plain 记录（约 3.45 ms）一致，口径有效。
- 收益几乎全在 `internal`（draw 中扣除行渲染与写屏的内部走查）：1698 → 566 µs。`visit_item`/布局的生成代码与 i_slint_core 走查代码在 462 KiB Flash `.text` 中取指成本高，搬 IRAM 后直接下降；`render_fn` 亦随渲染叶迁移降约 30%。
- 横向参照（口径各异，仅作量级）：eg plain 3.428 ms → eg fast 3.412 ms（无收益，见 eg 文档）；mirui-core host-stamped 1.320 ms（不同口径）。Slint fast 的 1.83 ms 已低于 eg 的 3.41 ms。
- write 项两版均随动画相位（填充宽度）变化（753 vs 905 µs 的差含相位分布噪声），仍是 SPI/行缓冲硬成本；touch 两版同量级。

复现命令：

```powershell
Set-Location targets/esp32s3-slint
cargo build --release --locked --features boot-bar,slint-iram-fast
espflash flash -p COM3 --flash-size 16mb --flash-mode dio --flash-freq 80mhz ..\..\target\xtensa-esp32s3-none-elf\release\wsesp32-esp32s3-slint
# 采样：.omc/scripts/readport.ps1 -Seconds 16，重定向进程 stdout 到日志（勿用 PS Out-File，见 eg 文档）
```

## 结论与风险

- 同一种代码放置优化在三栈结果迥异：mirui-core 大幅受益（取指主导）、Slint 腰斩（内部走查取指主导）、eg 无感（PSRAM 写与字形计算主导）。决定因素是热点代码 footprint 与取指缓存命中，不是优化本身；移植前应先看基线 nm 的热点符号分布与 `.text` 总量。
- 模式脆弱性：pattern 为长度前缀 mangled 名（含生成代码模块 `slint_generatedDashboard` 的路径片段），Slint 版本升级或 `.slint` 结构变动后须用 `xtensa-esp32s3-elf-nm -n -S -C` 复查；组断言只兜整组落空。
- fast 档距 104 KiB 预算仅余约 8 KiB，且 `.stack` 预留随占用降至 0x2c328（约 177 KiB），仍远超 96 KiB 下限断言；再扩档（如 `window` 输入分发或 image 页的 `draw_image_impl`/`draw_texture_line` 约 12.6 KiB）须同时考虑把 base/frame 让位或提高预算。
- 本机记录：`.omc/logs/slintiram-{plain-bootbar,fast-bootbar,fast-bootbar2}.log` 与同前缀 flash 日志。本文档完成时板上留 `boot-bar,slint-iram-fast` 固件，其后多轮实测已多次换板（当前板上状态见 [core-vs-app-four-page-benchmark.md](core-vs-app-four-page-benchmark.md)）；仓内 target 产物已恢复默认构建。
