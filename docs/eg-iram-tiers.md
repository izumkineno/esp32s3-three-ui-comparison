# eg 栈 IRAM 分档实测（mirui-iram 同思路移植）

> 适用范围：`targets/esp32s3-eg`（embedded-graphics 栈）BAR 页帧周期。本文记录把 mirui-core 的 `mirui-iram*` 代码位置优化（见 [mirui-frame-timing.md](mirui-frame-timing.md)「BAR 分档实测」）等价移植到 eg 侧的落点、分档内容与板上 A/B 结果。结论先行：**eg 侧同法迁移后稳态帧周期无收益（<0.5%，噪声量级）**，热点不在取指，下一步杠杆是重绘粒度而非代码放置。

## 方案要点

- 按累计 IRAM 预算分档：`eg-iram`（base，≤24 KiB）→ `eg-iram-frame`（≤64 KiB）→ `eg-iram-fast`（≤104 KiB），与 mirui-core 的 24/64/104 KiB 同档。
- 放置方式与 mirui-core 相同：esp-hal `ESP_HAL_CONFIG_USE_RWTEXT_LD_HOOK` 的 `rwtext_hook.x` 片段，字面量池与代码成对搬入 IRAM，组非空断言 + 预算断言 + frame 档起栈预留 ≥96 KiB 断言；feature 关时 hook 为空，默认行为不变。不改 `app-eg` 与 `../mirui` 源码，不删渲染内容。
- feature 开但未在 `targets/esp32s3-eg` 目录内构建（`.cargo/config.toml` 按 cwd 发现）时 build.rs 直接 panic，避免静默留在 Flash。

## eg 与 mirui 的关键结构差异

mirui 可按 paint/damage/frame 模块细拆（20/177/326 个符号）。eg 则相反：LTO 把 `draw_scene`/`draw_text`/`dirty_rects`/`write_rect`/`render_rect_impl` 全部内联，**没有独立符号**，帧循环主体住在 embassy 主任务的 `TaskStorage<F>::poll` 里（约 27,922 B，含渲染重放、脏矩形、flush 与主循环；sampler 任务的 poll 另有约 1,182 B）。因此 eg 的「帧档」只能整段搬 poll，无法像 mirui 那样按子路径分档。

分档内容（按基线 `xtensa-esp32s3-elf-nm -n -S` 实测符号大小选定）：

| 档 | 内容 | 实际 payload |
| --- | --- | ---: |
| `eg-iram`（base） | 叶原语：`Text::draw`（4,173 B，footer/标签文本）、`wsesp32_app_eg::ui/model` 剩余符号、`FrameTarget::fill_solid`、mono_font 字形映射、rounded-rectangle 扫描线、`Rectangle` 裁剪、ImageRaw 像素/迭代器 | 8,912 B |
| `eg-iram-frame` | + 两实例 `TaskStorage::poll`（帧循环主体，等价 mirui app::frame 档）、`esp_hal::spi::master::*`、`display::send_command`、`board_uptime_ns` | frame 组 33,106 B（累计 42,026 B） |
| `eg-iram-fast` | + `wsesp32_esp32s3_eg*` 剩余、`embassy_time*`、embedded-graphics/-core 其余实例化 | 仅 +251 B |

eg 热点总量只有约 42 KiB——poll 与 SPI 之外没有 mirui 式 ECS 变更追踪尾巴，fast 档近乎为空。

## 涉及文件

| 文件 | 改动 |
| --- | --- |
| `targets/esp32s3-eg/Cargo.toml` | `eg-iram` / `eg-iram-frame` / `eg-iram-fast` 累计 feature；`boot-bar`（见下） |
| `targets/esp32s3-eg/build.rs` | `write_rwtext_hook()` + `place()` 分组放置（`__eg_base/frame/fast/iram_start/end` 标记） |
| `targets/esp32s3-eg/.cargo/config.toml` | `ESP_HAL_CONFIG_USE_RWTEXT_LD_HOOK = "true"` |
| `targets/esp32s3-eg/src/main.rs` | `boot-bar` 时直启 BAR 页（`test_image=false`），仿 mirui-core `boot-bar`；默认仍为开机 IMAGE 页 |

## 段大小实测（PowerShell 进 `targets/esp32s3-eg`，`cargo build --release --locked`）

| 配置 | `.rwtext` | Flash `.text` | `.stack` 预留 |
| --- | ---: | ---: | ---: |
| 默认（feature 关） | 16,380 B | 80,549 B | 277,312 B |
| `eg-iram` | 25,236 B（payload 8,912 B） | 72,361 B | 267,880 B |
| `eg-iram-frame` | 58,472 B（payload 42,092 B） | 38,981 B | 235,288 B |
| `eg-iram-fast` | 58,724 B（payload 42,344 B） | 38,973 B | 235,032 B |

payload 为链接标记 `__eg_iram_end - __eg_iram_start`；迁移符号经 nm 确认位于 IRAM 地址段（`4037xxxx`）：`Text::draw`、两实例 poll、`half_duplex_write`。默认档 `.rwtext`/`.stack` 与改动前一致。`diag,eg-iram-fast` 组合亦可构建。

## 板上 A/B 实测（2026-12-20，DIO80）

口径：plain（无 diag）构建 `--features boot-bar` 与 `--features boot-bar,eg-iram-fast`，16 s 串口采样，`[EGPHASE]` 60 帧窗口加权平均；「仅条带窗」指 `bytes=7168 chunks=112` 窗口（排除 1 Hz 指标刷新窗 `bytes=8268`）。每版 79 窗 / 4,740 帧。

| 固件 | 周期（含 1 Hz 刷新） | 仅条带窗 | render | flush |
| --- | ---: | ---: | ---: | ---: |
| plain（稳态起采） | 3.433 ms | 3.383 ms | 2153 µs | 1051 µs |
| plain（开机起采） | 3.428 ms | 3.373 ms | 2146 µs | 1053 µs |
| `boot-bar,eg-iram-fast` | 3.412 ms | 3.365 ms | 2139 µs | 1049 µs |

- fast 相对 plain：含刷新 −0.5%、仅条带 −0.2%~−0.5%，落在 plain 两轮自身差异（条带 10 µs）量级内，判为无收益。flush 条带窗恒为 1019 µs（SPI FIFO 硬 bound），touch 两版同为 202–203 µs。
- plain 当日数值复现历史记录（3.418 ms 含刷新 / 3.364 ms 仅条带），口径有效；与 mirui 的 1.320 ms 为不同口径（mirui 为主机时间戳呈现间隔、eg 为设备端帧起点间隔）、不同成本结构，不可直接类推倍速。
- 易误判点：开机头 4 窗两版均为约 3.20 ms（render 约 1960 µs），那是 `fps=0` 时文本位数少的效应而非 IRAM 提速；比较须用开机后稳态窗（约第 6 窗起）。

构建/烧录命令：

```powershell
Set-Location targets/esp32s3-eg
cargo build --release --locked --features boot-bar,eg-iram-fast
espflash flash -p COM3 --flash-size 16mb --flash-mode dio --flash-freq 80mhz ..\..\target\xtensa-esp32s3-none-elf\release\wsesp32-esp32s3-eg
```

注意：`scripts/flash-switch.ps1` 在 PowerShell 5.1 下会被 espflash 的 stderr 日志打断，烧录以 espflash 直调 + 检查退出码为准；`.omc/scripts/readport.ps1` 用 `[Console]::Out` 直写，采样须重定向进程 stdout 而非 PowerShell 管道（`Out-File` 会得到空日志）。

## 结论与风险

- eg 稳态 render 约 2.14 ms 由 PSRAM framebuffer 写与字形遍历计算主导（diag 历史口径：文本/footer 重放约占 render 90%），约 42 KiB 热点循环体在 Flash 中已能被取指缓存覆盖，搬 IRAM 不改变瓶颈；这与 mirui 保留式组件树的查询/取指成本结构不同，同法不可类推。
- 下一步杠杆在重绘粒度：BAR 脏矩形帧跳过 footer/文本重放或缓存静态字形层，而不是代码放置；`eg-iram-frame` 单独档仅比 fast 少 251 B 叶符号，稳态同数，无需再烧。
- 模式脆弱性（与 mirui 同风险）：pattern 为长度前缀的 mangled 名（依赖 embedded-graphics 当前泛型实例化），依赖/工具链升级后须用 `xtensa-esp32s3-elf-nm -n -S -C` 复查；组断言只兜整组落空，单符号静默脱落不会被发现。poll pattern 同时搬入 sampler 任务 poll（约 1,182 B），无害。
- IRAM 余量宽裕：总占用 58.7 KiB，栈预留仍约 229 KiB。
- 本机记录：`.omc/logs/egiram-{plain-bootbar,plain-bootbar2,fast-bootbar,fast-final}.log` 与同前缀 flash 日志。
