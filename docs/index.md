# docs 索引

本目录（`wsesp32-rs/docs/`）全部文档的清单与阅读路径。新增文档时必须在本索引登记一行（见文末规则），保证索引始终与目录内容一致。

## 文档清单

| 文档 | 主题 | 何时读 |
| --- | --- | --- |
| [index.md](index.md) | 本索引：全目录清单、阅读顺序、新增登记规则 | 找资料时先看这里 |
| [ESP32-S3-Touch-LCD-1.85C-hardware.md](ESP32-S3-Touch-LCD-1.85C-hardware.md) | 板级硬件事实：芯片/存储、ST77916 QSPI 屏与 CST816 触摸、引脚总表、电源/音频/存储、官方资料链接、本地 Demo 驱动位置 | 任何板级开发前；查引脚、外设地址、驱动出处 |
| [mirui-guide.md](mirui-guide.md) | mirui UI 库调研：workspace 结构与 crate 地图、依赖配方、`#[compose]`/`ui!` 用法、状态/事件/主题/控件/字体、ESP32-S3 移植适配与注意事项清单 | 决定技术栈、写第一个界面、往板上移植 UI 时 |
| [fps-optimization-mirui-slint.md](fps-optimization-mirui-slint.md) | 帧率优化记录：条形基准下 mirui（paint-only 条带、TP_INT 门控、脏矩形增量推送）与 Slint（`[SPHASE]` 分阶段分布）的过程、实测结果与未实施候选 | 复盘帧率结论、重启环形或 DMA/Slint 免布局改造时 |
| [mirui-frame-timing.md](mirui-frame-timing.md) | mirui 单帧耗时图与 mirui-core BAR 实测：遍历计数、指标刷新、Flash 运行时频率与 IRAM 代码位置对照 | 区分稳态帧与周期性卡顿、评估取指开销和片内空间代价时 |
| [mirui-heap-research.md](mirui-heap-research.md) | mirui 运行时 HEAP 占用调研：整树四页全常驻（约 100 实体）下 99/100 KiB 稳态内部堆的成分探针与产品页裁剪方向 | 排查 retained app 堆用量、或规划产品固件裁页降堆时 |
| [mirui-core-heap-reduction-research.md](mirui-core-heap-reduction-research.md) | mirui-core 内部堆 97/100 KiB 降低路径调研：常驻树记账、库侧容量只增不减机制、分档杠杆（应用层拼拆/fork 预留/仅扩余量）与探针实验设计 | 续压 core heap、评估按页 despawn 或 fork mirui 预留 API 时 |
| [eg-iram-tiers.md](eg-iram-tiers.md) | eg（embedded-graphics）栈 IRAM 分档实测：mirui-iram 同法移植的落点、分档内容、段大小与板上 A/B（稳态无收益的结论与原因） | 在 eg 栈重试代码放置优化、或评估取指开销是否值得搬 IRAM 时 |
| [slint-iram-tiers.md](slint-iram-tiers.md) | Slint 栈 IRAM 分档实测：mirui-iram 同法移植的落点、分档、段大小与板上 A/B（周期腰斩 3.483→1.83 ms、`internal` 取指瓶颈） | 在 Slint 栈评估代码放置优化、或对比三栈取指成本结构时 |
| [mirui-app-iram-tiers.md](mirui-app-iram-tiers.md) | mirui-app（retained 大树）执行 core 优化方案的尝试清单与 IRAM 分档实测：diag 壁钟 10.07→4.17 ms、与 mirui-core 对比、绑定税/DMA 未移植项 | 在 retained app 上续做优化、或对比大小树取指成本时 |
| [mirui-core-perpage-optimization.md](mirui-core-perpage-optimization.md) | mirui-core 四页逐页优化实测：BAR 尾巴守卫、RING 象限拆分（28.8→18.7 ms）、COMPLEX 方角 tiles、IMAGE 紧致 blit 与前后对照 | 在 mirui-core 上续做逐页优化、或对比各页重绘粒度收益时 |
| [core-vs-app-four-page-benchmark.md](core-vs-app-four-page-benchmark.md) | mirui-core vs mirui-app 四测试页同板对比：BAR/RING/COMPLEX/IMAGE 在 plain/fast（及 core 逐页优化后）的周期、分段与形态归因 | 选栈或选页面实现形态、或续压某一页性能时 |
| [three-ui-bar-benchmark.md](three-ui-bar-benchmark.md) | 三套 UI 框架（mirui / Slint / embedded-graphics）条形进度条 FPS 测试对比：整体 FPS/CPU/内存/体积与内部阶段/渲染/输入参数 | 横向比较三套 UI、查内部渲染/输入/推送参数或规划 embedded-graphics 优化时 |
| [three-ui-complex-benchmark.md](three-ui-complex-benchmark.md) | 三套 UI 框架复杂画面上限对比：统一复杂测试页（整页动画）实测排序反转、框架成本缩放、flush 硬地板、mirui 工具链 ICE 与选型速查 | 决定复杂界面用哪个框架、评估全屏动画帧率上限时 |
| [three-ui-image-benchmark.md](three-ui-image-benchmark.md) | 三套 UI 框架图片帧循环测试页（IMAGE TEST）实测：6×225×225 帧 + `1/6..6/6` 帧号角标默认开机循环、各框架最快图像路径（PSRAM 缓存/静态纹理/直写 framebuffer）、FPS/内存/flush 对比与优化前后 | 测试图片渲染能力、比较三套 UI 图像路径或规划 DMA 写屏时 |
| [three-ui-framework-comparison-report.md](three-ui-framework-comparison-report.md) | 三套 UI 框架综合对比与选型报告：汇总条形/复杂/图片页实测，比较性能、内存、体积、开发体验、工具链风险，给出场景选型与优化优先级 | 做 UI 框架选型、架构评审、向他人解释三套框架优劣时 |
| [ui1-benchmark.md](ui1-benchmark.md) | ui1 core-only mirui 四页（bar/ring/complex/image）复测基准：diag 口径 FPS/阶段/热点 span、clean 锚点、eg 对照基线与初步差距 | 做 ui1 vs eg 对比、查 core-only 各页瓶颈时 |
| [lvgl-four-page-benchmark.md](lvgl-four-page-benchmark.md) | LVGL（oxivgl 0.9.2/LVGL 9.5.0）四页测试固件：Rust 绑定选型、xtensa-gcc 构建路线、四页实现映射、三处失效粒度缺陷（bar 钳位双峰、LV_INV_BUF_SIZE 溢出整屏失效、RING 整环失效）与修复后四页实测对比 | 新建 LVGL 栈、复查 LVGL 失效粒度问题、或对比五栈四页性能时 |
| [lvgl-iram-tiers.md](lvgl-iram-tiers.md) | LVGL 栈 IRAM 分档实测：C 符号名 pattern 直配 `.text.<func>`、三档 payload（10,098/49,442/87,513 B）、BAR 阶梯 1.892→1.645 ms 与四页 plain→fast（RING 零收益）对照图 | 在 LVGL 栈评估 IRAM 放置收益、或对比各栈取指成本结构时 |

## 推荐阅读顺序

1. **硬件文档** —— 先确认板子是什么（ESP32-S3R8、360×360 QSPI 触摸屏、引脚占用），后续所有移植决策都以它为事实源。
2. **mirui 指南前半（§1–§3）** —— 了解 mirui 的结构与桌面端用法，先在 PC 上把共享 UI 库跑起来。
3. **mirui 指南后半（§4–§7）** —— ESP32-S3 适配差距、必须自备的宿主契约（分配器/时钟/触摸/字体）、坑清单与落地顺序。
4. **性能优化记录（选读）** —— 已跑通基础界面、需要复盘或继续优化帧率时，读优化记录确认当前上限与未实施候选（DMA、Slint transform 免布局等）。
5. **综合对比报告（选型/评审前优先）** —— 需要决定三套 UI 框架取舍、向团队汇报或规划下一步优化时，读 [three-ui-framework-comparison-report.md](three-ui-framework-comparison-report.md)，再按需回查各专项基准文档。

## 上游参考（不在本目录内）

mirui 源码与官方文档位于 `E:\Code\ESP32\mirui`（引用路径均为该仓内相对路径）：

| 资源 | 位置 | 用途 |
| --- | --- | --- |
| 官方中文文档 | `mirui/docs/zh/`（quickstart、porting、logging-features、widgets、composition、state-management、typography 等） | API 与移植细节的权威出处，mirui-guide §6 有按篇索引 |
| 官方教程示例 | `mirui/docs/examples/first-app/` | 7 章任务清单教程成品，共享库 + 多端入口的参考结构 |
| 演示画廊 | `mirui/gallery/examples/`（40+ demo） | 查单个控件/效果的真实用法 |
| 板级示例（外部仓） | `W-Mai/mirui-examples` 的 `esp32c3-animation` 等 | ESP32 点屏参考（C3/SPI，S3 需自行适配，见 mirui-guide §4.1） |
| 脚手架（外部仓） | `W-Mai/mirui-templates` | `cargo generate` 生成 desktop/esp32c3/workspace 等工程骨架 |

## 新增文档登记规则

1. 新文档落入本目录后，立即在上面「文档清单」表增加一行：相对链接、主题一句话、何时读。
2. 若它改变推荐阅读路径，同步更新「推荐阅读顺序」。
3. 每篇文档 H1 标题与正文首段说明适用范围与事实出处（硬件参数注明来源与日期，移植结论注明验证状态：已验证 / `[待验证]`）。
4. 文档间用相对路径互链，不要写本机绝对路径（硬件文档中指向本地 Demo 包的绝对位置属事实引用，按原文保留）。
