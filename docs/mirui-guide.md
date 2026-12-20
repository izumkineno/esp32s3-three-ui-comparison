# mirui UI 库调研与使用指南

> 调研对象：`E:\Code\ESP32\mirui`（Rust workspace，`mirui` v0.62.0，edition 2024，MSRV Rust 1.85）。
> 调研日期：2026-12-18。本文结论均标注源码/官方文档出处；与本项目（ESP32-S3-Touch-LCD-1.85C）相关的推测标注 `[待验证]`。
> 配套文档：[ESP32-S3-Touch-LCD-1.85C 硬件描述](ESP32-S3-Touch-LCD-1.85C-hardware.md)；[docs 索引](index.md)。

## 1. mirui 是什么

mirui 是面向嵌入式、移动端、桌面与 WebAssembly 的 `no_std + alloc`、ECS 驱动 UI 框架（`mirui/src/lib.rs:1-4`）。核心特征：

| 特征 | 说明 |
| --- | --- |
| `no_std` 内核 | 关闭 `std` feature 时为 `#![no_std]` + `extern crate alloc`（`src/lib.rs:90-92`）；无硬件原子扩展的芯片（如 `riscv32imc`）亦可编译 |
| ECS 架构 | `World/Entity/Component/Resource/Query/System/Scheduler`（`src/ecs/`），UI 树挂在 ECS 之上 |
| 定点数几何 | 布局、命中测试、绘制几何用 24.8 定点（`Fixed`），软件光栅热路径无浮点 |
| 软件渲染器 | 默认 `SwRenderer` 逐像素写入帧缓冲；SDL-GPU / WGPU / Web Canvas 为可选显卡后端 |
| 多后端 Surface | `Surface` trait 抽象显示/输入；内置 SDL2、SDL-GPU、WGPU、Web Canvas、Linux fbdev/DRM、NuttX，裸机用 `FramebufSurface` 回调或自实现 `Surface` |
| 声明式 DSL | `#[compose]` 函数 + `ui! {}` 宏建树；另有无 DSL 的 builder API |

## 2. 项目结构

### 2.1 Workspace（17 个成员 crate）

根 `Cargo.toml` 的 `[workspace] members`（`Cargo.toml:24`）：根 crate `mirui` + `xtask, mirui-schema, miril, mirui-macros, mirx, mirvm, mircc, gallery, gallery/{web,pixel-flight,flux-run,continuum}, extensions/{sprite-stack,live}, docs/examples/{first-app,mirvm-playground}`。另有 `platform/android`（Gradle 工程，非 Rust 成员）。

| Crate | 角色 | ESP32 固件需要? |
| --- | --- | --- |
| `mirui`（根） | UI 框架本体：ECS、布局、控件、软件渲染器、`Surface` 后端、文本、动画、音频 | **是，唯一直接依赖** |
| `mirui-schema` | 零依赖共享表：控件/样式/属性/事件/颜色/token ID、`SCHEMA_ABI_VERSION`；经 `mirui::schema` 再导出 | 传递依赖（`alloc` feature） |
| `mirui-macros` | proc-macro：`ui!`、`compose`、`model`、`component`、`system`、`view`、`event`、`animate`、`timer`、`style!`、`scene`、`path!`、`preview`、`native` 等 | 编译期依赖（宿主编译，不链接进固件） |
| `mirx` | MIRX AOT 二进制资产格式（图片/字体/矢量/模块；`Reader` 零拷贝借用视图、CRC32）。`wide` SIMD 仅 x86_64/aarch64/wasm32，ESP32 走标量路径 | 传递依赖；自维护 `.mirx` 字体/图片时直接依赖 |
| `miril` | `syn` + `xrune` DSL 前端/HIR/类型推断，供 macros 与 mircc 共用 | 否（仅构建期传递） |
| `mirvm` | 零分配 `no_std` 字节码 VM + 验证器 + 链路器；动态模块/热更新运行时（`VmLimits::mcu_standard()` 约 20 KiB RAM 预算） | 可选：做动态模块热更新才需要 |
| `mircc` | Rust 子集编译器 → MRVM 字节码 + `.bind.rs`；含 CLI 二进制。硬依赖 `std` | 否（只能在 PC 上跑，产品侧用 `mirvm`） |
| `extensions/sprite-stack`（`mirui-sprite-stack`） | 分层 MIRX 精灵（等距/堆叠）控件与格式 | 可选：分层精灵内容才用 |
| `extensions/live`（`mirui-live`） | 热重载/双向镜像：`wire`（COBS+CRC 纯核心）→ `device`（`no_std+alloc`，面向 ESP32/NuttX）→ `host`（`std` 串口/TCP） | 可选：UART/USB/BLE/TCP 热更新才用 |
| `gallery` 及子件 `web/pixel-flight/flux-run/continuum` | 演示/展示工程（`publish = false`），40+ 示例 | 否（仅参考示例） |
| `xtask` | 内部构建驱动：`ci/build/test/lint/size/wasm/gen-mirx/bump/publish` 等 | 否（宿主工具） |
| `docs/examples/{first-app,mirvm-playground}` | 官方教程示例工程 | 否（可抄结构，见 §3.2） |
| `platform/android` | Android Gradle 库（剪贴板/快照桥） | 否 |

```mermaid
flowchart LR
  schema["mirui-schema<br/>零依赖叶子"] --> macros["mirui-macros<br/>proc-macro"]
  schema --> mirx["mirx<br/>资产格式"]
  schema --> mirui["mirui（根）<br/>UI 框架本体"]
  macros --> mirui
  mirx --> mirui
  mirui --> mirvm["mirvm<br/>动态模块 VM（可选）"]
  miril["miril<br/>DSL 前端"] --> macros
  miril --> mircc["mircc<br/>编译器（仅宿主）"]
  mircc --> mirvm
  subgraph fw["ESP32 固件实际链接"]
    direction LR
    subgraph link["mirui + schema + mirx（+可选 mirvm）"]
      mirui
    end
  end
```

要点：`mirui` **不**依赖 `mirvm/mircc/live`（`Cargo.toml:28-36`），静态固件应用只依赖 `mirui` 一个 crate（传递拉入 schema/macros/mirx）。

### 2.2 根 crate `src/` 模块地图（`src/lib.rs:101-116`）

| 模块 | 作用 |
| --- | --- |
| `app` | 入口 `App/AppBuilder/AppConfig`、`Plugin` trait 与内置插件、主循环 `run/tick/try_step` |
| `ecs` | `World/Entity/Component/Resource/Query/System/Scheduler`、延迟命令、`MonoClock` |
| `ui` | 控件树原语（`Style/View/Theme/Dirty`）、flexbox + 绝对定位布局、`widgets/` 内置控件、样式表、离屏纹理 |
| `render` | 软件光栅器、路径/纹理/绘制命令、字体；`backends/{sw,sdl_gpu,wgpu,web_canvas}`（后三者 feature 门控） |
| `surface` | `Surface` trait + `framebuf::FramebufSurface`（裸机路径）、SDL/WGPU/Web/Linux/NuttX 后端 |
| `text` | 有界 Unicode 排版与整形（`textflow-rs`）、OpenType、`TextPath` 曲线排字、MIRX 字体适配 |
| `types` | `Fixed`（24.8 定点）、`Color/Dimension/Point/Rect/PhysicalRect/Transform/Viewport` |
| `anim` | 缓动、弹簧/补间、进出场（`Presence`）、动效预设 `SNAPPY/SMOOTH/BOUNCY/INTERACTIVE` |
| `audio`（feature `audio`） | 定长命令总线、整数 PCM 混音器、`AudioMixer/AudioSink`（接 I2S/DMA） |
| `core` | 响应式 `Signal/Computed/Effect`、模型注册、缓存/资源/存储/持久化、i18n、日志、perf、时间/定时器、线程原语 |
| `input` | 事件分发、手势（Tap/Drag/Pinch/Rotate/LongPress）、命中测试、焦点、模拟时间线 |
| `api` | 向动态模块暴露原生 API 的注册（`#[native]`、`ModuleAsset`）；静态应用可忽略 |
| `preview` | `#[preview]` 无头预览框架（`PreviewApp/PreviewSpec`、像素对比、PNG 快照） |
| `schema` | 再导出 `mirui-schema` |
| `gallery`（feature `gallery`） | crate 内置演示注册表；默认/嵌入绎构建不编译 |

### 2.3 测试与文档组织

- 根 `tests/`：约 140 个按模块镜像的契约/行为测试（含 trybuild 编译失败契约）；各成员 crate 自有 `tests/`。
- 官方文档在 `mirui/docs/{zh,en}/`（VitePress，约 30 篇）+ `docs/examples/` 示例工程 + `docs/playground/`。核心篇目见 §6。

## 3. 怎么用

### 3.1 依赖配方（按场景选）

```toml
# 桌面窗口（SDL 窗口，保留默认 quad-aa + log-stderr）
mirui = { version = "0.62", features = ["sdl"] }

# 裸机 MCU（ESP32 最小体积，官方配方见 docs/zh/logging-features.md）
mirui = { version = "0.62", default-features = false, features = ["log-max-level-off"] }
```

规则（`Cargo.toml` `[features]` + `docs/zh/logging-features.md:119-125`）：

- 默认特性 `default = ["quad-aa", "log-stderr"]`，其中 `log-stderr` 传递开启 `std` —— **MCU 必须 `default-features = false`**，否则编不过。
- 宿主型 feature 一律带 `std`，裸机禁用：`sdl / sdl-gpu / wgpu / web-canvas / linux-fb / linux-drm / nuttx / preview-registry / log-bridge / tracing-bridge`。
- `quad-aa`：`std` 下 Fixed64 SDF、`no_std` 下 2×2 超采样的 3D 四边形抗锯齿；界面不用 `WidgetTransform3D` 就关掉省体积。
- `sync`（`Rc`→`Arc` 共享所有权）：无指针宽原子指令的目标有 `compile_error!`（`src/core/threading.rs:83-84`），ESP32-S3 不要盲开 `[待验证]`。
- 可选裸机安全项（无重依赖）：`audio`（整数 PCM 混音）、`preview`（仅元数据）、`persistence`（serde + postcard，需自备 `Storage`）、`perf`（诊断探针，增体积）、`log-max-level-*`（五选一，最多一个；多开按 `off>error>warn>info>debug>trace` 取最严，建议只在最终二进制 crate 指定）。

### 3.2 推荐工程结构：共享 UI 库 + 薄目标 crate

官方多端工作区模式（`docs/zh/quickstart.md:260-297`）：UI 代码放一个 `no_std` 共享库 crate，桌面/固件/Web 各有薄二进制入口，只做 Surface + App 装配：

```text
my-app/
├── Cargo.toml                 # [workspace] members = ["app", "targets/*"]
├── app/                       # 共享 UI（no_std，default-features = false）
│   └── src/lib.rs             # #[compose] build/install 函数
└── targets/
    ├── desktop/               # SDL 窗口入口：开 mirui/sdl + app/std
    └── esp32s3/               # 固件入口：esp-hal + FramebufSurface
```

参考实现：`docs/examples/first-app/`（`install(app, ...)` 函数与平台无关，桌面 `examples/desktop.rs` 与浏览器 `src/web.rs` 共用同一 install）。从零生成可用官方脚手架 `mirui-templates`：`cargo generate --git https://github.com/W-Mai/mirui-templates.git`（templates/desktop、esp32c3、workspace、wasm、android、ios）。

### 3.3 最小应用骨架

桌面 SDL 版与裸机版只差 Surface 一行（`src/lib.rs:19-51`，官方以 `cargo test --doc` 验证）：

```rust
use mirui::prelude::*;
use mirui::surface::framebuf::FramebufSurface;   // 桌面改为 mirui::surface::sdl::SdlSurface
use mirui::render::texture::ColorFormat;
use mirui::types::PhysicalRect;
use mirui::ui::widgets::Text;

#[compose]
fn build_ui() {
    ui! {
        View (
            bg_color: ColorToken::Primary,
            text_color: ColorToken::OnPrimary,
            border_radius: 8,
            padding: Padding::all(10)
        ) {
            Text ("Hello mirui!")
        }
    };
}

let backend = FramebufSurface::with_format(
    480, 320, ColorFormat::RGBA8888,
    |_bytes: &[u8], _area: PhysicalRect| { /* 把脏区推给屏幕 */ },
);
let mut app = App::new(backend);
app.with_default_systems();

let root = app.spawn_root().id();
app.compose(root, build_ui());

app.run();
```

需要状态/交互时，把静态函数升级为 `#[model]` + 事件（gallery `state_counter` demo 与 first-app 同款模式）：

```rust
#[model]
struct CounterModel { #[observe] value: i32 }
#[model]
impl CounterModel { fn increment(&mut self) { self.value += 1; } }

#[compose]
fn panel(counter: model!(CounterModel)) {
    ui! {
        Column (grow: 1.0, padding: Padding::all(10)) {
            Text (text: ${ format!("count: {}", counter.value()) }, height: 30)
            Button (text: "+") on Tap { counter.increment(); }
        }
    };
}
// 装配处：
let counter = app.add_model(CounterModel::default()).finish();
app.compose(app.spawn_root().id(), panel(counter));
```

`add_model(...).finish()`、`value()` 生成 getter 等 API 名实测于 `src/gallery/demos/state_counter/runtime.rs:17`、`docs/examples/first-app/src/lib.rs:107`。

### 3.4 装配与运行 API

| API | 作用 |
| --- | --- |
| `App::new(surface)` | 以默认软件渲染器工厂创建（要求 surface 实现 `FramebufferAccess`） |
| `App::builder(surface).with_config(...).with_fonts(...).with_factory(...).try_build()/.build()` | 高级装配；`try_build()` 返回 `AppConfigError` 不 panic，裸机优先；`build()` 失败 panic |
| `App::headless(w, h)` | 无显示测试装配（空 flush），与真机共用同一 UI 代码 |
| `app.with_default_systems()` | 安装默认布局/渲染/输入系统；不自动装时钟（见 §4.4） |
| `app.spawn_root()` | 创建根实体（默认 `FlexDirection::Stack` + Stretch）；`.direction(...)` 可改纵排 |
| `app.compose(root, views)` | 把 `#[compose]` 产物挂到父实体下 |
| `app.add_model(m).finish()` / `add_resource` / `add_system` / `add_timer` / `add_plugin` | 注册模型实例/资源/系统/定时器/插件 |
| `app.set_theme(t)` / `register_theme` / `with_style_sheet` / `with_fonts` | 主题、样式表、字体栈注入 |
| `app.run()` | 阻塞主循环（桌面/SDL 自带循环） |
| `app.tick() -> bool` / `app.try_step() -> Result<StepOutcome>` | 手动单步：`Presented/Idle/Quit`；裸机低功耗循环用 `try_step`（见 §4.5） |
| `app.render()` / `render_dirty()` / `snapshot()` | 整帧渲染 / 脏区渲染 / 回读一帧像素（宿主截图校验） |

### 3.5 写界面：`#[compose]` + `ui!`

- 结构：`View/Row/Column/Stack(props...) { 子节点 }`；属性写 `name: value`，整数自动转 `Fixed/Dimension`。
- 响应式属性：`${ expr }`（值变化自动刷新该属性）；布局查询：`@width`、`@id(name).width`（最多 4 个依赖）。裸字段访问不建立订阅，必须经 getter + `${}`。
- 条件/循环：`if cond { ... }`；列表用 `walk ${items.entries()} with row by row.0 { ... }`，以 `ModelItemId` 为键（禁拿下标当键）。
- 事件：内联 `on Tap { model.method(); }`，或具名 `#[event] fn handler(...)` 经 `handler::callback(...)` 挂接。
- 另一种建树方式：无 DSL 的 builder（`Text::build(..).style(..)`、` tree.spawn(...)`、`.on_event(...)`），见 gallery `builder_form` demo；自绘控件用 `#[component]` + `#[view]` + `path!`/`PaintCtx`（`prelude::draw`）。

### 3.6 状态与事件模型

- **首选 `#[model]`**：`#[model] struct S { #[observe] field }` 生成 `field()` getter；`&mut self` 方法调用从事件里改状态并原子发布通知；派生属性写 `#[observe] fn total(&self)`。嵌套：`model!(owned Child)`、`ModelList::bounded(N)` 有界集合 + 稳定 `ModelItemId`。
- **轻量响应式原语**（`core::reactive`，prelude 已导出）：`Signal`（`.get()/.set()/.update()`）、`Computed`（派生值）、`Effect`（副作用）。适合局部小状态，不必上模型。
- **事件**：手势 Tap/Drag（Start/Move/End/Cancel）/LongPress/Pinch/Rotate、按键 Key/Wheel/Rotary、焦点/尺寸/生命周期事件均在 prelude；控件事件带载荷（`Slider::ValueChanged` 的 `event.new`、`Switch::Toggled` 的 `event.now`）。
- **定时器/动画**：`#[timer(every = ...)]` 需 `app.add_timer(...)`；动画值 `animate: (prop = SNAPPY)` 或 `animated!(...)`，预设见 prelude；前提是时钟已装（§4.4）。

### 3.7 主题

控件用语义色 `ColorToken::{Primary, OnPrimary, Surface, OnSurface, SurfaceVariant, Outline, ...}` 而非写死色值，绘制时按当前 `Theme` 解析，运行时切主题不用重建树：

```rust
let theme = Theme::dark().with_many([(ColorToken::Primary, Color::rgb(0x66, 0x88, 0xff))]);
app.set_theme(theme);   // 或 register_theme 后按 id 切换
```

可复用样式：`style!(...)` 定义 `StylePreset`、或 `StyleSheetPlugin` 类名（`class: "task.complete"`）。参考实现：first-app `src/palette.rs`。

### 3.8 控件清单（`src/ui/widgets/mod.rs`，分类见官方 `docs/zh/widgets.md`）

| 类别 | 控件 |
| --- | --- |
| 布局容器 | `View`（Row）、`Column`、`Row`、`Stack`、`Spacer`、`Scroll` |
| 展示 | `Text`、`Icon`、`Image`、`ProgressBar`、`Canvas`（2D 绘图面） |
| 交互 | `Button`、`Switch`、`Checkbox`、`Slider`、`TextInput` |
| 集合/导航 | `LazyList`（虚拟列表）、`PageView`、`NavigationStack`、`TabBar/TabContent`、`FollowBounds` |
| 效果/变换 | `BackgroundBlur`、`DropShadow`、`WidgetTransform`、`WidgetTransform3D`、`MirrorOf`、`TemporalMix` |

布局为 flexbox + 绝对定位；`LazyList` 只实例化可见行，长列表必须用它。

### 3.9 文本与字体（中文 UI 必读）

- 默认字体是内嵌 8 px ASCII MIRX 字体（`Font::default()`），字形图集借自程序只读区；ASCII 以外字符回退为问号字形（`docs/zh/typography.md:19-32`）。
- 中文界面必须另行提供字体：把 CJK 字体（子集化后）转成 `.mirx` 资产，用 `AppBuilder::with_fonts(FontManager)` 注入（参考 first-app `fonts()`：`include_bytes!` + `FontManager::new(...)`）。
- 缓存要有界：默认 `FontManager` 预算为 `MaxSize::Unbound`（无界增长），MCU 上应显式给 `MaxSize` 上限。
- 文本本身有界：动态文本建议声明 `Text(capacity: N)`，官方验收清单要求上板前在单测里验证布局与容量（`docs/zh/porting.md:888`）。

## 4. 落到本项目 ESP32-S3-Touch-LCD-1.85C

### 4.1 与官方示例的差距（先对齐预期）

| 事项 | 官方现状 | 本项目 |
| --- | --- | --- |
| 芯片 | 仅 ESP32-C3（RISC-V `riscv32imc-unknown-none-elf`，`esp32c3-animation` 示例）完整工程，维护在外部仓 `W-Mai/mirui-examples` | ESP32-S3（Xtensa LX7）：仓库内无 S3 工程、无 Xtensa cfg，文档只说「复制 C3 目标目录改三元组/HAL」（`docs/zh/quickstart.md:292-297`）；S3 性能数字为宿主成本 ×15–30 估算，非实测，Xtensa 性能门禁明确缺失（`docs/zh/timing-diagnostics.md:173,191`） |
| 屏幕接口 | SPI 屏（ST7735S 128×128，26 MHz 局部刷新） | QSPI 屏 ST77916（360×360），引脚/复位细节见 [硬件文档](ESP32-S3-Touch-LCD-1.85C-hardware.md) |
| 输入 | `FramebufSurface` 无输入（`poll_event` 恒 `None`） | CST816 I2C 电容触摸（TP_INT=GPIO4），必须自理事件注入 |
| 唯一 ESP32 专属 cfg | `cfg(mirui_esp32c3)` 仅把 4 个 ECS 查询函数放进 esp-hal C3 的 `.rwtext` 段（`src/ecs/world.rs:26-68`，启用法见 `docs/zh/porting.md:906-915`） | 不要在 S3 上启用 C3 cfg。S3 的 esp-hal 1.1.1 链接脚本也有 `.rwtext`，已用 [BAR 取指对照](mirui-frame-timing.md) 验证；要同时计算共享 SRAM 中的栈空间代价。 |

结论：UI 层（共享库）与数据通路完全可移植，但板级层（工具链、QSPI 驱动、触摸、时钟、分配器）需要按 ESP32-S3 从零对接，无现成工程可抄。

### 4.2 接入层级选型

官方三级移植（`docs/zh/porting.md:36-40`）：

| 层级 | 做法 | 输入 | 本板适用性 |
| --- | --- | --- | --- |
| Tier 1 回调帧缓冲 | `FramebufSurface::with_format` + flush 闭包；内部 `Vec<u8>` 整帧 | 无 | 最快点屏验证显示通路，但触摸需另想注入点 |
| Tier 2 自定义 `Surface` | 实现 `Surface` + `FramebufferAccess`（静态/PSRAM 帧缓冲、双缓冲镜像自动） | `poll_event` 全量事件 | **正式形态**：本板有触摸（CST816），多半直接走 Tier 2 |
| Tier 3 硬件加速 | `compose_backend!` 接 2D 位块/VG-Lite | 同上 | ESP32-S3 无此类外设，不适用 |

### 4.3 显示通路关键参数

- 分辨率 360×360、`RGB565Swapped`（大端 MSB-first，DMA 直发免翻转）时整帧 `360×360×2 = 259,200 B ≈ 253 KiB`，由 `FramebufSurface` 在堆上持有。官方注记：该表面无条带模式，整帧常驻（240×240=112.5 KiB、480×320=300 KiB 为官方例值，`docs/zh/timing-diagnostics.md:177`）。S3 内部 SRAM 仅 512 KB 时优先 Tier 2 静态/PSRAM 帧缓冲（`#[repr(C, align(32))]` DMA 对齐）。
- flush 回调收到**整屏**缓冲 + 物理脏矩形 `area`：行跨距 `STRIDE = W*bpp`；局部刷新须逐行切片 `row*STRIDE + x0*bpp`，CASET/RASET 用闭区间 `[x, x+w-1]`（官方完整示例 `docs/zh/porting.md:64-115`）。
- 字节序对不对看三色条：红蓝颠倒查 MADCTL BGR 位；绿色断裂在 `RGB565/RGB565Swapped` 间切换——顺序因屏而异，ST77916（QSPI）取哪种 `[待验证]`，上板用纯红/绿/蓝三色块验收（`docs/zh/porting.md:886-890`）。
- SPI/QSPI 片选开销大时可用 `.with_redraw_strategy(RedrawStrategy::BoundingBox)` 合并稀疏脏区。
- 宿主调试的 `App::headless` 默认 `RGBA8888`，与真机 RGB565 的 stride 不同：调试时同样用 `with_format` 对齐设备格式。

### 4.4 宿主（固件二进制 crate）必须提供的东西

| 项 | 要求 | 出处 |
| --- | --- | --- |
| 全局分配器 | 库只 `extern crate alloc`，无内置分配器；自备（如 `esp-alloc`，堆可放 PSRAM） | `src/lib.rs:92`、`src/surface/framebuf.rs:13-22` |
| panic 处理 | `#[panic_handler]` + 自设 `[profile.release]`（库的 profile 不随依赖生效）；启动用 `try_build()` 避免 panic | `docs/zh/quickstart.md` AppConfig 节 |
| critical-section 实现 | `no_std` 下日志/时钟/线程模块直调 `critical_section::with`，目标须提供实现，否则链接期未定义符号 | `Cargo.toml:37`、`src/core/log/mod.rs:168-179` |
| 时钟（不装则动画冻结） | 板级调用 `mirui::core::time::set_clock(fn() -> u64/*ns*/)` 并 `app.add_resource(MonoClock::from_time_source())`；未装时返回 0 且无报错 | `src/core/time/mod.rs:29-66`、`docs/zh/porting.md:753-780` |
| 输入 | Tier 2 的 `poll_event()` 逐条排空至 `None`；坐标逻辑像素（`scale=1` 时 `Fixed::from_int(raw)`）；ISR 禁止直调 App，用 SPSC 无锁环形队列 → 主线程排空（官方示例 `docs/zh/porting.md:455-520`）；触摸旋转映射公式同节 | `src/surface/mod.rs:144-210`、`src/input/event/input.rs:134-200` |
| 配置预算 | `AppConfig::mcu_standard()`（no_std 默认：32 条动态路径、32 KiB 文本布局缓存、离屏池 0）；用 `with_path_capacity`/`with_offscreen_pool_budget`/`with_text_layout_limits` 按需上调，不要全量照搬桌面档（4096 路径/128 MiB） | `src/app/config.rs:24-92` |
| 字体（中文必需） | `.mirx` CJK 子集字体 + `with_fonts`，`FontManager` 设字节上限 | §3.9 |
| 存储（可选） | 仅 `persistence` 需要：实现同步 `Storage` trait（相同字节返回 `Unchanged` 跳过擦写） | `src/core/storage/mod.rs:90-105` |
| 日志（可选） | 自定义 `Sink`（串口/RTT），`app.with_log(sink)`；`no_std` 无默认 sink | `src/core/log/mod.rs:53-59` |
| 音频（可选，`feature = "audio"`） | `AudioMixer` 向自备缓冲渲染 + `AudioSink` 对接本板 I2S（PCM5101，见硬件文档音频节） | `docs/zh/porting.md:843-883` |

另外注意：`with_default_systems()` 不自动插入 `MonoClock`（`src/app/mod.rs:784-805`）——桌面示例能动是因为 std 自动时钟 + first-app 显式装了 `StdInstantClockPlugin`，裸机两样都得自己做。

### 4.5 主循环形态

```rust
match app.try_step() {
    Ok(StepOutcome::Presented) => { /* 按帧节拍推进 */ }
    Ok(StepOutcome::Idle) => { /* wfi / 等信号量；保留周期唤醒定时器推进长按与 #[timer] */ }
    Ok(StepOutcome::Quit) => break,
    Err(_) => { /* RenderError 处理 */ }
}
```

（`src/app/runner.rs:12,188`、`docs/zh/porting.md:781-832`。）简单验证阶段可直接 `app.run()` 或循环 `app.render_dirty()`。

### 4.6 宿主先行策略（强烈建议）

同一份共享 UI 库在 PC 上三种跑法，改完问题不用烧板：

1. `App::headless(360, 360)` + `cargo test`：布局/容量契约测试（官方验收清单 01）。
2. `#[preview]` + `PreviewApp`：快照对比（`diff_textures` 逐像素、`save_png` 仅 std）。
3. 桌面 SDL 窗口：`targets/desktop` 以 `mirui/sdl` 打开同一 UI 做交互调试。

## 5. 注意事项清单

1. **默认特性拉 `std`**：`default-features = false` 前置，否则联到 `std/linkme` 在无原子扩展目标上编不过（`docs/zh/logging-features.md:121`）。
2. **整帧常驻堆**：`FramebufSurface` 无条带模式；360×360 RGB565 约 253 KiB。条带渲染仍属未发布优化（`docs/zh/timing-diagnostics.md:177`）。
3. **时钟未装 = 全静止**：动画/长按/定时器无声失效（§4.4）。
4. **日志字符串进固件**：不选 `log-max-level-*` 时上限为运行期默认甚至 Info 级，全部格式串打包；最小体积选 `log-max-level-off` 编译期 DCE。已知 `api::fmt::write_with` 在 riscv32imc 审计中单符号 13.9 KiB 为官方未修复点（`docs/zh/timing-diagnostics.md:185`）。
5. **`sync` 可能编不过**：目标无指针宽原子时 `compile_error!`（`src/core/threading.rs:83-84`）；Xtensa 先验证再开。
6. **默认字体缓存无界 + 仅 ASCII**：CJK 需自备 MIRX 字体且给 `FontManager` 限额（§3.9）。
7. **路径上限 32**：`mcu_standard` 只许 32 条动态路径（`src/render/path/store.rs:104`），多动效路径需上调。
8. **离屏池默认 0**：用 `OffscreenRender` 的控件在 MCU 上先走内联绘制，确需离屏用 `with_offscreen_pool_budget(bytes)` 显式配。
9. **脏区跨距与字节序**：局部刷新斜纹查 CASET/RASET 闭区间与 `W*bpp` 行偏移；红蓝/断裂问题按 §4.3 方法切换（`docs/zh/porting.md:886-892`）。
10. **DMA 与 D-Cache**：启动 DMA 前按脏矩形 Clean D-Cache、`begin_flush()` 等上一帧 DMA 完成，否则局部刷新出现陈旧横纹（§验收清单 04）。
11. **库内有可 panic 点**：嵌入字体校验、`FramebufSurface::framebuffer()`、`AppBuilder::build()` 的 `expect` —— 裸机用 `try_build()` 并保证字体资产合法。
12. **`preview-registry` 仅宿主**（`std + linkme`）；`preview` 元数据特性本身无 std 依赖，固件可开可不开。
13. **动态模块栈（mirvm/mircc/live）默认不需要**：静态固件省略；需要时 mircc 只能在 PC 跑、mirvm 设备端解释，复杂度与体积另算（`VmLimits::mcu_standard()` 约 20 KiB RAM，`default-features = false` 裁 `mirx-api` 在 ESP32-C3 上省约 228 KiB Flash，`docs/zh/dynamic-modules.md:656`）。
14. **版本面**：0.62.0 是当前本地源码版本；生态仍在快速迭代（`#[model]` 等宏 API 以源码 demos 为准，上游文档与源码可能有版本差）。

## 6. 官方资料（mirui 仓库内路径）

| 文档 | 内容 |
| --- | --- |
| `mirui/docs/zh/quickstart.md` | 桌面从零工程、ESP32-C3 上板、多端工作区、AppConfig 预算、脚手架 |
| `mirui/docs/zh/porting.md` | Tier1/2/3 移植全文：字节序、CASET 切片、双缓冲、D-Cache、触摸/ISR 环、时钟、存储、验收清单、C3 IRAM cfg |
| `mirui/docs/zh/logging-features.md` | feature 矩阵、三平台依赖配方、嵌入式体积守则 |
| `mirui/docs/zh/widgets.md` / `composition.md` | 控件分类表、组合函数/`prop!`/`res!`/查询/系统/定时器 |
| `mirui/docs/zh/state-management.md` / `events.md` / `widget-events.md` | 模型/Signal、事件契约与容量预算、自定义控件 |
| `mirui/docs/zh/typography.md` / `text-editing.md` / `theming-i18n.md` | 字体栈与曲线排字、文本输入、主题与国际化 |
| `mirui/docs/zh/learn/` | 7 章教程（任务清单：《打开窗口→勾选→增删筛选→组件样式→动画→持久化→浏览器》），成品即 `docs/examples/first-app` |
| `mirui/docs/zh/{backend-targets,backend-fallback,timing-diagnostics}.md` | 后端目标/回退契约、性能与已知优化点（条带渲染、Xtensa 门禁等待办） |
| `mirui/gallery/examples/` | 40+ 单项 demo（run 命令如 `cargo run -p gallery --example widgets_demo --release --features wgpu`） |
| 外部仓 `W-Mai/mirui-examples` | `esp32c3-animation`（ST7735S）、`esp32c3-chord-prompter`（BLE）、`nuttx_demo` 板级工程 |
| 外部仓 `W-Mai/mirui-templates` | `cargo generate` 脚手架（desktop/esp32c3/workspace/wasm/android/ios） |

## 7. 本项目落地建议顺序

1. 建工作区骨架：根 `Cargo.toml` + `app/`（共享 UI，`default-features = false`）+ `targets/desktop`（SDL）+ `targets/esp32s3`（空固件入口）。
2. PC 先行：共享库 `build_ui()` 在 SDL 窗口与 `App::headless` 测试中跑通（§4.6）。
3. 固件最小点屏：Tier 1 `FramebufSurface::with_format(360, 360, RGB565Swapped, ...)`，QSPI 写 ST77916（驱动寄存器序参考本地 Demo 包的 `esp_lcd_st77916`，见硬件文档参考驱动节）；三色条验收字节序。
4. 补齐宿主契约：分配器、`#[panic_handler]`、critical-section、时钟插件、`try_build()`（§4.4 清单逐项打勾）。
5. 触摸接入：Tier 2 `poll_event`（CST816 I2C 轮询或 TP_INT 中断 + SPSC 队列），四角点击验收坐标映射。
6. 中文字体：CJK 子集转 `.mirx` → `with_fonts` + 有界 `FontManager`。
7. 按需开可选件：`audio`（PCM5101 全双工注意音频占用）、`persistence`（Flash Storage）、低功耗主循环（`try_step` + `Idle` 睡眠）。

> 第 3–5 步的 ST77916 QSPI 时序与字节序、ESP32-S3 Xtensa 工具链细节（`esp-hal` 三元组与链接脚本）均属上板时核对项，本文不预设结论，以板级 Demo 与 esp-hal 文档为准，验证后回填本文并在 [索引](index.md) 中登记变更。
