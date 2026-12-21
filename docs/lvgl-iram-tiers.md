# LVGL IRAM tiers（2026-12-21 板上实测）

> 适用范围：`targets/esp32s3-lvgl` 的 `lvgl-iram` / `lvgl-iram-frame` / `lvgl-iram-fast` 三档 IRAM 放置（24/64/104 KiB 累进预算，与 eg/slint/mirui 同构）。配套：[lvgl-four-page-benchmark.md](lvgl-four-page-benchmark.md)、图 [lvgl-iram-tiers.svg](lvgl-iram-tiers.svg)。日志 `.omc/logs/lvgliram-*.log`，零 PANIC。

## 落地

- `Cargo.toml`：`lvgl-iram`、`lvgl-iram-frame=["lvgl-iram"]`、`lvgl-iram-fast=["lvgl-iram-frame"]`（boot 页 feature 已有：`boot-bar` 等）。
- `build.rs`：`write_rwtext_hook` 从空 hook 扩为三档 `place()`（BASE/FRAME/FAST pattern 表 + 预算 ASSERT + frame 起 `.stack ≥ 96K` ASSERT + `--require-defined=__lvgl_iram_start` + hook env 未开时 panic），与 [eg/slint build.rs](../targets/esp32s3-eg/build.rs) 同款；feature 关时 hook 仍只写空 start/end 标记，默认构建不变（`.rwtext` 0x3ffc 的 esp-hal 默认内容）。
- `.cargo/config.toml` 无需改：`ESP_HAL_CONFIG_USE_RWTEXT_LD_HOOK=true` 原已设置（空 hook 即为此预留）。
- 关键差异：热点渲染器是 C 代码。oxivgl-sys 以 cc + xtensa-gcc 编 LVGL 且带 `-ffunction-sections`（实测中间 `.o` 有 `.text.<func>` / `.literal.<func>` 分节），故普通符号名 pattern（`lv_draw_sw_fill`、`lv_timer_handler`、`draw_main` 等）与 Rust mangled pattern 共用同一 `place()` 规则，不必改 oxivgl 编译开关。静态函数同名分节（`draw_main` 三处：bar/slider/arc）一并命中，无害。

## Pattern 分组（基线 nm -S 体积，2026-12-21 默认 release ELF）

| 档 | 内容 | 符号体积 |
| --- | --- | --- |
| BASE | `lv_draw_sw_blend*`（6,012 B）+ `lv_draw_sw_fill`（1,707 B）+ Rust `flush_cb`（1,718 B）+ `display*` | ≈9.5 KiB |
| FRAME | Rust `__main` 闭包（29,575 B，LTO 内联主循环）+ `lv_timer_handler` / `lv_display_refr_timer` / `refr_area` / `refr_obj_and_children` / `lv_obj_redraw` / `lv_obj_draw` + esp-hal SPI master + `board_uptime_ns` | ≈35.2 KiB |
| FAST | `lv_draw_rect` / `lv_obj_init_draw_rect_dsc` / `lv_draw_sw_border`·`line`·`triangle`、`lv_obj_refr*`、label 文本迭代 + 字体位图、`lv_bar*`/`draw_main`/`draw_indic`、`lv_arc_event`/`lv_draw_sw_arc`、image 绘制（`img_draw_core` 等）、`lv_obj_event`、其余 Rust crate 符号 | ≈38 KiB 增量 |

冷代码（theme init、flex/grid layout、indev read、transform）留在 Flash。

## 实测 payload（marker 差，含 literal 池）

| 档 | payload | 预算 | `.rwtext` | `.stack` |
| --- | ---: | ---: | ---: | ---: |
| base | 10,098 B | 24 KiB | 0x6770 | — |
| frame（累进） | 49,442 B | 64 KiB | — | ≥96 KiB（断言通过） |
| fast（累进） | 87,513 B | 104 KiB | 0x195d8 | 0x21b28（138,280 B） |

## 板上 A/B（COM3，DIO80，`[LVPHASE]` 60 帧窗口，丢首窗取均值）

BAR 阶梯（boot-bar）：

| 臂 | period | render | flush | bytes |
| --- | ---: | ---: | ---: | ---: |
| plain | 1.892 ms | 806 µs | 1,018 µs | 7,236 |
| lvgl-iram | 1.816 ms（−4.0%） | 750 | 1,008 | 7,223 |
| lvgl-iram-frame | 1.651 ms（−12.7%） | 623 | 996 | 7,228 |
| lvgl-iram-fast | 1.645 ms（−13.0%） | 621 | 995 | 7,218 |

四页 plain → fast：

| 页 | plain period（render/flush） | fast period（render/flush） | 差 |
| --- | --- | --- | --- |
| BAR | 1.892 ms（806/1,018 µs） | 1.645 ms（621/995 µs） | −13.0% |
| RING | 15.720 ms（10,510/813 µs） | 15.721 ms（10,477/651 µs） | ±0.0% |
| COMPLEX | 19.303 ms（13,002/4,737 µs） | 17.668 ms（11,618/4,435 µs） | −8.5% |
| IMAGE | 27.553 ms（11,112/15,747 µs） | 24.058 ms（8,165/15,521 µs） | −12.7% |

## 结论与口径

- 收益全部在 render：BAR render −23%（806→621 µs）、IMAGE render −26.5%；flush 为同步 SPI 写（BAR 7,168 B/帧），放置不变，故 period 收益上限受 flush 占比封顶（BAR flush 占 53%）。与 slint（period −47%，internal walk 为主）相比 LVGL 收益小一个量级：C 热循环（fill/blend）本身紧凑、Flash cache 命中率高，fetch-bound 占比低；FRAME 的 Rust 主闭包（29.6 KiB）贡献了大部分剩余收益（frame→fast 在 BAR 上持平）。
- RING 零收益：arc 路径（角度/正弦计算）为 compute-bound，非 fetch-bound，FAST 里的 arc leaves 无效——与 eg RING 的 fast 无收益同因（eg 22.38→22.36 ms），形态不同而结论一致。
- COMPLEX −8.5% 最小：其 render 大头在 32 条 spark bar + 指标条的 widget 分发（`lv_bar*`/`draw_main` 已在 FAST），仍有不可放置代码（style/layout 慢路径）占比。
- plain 基线复现四页基准（1.892/15.720/19.303/27.553 vs 1.88/15.7/18.7/27.4，COMPLEX 本轮略高），栈内前后比有效，跨栈类推仍须注意设备端口径与主机呈现口径差异（见四页基准文口径提醒）。
- 未做：更激进的 BASE 扩容（`lv_draw_sw_*` 全家桶 25.8 KiB 符号体积可塞预算，但 BAR frame≈fast 已证明边际收益低）；DMA flush（flush 已是同步 SPI 且放置不变）；clean 档的栈高水位长测（fast `.stack` 138 KiB，有断言兜底）。

## 复现

```powershell
Set-Location targets/esp32s3-lvgl
cargo build --release --features boot-bar,lvgl-iram-fast
espflash flash -p COM3 --flash-size 16mb --flash-mode dio --flash-freq 80mhz ..\..\target\xtensa-esp32s3-none-elf\release\wsesp32-esp32s3-lvgl
# 仓根采集：powershell -File .omc/scripts/readport.ps1 -Seconds 14
```

测量后板上已恢复默认固件（无 feature，boot-bar），crate target 亦已重建默认。
