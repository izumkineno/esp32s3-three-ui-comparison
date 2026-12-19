# 三套 UI 框架图片帧循环测试页对比（mirui / Slint / embedded-graphics）

> 适用范围：`wsesp32-rs` 三套解耦 UI 固件在 Waveshare ESP32-S3-Touch-LCD-1.85C（360×360 圆屏，ST77916 QSPI，16 MiB Flash，8 MiB PSRAM）上运行同一个 **IMAGE TEST** 页的 release 实测（含 `1/6..6/6` 帧号角标）。事实出处：2026-12-19 按 `mirui → Slint → embedded-graphics` 烧录并用 `.omc/scripts/readport.ps1` 采集 15–16 s 串口日志，最终日志见 `.omc/logs/bench-image-{mirui-badge2,slint-badge,eg-badge}-20261219.log`。稳态均值取开机后稳定进入 image 页的窗口（eg 丢弃含 bar/complex 的早期窗口；mirui 取 8 个 30-op 窗口；Slint 取 4 个 225 行窗口）。

## 1. 测试页规格（三套同构）

- 6 张 225×225 帧（`frames_225/frame_01..06.png`），开机默认进入 image 页；高刷新循环每次 presented/rendered 帧推进一帧 `0→1→…→5→0`（无墙钟节拍）。
- 图像绝对整数位置 `(67, 39, 225×225)`（页区 `52,37,256×230` 内 15 px 左 / 16 px 右、2 px 上 / 3 px 下）；背景 `#17171d`，底部按钮/提示条保持原位。
- 左上角 4 px 内缩处叠加 34×18 帧号角标 `(71, 43)`，显示 `1/6..6/6`（圆角 3 px，#17171d 底白字）；角标位于 `IMAGE_RECT` 内，不新增脏区。
- 左按钮页序：`bar → ring → complex → image → bar`；image 页左按钮文案 `BAR TEST`，右按钮 `DASHBOARD`。
- 每帧有效像素负载：225×225×2 B = **101,250 B**，按 64 B（32 px）分块 = **1,800 chunks**；Slint 逐行 225 行 × 225 px（每行 8 chunks）同样 1,800 chunks。帧变化只脏 `IMAGE_RECT`，不重绘页脚。

## 2. 各框架最快路径（实现）

| 框架 | 实现 | 每帧读取路径 | 帧数据驻留 |
| --- | --- | --- | --- |
| mirui | 自绘 `#[component] FrameArt`：单条 `DrawCommand::Blit`（1:1，RGB565Swapped→RGB565Swapped，命中 `blit_1to1_565sw_to_565sw` 行拷贝）+ 角标在同一 paint-only 组件内用 5×7 位图 `Fill` 横条绘制（不进文本布局）；`FrameArt` 放在 `(67,39)`，布局同时适配目标 12 px 上下安全区（外列 padding 24 + 安全区 12 = 36 起始，`top:2.5` 得到整数 39） | 启动时把共享资产拷入 PSRAM `FrameCache`（607,500 B）；渲染时 `Texture::from_ref` 直接借 PSRAM 切片，无分配、无逐像素转换；去掉外层 Column 的重复背景填充（只保留 root 填充） | PSRAM 607.5 KB；HEAP 99/100 KiB、PSRAM 336→929 KiB |
| Slint | Window 根级绝对定位单节点 `Image`（225×225，`image-fit: fill`）；`source` 用条件表达式在 6 张编译期 `@image-url` 静态纹理间选择（保持同一个 `Image` item，无每帧条件节点创建/销毁）；根级常驻 `Rectangle`+`Text` 角标绑定 `1/6..6/6` | 软件渲染器 `draw_texture_line` 的 RGB8（`alpha==255`）直写分支→`Rgb565Pixel::from_rgb`；无缩放、无混合；角标仅更新一个 `Text` 绑定 | Flash 静态 RGB8（6×151,875 B）；**零 PSRAM**（HEAP 8/100 KiB） |
| embedded-graphics | `FrameCache` 启动时把 RGB565BE 资产转成 native `u16` 存 PSRAM；image 页在 `render_rect` 入口按 `IMAGE_RECT` 特判，直接按行 `copy_from_slice` 写 PSRAM framebuffer（绕过 `DrawTarget` 逐像素迭代器），随后在该矩形上叠画 `FONT_8X13` 角标；页切换/整帧仍走既有 eg 场景与页脚绘制 | PSRAM→PSRAM 行拷贝；flash 资产保留为无 cache 调用方/测试的 fallback | PSRAM 607.5 KB；HEAP 0/100 KiB、PSRAM 253→846 KiB |

被实测否决/回退的方案：
- **Slint 程序化 `Image::from_rgb8` + PSRAM 缓冲**（6 帧 RGB8 扩到 ~889 KiB PSRAM）：`render_fn` 16.65 ms vs 静态纹理 16.86 ms，FPS 同为 21（无角标），无收益且多占 889 KiB PSRAM，已回退保留零堆静态纹理。
- **mirui 继续从 flash 读静态纹理**：`sw.blit` 12.9 ms（101 KB XIP 读约 7.8 MB/s）；改 PSRAM 后 9.3 ms；再删一层重复背景 fill（−5.9 ms）。
- **mirui 角标用普通 `Text` 节点**：每帧字符串绑定触发文本重排，layout 3.2→13.8 ms、render 23.7→26.9 ms，FPS 17.8→14.0；改为 `FrameArt` 内位图 `Fill` 后 layout 回到 3.2 ms，FPS 17.0（仅角标绘制 +1.3 ms）。

## 3. 实测结果（release，2026-12-19，含帧号角标）

| 指标 | mirui | Slint | embedded-graphics |
| --- | --- | --- | --- |
| FPS（MON 稳态） | **17.0** | **20.0** | **29.0** |
| 实际帧周期 | wall 54.1 ms（≈58.8 ms） | 49.36 ms | 33.66 ms |
| CPU0 | 97% | 97% | 96–97% |
| HEAP / PSRAM | 99/100 KiB / **929 KiB** | 8/100 KiB / **0 KiB** | 0/100 KiB / **846 KiB** |
| app 镜像大小 | 1,750,352 B | 1,630,064 B | 741,728 B |
| 每帧推送 | 101,250 B / 1,800 chunks | 225 行 / 50,625 px / 1,800 chunks / 101,250 B | 101,250 B / 1,800 chunks |

框架阶段均值（µs/帧）：

| 阶段 | mirui（每 op） | Slint（每渲染帧） | embedded-graphics（每渲染帧） |
| --- | --- | --- | --- |
| 输入/触摸 | input 2,050 | touch 360 | touch 218 |
| 系统/布局/准备 | systems 799 + layout 3,354 + seed 951 | internal 4,569（含角标 Text 更新/绑定） | sys 4 |
| 图像/角标渲染 | **render 25,072**（`draw_tree`，含 `sw.blit` 9.3 ms、root fill ~6 ms、角标 Fill 组） | **render_fn 17,452**（含角标重绘行） | **render 8,804**（PSRAM 行拷贝 + `FONT_8X13` 角标） |
| 写屏/flush | 19,995 | write 25,555 | 23,591 |
| 框架成本（不含 flush/输入） | ≈30,176 | 22,021 | 8,808 |
| 等待/让出 | wall 内余量 ≈2.0 ms | period − touch − draw ≈1.4 ms + 1 ms yield | wait 1,031 |

### 优化过程（同 image 页）

| 阶段 | mirui FPS | Slint FPS | embedded-graphics FPS |
| --- | --- | --- | --- |
| 初版（flash 纹理/逐像素路径，无角标） | 15.0（render 33.3 ms，wall 62.6 ms） | 21.0（render_fn 16.86 ms） | 26.5（render 12.13 ms，period 37.0 ms） |
| + 最快数据路径（PSRAM 缓存/静态纹理/直拷，无角标） | 17.8（render 23.7 ms，wall 52.9 ms） | 21.0（PSRAM 试验无收益，保持 0 PSRAM） | 30.0（render 8.39 ms，period 33.26 ms） |
| 最终 + `1/6..6/6` 角标 | **17.0**（paint-only 位图，render 25.1 ms） | **20.0**（常量 Text，internal +1.8 ms，render_fn +0.6 ms） | **29.0**（FONT_8X13，render +0.42 ms） |

## 4. 结论

1. **图片帧循环排序：embedded-graphics (29 FPS) > Slint (20 FPS) > mirui (17 FPS)**（均为含角标最终版）。eg 无布局/绑定树，每帧框架成本仅 8.8 ms；Slint 的 `draw_texture_line` 逐像素 RGB8→RGB565 约 17.5 ms 但整帧只脏 225 行、零 PSRAM；mirui 自绘 blit 9.3 ms，但 `draw_tree` 全树行走 + root fill 拖住 render（约 25 ms）。
2. **角标成本不可忽视**：mirui 普通 Text 节点会让布局成本 ×4（17.8→14 FPS），必须走 paint-only 位图；Slint 的常量 Text 绑定约 +2.5 ms 帧周期；eg 直接叠画字体约 +0.4 ms。角标统一在 `IMAGE_RECT` 内，不改变 flush 的 1,800 chunks。
3. **共同硬地板仍是 QSPI 分块写屏**：三套均 1,800 chunks / 101,250 B，flush/write 20.0–25.6 ms；即使框架渲染为零，上限约 35–40 FPS。要再上台阶需先改显示驱动（DMA/更大单次事务）。
4. 后续杠杆：mirui 用条件构建替代隐藏页面子树/合并页面以减少 `draw_tree`；Slint 已有余量但角标文字可改为预渲染 6 张小图以减 internal；eg 已是三者最高，flush 占 70% 帧周期。

## 5. 复现

```powershell
# 三个固件当前均开机直达含 1/6..6/6 角标的 image 页；先构建三个 release 固件
powershell -File scripts/flash-switch.ps1 mirui -SkipBuild
powershell -File .omc/scripts/readport.ps1 -Seconds 16 > .omc/logs/bench-image-mirui-badge2-20261219.log

powershell -File scripts/flash-switch.ps1 slint -SkipBuild
powershell -File .omc/scripts/readport.ps1 -Seconds 15 > .omc/logs/bench-image-slint-badge-20261219.log

powershell -File scripts/flash-switch.ps1 eg -SkipBuild
powershell -File .omc/scripts/readport.ps1 -Seconds 15 > .omc/logs/bench-image-eg-badge-20261219.log
```

解析：mirui 取 `[PHASE] ops=30` 窗口均值 + `[PERF]` 阶段子项 + `MON FPS`；Slint 取 `[SPHASE] ... lines=225 pixels=50625 bytes=101250` 稳态窗口；eg 取 `[EGPHASE] ... bytes=101250 chunks=1800` 稳态窗口并丢弃含其他页早期窗口。三套图像像素经 host 预览/单元与集成测试核对与 `assets/frames_225_rgb565be.bin` 在 `(67,39,225,225)` 逐像素一致；另断言角标底色/白字/帧号变化与布局坐标。
