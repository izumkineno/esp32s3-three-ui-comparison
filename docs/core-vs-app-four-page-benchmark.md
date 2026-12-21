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
| BAR | 5.942 | 1.320 | **1.30**（shadow版） | 10.070 / 11.71 | 4.174 / 5.24 |
| RING | 32.880 | 28.776 | **16.71**（直推版） | 31.015 / 33.33 | 24.721 / 26.48 |
| COMPLEX | 38.791 | 34.364 | **25.27**（直推版） | 72.234 / 76.92 | 56.036 / 58.82 |
| IMAGE | 34.828 | 30.359 | **16.46**（续修+直推） | 27.119 / 28.57 | 22.489 / 23.81 |

图表版（app 取稳态壁钟，MON 周期见上表）：[core-vs-app-four-page.svg](core-vs-app-four-page.svg)（core 最佳形态 vs app）；直推前快照（badge 合并版，IMAGE 24.23 ms）：[core-vs-app-four-page-pre-directpush.svg](core-vs-app-four-page-pre-directpush.svg)；分组对比（shadow vs 直推 vs app fast 壁钟）：[core-vs-app-shadow-vs-direct.svg](core-vs-app-shadow-vs-direct.svg)。

app BAR frame 档（64 KiB）：壁钟 6.137 ms / MON 7.54 ms（core 同档 2.845 ms），介于 plain 与 fast 之间，形态与两档一致，不单列。
2026-12-20 追加修正（core fast+opt 列数值来源）：core surface 删除 S3 shadow diff-skip、改直推 mirui 脏区 rect（app surface 本无 shadow）——IMAGE 24.23→16.46、COMPLEX 33.50→25.27、RING 18.70→16.71、BAR 1.31→1.47 ms，PSRAM 减 259 KiB。后续按页最佳分流为编译期二选一：`flush-shadow` 构建（`boot-bar` 测试）纯 shadow 扫描（1.302 ms），其余构建纯直推；运行时混合开关（面积阈值/按页旗标/拆分函数运行时选择，六变体）BAR 测得 1.62–1.76 ms，双路径二进制布局回退，已弃。机制见 [perpage 文档](mirui-core-perpage-optimization.md)「flush 直推」一节；本文其余解读已按最佳形态数值更新。

## 栈内 IRAM 收益（plain → fast）

| 页面 | core | app |
| --- | ---: | ---: |
| BAR | −77.8% | −58.6% |
| RING | −12.5% | −20.3% |
| COMPLEX | −11.4% | −22.4% |
| IMAGE | −12.8% | −17.1% |

两栈结论一致：IRAM 只削 Flash 取指那条固定路径（每页绝对值约 1–6 ms），重绘/刷屏重的页面相对收益只有一到两成；BAR 这种轻页才是大头。app 的 input/layout/seed 三段在 fast 档降幅 68–73%（BAR），与 core 同型。

## 逐页解读（最佳形态对最佳形态：core fast+opt vs app fast）

- **BAR：core 快约 3 倍**（shadow 版 1.30 ms 对 app 壁钟 4.17 / MON 5.24 ms；直推版 1.47 ms）。小脏区的 bbox 收缩是 shadow 扫描唯一跑赢的场景，故 `boot-bar` 构建经 cfg `flush-shadow` 纯扫描（编译期折叠直推分支）；运行时混合开关六变体测得 1.62–1.76 ms（双路径二进制布局回退；拆分函数+cfg 选择同代码可达 1.304）已弃。app 的剩余成本是保留树的结构性工作（fast 档 input 712 + layout 483 + seed 114 µs 的每帧全树走查），代码位置优化到顶也无法消除；core 单视图没有这笔账。
- **RING：core 优化后反超约 1.5 倍**（16.71 对 24.72 壁钟 / 26.48 MON）。app 的 `QuadrantRing` 本来就是分段绘制（plain 31.0 ms 已与 core plain 32.9 ms 大致打平），core 靠象限拆分（28.78→18.70）追上、再靠 flush 直推（→16.71）拉开。flush 对比：app 6.4 ms 两档一致（无 shadow，纯搬运）；core 删除 shadow 前 ring 的扫描+拷贝在大 bbox 上白付约 2 ms。
- **COMPLEX：core 快约 2.2 倍**（25.27 对 56.04 壁钟）。app complex 的 layout+render 两段占壁钟约 75%（plain 24.2+30.9 ms），32 个 spark 绑定每 tick 全量求值+重排是结构成本；core 单视图手绘绕开了布局/绑定机器。app 的 72.2 ms plain 已比 12-19 的 144 ms（旧库口径）减半（D2 存储句柄等库侧修复），差距主要剩在框架形态而非实现细节。样本提醒：app complex 16 s 仅 7–9 个 PHASE 窗，稳态子集 3–5 窗，读数不确定度数毫秒级。
- **IMAGE：core 直推后反超**。app 的 `FrameArt` 是紧致单 Blit + PSRAM 缓存的优化形态，plain（27.1 ms 壁钟）曾打平 core 逐页优化后的 27.81 ms；core 续修区域重放与 badge 合并后 24.23 ms，再删 surface 的 shadow diff-skip 改直推后 **16.46 ms**，反超 app 壁钟 22.49 / MON 23.81 约 6–7 ms。blit 路径两栈同构已证（同 `blit_1to1_565sw_to_565sw` 快路径），差距全在 flush：core 独有 shadow 在 101 KiB 大帧上 memcmp+拷贝白付 ~7.9 ms（`FLUSH_MS chunks=scanned` 全量推送），app surface 从无 shadow。直推后两栈同为 QSPI 写段地板（core 写段 5 ms）。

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
| 轻量高频小脏区（BAR 类） | core（单视图；shadow 版最佳） | 1.30 ms vs app 4.17 ms 壁钟 |
| 分段小图元更新（RING 类） | core（优化后） | 16.71 vs 24.72 ms |
| 节点数膨胀的整页动画（COMPLEX 类） | core（绕开布局/绑定） | 25.27 vs 56.04 ms |
| 大图整帧 blit（IMAGE 类） | core（直推后；曾因 shadow 落后） | 16.46 vs 22.49 ms |

一句话：**速度差主要来自页面实现形态（单视图手绘 vs 保留树）与 surface flush 策略，不来自 mirui 库本身**——同一库上，app 的 RING 因实现一开始就分段而占优至 core 象限拆分、IMAGE 因 core 独有 shadow 开销曾落后（直推删除后 core 反超），BAR/COMPLEX 因保留树固定成本与绑定求值而落后；IRAM 分档两栈同法同效（轻页 −59~−78%，重页 −11~−22%）。若要继续压 app 侧，杠杆依次是：复杂页改 paint-only 自绘组件（绕开 layout/bind 机器）、ring/image 的 flush 数据路径（DMA/脏矩形传输）、core 已证的逐页重绘粒度拆分。

## 涉及文件与复现

本轮新增 `boot-ring`/`boot-complex` feature（`targets/esp32s3/Cargo.toml` + `src/main.rs` 各 2/3 次 toggle，仿已有 `boot-bar`；IMAGE 为默认开机页）。复测示例：

```powershell
Set-Location targets/esp32s3
cargo build --release --locked --features boot-ring,phase-log,mirui-iram-fast
espflash flash -p COM3 --flash-size 16mb --flash-mode dio --flash-freq 80mhz ..\..\target\xtensa-esp32s3-none-elf\release\wsesp32-esp32s3
```

本机记录：`.omc/logs/app4-{ring,complex,image}-{plain,fast}.log`（含 flash 日志）、BAR 复用 `.omc/logs/retiram-{plain,frame,fast}-bootbar.log`；全部零 PANIC/STEP_ERR。板上现为 app 干净版 `mirui-iram-fast`（默认 IMAGE 页开机，MON 44 FPS）；仓内 `targets/esp32s3` 产物已恢复默认构建。
