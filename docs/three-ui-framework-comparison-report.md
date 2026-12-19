# 三套 UI 框架综合对比与选型报告（mirui / Slint / embedded-graphics）

> 适用范围：`wsesp32-rs` 三套解耦 UI 固件（`targets/esp32s3` = mirui、`targets/esp32s3-slint` = Slint、`targets/esp32s3-eg` = embedded-graphics）在 Waveshare ESP32-S3-Touch-LCD-1.85C（ESP32-S3R8，240 MHz，360×360 ST77916 QSPI，16 MiB Flash，8 MiB PSRAM）上的综合评估，面向“下一版 UI 选型、性能优化与维护投入”决策。
> 事实出处：2026-12-19 同板 release 实测（板上已验证），汇总自 [条形页基准](three-ui-bar-benchmark.md)、[复杂页基准](three-ui-complex-benchmark.md)、[图片帧循环页基准](three-ui-image-benchmark.md) 及 [帧率优化记录](fps-optimization-mirui-slint.md)；原始串口日志位于 `.omc/logs/bench-*.log`。本文只做横向归纳，具体测试口径以各专项文档为准。

> **口径提醒**：三组专项测试采集于不同的迭代阶段（条形页基线早于图像页/自绘复杂组件合入；复杂页同时记录了初版与 `SparkArt/TileArt` 自绘版；图像页为带 `1/6..6/6` 角标的最终形态）。因此下文的数字用于**比较架构特性与数量级趋势**，不是“同一份最终固件上所有页面”的单一排行榜；跨阶段差异均单独标注。

## 1. 结论摘要

1. **没有全能赢家，负载形状决定排序**：
   - **小脏区、持续数据更新的常规仪表盘**：**Slint** 明显领先（条形页 **177.9 FPS**，且零 PSRAM、最低 CPU、最小常驻内存），声明式布局与组件化开发成本最低。
   - **整页重绘、全页动画、自绘图形/图片帧循环**：**embedded-graphics** 领先（复杂全脏页 **22 FPS**，图片页 **29 FPS**），因为无布局/绑定层、成本随实际图元线性增长；代价是坐标、文本、控件全部手工，且需要整块 PSRAM framebuffer。
   - **mirui** 有完整的声明式组件/响应式绑定/ECS 体系与控件库，适合小页面快速搭界面；但 presented-op 固定成本和全页绑定成本最高（复杂页 **8.0 FPS**，图片页 **17.0 FPS**），且内部堆几乎用满（99/100 KiB）、`ui!` 在 Xtensa nightly 上存在 ICE 约束，当前不适合直接承担复杂全动画页面。
2. **共同硬上限是显示驱动，不是 UI 框架**：ST77916 阻塞 QSPI、单次事务 ≤64 B，整页/大图推送出现 1,800–1,840 chunks（101–118 KB），`flush/write` 占 20–27 ms；即使框架渲染耗时为零，全屏上限也只有约 **35–40 FPS**。DMA/更大事务块长是三套框架共同的最高杠杆。
3. **“隐藏页面”和“文本绑定”是保留式框架的典型隐形税**：mirui 加入隐藏的复杂页子树后，条形页从 58.1 降至 **46.8 FPS**（隐藏绑定的求值/遍历成本）；mirui 帧号角标若用普通 `Text` 节点，layout 从 3.2 ms 涨到 13.8 ms、FPS 从 17.8 跌到 14.0。Slint 的常量文本角标也要约 +2.5 ms/帧周期；embedded-graphics 直接叠画字形仅约 +0.42 ms。
4. **若只能选一套作为本板默认基础栈**：**推荐 Slint**（常规 UI、低内存、开发效率与性能最均衡）；若产品核心是**高性能自绘/全屏动画/图片/游戏化画面**，选 **embedded-graphics**；只有当小页面、明确需要 ECS/控件生态且接受性能与工具链约束时才选 **mirui**。

## 2. 实测总览

### 2.1 三个测试页的帧率对比

| 测试页 | 测试阶段 | mirui | Slint | embedded-graphics | 排序 |
| --- | --- | ---: | ---: | ---: | --- |
| **BAR 条形进度条**（小脏区、1 Hz 文本刷新） | 条形页专项基线 | 58.1 FPS（57–60） | **177.9 FPS**（168–187） | 136.9 FPS（136–139） | Slint > eg > mirui |
| **COMPLEX 复杂全脏页**（约 70–85 节点/图元每帧全变） | 复杂页专项；mirui 为自绘 Art 版 | 8.0 FPS（初版 6.9） | 18.0 FPS | **22.0 FPS** | eg > Slint > mirui |
| **IMAGE 图片帧循环**（6×225×225 + 帧号角标，整块 225×225 更新） | 最终带角标固件 | 17.0 FPS | 20.0 FPS | **29.0 FPS** | eg > Slint > mirui |

补充口径：

- 条形页专项采集时，图像页尚未合入；之后 mirui 在加入隐藏复杂页子树后的条形页复测为 **46.8 FPS**（`wall` 14.25→18.48 ms，input +2.84 ms、layout +0.91 ms、render +0.28 ms），这是当前 mirui 页面常驻模型的真实风险；同轮未复测 Slint/eg 的最新条形页。
- 复杂页 mirui 初版 6.9 FPS；改用 `SparkArt/TileArt` 自绘组件后 8.0 FPS，构建 ICE 消除，PSRAM 413→338 KiB，HEAP 仍为 99/100 KiB。
- 图片页三套均为最终角标版实测，帧像素与角标经 host 预览/单元测试核对一致；镜像大小：mirui 1,750,352 B、Slint 1,630,064 B、eg 741,728 B。

### 2.2 阶段耗时与瓶颈位置

| 指标（单位/帧） | mirui | Slint | embedded-graphics |
| --- | ---: | ---: | ---: |
| 条形页框架成本（不含 flush/输入/等待） | ≈8.14 ms（layout 3.00 + render 3.59 + systems 0.66 + seed 0.89） | ≈2.83 ms（internal 2.34 + render_fn 0.49） | ≈4.40 ms（render 4.39 + sys 0.01） |
| 复杂页框架成本（不含 flush/输入；初版 / Art 版） | ≈103.3 ms（layout 58.2 + render 42.3 + seed 2.08 + systems 0.70；Art 版 layout 42.8 + render 44.9） | ≈26.7 ms（internal 19.8 + render_fn 6.9） | ≈17.1 ms（render 17.1 + sys 0.01） |
| 图片页框架成本（不含 flush/输入） | ≈30.2 ms（render 25.1 为大头） | ≈22.0 ms（internal 4.57 + render_fn 17.45） | ≈8.81 ms（render 8.80 + sys 0.004） |
| 条形页 `flush/write` | 1.66 ms（112 chunks / 7,168 B） | 1.15 ms（均值 63 chunks / 3,669 B，按脏行） | 1.57 ms（112 chunks / 7,168 B） |
| 复杂页 `flush/write` | 14.7 ms（初版；Art 版 16.4 ms；分次 flush，116–720 chunks） | 24.8 ms（1,612 chunks / 102,256 B） | 26.6 ms（1,840 chunks / 117,760 B） |
| 图片页 `flush/write` | 20.0 ms（1,800 chunks / 101,250 B） | 25.6 ms（1,800 chunks / 101,250 B） | 23.6 ms（1,800 chunks / 101,250 B） |
| 稳态 CPU0 | 条形 90%；复杂/图片 97–99% | 条形 78%；复杂 97%；图片 97% | 条形 85%；复杂 97%；图片 97% |

读法：

- **Slint** 在条形页把每帧推送量压到均值 63 chunks（随脏行自适应），`render_fn` 不足 0.5 ms；其固定成本主要是 `internal`（属性绑定 + 声明式布局/场景准备）。复杂全脏页时 `internal` 涨到 19.8 ms、`render_fn` 6.9 ms，仍快于 mirui，但被 eg 超过。
- **embedded-graphics** 的条形页 `render` 4.39 ms 看起来比 Slint 重：EGDIAG 拆解显示约 90% 是 `Text::draw` 对被裁剪区域仍逐字形读位图的浪费（实际可见绘制仅约 0.41 ms）；但复杂全脏页没有布局/绑定税，直接重放图元，成本可预测。图片页用 PSRAM 缓存 + 行拷贝后框架成本降到 8.8 ms，是三套中最低。
- **mirui** 的每个 presented op 都要承担布局遍历、脏收集、render 树行走等固定成本（小页面也约 12–14 ms `wall`）；页面节点和绑定变多后近似超线性放大，复杂页 `layout + render` 近 90 ms。它的自绘组件能显著降 layout/input，但无法消除整树遍历与隐藏子树成本。
- **flush 是三者共同地板**：复杂/图片页仅阻塞 QSPI 写屏就 15–27 ms，三套都受到同一 64 B 分块事务上限约束。
- **1 Hz FPS 文本刷新的代价差异很大**：mirui 折算每次约 +45.8 ms（布局/大字号重绘/更大 flush）；embedded-graphics 约 +23.6 ms（同一帧两个脏矩形）；Slint 未观察到独立整帧尖峰，行级脏推送把文本更新吸收在若干脏行内。

### 2.3 内存与固件体积

| 资源 | mirui | Slint | embedded-graphics |
| --- | --- | --- | --- |
| 内部堆 HEAP（总量 100 KiB） | **96–99 KiB**（条形 96 / 复杂与图片 99，几乎满载） | 8–30 KiB（条形 8 / 复杂 30 / 图片 8） | **0 KiB**（仅瞬态分配，帧末归还） |
| PSRAM（总量 8 MiB） | 302–929 KiB（条形 302 / 复杂 Art 338 / 图片 929，含 607.5 KB 帧缓存） | **0 KiB**（全部在内部堆内，无 framebuffer） | 253–846 KiB（整块 360×360 framebuffer 253 KiB；图片页加 607.5 KB 帧缓存） |
| 固件 app 镜像 | 1.09–1.75 MB（条形 1.11 MB / 复杂 Art 1.13 MB / 图片 1.75 MB） | 0.66–1.63 MB（条形 0.66 MB / 复杂 0.70 MB / 图片 1.63 MB） | **0.136–0.742 MB**（条形 0.136 MB / 复杂 0.137 MB / 图片 0.742 MB） |
| 渲染缓冲模式 | 单 PSRAM framebuffer 259,200 B（应用层另加帧缓存） | 无 framebuffer；单行 360×2 B 复用行缓冲直推 | 单 PSRAM framebuffer 259,200 B（+ 图片帧缓存） |

- **Slint 内存优势非常大**：复杂页 30 KiB HEAP 是三套中最低的运行时占用；无 PSRAM（图片页静态帧纹理全部留在 Flash）。图片页镜像变大主要是 6 张编译期 RGB8 静态纹理的 Flash 占用（6×151,875 B），换性能可接受。
- **mirui 的 HEAP 是硬红线**：99/100 KiB 只剩约 1 KiB，界面继续增加节点/文本/绑定将先撞 OOM，而不是先掉 FPS；其固件镜像也最大（框架 + widget catalog + 字体资源）。
- **embedded-graphics 的 RAM 取舍清晰**：无框架堆，但必须有整块 PSRAM framebuffer；图片页再加帧缓存，PSRAM 846 KiB。Flash 体积最小，适合对固件分区敏感的固件。

## 3. 各框架优劣详评

### 3.1 mirui

**优势**

- 声明式 `ui!` + 响应式绑定 + ECS/组件/控件库完整，适合快速搭有状态仪表盘、文本、列表等组件化页面；有主题令牌、字体管理、内置 `ProgressBar`、动画/布局系统等（接入与 API 见 [mirui-guide.md](mirui-guide.md)）。
- 在小节点数、小脏区、少量动态绑定的页面上足够用（条形页基线 58.1 FPS，release 相比早期优化明显）；`#[component]` paint-only 组件可把动态图形从布局/绑定中移出（`FrameArt`、`SparkArt/TileArt`、`QuadrantRing` 已验证）。
- 内置 `FrameTimings`/`PERF` 诊断信息细致，便于定位阶段成本。

**短板**

- **presented-op 固定成本最高**：即使小页面也会对树做布局、脏收集、覆盖/分发；复杂页布局 42.8 ms + render 44.9 ms（Art 版），全页每帧动画只有 8 FPS。
- **隐藏子树不免税**：`visible: false` 的页面仍被树行走/绑定求值；条形页从 58.1 降到 46.8 FPS 是直接证据。需要条件构建或按页面裁剪子树，而不是常驻隐藏页面。
- **动态文本/布局绑定昂贵**：角标用普通 `Text` 节点导致每帧重排（layout 3.2→13.8 ms、17.8→14 FPS）；必须用 paint-only 位图/预渲染方案绕开。
- **内部堆接近上限**（96–99/100 KiB），扩展性受限；PSRAM 使用依赖于页面/缓存，图片页 929 KiB。
- **构建与依赖约束**：workspace 依赖 sibling 路径 `../mirui`；Xtensa nightly 上 16 个同形 `bg_color` `View` 绑定曾稳定触发 rustc ICE（`Undefined temporary symbol`），当前靠 paint-only 合并组件规避。固件体积最大。
- 与另外两套相比，平台 surface/input/字体等宿主契约需要自备的集成面更大（详见 README 与 `mirui-guide.md`）。

**适合 / 不适合**

- 适合：节点数少（≤20 量级）、以静态布局 + 小区域动态更新为主、需要 ECS/组件化架构的已有 mirui 项目；使用 paint-only 组件的自绘小动画。
- 不适合：数十节点全页每帧动画、内存余量极小、不能接受 nightly 工具链风险或大固件体积的项目。

### 3.2 Slint

**优势**

- **小脏区更新最快**：条形页 177.9 FPS（5.62 ms 周期），零 PSRAM、HEAP 8–30 KiB、CPU 最低（条形页 77.8%）；逐行脏推送与 `render_fn` 行缓冲直写，没有整帧 framebuffer 的搬运/clear 开销。
- 声明式 `.slint` DSL + Rust 属性绑定，布局/样式/组件复用方便，文本排版与字体处理开箱即用；常驻 `Image` + 条件静态纹理、常驻角标控件即可完成图片帧循环页，开发量小。
- 内存模型最省心：无 framebuffer，复杂页也只有约 30 KiB HEAP；图片页零 PSRAM，帧纹理留 Flash。
- 图片页 20 FPS 已高于 mirui，且大量优化空间仍在（当前 `internal` 4.57 ms、角标 Text 更新、逐像素 RGB8→RGB565 转换 ~17.5 ms）。

**短板**

- **全页绑定变化时 `internal` 膨胀**：复杂页 `internal`（绑定求值 + 布局/场景准备）从条形页 2.34 ms 涨到 19.8 ms，`render_fn` 0.49→6.9 ms；总框架成本 26.7 ms，输给 eg 的 17.1 ms。逐节点 `anim-pct`/`sin` 绑定是主因，需要把连续动画收敛到少量属性或自绘路径。
- 逐像素 `draw_texture_line` 做 RGB8→RGB565 转换约 17.5 ms/帧（图片页），在整块 225×225 图中不如 eg 的 PSRAM 行拷贝（8.8 ms 框架成本）；且整行缓冲推送在图片页产生 1,800 chunks / 25.6 ms。
- 诊断中 `internal` 是合并项（绑定/布局/场景准备未再细分），深度优化前需要补精准拆分；当前没有 mirui 那样现成的细粒度阶段 API，需在平台/框架侧埋点。
- 全页大量节点 + 全绑定动画不是其强项，需架构约束（静态层与动态层分离、少用逐节点连续绑定）。

**适合 / 不适合**

- 适合：常规仪表盘、设置/表单/列表类界面、小到中等脏区的高刷新页面、需要声明式快速开发且希望低 RAM/无 PSRAM 的项目；作为本板默认 UI 框架最稳妥。
- 不适合：整页几十个元素每帧全部动画、追求极限全屏图像 blit 且不愿做绑定架构约束的场景。

### 3.3 embedded-graphics

**优势**

- **全页自绘/动画/图片的最快框架成本**：无布局/绑定层，复杂全脏页 22 FPS（框架成本 17.1 ms），图片页 29 FPS（框架成本 8.8 ms），均由 `render` 线性主导、行为可预测。
- **内存/体积最轻的运行时**：HEAP 0 KiB，app 镜像 136–742 KB（各页中最小）；无隐藏的绑定/布局状态，调试与性能分析简单。
- 图片页最快的快速路径：启动时把 RGB565BE 资产转 native `u16` 放入 PSRAM `FrameCache`，按行 `copy_from_slice` 直写 PSRAM framebuffer，绕过逐像素转换和迭代器；角标用 `FONT_8X13` 直接叠画。
- 全部像素/坐标在 Rust 中显式可控，适合图表、瓦片、Canvas、游戏化 UI 等定制画面；host 端可测试性强（本仓 24 个测试）。

**短板**

- **无布局引擎、无控件库、无抗锯齿/高保真矢量文本**：坐标/尺寸/边距/文本定位全手工，按钮/列表/滚动/输入等都要自研；UI 迭代效率和复杂界面表达力明显不如声明式框架。
- **immediate-mode 重放浪费**：条形页中 `render_rect` 重放固定 Scene，被裁剪区域的文本仍逐字形迭代（footer 约 57% 渲染时间）；只有 0.41 ms 是真正可见绘制。需要按脏矩形裁剪 Scene/跳过静态文本，否则小脏区性价比低。
- 需要整块 PSRAM framebuffer（253 KiB 基础，图片页 +607.5 KB 帧缓存）；图片页与复杂页 flush 仍占 23.6–26.6 ms。
- 手写 UI 的维护成本高，风格/主题/响应式变化需要自己搭基础设施。

**适合 / 不适合**

- 适合：内容/画面高度定制、全屏绘制占比高、图片/全屏动画、Flash 紧张或需要确定性性能的控制类界面。
- 不适合：组件复杂、交互/表单/列表密集、需要设计系统复用与快速迭代的业务界面（这时 Slint 更合适）。

## 4. 横向能力矩阵

评级依据本板实测与接入事实；“优/良/中/弱”为相对评级，不代表通用框架排名。

| 维度 | mirui | Slint | embedded-graphics |
| --- | --- | --- | --- |
| 小脏区/常规仪表盘帧率 | 中（基线 58；隐藏子树后 47） | **优**（178） | 良（137，但需优化裁剪文本） |
| 全页动画/复杂自绘帧率 | 弱（8） | 良（18） | **优**（22） |
| 图片帧循环能力 | 中（17） | 良（20） | **优**（29） |
| 运行时内存（HEAP/PSRAM） | 弱（HEAP 96–99/100，PSRAM 最高 929 KiB） | **优**（HEAP 8–30，0 PSRAM） | 良（HEAP 0，需 253–846 KiB PSRAM） |
| 固件体积 | 弱（1.09–1.75 MB） | 中（0.66–1.63 MB） | **优**（0.136–0.742 MB） |
| UI 表达力/组件与布局 | **优**（控件、布局、ECS、主题） | **优**（声明式 DSL、布局、控件） | 弱（全靠手写） |
| 接入与开发效率 | 中（宿主契约较重、构建有约束） | **优**（Slint 文件 + Rust 绑定，改动集中） | 中（需自建 UI 基础，但运行时最简单） |
| 工具链稳定性 | 弱（Xtensa nightly ICE 历史） | 良 | **优**（纯 Rust，无 nightly 约束） |
| 性能可预测性 | 弱（树遍历/绑定/隐藏子树） | 中（全脏时绑定放大） | **优**（图元线性成本） |
| 优化余量 | 中（条件节点/隐藏子树/自绘） | 中（减绑定、少文本更新） | 中（裁剪、静态层缓存、DMA） |

## 5. 场景选型速查

| 场景 | 首选 | 理由与备注 |
| --- | --- | --- |
| 系统监控仪表盘、设置、表单、列表、1 Hz 数据更新 | **Slint** | 小脏区最快、RAM 最省、声明式开发效率最高；需避免逐节点每帧全绑定动画 |
| 全屏动画、图表/瓦片/游戏化自绘界面 | **embedded-graphics** | 无布局/绑定税，全脏页 22 FPS；接受手工坐标与 framebuffer 成本 |
| 图片帧循环/全屏位图/相机或资源预览 | **embedded-graphics** | PSRAM `FrameCache` + 行拷贝 29 FPS；Slint 20 FPS 可用但需接受 RGB8 逐像素转换；mirui 17 FPS 且内存高 |
| 已有 mirui 组件/ECS 体系的小页面应用 | **mirui**（受限使用） | ≤20 节点、小脏区；动态图形用 paint-only，隐藏页面改条件构建，预留 HEAP 余量并锁定工具链 |
| 想同时要“复杂控件 + 全屏动画” | 优先 **Slint**，必要时评估双栈/分层 | 需先实测两栈并存的 RAM/Flash；或者 Slint UI + 自绘 `Path`/少绑定方案 |
| 任何页面要突破当前帧率上限 | **先改驱动** | 阻塞 QSPI 分块导致 20–27 ms flush；DMA/大块事务可把全屏上限从 ~38 FPS 抬升 |

## 6. 优化路线与风险清单

### 共同优先级

1. **显示驱动 DMA / 更大事务块**：三套在复杂/图片页都被 flush 主导（20–27 ms），单次事务 ≤64 B 是共同天花板；这是唯一能同时抬高全部框架上限的改造。
2. **CPU0 饱和**：三套复杂/图片页均 96–99% 占用，当前没有多核卸载/异步渲染余量；若加 DMA，注意同时释放 CPU 轮询与写屏等待。
3. **测量固件与正式固件的区别**：现有数据来自带阶段诊断的 release 固件；正式关闭日志后可再有少量提升，但排序与瓶颈结构不变。

### 分框架

- **mirui**：
  - 隐藏页面改条件构建/按需注册，避免 `visible: false` 的绑定求值与树行走；这是条形页 58→47 FPS 的直接教训。
  - 动态图形/进度/角标全部 paint-only（位图 `Fill`/`Blit`）或自绘组件；避免每帧文本重排。
  - 评估内部堆扩容、减小常驻树/字体资源；保留 99/100 KiB 现状随时可能 OOM。
  - 锁定 nightly 版本并限制同形 `bg_color` View 绑定数量；复杂瓦片用单组件自绘替代批量 View。
- **Slint**：
  - 全页动画把连续相位绑定收敛为少量属性/自绘路径，静态与动态层拆分脏行，目标是把复杂页 `internal` 从 19.8 ms 压下去。
  - 图片页可继续评估角标预渲染小图（减 Text 形状/布局成本）、TP_INT 触摸门控、以及预转换 RGB565 纹理避免每帧 `from_rgb` 逐像素转换；DMA 写屏收益对 Slint 更直接。
  - 保持零 PSRAM/低 HEAP 优势，不为全屏动画轻易引入大 framebuffer。
- **embedded-graphics**：
  - `render_rect` 按脏矩形跳过 clip 外 Scene/静态文本（或缓存静态文本位图），消除条形页约 90% 的无效字形迭代；这是小脏区场景追赶 Slint 的关键。
  - 图片/自绘页继续用 PSRAM `FrameCache`/行拷贝；通用 `Image` 与缓存回退保持像素等价测试。
  - 继续手工 UI 时沉淀坐标/文本/控件辅助层，控制维护成本。

### 已落地的 mirui 源码 feature 裁剪（2026-12-19）

- `mirui` 新增 `complex-shaping`（默认开；ESP32-S3 目标关闭）与 `embedded-font`（默认关；ESP32-S3 目标开启）；`preview` 模块/prelude 真正由 `preview` feature 控制（默认开）。
- `complex-shaping` 关闭后移除 OpenType 塑形、阿拉伯/天城/泰语脚本提供器及 `textflow` 复杂 shaping 代码；当前 ASCII 仪表盘保持简单塑形。
- `embedded-font` 仅对编译器校验过的内嵌 `default.mirx` 走受信任结构打开路径，跳过容器/字体 payload 预检；公开 `Reader`/`font` API 仍严格校验。
- 实测（release，`targets/esp32s3`，基线 `.omc/baseline/wsesp32-esp32s3.elf`）：ELF `text` **1,737,086 → 1,639,654 B**（-97,432 B），ELF 文件 **3,012,200 → 2,898,628 B**（-113,572 B）；`text::opentype`、`textflow` 脚本、`mirx` 通用 preflight/image-preflight 符号已移除。
- 板上实测（同一块板 COM3，release 两版依次烧录，各抓 45 s `MON`，日志 `.omc/logs/runtime-baseline.log` / `.omc/logs/runtime-trimmed.log`）：稳态逐样本一致 — HEAP 99/100 KiB、PSRAM 929/8192 KiB、CPU0 97%、CPU1 0%、FPS 17、`FLUSH_MS last=19 ms full_est=44 ms chunks=1800`，两版均 0 panic / 0 `FLUSH_ERR`，espflash app 分区 1,750,352 → 1,652,816 B。feature 裁剪只省 Flash 代码区，不改变运行时 RAM 占用；板上现运行裁剪版固件。

## 7. 测量局限与复现

- 三组专项测试阶段不同：条形页为 git 早期默认 bar 页；复杂页包含初版与 Art 版两组；图片页为最终带角标固件。**不要直接拿不同阶段的单次数字当作同一最终固件的绝对排名**；共同趋势（小脏区 Slint 领先、全脏/图片 eg 领先、mirui 固定成本与隐藏子树最重、flush 为共同瓶颈）是稳健结论。
- 阶段口径不可直接相减：mirui 用 `FrameTimings` 六阶段 + span，Slint 用 `[SPHASE]`（`internal` 为合并残余，含绑定/布局/准备），eg 用 `[EGPHASE]` 分段；各行阶段定义见专项文档。
- 日志埋点本身有开销（eg `--features diag` 约 2% 额外开销；三套 release 均带诊断），绝对 FPS 会略低于无诊断正式固件；`MON FPS` 为 1 s 归一化均值，会受 1 Hz 文本刷新尖峰影响。
- 三套均在单核 CPU0 上运行；三套固件共用同一板卡、同一轮 COM3 烧录采集和相同屏/触摸驱动，但各框架的阶段插桩方式不同。
- RING 页未做三套同轮对比（历史仅有局部记录），本报告不参与排序；如需完整覆盖可补一轮三套 ring 页实测。
- 各专项数据与复现命令：
  - [three-ui-bar-benchmark.md](three-ui-bar-benchmark.md)：条形页 FPS/内存/体积、EGDIAG 拆解、1 Hz 文本尖峰
  - [three-ui-complex-benchmark.md](three-ui-complex-benchmark.md)：复杂全脏页、mirui SparkArt/TileArt 变体与 ICE 记录、驱动地板
  - [three-ui-image-benchmark.md](three-ui-image-benchmark.md)：图片帧循环、PSRAM 缓存/静态纹理/行拷贝路径与角标优化过程
  - [fps-optimization-mirui-slint.md](fps-optimization-mirui-slint.md)：mirui/Slint 帧耗时优化过程、未实施 DMA 候选
  - [mirui-frame-timing.md](mirui-frame-timing.md)：mirui 单帧耗时构成图
