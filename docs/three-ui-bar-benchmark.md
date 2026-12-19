# 三套 UI 框架条形进度条测试对比（mirui / Slint / embedded-graphics）

> 后续变更说明（2026-12-19）：三套固件之后默认启动到新增的 image 帧循环测试页，测试页顺序改为 bar → ring → complex → image → bar（见根目录 README）。下文数据与复现步骤保留当时 bar 页默认开机的实测语境；若用当前固件复现，需先按左按钮切到 bar 页，或暂时将各框架 `test_image` 默认值改回 `false`。

> 适用范围：`wsesp32-rs` 三套解耦 UI 固件（`targets/esp32s3` = mirui、`targets/esp32s3-slint` = Slint、`targets/esp32s3-eg` = embedded-graphics）在 Waveshare ESP32-S3-Touch-LCD-1.85C 上的 **条形（BAR）FPS 测试页** release 实测对比。
> 事实出处：2026-12-19 通过 `scripts/flash-switch.ps1` 依次切换三者、`.omc/scripts/readport.ps1` 采集 16 s 串口日志得到；原始日志见 `.omc/logs/bench-mirui-20261219.log`、`bench-slint-20261219.log`、`bench-eg-phase2-20261219.log`、`bench-eg-diag3-20261219.log`。除标注“历史探针”的数据外，均为本次板上实测；阶段均值已剔除启动预热窗口。

## 1. 测试条件与口径

### 1.1 硬件与测试页

| 项目 | 值 |
| --- | --- |
| 板卡 / MCU | Waveshare ESP32-S3-Touch-LCD-1.85C / ESP32-S3R8（240 MHz，8 MiB PSRAM，16 MiB Flash） |
| 屏幕 | ST77916 360×360 QSPI，40 MHz，阻塞半双工，单次事务 ≤64 B |
| 触摸 | CST816S，I2C 400 kHz，地址 0x15 |
| 测试页 | 三套固件均开机直达 **BAR FPS TEST** 页；256×14 进度条，1.6 s 锯齿（0→100%）动画；每 1 s 采样器发布一次 `MonitorData`；不进行触摸操作 |
| 构建 | `cargo build --release`（fat LTO、opt-z、关闭 debug assertions/溢出检查） |
| 采集方式 | 烧录后 16 s 串口捕获；FPS/CPU/MON 取 `up>=3s` 的 14 个 1 s 样本；阶段日志剔除前 1–2 个预热窗口 |

三套实现的小差异：mirui 使用官方 `ProgressBar`（默认圆角 0）；Slint 与 embedded-graphics 使用圆角 7 px 的 track + fill。三者进度条外框几何相同（256×14）。

### 1.2 各框架内部埋点与统计口径

| 框架 | 日志标签 | 统计窗口 | 字段与口径 |
| --- | --- | --- | --- |
| mirui | `[PHASE]` | 每 30 个 `Tick` op | `input` / `systems` / `layout` / `render` / `flush` / `seed` / `wall`（`FrameTimings` 六阶段 + 单次 op wall；**不含** `try_step` 外的 1 ms 让出与主循环动画/模型写入） |
| mirui | `[PERF]` | 每 60 个 op | `frame.*` / `draw.*` / `sw.*` 等内部 span；span 可嵌套/重叠，不可直接相加 |
| mirui | `FLUSH_MS` | 至多 1 行/s | 最近一次 flush 的耗时、按 64 B 块折算的整屏估计 `full_est`、像素块数 `chunks` |
| Slint | `[SPHASE]` | 每 60 个渲染帧 | `touch`（主循环 `touch.read()`） / `draw`（`window.draw_if_needed` 全程） / `render_fn`（逐行光栅化） / `write`（`write_line` SPI 推送） / `internal`（= draw − render_fn − write） / `lines` / `pixels` / `chunks` / `bytes` / `period`（渲染帧起点到起点） |
| embedded-graphics | `[EGPHASE]` | 每 60 个渲染帧 | `touch` / `sys`（快照拷贝 + 动画相位 + `dirty_rects`） / `render`（`render_rect` 总和） / `flush`（`write_rect` 总和） / `work`（循环起点到 flush 结束，即每帧 busy） / `wait`（`Timer::after_millis(1)` 实测） / `period` / `bytes` / `chunks` |
| embedded-graphics（`--features diag`） | `[EGDIAG]` | 每 60 个渲染帧 | 内部操作计数与分段耗时：`fill_calls/fill_empty/fill_px`、`iter_calls/iter_px`、`text_calls/glyphs/cells/runs`、`clear/label/scaled/frame/bar/footer` 分段 µs |

补充口径：

- `FPS` 来自 `MON ... FPS n`：采样器以实际 wall 时间归一化帧计数（`frames * 1_000_000 / window_us`），因此包含 1 Hz 文本刷新帧的抖动。
- `chunks` 均按 **像素数据 64 B 块** 计（32 像素/块），不含命令/窗口指令字节；`bytes = pixels × 2`。
- Slint 的 `touch` 是主循环每次循环累加后除以 60 个渲染帧；若存在未渲染的循环，会包含额外轮询。
- Slint 有真实的声明式布局（`VerticalLayout`/`HorizontalLayout` 等）；`internal = draw − render_fn − write` 是合并残余项，包含属性绑定求解（如 `anim-pct`）、脏项/布局/几何更新与场景准备，本次未把纯布局单独拆出，不能把 2.34 ms 全部归为布局。
- embedded-graphics 本身和 `app-eg` 都没有布局引擎/布局阶段：坐标、尺寸、文本矩形均由常量与手动偏移固定；文本在 `render` 的 `Text::draw` 内完成逐字符定位与字形位图遍历，不单独计入布局。
- mirui `[PHASE] wall` 与真实帧周期不是同一个量：实际帧周期以 `1000 / FPS` 为准（外面还有高刷新 yield 与动画更新）。
- embedded-graphics 的 `[EGPHASE]` 默认构建即启用；`[EGDIAG]` 仅在 `cargo build --release --features diag` 时编入（diag 构建会带来约 2% 的额外开销，仅用于内部拆解）。

### 1.3 复现命令

```powershell
# 三套固件默认均带各自的阶段诊断日志
powershell -File scripts/flash-switch.ps1 mirui
powershell -File .omc/scripts/readport.ps1 -Seconds 16 > .omc/logs/bench-mirui-20261219.log

powershell -File scripts/flash-switch.ps1 slint
powershell -File .omc/scripts/readport.ps1 -Seconds 16 > .omc/logs/bench-slint-20261219.log

# embedded-graphics：默认 phase-only 构建
cd targets/esp32s3-eg; cargo build --release; cd ../..
powershell -File scripts/flash-switch.ps1 eg -SkipBuild
powershell -File .omc/scripts/readport.ps1 -Seconds 16 > .omc/logs/bench-eg-phase2-20261219.log

# embedded-graphics：内部操作计数构建（仅用于 EGDIAG 拆解）
cd targets/esp32s3-eg; cargo build --release --features diag; cd ../..
powershell -File scripts/flash-switch.ps1 eg -SkipBuild
powershell -File .omc/scripts/readport.ps1 -Seconds 16 > .omc/logs/bench-eg-diag3-20261219.log
```

## 2. 总体对比

| 指标 | mirui | Slint | embedded-graphics |
| --- | --- | --- | --- |
| 实测 FPS（MON 均值，范围） | **58.1**（57–60） | **177.9**（168–187） | **136.9**（136–139） |
| 实际帧周期（1000/FPS） | 17.21 ms | 5.62 ms | 7.30 ms |
| 框架实测帧周期 | `wall` 14.25 ms（不含循环外等待） | `period` 5.58 ms | `period` 7.25 ms |
| CPU0（MON） | 90% | 77.8%（76–79） | 85% |
| 内部堆 HEAP（MON） | 96 / 100 KiB | 8 / 100 KiB | 0 / 100 KiB（仅瞬态分配，帧末归还） |
| PSRAM（MON） | 302 / 8192 KiB | 0 / 8192 KiB | 253 / 8192 KiB（整块 framebuffer 259,200 B） |
| 固件 app 大小（espflash 报告） | 1,109,488 B（6.77%） | 661,840 B（4.04%） | 135,712 B（0.83%，phase-only 构建） |
| 渲染帧缓冲 | 单块 360×360 RGB565 PSRAM framebuffer 259,200 B | 无 framebuffer；单行复用行缓冲 360×2 B = 720 B | 单块 360×360 RGB565 PSRAM framebuffer 259,200 B |
| 条形页脏区 / 每帧推送 | 256×14 矩形，112 chunks，7,168 B | 14–15 行；像素跨度随填充宽度变化（实测 376–3351 px/帧，均值 1834 px；19–111 chunks，均值 63 chunks；753–6703 B，均值 3669 B） | 256×14 矩形，112 chunks，7,168 B（条形帧） |
| 帧内主要耗时 | layout 3.00 ms + render 3.59 ms + input 2.58 ms + flush 1.66 ms + seed 0.89 ms + systems 0.66 ms | internal 2.34 ms + write 1.15 ms + render_fn 0.49 ms + touch 0.33 ms + wait/gap 1.27 ms | render 4.39 ms + flush 1.57 ms + touch 0.21 ms + sys 0.007 ms + wait 1.05 ms |
| 触摸输入方式 | `poll_event` 读一次/次 drain + TP_INT 门控（空闲时仅每 16 次 drain 兜底读一次 I2C） | 每循环直接 I2C 读一次，无 TP_INT 门控 | 每循环直接 I2C 读一次，无 TP_INT 门控 |
| 1 Hz FPS 文本刷新影响 | 约 1/3 的 30-op 窗口出现高耗时模式 B；折算每次约 +45.8 ms（layout +18.9 / render +18.4 / flush +5.7 / input +2.5） | 未观察到独立整帧尖峰；脏行范围自适应（14–15 行） | FPS 整数变化时同一帧渲染两脏矩形（text 256×129 + bar）；折算约 +23.6 ms/次（render +8.1 / flush +14.9） |

## 3. 分框架内部参数

### 3.1 mirui

`[PHASE]` 热身后 30 个 30-op 窗口；其中 20 个为 A 型（纯条形帧为主），10 个为 B 型（包含 FPS 文本刷新帧，layout/render/flush 同步抬升）：

| 阶段（µs/op） | A 型（n=20） | B 型（n=10） | 总平均（n=30） | 占总平均 wall |
| --- | ---: | ---: | ---: | ---: |
| input | 2552.7 | 2637.6 | 2581.0 | 18.1% |
| systems | 662.8 | 662.9 | 662.8 | 4.7% |
| layout | 2789.6 | 3420.7 | 3000.0 | 21.1% |
| render | 3387.8 | 4001.0 | 3592.2 | 25.2% |
| flush | 1595.7 | 1784.8 | 1658.7 | 11.6% |
| seed_prev | 886.0 | 889.1 | 887.0 | 6.2% |
| 六阶段合计 | 11874.6 | 13396.1 | 12381.8 | 86.9% |
| op 内其他（wall − 六阶段） | 1865.5 | 1871.7 | 1867.5 | 13.1% |
| **wall** | **13740.0** | **15267.8** | **14249.3** | 100% |

- 实测帧周期（MON FPS 反推）为 **17.21 ms**；`try_step` wall（14.25 ms）之外还有约 **2.96 ms**（含高刷新循环的 1 ms yield、`anim_pct` 模型写入、循环/调度开销；该部分未在 `[PHASE]` 中细分）。
- 波动范围（总平均，n=30）：input 2527–2669、layout 2784–3465、render 3380–4044、flush 1589–1790、seed 884–891、wall 13712–15340 µs。
- B 型窗口与 A 型差值折算（每窗口 30 op）：wall +45.8 ms，其中 layout +18.9 ms、render +18.4 ms、flush +5.7 ms、input +2.5 ms；对应 FPS 文本刷新带来的重布局/大字号文本重绘与更大脏区 push。
- `FLUSH_MS`：16 次日志中 14 次为条形帧 `chunks=112`、`last=1 ms`、`full_est=48–49 ms`（整屏 4050 chunks 外推估算）；2 次落在更大刷新（`chunks=465`，文本刷新附近）。
- 内存：HEAP 96/100 KiB（mirui 运行时/资源常驻内部堆）；PSRAM 302/8192 KiB（含单块 259,200 B framebuffer）。
- 内存构成：PSRAM 的 302 KiB = 单帧 framebuffer 253.1 KiB（259,200 B，`buffer_count=1`）+ 约 49 KiB 其余动态缓存/工作区（`AppConfig::mcu_standard` 允许最多 32 KiB text layout cache，`install` 为字体 `ResourceManager` 设了 32 KiB 上限，另有渲染 prepared-paint/damage/coverage、路径与脏区等内部 `Vec`；这些分配随实际用量增长，大块扩容在内部堆接近用满后进入 PSRAM）。HEAP 96 KiB 是 mirui 保留式框架状态：ECS world/组件存储、响应式组件树与属性绑定、布局/文本几何、软件渲染器工作区、默认 systems 与诊断/Perf 插件等；稳态不随 uptime 增长（非泄漏），100 KiB 内部堆仅余约 4 KiB。app 1.11 MB 主要为框架代码、widget catalog、字体等 flash/rodata，不占 RAM。

**同轮 `[PERF]` 内部 span（15 个统计块均值，观察内部比例用；span 存在嵌套，不能相加）：**

| span | count/op（平均） | 单次/阶段均值 | 说明 |
| --- | ---: | ---: | --- |
| `frame.render_region` | ~1 | 3327 µs | 对应 render 阶段主体 |
| `render.draw_tree` | ~1 | 2432 µs | 渲染树遍历/绘制分发 |
| `draw.view_dispatch` | ~3 | 342 µs | 每 op 约 3 次 view paint 分发（60-op 窗口 count≈180） |
| `sw.fill` | ~4 | 103 µs | 软件填充调用（count≈238/60） |
| `sw.fill_aligned` | ~4 | 45 µs | 对齐矩形填充走 memcpy 快路径 |
| `frame.collect_dirty` | ~1 | 2918 µs | dirty 收集/布局侧行走 |
| `dirty.walk` | ~1 | 1101 µs | dirty 树遍历子项 |
| `frame.input` | ~1 | 2117 µs | input 阶段内的 perf span（含绑定刷新/触摸等，小于整个 input 阶段） |
| `frame.systems` | ~1 | 461 µs | ECS systems |
| `frame.flush` | ~1 | 1403 µs | flush span |
| `frame.seed_prev` | ~1 | 861 µs | 上一帧脏区/覆盖种子 |
| `draw.entity` | ~15 | 486 µs | 每 op 约 15 次实体绘制（60-op count≈892） |

> 历史专项探针（同一测试页、早前 debug/opt 混合基线，仅用于内部构成比例）：render 阶段中 `draw_prepared_region` ≈ 3.2 ms（≈75%），其中 `visible_paint_coverage` ≈1.1 ms、`render_views` 1.4–2.0 ms；应用侧自绘回调合计仅 ≈300 µs（≈7%），填充全部走对齐 memcpy 路径，不在光栅化。layout 阶段约：头部 reset/invalidate ≈0.39 ms、dirty 预检双行走 ≈0.74 ms、快照协调 ≈0.66 ms、`collect_dirty_walk` ≈1.4–1.7 ms、hit 几何更新 0.53 ms。input 阶段：绑定刷新 demand-flush ≈2.2 ms、约 11 次空转 prepare ≈0.35 ms、CST816 I2C 读 ≈0.75 ms（当前已做 TP_INT 空闲门控）。

### 3.2 Slint

`[SPHASE]` 热身后 47 个 60-frame 窗口（去掉前 2 个启动窗口）：

| 字段 | 均值 | 范围 | 占 period |
| --- | ---: | ---: | ---: |
| touch（`touch.read()`） | 331.2 µs/fr | 329–332 | 5.9% |
| draw（`draw_if_needed` 全程） | 3971.8 µs/fr | 3217–4781 | 71.2% |
| └ render_fn（逐行 `render_fn`） | 488.9 µs/fr | 362–625 | 8.8% |
| └ write（逐行 `write_line` SPI） | 1145.2 µs/fr | 541–1784 | 20.5% |
| └ internal（draw − render_fn − write） | 2337.7 µs/fr | 2302–2390 | 41.9% |
| lines | 14.3 行/fr | 14–15 | — |
| pixels（行内像素跨度合计） | 1834.0 px/fr | 376–3351 | — |
| chunks（每行按 32 px 分块） | 63.3 块/fr | 19–111 | — |
| bytes（pixels×2） | 3668.6 B/fr | 753–6703 | — |
| period（帧起点间隔） | 5575.8 µs/fr | 4821–6415 | 100% |
| wait+gap（period − touch − draw） | 1272.7 µs/fr | 968–1324 | 22.8% |

- `internal` 非常稳定（标准差 29 µs），对应 `draw_if_needed` 中 `render_fn` 与 `write_line` 之外的合并开销：属性绑定/求值、声明式布局与几何更新、脏区/场景准备等（`anim-pct` 宽度绑定每帧触发）；当前埋点没有把纯布局求解从绑定/场景准备中拆开，因此只能确定 `internal` 整体为 2.34 ms。
- `period` 5576 µs → 179.3 FPS，与 MON 178 FPS 一致；剩余 `wait+gap` 1273 µs ≈ 1 ms `Timer::after_millis(1)` + 约 0.27 ms 循环/动画更新/调度开销。
- 写入侧没有整屏/整行缓冲：`MinimalSoftwareWindow(ReusedBuffer)` 只保留一条 360 像素行缓冲（720 B），每帧 `render_by_line` 把脏行逐条 `write_line` 推给 ST77916；每行单独设置窗口，再按 32 px/64 B 分块发送。
- 内存：HEAP 8/100 KiB，主要是 `line_buffer`（`vec![Rgb565Pixel(0); 360]`，720 B）+ Slint 的少量界面 item/属性字符串/平台对象；没有 framebuffer、纹理或大字形缓存。PSRAM 0/8192 KiB 不是 PSRAM 未启用：板级 `board::init` 已注册 8 MiB octal PSRAM 并统计总量，但 Slint 目标所有分配都落在约 100 KiB 的内部堆内，没有任何 `External` 分配，因此 `psram_total − free_external` 始终为 0。MON 稳态：CPU 77.8%（76–79%），FPS 168–187。
- 观察窗口内没有出现类似 mirui/eg 的独立 1 Hz 全帧尖峰；文本刷新被行级脏范围吸收。

### 3.3 embedded-graphics

#### 3.3.1 阶段均值（默认 phase-only 构建）

`[EGPHASE]` 热身后 35 个 60-frame 窗口；按每帧平均字节数区分条形帧窗口（bytes=7168，n=25）与包含一次 FPS 文本刷新的窗口（bytes=8268，n=10）：

| 字段（µs/fr） | 条形帧窗口（n=25） | 含文本刷新窗口（n=10） | 总平均（n=35） | 占 period |
| --- | ---: | ---: | ---: | ---: |
| touch | 213.1 | 213.6 | 213.3 | 2.9% |
| sys（快照+动画+dirty） | 7.0 | 7.0 | 7.0 | 0.1% |
| render（`render_rect`） | 4351.7 | 4487.2 | 4390.4 | 60.5% |
| flush（`write_rect`） | 1496.0 | 1744.0 | 1566.9 | 21.6% |
| work（循环内 busy） | 6090.8 | 6474.2 | 6200.4 | 85.5% |
| wait（1 ms await 实测） | 1051.7 | 1061.7 | 1054.5 | 14.5% |
| period（帧起点间隔） | 7142.5 | 7535.9 | 7254.9 | 100% |
| bytes | 7168 | 8268 | 7482.3 | — |
| chunks | 112 | 129 | 116.9 | — |

- `work − (touch+sys+render+flush)` 均值 ≈ **22.9 µs**（循环控制/时钟读取等残余）。
- embedded-graphics / `app-eg` 没有独立布局阶段：`Scene` 的坐标、尺寸与文本矩形均由编译期常量和手动偏移固定；`sys` 只做快照拷贝、动画相位和 `dirty_rects`（约 7 µs）。`render` 中每个 `render_rect` 重放固定坐标 Scene，文本的逐字符定位与字形位图遍历发生在 `Text::draw` 里，已包含在 label/scaled/frame/footer 分段耗时中，不存在单独的 layout 计数。
- 波动范围（总平均）：render 4298–4520、flush 1496–1744、work 6038–6507、period 7089–7569、wait 1051–1071 µs。
- 条形帧：256×14 矩形一次 `write_rect`，112 chunks / 7168 B，flush 稳定 1496 µs（约 13.4 µs/chunk）；`touch` 每次循环直接读 CST816S（约 213 µs）。
- 文本刷新帧（`fps` 整数变化时）：`dirty_rects` 同一帧返回 `TEST_TEXT_RECT (52,75,256,129)` + `BAR_RECT (52,212,256,14)` 两块，分别 `render_rect` + `write_rect`。由窗口差值折算该帧额外开销：**render +8.1 ms、flush +14.9 ms、work/period +23–24 ms** → 该帧实际周期约 **31 ms**（条形帧约 7.14 ms）；每帧额外字节 ≈66,048 B / 1032 chunks（≈256×129×2）。
- 内存/构建：HEAP 0/100 KiB（`format!` 等瞬态分配帧末归还）；PSRAM 253/8192 KiB（单块 360×360 u16 framebuffer =259,200 B）；默认 phase-only 固件 app 大小 135,712 B；MON 稳态 CPU 85%，FPS 136–139。

#### 3.3.2 渲染内部拆解（`--features diag`，60-frame 窗口，条形帧 n=22）

diag 构建加入 `EGDIAG` 计数和分段时钟钩子，本身带来约 2% 开销（period 7299 µs vs phase-only 7143 µs；render 4450 µs vs 4352 µs；FPS 133–136 vs 136–139），用于观察内部构成：

| 渲染分段（条形帧平均） | 实测 µs/fr | 占分段合计 | 说明 |
| --- | ---: | ---: | --- |
| clear（`target.clear(BG)`） | 118.0 | 2.7% | 仅清 clip 后的 256×14 = 3,584 px |
| label（`FPS`，FONT_9X15） | 310.0 | 7.0% | 3 字符 × 9×15 = 405 个字形单元位读取 |
| scaled（72px 数字，FONT_10X20 ×4） | 441.4 | 10.0% | 3 数字 × 10×20 = 600 个单元读取（含 ON run `fill_solid`） |
| frame（`7.8 ms / frame`，FONT_6X10） | 725.1 | 16.4% | 13 字符 × 6×10 = 780 个单元读取 |
| bar（track + fill 圆角条） | 288.7 | 6.5% | 两个 RoundedRectangle 的扫描线 `fill_solid`；随填充宽度/相位波动 262–325 µs |
| footer（两个按钮 + TAP 提示） | 2538.0 | 57.4% | 全部落在 BAR_RECT 之外被 clip，但仍消耗字形迭代 |
| 分段合计 | 4421.2 | 100% | 与 `EGPHASE render` 4450 µs 相差约 29 µs（分段计时钩子/循环开销） |

操作计数（同一 diag 条形帧窗口）：

| 计数器 | 均值/帧 | 解读 |
| --- | ---: | --- |
| `fill_calls` | 147.3 | `FrameTarget::fill_solid` 调用总数（含被 clip 空的） |
| `fill_empty` | 118.6 | 与 clip 矩形无交集的空填充（按钮圆角扫描线、被裁掉的实心字形 run 等） |
| non-empty fills | ≈28.7 | 实际写入 framebuffer 的填充次数（背景 1 + 两个圆角条的扫描线等） |
| `fill_px` | 8937.3 px/fr | 实际写入 framebuffer 像素数（约 17.4 KiB；对应背景 + track + fill，随填充宽度 8001–10130 变化） |
| `iter_calls` | 52.0 次/fr | 字形/图像 `draw_iter` 调用（5 个文本绘制原语展开的字符层级） |
| `iter_px` | 0.0 px/fr | 条形帧中没有任何文本像素进入 clip 区域：**所有字形迭代结果都被裁掉** |
| `text_calls` | 5.0 次/fr | `draw_text` 调用数（FPS 标签、frame 文本、两个按钮文本、hint） |
| `scaled glyphs / cells` | 3.0 / 600 | 大号 FPS 数字（3 位 × 10×20） |
| `scaled runs` | 50.6 | 大号数字 ON 像素连续段 → `fill_solid` 矩形数（全部被 clip 空） |
| `render_rects` | 1.0 次/fr | 条形帧只渲染 1 个脏矩形；文本刷新帧为 2 |

**渲染开销结论（实测 + 计数推算）：**

- 每帧字形单元读取总数 ≈ **4,677**：FPS 标签 405 + 大号数字 600 + frame 文本 780 + footer（两个 9 字符 FONT_8X13 = 1,872 + hint `TAP FOR BACKLIGHT` 17×6×10 = 1,020，共 2,892）。
- 单位成本一致落在 **0.74–0.93 µs/字形单元**（label 310/405≈0.77、scaled 441/600≈0.74、frame 725/780≈0.93、footer 2538/2892≈0.88 µs），对应约 4.1 ms；而真正可见的条形绘制 + 背景清屏只有约 **0.41 ms**（clear 118 + bar 289 µs）。
- 也就是说，当前 immediate-mode + `Clipped` 实现虽然在像素写入层做了裁剪（`fill_px` 仅 ~8.9k、`iter_px=0`），但 **`render_rect` 每次仍重放固定坐标的整个 Scene，并在 `Text::draw` 中逐字符定位、逐字形单元读取位图**，绝大部分成本花在被裁掉区域的字形迭代上（尤其 footer 2.54 ms，占 render 57%）。`Text`/`ImageRaw` 的逐像素位读取是各文本段共同瓶颈，不是 framebuffer 写入（PSRAM 写入次数少且集中）。

## 4. 横向分析与结论

1. **帧率排序**：Slint 177.9 FPS（5.62 ms）> embedded-graphics 136.9 FPS（7.30 ms）> mirui 58.1 FPS（17.21 ms）。
2. **Slint 的优势来源**：没有 framebuffer，行缓冲直推；64B 分块的脏行推送量最小（平均 63 chunks / 3.67 KB per frame，随填充宽度 19–111 chunks 自适应）；`render_fn` 仅 0.49 ms；主要固定成本是 Slint 自身 `internal` 2.34 ms（42% period，合并属性绑定、声明式布局与场景准备，纯布局未单独拆分），另有 1.27 ms 等待/间隙（含 1 ms yield）。CPU 也最低（78%）。
3. **embedded-graphics 的位置**：framebuffer 架构，无布局引擎/布局阶段（手动固定坐标）；条帧像素写入 112 chunks / 7.17 KB 与 mirui 相同、flush 略快（1.50 ms vs mirui 1.59 ms），触控直接轮询 0.21 ms；它慢于 Slint 的主因不是 SPI/flush，而是 **render 4.35 ms**：其中约 3.9–4.0 ms 是 immediate-mode 重放固定坐标 Scene 时、被裁掉区域仍在 `Text::draw` 内逐字形单元读取位图的成本（90.8% 的分段耗时分布在 label/scaled/frame/footer），真正 bar+clear 仅 0.41 ms；另外时钟精度/等待 ~1.05 ms。若后续按脏矩形做图层裁剪（BAR_RECT 帧跳过文本/footer）或缓存静态文本位图，条帧渲染可降到 ~0.4 ms 量级（粗略估算后续帧周期 ~3 ms 级，需另行实测，未实施）。
4. **mirui 的主要成本**：六阶段合计 12.38 ms + op 内其他 1.87 ms = wall 14.25 ms，加上循环外 ~2.96 ms 到 17.21 ms 帧周期；最大项是 layout（3.00 ms）与 render（3.59 ms），均为 presented-op 框架固定成本（树遍历/覆盖/分发，非像素填充）；input 2.58 ms 主要是绑定刷新等 mirui 输入管线成本（I2C 实际读取约 0.75 ms，且有 TP_INT 空闲门控）；flush 1.66 ms 为 112×64B 阻塞 SPI。
5. **1 Hz 文本刷新的代价差异**：mirui 文本刷新窗口折算单次约 +45.8 ms（重布局 + 大字号文本重绘 + 较大 flush）；embedded-graphics 单次 +23.6 ms（同一帧渲染 text+bar 两脏矩形，其中 text 矩形 flush 约 14.9 ms）；Slint 没有独立尖峰，行级增量推送吸收了文本刷新。三者 FPS 的 168–187 / 136–139 / 57–60 范围都反映了持续 1 Hz 文本更新叠加条形动画后的实际观感上限。
6. **内存/体积**：mirui 运行时占内部堆 96 KiB、PSRAM 302 KiB，固件最大（1.11 MB app）；Slint 运行时最小（8 KiB HEAP、0 PSRAM）且无 framebuffer；embedded-graphics 内部堆几乎为零但需 253 KiB PSRAM 放整块 framebuffer，固件 app 最小（136 KB）。三者的采样器、MON 输出和板级驱动一致。

## 5. 测量局限与复现说明

- 所有数据来自同一块板、同一轮连续切换烧录（2026-12-19，COM3），但三套固件的诊断埋点不同：mirui 使用 `FrameTimings` 阶段 + `[PERF]` span；Slint 使用行回调计数器；embedded-graphics 使用主循环计时 + 可选 `[EGDIAG]`。跨框架对比应以 FPS、实际帧周期、CPU、内存和各自明确标注的阶段值为准，不宜把不同口径的字段逐项相减。
- 串口日志本身（每 30/60 帧一行）与断言式诊断会带来少量开销；三套 release 固件均带诊断，因此对比是公平的，但绝对性能会略低于无诊断固件。
- `FPS` 是 1 s 归一化均值；受 1 Hz FPS 文本刷新帧相位影响会出现 57–60 / 168–187 / 136–139 的短时波动，表中同时给出了范围。
- `[EGPHASE]` 早期版本曾把 touch 重复计入 `sys`（已修复），本文使用的是修复后的 `bench-eg-phase2-20261219.log` 与 `bench-eg-diag3-20261219.log`；`bench-eg-phase-20261219.log` / `bench-eg-diag2-20261219.log` 为修复前日志，仅保留作对照。
- `--features diag` 构建的绝对时间比 phase-only 构建高约 2%（touch 读数受构建布局/缓存影响也偏高），其分段比例用于定位瓶颈，不作为最终 FPS 数字。
