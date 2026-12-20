# mirui-core vs mirui-app 四测试页性能对比

> 适用范围：同板（ESP32-S3）上 `targets/esp32s3-mirui-core`（单视图 paint-only，`app-mirui-core`）与 `targets/esp32s3`（保留式组件树，`app/`）两个 mirui 固件在 BAR / RING / COMPLEX / IMAGE 四个测试页的周期对比。core 侧数据见 [mirui-frame-timing.md](mirui-frame-timing.md) 与 [mirui-core-perpage-optimization.md](mirui-core-perpage-optimization.md)；app 侧 BAR 三档见 [mirui-app-iram-tiers.md](mirui-app-iram-tiers.md)，其余三页 2026-12-20 同日补测（本文）。

## 口径（先读，跨栈数字不可直接类推）

- **core**：干净固件（无 diag），`[UI1] steps=` 主机时间戳呈现间隔（16 s、去首报告），**含** 1 Hz 指标刷新帧与调度。plain = 默认构建；fast = `mirui-iram-fast`；fast+opt = fast 之上叠加逐页重绘优化（见 perpage 文档）。
- **app**：`phase-log` diag 开启。主口径 `[PHASE]` 30-op 窗口壁钟，去首 2 窗后按 wall 排序取底部 75% 均值（**剔除** 1 Hz 刷新窗）；括号内为 MON FPS 周期（设备整数 FPS，含刷新、含 diag），作跨栈桥接参考。diag 本身在 BAR 尺度约 +0.5 ms，慢页占比小 [INFERENCE]。
- 页面内容同用途非同构：app BAR 是保留树上的条形测试页、RING 用 `QuadrantRing` 分段组件、COMPLEX 为约 85 实体的声明式树（32 spark View + 8 大瓦片，16 瓦片触发构建 ICE 故减半，见 complex 基准文档）、IMAGE 用 `FrameArt` 单组件 Blit（PSRAM 帧缓存 607.5 KiB）；core 四页均为单 `CoreDemo` 视图内手绘（优化后部分页拆为兄弟组件）。像素级同构只在 eg/Slint/core 三胞胎之间成立。
- 构建均为 DIO80、PSRAM 80 MHz，espflash 直调。

## 主表：周期（ms）

| 页面 | core plain | core fast | core fast+逐页opt | app plain（壁钟 / MON） | app fast（壁钟 / MON） |
| --- | ---: | ---: | ---: | ---: | ---: |
| BAR | 5.942 | 1.320 | 1.312 | 10.070 / 11.71 | 4.174 / 5.24 |
| RING | 32.880 | 28.776 | **18.704** | 31.015 / 33.33 | 24.721 / 26.48 |
| COMPLEX | 38.791 | 34.364 | 33.495 | 72.234 / 76.92 | 56.036 / 58.82 |
| IMAGE | 34.828 | 30.359 | 27.810 | 27.119 / 28.57 | **22.489 / 23.81** |

图表版（app 取稳态壁钟，MON 周期见上表）：[core-vs-app-four-page.svg](core-vs-app-four-page.svg)

app BAR frame 档（64 KiB）：壁钟 6.137 ms / MON 7.54 ms（core 同档 2.845 ms），介于 plain 与 fast 之间，形态与两档一致，不单列。

## 栈内 IRAM 收益（plain → fast）

| 页面 | core | app |
| --- | ---: | ---: |
| BAR | −77.8% | −58.6% |
| RING | −12.5% | −20.3% |
| COMPLEX | −11.4% | −22.4% |
| IMAGE | −12.8% | −17.1% |

两栈结论一致：IRAM 只削 Flash 取指那条固定路径（每页绝对值约 1–6 ms），重绘/刷屏重的页面相对收益只有一到两成；BAR 这种轻页才是大头。app 的 input/layout/seed 三段在 fast 档降幅 68–73%（BAR），与 core 同型。

## 逐页解读（最佳形态对最佳形态：core fast+opt vs app fast）

- **BAR：core 快约 3–4 倍**（1.31 ms 对 app 壁钟 4.17 / MON 5.24 ms）。app 的剩余成本是保留树的结构性工作（fast 档 input 712 + layout 483 + seed 114 µs 的每帧全树走查），代码位置优化到顶也无法消除；core 单视图没有这笔账。反过来在需要真实保留树语义（布局、绑定、嵌套）时 app 是唯一选项，代价即此。
- **RING：core 优化后反超约 1.3 倍**（18.70 对 24.72 壁钟 / 26.48 MON）。但注意起点：app 的 `QuadrantRing` 本来就是分段绘制（plain 壁钟 31.0 ms 已与 core plain 32.9 ms presented 大致打平），core 是靠本轮象限拆分（28.78→18.70）才追上并超过。两栈 ring 的 flush 都纹丝不动（app 6.4 ms 两档一致）：大 dirty bbox 的影子扫描+拷贝在数据侧，IRAM 碰不到。
- **COMPLEX：core 快约 1.7 倍**（33.50 对 56.04 壁钟）。app complex 的 layout+render 两段占壁钟约 75%（plain 24.2+30.9 ms），32 个 spark 绑定每 tick 全量求值+重排是结构成本；core 单视图手绘绕开了布局/绑定机器。app 的 72.2 ms plain 已比 12-19 的 144 ms（旧库口径）减半（D2 存储句柄等库侧修复），差距主要剩在框架形态而非实现细节。样本提醒：app complex 16 s 仅 7–9 个 PHASE 窗，稳态子集 3–5 窗，读数不确定度数毫秒级。
- **IMAGE：app 反超约 1.2 倍**（fast 壁钟 22.49 / MON 23.81 对 core 27.81 presented）。app 的 `FrameArt` 从一开始就是紧致单 Blit + PSRAM 缓存的优化形态，plain（27.1 ms 壁钟）已打平 core 本轮优化后的 27.8 ms。两栈此页都是 flush bound（app flush 11.6–11.9 ms 约占壁钟一半，为 101 KiB/帧 QSPI 写入的硬地板），后续杠杆在传输侧（DMA/分块）不在取指或重绘。

## 分段速览（app，µs/帧，稳态子集均值）

| 页·档 | input | systems | layout | render | flush | seed |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| BAR plain→fast | 2299→712 | 617→215 | 1607→483 | 2565→1399 | 1099→830 | 416→114 |
| RING plain→fast | 3293→2117 | 661→318 | 1960→1026 | 16361→13984 | 6718→6402 | 462→212 |
| COMPLEX plain→fast | 3383→2125 | 641→287 | 24188→19981 | 30910→22113 | 10243→9906 | 1258→917 |
| IMAGE plain→fast | 1172→566 | 686→252 | 1402→435 | 10227→9033 | 11850→11597 | 437→149 |

模式与 BAR 三档相同：计算段（input/layout/seed）被 IRAM 大幅削减，render 中段部分受益，flush 几乎不变。页越重，flush+render 的数据侧成本占比越高，IRAM 相对收益越被稀释——与 core 逐页表「每页绝对缩短 0.96–1.15 ms（base 档）」互证。

## 结论

| 场景 | 更优形态 | 关键数 |
| --- | --- | --- |
| 轻量高频小脏区（BAR 类） | core（单视图） | 1.31 ms vs app 4.17 ms 壁钟 |
| 分段小图元更新（RING 类） | 两栈可打平，优化后 core 略优 | 18.70 vs 24.72 ms |
| 节点数膨胀的整页动画（COMPLEX 类） | core（绕开布局/绑定） | 33.50 vs 56.04 ms |
| 大图整帧 blit（IMAGE 类） | app（FrameArt 已是紧致形态） | 22.49 vs 27.81 ms |

一句话：**速度差主要来自页面实现形态（单视图手绘 vs 保留树），不来自 mirui 库本身**——同一库上，app 的 RING/IMAGE 因实现一开始就分段/紧致而占优，BAR/COMPLEX 因保留树固定成本与绑定求值而落后；IRAM 分档两栈同法同效（轻页 −59~−78%，重页 −11~−22%）。若要继续压 app 侧，杠杆依次是：复杂页改 paint-only 自绘组件（绕开 layout/bind 机器）、ring/image 的 flush 数据路径（DMA/脏矩形传输）、core 已证的逐页重绘粒度拆分。

## 涉及文件与复现

本轮新增 `boot-ring`/`boot-complex` feature（`targets/esp32s3/Cargo.toml` + `src/main.rs` 各 2/3 次 toggle，仿已有 `boot-bar`；IMAGE 为默认开机页）。复测示例：

```powershell
Set-Location targets/esp32s3
cargo build --release --locked --features boot-ring,phase-log,mirui-iram-fast
espflash flash -p COM3 --flash-size 16mb --flash-mode dio --flash-freq 80mhz ..\..\target\xtensa-esp32s3-none-elf\release\wsesp32-esp32s3
```

本机记录：`.omc/logs/app4-{ring,complex,image}-{plain,fast}.log`（含 flash 日志）、BAR 复用 `.omc/logs/retiram-{plain,frame,fast}-bootbar.log`；全部零 PANIC/STEP_ERR。板上现为 app 干净版 `mirui-iram-fast`（默认 IMAGE 页开机，MON 44 FPS）；仓内 `targets/esp32s3` 产物已恢复默认构建。
