# LVGL 版四页测试固件：绑定选型、移植与实测（2026-12-21）

> 适用范围：`targets/esp32s3-lvgl`（oxivgl 0.9.2 / LVGL 9.5.0，ESP32-S3，esp-hal no_std）四页测试固件（BAR/RING/COMPLEX/IMAGE）的 Rust 绑定选型、xtensa 构建路线、四页实现映射、首测缺陷与修复后实测。事实出处：2026-12-21 板上实测（COM3，DIO80、PSRAM 80 MHz），日志 `.omc/logs/lvgl-{bar,ring,complex,image}.log` 与 `.omc/logs/lvgl-fix-{bar,ring,complex,default}.log`、二分 `.omc/logs/lvgl-bisect-sparkoff.log`。跨栈对照见文末表；mirui 数字出处 [core-vs-app-four-page-benchmark.md](core-vs-app-four-page-benchmark.md) 与 [mirui-core-perpage-optimization.md](mirui-core-perpage-optimization.md)，slint/eg 历史值出处 [slint-iram-tiers.md](slint-iram-tiers.md)、[eg-iram-tiers.md](eg-iram-tiers.md)、[three-ui-complex-benchmark.md](three-ui-complex-benchmark.md)、[three-ui-image-benchmark.md](three-ui-image-benchmark.md)。

## 绑定库选型

| 候选 | 结论 | 依据 |
| --- | --- | --- |
| `oxivgl =0.9.2`（oxivgl-sys 0.2.6，LVGL 9.5.0） | **采用** | 唯一有 xtensa-esp32s3-none-elf CI 编译实证的绑定（其 CI 对 ESP32/CoreS3 双板交叉编译示例）；no_std + 缺省无 esp feature，crate 本体不拉 esp-hal（禁用其 `esp32s3` feature 以免与本仓 esp-hal 1.1.1 冲突） |
| `lvgl-rust 0.4.1+lvgl.9.6.0` | 不采用 | 设计可行但官方自述 CI 不编 Xtensa；小结构体 sret ABI 无处理，用 esp-clang 编 C 有静默损坏风险 |
| `lvgl 0.6.2`（LVGL 8.3） | 不采用 | xtensa-none-elf 构建已知损坏（上游 issue #102 至今未修）；唯一跑通案例是 esp-idf std 路线 |
| 手工 vendor LVGL C + FFI | 不采用 | 等于重写 oxivgl-sys（含 libc shims、补丁集），仅当采用路线失败时回退 |
| esp-idf + LVGL 组件 | 不采用 | std 目标与本仓 esp-hal no_std 板级代码不兼容 |

oxivgl 0.9.x 为 pre-1.0，必须精确钉 `=0.9.2` / `oxivgl-sys =0.2.6`。

## xtensa 构建路线（已验证）

- C 工具链：published oxivgl-sys 0.2.6 **不读** `ESP_TOOLCHAIN`（该机制是 upstream master 后来的重构），实际走 cc 默认探测；本机路线为 `CC_xtensa_esp32s3_none_elf=xtensa-esp32s3-elf-gcc`、`AR_…=xtensa-esp32s3-elf-ar`（写在 crate 的 `.cargo/config.toml` [env]），gcc 模式下小结构体寄存器返回与 rustc 一致。真 llvm 模式（esp-clang 编 C + ld.lld）需另装 `espup --extended-llvm`，本机未装；`.cargo` 中保留的 `ESP_TOOLCHAIN=llvm` 当前被忽略。
- bindgen 链：`LIBCLANG_PATH` 指 esp-clang 的 lib 目录；`CLANG_PATH` 故意指向不存在的 esp-clang clang，使 include 探测不注入宿主 clang 头（与 esp libclang 的 `stdint.h` 守卫冲突是首轮失败根因）；`BINDGEN_EXTRA_CLANG_ARGS` 补 picolibc 与 GCC 自带头路径。
- LVGL 源码：sys build 从 GitHub 下 `v9.5.0.tar.gz` 并校验硬编码 SHA256，一次成功；解压树缓存在 cargo build 输出目录，离线重编可直用，弱网时以该目录设 `LVGL_SRC_DIR`。
- `lv_conf.h`（crate `conf/` 下，经 `DEP_LV_CONFIG_PATH` 注入）：RGB565；堆 BUILTIN（TLSF）+ 512 KiB PSRAM 池（`reserve_pool` 须在 driver init 前调用）；字符串 CLIB；`LV_DEF_REFR_PERIOD=1`（照搬示例的 32 会把帧周期量化到 32ms 步长）；关 SYSMON 与 RGB888/ARGB8888 支持省 flash。
- 显示：PARTIAL 双缓冲 360×36×2 B（PSRAM 外部内存 16B 对齐），flush 回调同步写完后立即 `lv_display_flush_ready`；presented 以 `lv_display_flush_is_last` 计整帧。`write_area` 行步长 = 脏区宽×2，像素按 LE u16 取值做 BE 交换上 wire（与 eg 已上板路径同款）。
- 时基：driver init 后以 `lv_tick_set_cb` 覆盖为 `board_uptime_ns()/1_000_000`；触摸走 oxivgl PointerIndev（TIMER 模式），port 在 handler 内 20ms 节流轮询 CST816 并喂 PointerState，释放边沿另供主循环翻页（背光保持 init 满亮，不 cycle，与 eg 口径故意不同）。

## 四页实现映射

数据口径与 mirui-core 同源：permille = 墙钟 µs 的 1.6s 锯齿（0..9999），pct = permille/100，fps = 1s 窗口 presented 数，IMAGE 每呈现帧步进一帧（eg 口径）。页框 256×230 放屏幕 (52,37)，触摸释放边沿循环翻页，boot 页由 `boot-bar|boot-ring|boot-complex|boot-image` feature 选（默认 BAR）。

| 页 | LVGL 实现 |
| --- | --- |
| BAR | `lv_bar`（range 0..10000 直 poke permille、动画关、直角）+ montserrat_48 大数字 + ms 行（`10000/fps` 整除拼文） |
| RING | 四象限容器（各 115×115）内嵌全尺寸 arc，溢出裁剪只露本象限；轨道静态、点亮段按象限 overlap 裁剪后 `set_value` poke（不用 `set_rotation`，避免整对象失效） |
| COMPLEX | 页眉双 label + 32 根竖 `lv_bar` 火花条（先整 track 一次 `invalidate` 去重再逐条 poke）+ 4 行指标 label+bar（三角波）+ 16 色块（style 直设） |
| IMAGE | `lv_image` ×6 描述符共用 225×225 RGB565 数据（启动时 BE→原生 u16 一次性转换进堆），34×18 角标 label |

与 mirui 规格的已知偏差：内置 montserrat 最大 48 号，BAR 大数字达不到规格的 50×70 纹理像素盒；COMPLEX 火花条用竖 Bar 近似原矩形条；RGB565 字节序按代码推理与 eg 同款，颜色正确性 `[待验证]`（需目视判读，错时改 RGB565_SWAPPED 直送原 bytes）。

### 第五页 DASHBOARD（占用比看板，2026-12-21 补）

翻页循环第五页（BAR→RING→COMPLEX→IMAGE→DASHBOARD→BAR，`boot-dashboard` feature 可直开）：四行占用比条 + 数值，1Hz 更新——HEAP INT（内部堆 used/total KiB 与 %，esp-alloc free_caps）、PSRAM（external 同法）、LVGL HEAP（TLSF 池 used_pct，`lv_mem_monitor`）、FRAME BUSY（1s 窗 handler 总时/窗长 %）；底部 FPS + ms/frame 行。静态页仅在数值变化时呈现（实测 fps≈0–1、内部堆 7 KiB、PSRAM 1155 KiB 稳态），不参与四页周期对比。

## 首测与失效粒度修复（LVGL 通用教训）

首测四页全部可跑（零 PANIC），但三页有失效粒度缺陷，根因与修复均已实测锁定：

1. **BAR 双峰（1.89 / 25.9ms）**：bar 创建 range 0..1000 却传入 permille 0..9999，`lv_bar_set_value` 钳位后值不变即不再失效（`lv_bar.c` 钳位后等值 return），锯齿后 90% 区间帧由其余定时器零星驱动。修复：创建 max 改 10000。
2. **COMPLEX 整屏失效（82.1ms，259200B/帧）**：`lv_inv_area()` 失效区缓冲仅 `LV_INV_BUF_SIZE=32`，溢出时 LVGL 直接把整块 360×360 屏幕标脏（`lv_refr.c`）。spark 32 条逐条 `height()/y()` 失效 + 其余对象同周期合计远超 32 必溢出。修复：spark 改竖 Bar 先对 track 整区 invalidate 一次再 poke，32 个小失效区被包含去重，总失效区 ≤22。
3. **RING 整环失效（34.0ms，107640B/帧）**：`set_rotation` 使整个 230×230 arc 对象失效。修复：四象限拆分 + 只 poke 与点亮段相交象限的 overlap，flush 15.6ms→0.55ms。
4. **RING 点亮段错位/绕环多条（2026-12-21 用户目视，两轮）**：象限拆分初版只传 overlap 长度，`set_value` 恒从 bg 起点起画，头角在象限内部时点亮段粘住象限界限（超前多画、头部前方留缝）；初修改传长度+移起点后，头在象限后半时终点<起点，LVGL 顺时针绕环画 ~290° 长弧，裁剪到象限内即多条显示。终修：value 传终点偏移 `e-qs`（终点恒在 `qs+off` 之后），再 `lv_arc_set_start_angle(qs+off)` 移起点（仍扇区失效）；track/lit 另显式 knob 透明。同类裁剪：中心容器 75px 装不下 montserrat 行盒致 ms 行被裁（高度改 96）、BAR 提示行 y222 超页框 230（改 212）。终态 RING 15.7ms、flush 0.78ms/~4.0KB/帧。

## 修复后实测与对比

`[LVPHASE]` 为 60 presented 帧窗口均值（设备端帧起点口径，与 eg `[EGPHASE]`、slint `[SPHASE]` 同族）。

| 页 | LVGL（修复后） | render | flush | bytes/帧 | mirui-core 优化后（主机呈现口径） | slint fast | eg fast |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| BAR | **1.88 ms** | 0.81 | 1.01 | 7168 | 1.304（shadow 构建）/ 1.47（直推） | 1.83 | 3.412 |
| RING | **15.7 ms** | 10.7 | 0.78 | ~4000 | 16.71 | 31.14（plain 33.42） | 22.36（与 plain 22.38 无差） |
| COMPLEX | **18.7 ms** | 12.4 | 4.69 | 32162 | 25.27 | 53.6 | 45.1 |
| IMAGE | **27.4 ms** | 11.0 | 15.7 | 101250 | 16.46 | 49.36 | 33.66 |

段大小：ELF text=1128537、data=9468、app≈1.14 MB（16 MB 的 6.95%）；运行时内部 heap_used≈4 KiB（LVGL 池与缓冲全在 PSRAM，psram_used≈1155 KiB）。

口径提醒：mirui 数字是主机时间戳呈现间隔（含 1 Hz 更新与调度），LVGL/slint/eg 是设备端帧起点间隔，跨栈不可直接类推倍速；栈内前后比有效（BAR 双峰消除、COMPLEX 82.1→18.7ms 为 4.4×、RING 34.0→15.7ms 为 2.2×）。slint/eg 的 COMPLEX/IMAGE 历史值出自旧驱动口径的三栈基准，跨期对比仅作量级参照。在同族设备端口径下，LVGL 四页中 BAR 与 slint fast 同量级（1.88 vs 1.83），COMPLEX/IMAGE 低于 eg/slint 历史值。RING 已于 2026-12-21 以 `boot-ring` feature 同轮补测（设备端口径，日志 `.omc/logs/ring-{slint,eg}-{plain,fast}.log`）：eg plain/fast 22.38/22.36 ms（230×230 整脏矩形 105800 B/帧，render 5.78、flush 16.35 ms，fast 无收益与 BAR 同因）、slint plain/fast 33.42/31.14 ms（行缓冲重绘约 90.6 KB/帧，write 18.2 ms 占大头，fast 收益几乎全在 internal 10.04→8.29 ms）；LVGL 约 4.0 KB/帧的象限 poke 使 flush 仅 0.78 ms。注意 slint/eg 的 ring 是 48 点阵形态，与 LVGL/mirui 的 arc 形态不同构，周期比只作量级参照。优化投入亦不对等：mirui 两形态做了逐页粒度优化，slint/eg/LVGL 基本只有 pacing、IRAM 放置试错与缺陷修复，此表是「优化后的 mirui」对「移植加试错后的三栈」、非同等投入横评。结论只到「LVGL 路线可行且四页可用」，不外推为框架优劣。

## 复现命令

```powershell
# 构建（crate 目录内；feature 选 boot 页，缺省 BAR）
Set-Location targets/esp32s3-lvgl
cargo build --release --features boot-ring
# 烧录（DIO80）
espflash flash -p COM3 --flash-size 16mb --flash-mode dio --flash-freq 80mhz ..\..\target\xtensa-esp32s3-none-elf\release\wsesp32-esp32s3-lvgl
# 采集（仓根目录）
powershell -File .omc/scripts/readport.ps1 -Seconds 18
```

本机记录：`.omc/logs/lvgl-{bar,ring,complex,image}.log`（首测）、`.omc/logs/lvgl-fix-{bar,complex,ring,default}.log` 与 `.omc/logs/lvgl-bisect-sparkoff.log`（修复轮）、`.omc/logs/lvgl-ring-{headfix,wrapfix}.log`（RING 点亮段两轮修复）。本文档完成时板上为默认固件（无 feature，停在 BAR 页）。
