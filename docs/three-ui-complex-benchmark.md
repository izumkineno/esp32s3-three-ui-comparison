# 三套 UI 框架复杂画面上限对比（mirui / Slint / embedded-graphics）

> 后续变更说明（2026-12-19）：三套固件之后默认启动到新增的 image 帧循环测试页，测试页顺序改为 bar → ring → complex → image → bar（见根目录 README）。下文数据与复现步骤保留当时 complex 页默认开机的实测语境；若用当前固件复现，需先按左按钮切回 complex 页，或暂时将各框架 `test_image` 默认值改回 `false` 并恢复 `test_complex: true`。

> 适用范围：`wsesp32-rs` 三套解耦 UI 固件在 Waveshare ESP32-S3-Touch-LCD-1.85C 上运行**同一复杂测试页**（全页元素每帧动画、整页脏区）的 release 实测对比，与条形页基准（[three-ui-bar-benchmark.md](three-ui-bar-benchmark.md)）互为对照。事实出处：2026-12-19 依次烧录三者、`.omc/scripts/readport.ps1` 各采集 16 s 串口日志；原始日志见 `.omc/logs/bench-complex-{eg,slint,mirui}-20261219.log`，mirui 构建 ICE 证据见 `.omc/logs/mirui-bisect*.log`。阶段均值已剔除前 2 个预热窗口。

## 1. 复杂测试页规格（三套同构）

页面为既有 256×230 安全区（`x=52` 起），全部元素由动画相位驱动、每帧变化，底部按钮/提示条不变：

| 区块 | 内容 | 元素数 |
| --- | --- | --- |
| 页眉 | 左 `COMPLEX TEST` + 右 `F<相位> FPS<n>` 文本（每帧变） | 2 文本 |
| Sparkline | 256×48 底 + 32 根竖条（正弦高、整组平移） | 33 矩形 |
| 指标行 ×4 | 标签 + 百分比文本（三角波）+ 进度条填充（每帧变） | 4×(2 文本 + 2 矩形) |
| 瓦片阵 | 2 行彩色圆角瓦片，颜色四态循环（每帧变） | 16（mirui 8，见 §5） |
| 合计 | 可见节点/图元约 70（eg/Slint）/ 约 85 实体（mirui 含容器） | 脏区 ≈ 整页 256×230 |

实现映射（各框架的惯用法）：eg 在 `draw_complex_page` 中用 `format!` + `fill_rect`/`fill_rounded_rect` 手工坐标绘制（`app-eg/src/ui.rs`）；Slint 用声明式 `for i in 32` + `sin(anim-pct …)` 绑定、指标行复用 `Metric` 组件、数值由 Rust 侧 `apply_complex` 每帧推入属性（`app-slint/`）；mirui 在 `ui!` 中逐个写出 32 个 spark `View`、16→8 个瓦片 `View`，高度/宽度/颜色由 `${ spark_height(..) }`、`${ complex_pct(..) }`、`${ tile_color(..) }` 绑定从 `anim_pct` 派生（`app/src/ui.rs`）。三套开机直达复杂页，左按钮循环 bar → ring → complex → bar（改回条形页开机只需把各自默认值改回：eg `UiState::default().test_complex`、Slint `.slint` 的 `test-complex`、mirui `from_snapshot` 的 `test_complex`）。

微小差异（不影响量级结论）：Slint 的 spark/瓦片相位连续（`sin`），eg/mirui 为相位表步进；mirui 间距 gap=4、瓦片 8×(60×20) 而非 16×(28×20)（原因见 §5）。

复现：

```powershell
powershell -File scripts/flash-switch.ps1 eg
powershell -File .omc/scripts/readport.ps1 -Seconds 16 > .omc/logs/bench-complex-eg-20261219.log
powershell -File scripts/flash-switch.ps1 slint
powershell -File .omc/scripts/readport.ps1 -Seconds 16 > .omc/logs/bench-complex-slint-20261219.log
powershell -File scripts/flash-switch.ps1 mirui
powershell -File .omc/scripts/readport.ps1 -Seconds 16 > .omc/logs/bench-complex-mirui-20261219.log
```

## 2. 实测结果

| 指标 | mirui | Slint | embedded-graphics |
| --- | --- | --- | --- |
| FPS（MON 稳态） | **6.9**（6–7） | **18.0** | **22.0** |
| 实际帧周期 | ≈144 ms | 53.6 ms | 45.1 ms |
| 框架阶段日志周期 | `wall` 129.5 ms/op | `period` 53.6 ms | `period` 45.1 ms |
| CPU0 | 98% | 97% | 97% |
| HEAP / PSRAM | **99/100 KiB** / 413 KiB | 30/100 KiB / 0 | 0/100 KiB / 253 KiB |
| 固件 app | 1,200,592 B | 702,640 B | 136,752 B |
| 每帧推送 | 分次 flush（`FLUSH_MS chunks` 116–720） | 210 行 / 1612 chunks / 102,256 B | 整页一 rect：117,760 B / 1840 chunks |

分阶段均值（µs/帧，剔除预热；口径与条形页文档 §1.2 相同）：

| 阶段 | mirui（每 op） | Slint（每帧） | eg（每帧） |
| --- | --- | --- | --- |
| 输入/触摸 | input 9115 | touch 357 | touch 231 |
| 系统/准备 | systems 697 + seed 2076 | — | sys 13 |
| 布局/绑定内部 | **layout 58,171** | **internal 19,777** | 无（坐标手工计算含在 sys） |
| 光栅/渲染 | **render 42,325**（含 `draw_tree` 遍历） | render_fn 6,903 | render 17,140 |
| flush/写屏 | 14,747 | write 24,785 | 26,624 |
| 等待间隙 | wall 外约 15 ms | period−touch−draw ≈ 1794 | wait 1069 |
| **框架自身成本（不含 flush/输入）** | **≈103,269（layout 58,171 + render 42,325 + seed 2,076 + systems 697）** | **26,680（internal+render_fn）** | **17,153（render+sys）** |

排序结论：**复杂全脏场景下 eg（22 FPS）> Slint（18 FPS）≫ mirui（7 FPS）**，与条形页（Slint 178 > eg 137 > mirui 58）**完全反转**。

## 3. 与条形页的缩放（框架成本如何随节点数/脏区增长）

条形页约 10–15 个节点、每帧仅进度条宽度变化（脏区 256×14）；复杂页约 70+ 节点、全部绑定每帧变化（脏区整页）：

| 框架成本项 | 条形页 | 复杂页 | 倍数 |
| --- | --- | --- | --- |
| eg `render` | 4.39 ms | 17.14 ms | ×3.9（且条形页含约 90% 被裁剪的字形迭代浪费，有效绘制仅 0.41 ms；复杂页图元全部可见） |
| Slint `internal`（绑定/布局/场景准备） | 2.34 ms | 19.78 ms | ×8.5 |
| Slint `render_fn` | 0.49 ms | 6.90 ms | ×14（像素量 ×14 同步） |
| mirui `layout` | 3.00 ms | 58.17 ms | ×19 |
| mirui `render` | 3.59 ms | 42.33 ms | ×12 |
| mirui `input` | 2.58 ms | 9.11 ms | ×3.5 |

三点解读：

1. **保留式框架的固定成本随“脏节点数 × 绑定数”增长且近似超线性**（mirui 布局要对整棵 flex 树做失效重排 + 脏收集多 pass 行走，`collect_dirty_walk`/`dirty.walk` 在条形页已经占 layout 大头；Slint 每帧对 `anim-pct` 驱动的数十个绑定逐一求值并做场景准备）。节点从十级涨到七十级，mirui 布局涨 19 倍。
2. **immediate-mode 的 eg 没有布局/绑定层**，成本 = 实际执行的 `fill_solid`/文本图元数，线性可预测；代价是每帧重放整场景（条形页的裁剪浪费即源于此，复杂页中浪费仅剩页脚文本约 2.5 ms 量级）。
3. **flush 是三套共同的硬地板**：整页 117,760 B 按 32 px（64 B）分块 = 1840 chunks，eg 实测 26.6 ms（≈14.5 µs/chunk，由阻塞 SPI 事务开销主导）；Slint 按行推送实测 1612 chunks / 24.8 ms。仅线缆时间（40 MHz QSPI 四线约 20 MB/s）下限约 5.9 ms——**即使框架成本为零，本页在当前分块驱动下上限也只有约 38 FPS**。提高单次事务块长/DMA 是三套框架共同的最高杠杆（潜在省约 20 ms/帧）。

## 4. 各框架复杂画面上限判断

### embedded-graphics — 原始像素上限最高

- 上限 = Σ图元绘制 + flush，无布局/绑定税；复杂全脏 22 FPS 中框架仅 17.1 ms，被 26.6 ms flush 卡住。优化后（跳过裁剪外图元、静态层缓存）框架可再降数 ms；驱动块长放大后，本页上限约 35–40 FPS。
- 短板在**表达力与开发成本**：无布局引擎（坐标全手工常量，正是本测试的写法）、无控件库（列表/滚动/输入框要自研）、字体只有位图 MonoFont（无缩放，靠手工放大像素块）、无抗锯齿与渐变（圆角靠扫描线近似）。适合“画面明确、以图表/瓦片/自绘元素为主”的场景。

### Slint — 中等脏区/静态复杂界面的最佳平衡，全脏动画次之

- 强项仍在 small-dirty：条形页 178 FPS、行级脏推送、声明式布局 + `for` 生成节点、真实文本排版；内存无整帧缓冲（复杂页 HEAP 30 KiB，主要为节点/字符串）。
- 弱点是 **每帧全绑定变化时 `internal` 膨胀**（2.34 → 19.78 ms）：`anim-pct` 驱动的三角/正弦绑定在每个 spark/瓦片节点上求值。规避法：少用逐节点连续绑定（把动画收敛为单个属性 + 自绘 `Path`/组件 paint、或 Rust 侧一次性推数组属性）、静态部分与动态部分分层让脏行局部化。
- 上限判断：以 1 Hz 数据 + 局部动画为典型的“复杂仪表盘”，Slint 仍是三者中最省心且帧率最高的；只有“整页数十元素 60 fps 全动”这类极端负载才输给手写 immediate-mode（18 vs 22，还同被 flush 卡住）。

### mirui — 当前形态下复杂画面上限最低，且有内存与构建双红线

- 复杂页 7 FPS：layout 58.2 ms + render 42.3 ms（每帧约 80 实体、55+ 绑定全脏时两阶段合计超 100 ms），input 亦涨至 9.1 ms。条形页每帧固定成本（六阶段 12.4 ms）已说明其小场景下限高，复杂场景按脏节点超线性放大。
- **HEAP 99/100 KiB 只剩约 1 KiB 余量**（条形页已 96 KiB）：复杂树继续长大将先于帧率撞 OOM（大块转 PSRAM 缓解，但内部小分配即上限）。
- 本仓可用的优化杠杆（QuadrantRing 已验证的 paint-only 模式）：把 spark/瓦片改为单个自绘组件（`#[view]` + PaintCtx，属性不进布局）、指标行走 paint-only 进度（避免每行独立绑定）、列表必须用 `LazyList` 虚拟化（见 [mirui-guide.md](mirui-guide.md) §3.8）。不做此改造时，mirui 在本板的现实上限约等于“条形/环形级小页面（≤20 节点、小脏区）流畅，仪表盘级（6 行静态+小动画）勉强，复杂全动画不可用”。

## 5. mirui 构建侧发现：16 个瓦片绑定触发 esp-rustc ICE

mirui 复杂页初版含 16 个 `View(bg_color: ${ tile_color(i, ..) })` 瓦片，xtensa release 构建（fat/thin/无 LTO 均）稳定 ICE：`Undefined temporary symbol .L…`（rustc-ice 报告已留 `.omc/logs/mirui-build-*.log`，根目录 `rustc-ice-*.txt` 为附带产物已清理）。二分定位：去掉全部瓦片恢复编译，去掉 spark 32 条与指标绑定仍可编译，**8 个瓦片恢复后 fat LTO 构建通过**（1,200,592 B）。即“十余个同形 `bg_color` 绑定在同一 `ui!` 宏内”即可触发 esp nightly（rustc 1.88）代码生成缺陷——这是 mirui `ui!` 路径在 Xtensa 上的现实构建上限（桌面/宿主编译无此问题），已以 8 瓦片规避并保留在最终固件。eg/Slint 同规模代码构建无异常。

## 6. 测量局限

- 本页是“全元素每帧动画”的最坏负载，不代表静态复杂界面：三套框架在静态部分多、脏区小的时候排序回到条形页结论（Slint 最优）。未经实测的推测已在 §4 标注为判断而非结论。
- mirui 瓦片 8 个（60×20）vs 其余 16 个（28×20）像素面积相同、节点数少 8 个（约占其复杂页实体的 10%），不改变量级结论。
- Slint 相位连续、eg/mirui 步进；三套诊断日志开销与条形页同口径，均为 release 带诊断固件。
- CPU0 三套均 97–98% 饱和，FPS 即单核上限而非调度余量结果。

## 7. 结论速查

| 场景 | 首选 | 理由（一句话） |
| --- | --- | --- |
| 图表/瓦片/自绘动画拉满的复杂画面 | embedded-graphics | 无布局/绑定税，17 ms 框架成本线性可预测，22 FPS 受 flush 主导 |
| 组件丰富的仪表盘（布局、文本、按钮、1 Hz 数据 + 局部动画） | Slint | small-dirty 行推送最省，178 FPS 级别余量最大，声明式开发成本最低 |
| 需要 ECS/Canvas/动画生态且页面小（≤20 节点级） | mirui（须 paint-only 改造） | 固定成本决定其下限最高；复杂全脏 7 FPS、HEAP 99/100 KiB、且 `ui!` 堆节点可触发工具链 ICE |
| 任何框架想突破整页动画帧率 | 先改显示驱动 | 1840×64 B 分块事务 ≈26 ms 是共同地板，DMA/大块长可把上限从约 38 FPS 抬升 |

后续若要继续压测，建议下一刀依次为：① 显示驱动大块长/DMA（共同收益）；② eg 按脏矩形跳过图层（消灭重放浪费）；③ Slint 把 spark/瓦片收敛为自绘组件减少逐节点绑定；④ mirui paint-only 化 + 内部堆扩容评估。

## 8. mirui 变体：spark/瓦片改图形原语自绘组件（2026-12-19 追加实测）

把 mirui 复杂页的 sparkline（32 个 `View`）与瓦片阵改为两个 paint-only 自绘组件 `SparkArt`/`TileArt`（`app/src/ui.rs`）：单个布局节点 + 单个 `anim` 绑定，视图内用 `DrawCommand::Fill` 图元画 32 根柱与 16 个圆角瓦片（与 QuadrantRing 同模式，瓦片颜色仍走 `tile_color` 色板令牌）。16 瓦片从此不再需要 8 个的规避——ICE 只在“16 个同形 `View` 绑定”形态下触发，单组件形态 fat LTO 构建正常。日志：`.omc/logs/bench-complex-mirui-art-20261219.log`（构建 `.omc/logs/mirui-art-build.log`）。

| 指标（每 op 均值） | View 版（§2） | 自绘组件版 | 变化 |
| --- | --- | --- | --- |
| FPS | 6.9 | **8.0** | +16% |
| `wall` | 129.5 ms | 114.0 ms | −12% |
| `layout` | 58.2 ms | **42.8 ms** | −27%（spark 高度/瓦片颜色绑定退出布局） |
| `render` | 42.3 ms | 44.9 ms | 不变（整页脏区时 `draw_tree` 全树行走与图元绘制无关） |
| `input` | 9.1 ms | 5.7 ms | −37% |
| `flush` | 14.7 ms | 16.4 ms | 持平量级 |
| HEAP / PSRAM | 99 / 413 KiB | 99 / 338 KiB | PSRAM −75 KiB |
| 固件 app | 1,200,592 B | 1,132,848 B | −68 KB |

结论：自绘组件把 spark/瓦片移出布局与绑定路径（layout −15 ms、input −3.4 ms）并消除了 ICE，但剩余大头不在此处——layout 仍有 42.8 ms（PERF：`dirty.layout` ≈30 ms、`layout.build_tree` 12.6 ms、`layout.text` 12.5 ms），因为 4 行指标的宽度绑定与 9 个动态文本仍每帧令全树（约 120 实体，含隐藏的 dashboard/bar/ring 子树）重排；render 44.9 ms 亦未随节点减少下降，属整页脏区下穿越树绘制结构的固定成本。故 mirui 复杂页经此改造仅从 7 → 8 FPS，排序与“paint-only 化 + 指标行同样自绘 + 隐藏子树懒构建”才是下一杠杆（未实测）。

附带回归（同固件切到 bar 页复测，日志 `.omc/logs/bench-bar-mirui-art-20261219.log`）：bar 页从基线 58.1 FPS 降至 **46.8 FPS**（`wall` 14.25→18.48 ms/op），增量分解为 input +2.84 ms（67%）、layout +0.91 ms、render +0.28 ms。原因：`visible: false` 的复杂页子树（SparkArt/TileArt/指标行约 30 实体）仍在每帧求值其 `anim_pct` 绑定（含 5 处 `format!` 文本），且全树从约 85 实体涨到约 120 实体使布局行走变长——隐藏页面的绑定成本不会随可见性消失。修复方向：非活跃页面用条件构建（`if` 节点）而非 `visible` 常驻、或按固件只编入一个测试页。eg/Slint 的三页同理常驻但无此绑定求值成本（eg 无布局层、Slint 不渲染页不求值），本次未复测其 bar 页。
