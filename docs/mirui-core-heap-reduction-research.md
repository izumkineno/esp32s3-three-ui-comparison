# mirui-core 内部堆占用与降低路径调研（2026-12-21）

> 范围：`targets/esp32s3-mirui-core` + `app-mirui-core` 固件，库源码 `E:/Code/ESP32/mirui`（0.63，只读调研，未改代码、未上板）。数字标注：实测（同板日志/探针）/ 推导（代码计数）/ 推断。retained app（`targets/esp32s3`）的更早全量归因见 [mirui-heap-research.md](mirui-heap-research.md)，本文只讲 core 与它的差异。

## 结论速览

- core 的 `[UI1] built heap_used` 开机读数为 **97/100 KiB**（实测，`main.rs:127-131`，**首帧前口径**：打印在首帧与切页之前，首帧后稳态从未测过，真实余量 ≤3 KiB）。池为 internal-first 的 64 KiB（reclaimed）+ 36 KiB 两段（`targets/esp32s3-mirui-core/src/board.rs:184-196`），全仓五个孪生固件同口径。
- 构成里**约 85 KiB 是常驻保留树**（三棵 compose 根开机全量构建、切页只改 `visible` 从不销毁），其余是库固定成本。降堆的真实杠杆只有一个方向：**不构建/不常驻**；库侧容量浪费（倍增增长、从不收缩）是第二方向，需要 fork mirui。
- 对 core **不适用**的 retained 杠杆：删诊断插件（core 根本没注册，见 §3）、文本缓存精确预留（core 无 Text 节点、32 KiB 预算池为空）。
- 仅记账不降总量的手段（PSRAM-first、扩池）单列在 §5 第三档，不要混为降堆收益。

## 1. 97 KiB 记账

| 成分 | KiB | 口径 | 出处 |
|---|---|---|---|
| `App::try_build`（World、~24 个 boxed resource、EventRuntime Rc、PaintWake Rc、两块 DirtyRegions 预留） | ~6.8 | 实测（retained 同库探针 −6,928 B） | `mirui/src/app/config.rs:241-274`；`docs/mirui-heap-research.md:17` |
| default systems + BoardClockPlugin | ~1.2 | 实测（retained，8 系统 −1,208 B）；core 为 6 系统（`mirui/src/app/mod.rs:784-805`），差额 ≤~0.4 KiB 并入下行残差范围 | `main.rs:101-102` |
| install 非树部分（model、FontManager、view registry 注册 10 个 view 函数） | ~4.5（retained 全量；core 子集更小） | 实测/推断 | `app-mirui-core/src/lib.rs:38-58` |
| `build_core` + `build_bind` 常驻树（35 节点中的 27、约 65 个 prop cell、约 70 条绑定） | ~68–70 | 推导残差（82 KiB 首帧前实测基线减上行；**不含**首帧分配，见下「未切分项」） | `app-mirui-core/src/ui.rs:1400-1565` |
| `build_pages_extra` 束（RingQuad×4 + RingCenter + ImageBlit + 复刻 wrapper，8 实体、10 cell、6 Tap） | 15–16 | 实测增量（81–83→98，badge 合并后 97）；逐组件拆分推断 | `docs/mirui-core-perpage-optimization.md:39,50` |
| **合计 used（首帧前）** | **97** | 实测（`[UI1]` 开机读数） | `main.rs:127-131` |

节点计数（推导，`ui.rs`）：三个 compose 根共 11 容器 + 24 叶节点、75 个 prop cell（不含 `visible`/width 绑定口径；CoreDemo 自带 13 个 `#[property] Fixed`，`ui.rs:243-270`；LayoutCell 9 个 × 5 cell = 45，占大头且多为常量绑定，`ui.rs:1281-1291,1424-1437`）、约 87 条反应式绑定（不含 5 条 width 绑定，`${}` 原始计数 92）、24 个 Tap handler。逐实体边际成本下限由 badge 合并实测给出：删 1 实体+绑定 = −1 KiB（98→97）。

未切分项：~68–70 KiB 残差里 `build_core` 与 `build_bind` 各占多少，需在三个 compose 调用之间插 `used_kib` 打印才能定论（实验设计见 §6 第 1 步）。首帧高水位：`[UI1]` 读数在首帧前，首帧后稳态从未测过（retained 首帧内部再吃 +2,368 B 参照，`docs/mirui-heap-research.md:22`）——「余量 3 KiB」是下限口径，真实首帧后余量 ≤3 KiB、数值未知。

## 2. 大块分配都在 PSRAM（不计这笔账）

| 分配 | 大小 | 池 | 依据 |
|---|---|---|---|
| framebuffer | 259,200 B | PSRAM（尺寸溢出 + drop-band 断言） | `surface.rs:157-166,239-251` |
| shadow 副本 | 259,200 B | PSRAM | `surface.rs:264-285` |
| FrameCache 6 帧 | 607,500 B | PSRAM（尺寸溢出） | `app-mirui-core/src/ui.rs:31-35` |
| DigitCache backing | 70,000 B | PSRAM（强制 External；曾实测普通 Vec 吃 +68 KiB 内部堆） | `main.rs:116-125` |
| shadow_valid | 544 B | PSRAM（强制 External） | `surface.rs:178-190` |

⚠️ 修正一条旧说法：shadow 缓冲在**纯直推构建里并没有被删**——`BoardSurface::new` 无条件分配 shadow+valid，只有 flush 路径按 `flush-shadow` feature 二分（`surface.rs:639-643`）。直推版白占 259,744 B PSRAM（内部堆 0）。这也是「直推版 PSRAM 927 KiB」旧记录的来源差异，见逐页优化文档。

不在堆上的：ASCII 位图字库在 rodata；offscreen pool = 0（`mcu_standard`，`mirui/src/app/config.rs:36-45`）；`path_capacity=32` 是逻辑上限非预留（`render/path/store.rs:104`）。

## 3. 库侧机制：为什么常驻树这么贵

1. **容量只增不减**：`mirui/src` 全仓 `shrink_to_fit` 命中 0 次。SparseSet 三件套 Vec（`ecs/sparse_set.rs:107-116`）、文本缓存 7 个 Vec（`text/layout.rs`）、反应图、注册表全部只扩不缩；文本预算按 **capacity** 计费（`layout.rs:1769-1771`），截断只改 len。
2. **倍增增长**：活字节 <4 KiB 时走 `try_reserve(1)` 试探性加倍（Vec 惯例策略，非容量保证），≥4 KiB 才 1.5×（`sparse_set.rs:158-166`）。core 多数组件集活量不足 4 KiB（如 Style 35×~110 B ≈3.9 KiB 推导），全程在该区，容量浪费可达活量量级。
3. **稀疏数组按最大 id 定长**：每个组件类型各持一份 `sparse: Vec<Option<DenseIndex>>`，长度 = max_id+1（`sparse_set.rs:178`，4 B/槽）。35 节点 × ~15 类型 ≈ 2–3 KiB（推导）。
4. **每条绑定都有反应式节点**：`${}`/`visible` 绑定注册 effect，消费者挂在 BitGraph 上，行分配随源数增长（`core/reactive/graph.rs:126-155,246-259`）。推导每条绑定约 0.1–0.3 KiB（闭包 Rc + 节点 + 行摊销），20 条 ≈1–3 KiB。
5. **无公开预留/收缩 API**：`World::with_capacity` 不存在；`reserve_component_storage` 等是 `pub(crate)`（`ecs/world.rs:923-930`）；唯一公开预留是文本专用的 `App::require_text_layout_capacity`（`app/mod.rs:430`），core 用不上。（诊断侧已补齐：`World::storage_snapshot`/`App::diagnostics_snapshot` 提供逐存储容量记账，见 §6 第 1 步。）
6. **构建已是最省配置**：workspace 以 `default-features=false` 引入（根 `Cargo.toml:6`），`sync` 关 → Rc/Cell 无堆原子；0.63 已删除 `embedded-font`/`complex-shaping` feature（旧文档提及者已失效），字体恒为 rodata 内嵌字面。诊断插件方面：core 只注册 BoardClockPlugin（`main.rs:101-102`），`PhaseLogPlugin` 定义了但从不安装（`board.rs:116-163`）——retained 的 −8,168 B 杠杆不存在。
7. **`App::compose` 可重复调用、`World::despawn` 存在**（`app/mod.rs:1152`、`ecs/world.rs:609`），但应用层从未用：三棵根开机一次构建到底。

孪生对照（同为 64+36 internal-first，口径同公式、采样时刻不同）：Slint 稳态 ~8 KiB（BAR）/30 KiB（COMPLEX）——编译期生成字段无保留树，其 8 KiB 地板约等于 mirui 单 `try_build`+systems 固定成本（~8 KiB），即只要用 `App` 就不可能到 Slint 量级；eg 为 0（立即模式无保留状态）；LVGL 内部 ~4 KiB、靠自有 512 KiB PSRAM TLSF 池（强制 External 的现成先例，但只能管应用自有缓冲，mirui 内部 Vec 需 fork 才能定向）。

## 4. 降堆杠杆（真实降 used，按收益/风险）

### 第一档：应用层，不改库

| # | 杠杆 | 预期 | 风险 |
|---|---|---|---|
| A1 | 按页 compose/despawn（或首次访问才 compose）替代 `visible` 常驻：先拿下 `build_pages_extra` 15–16 KiB（实测增量），`build_bind` 待探针定量 | used → ~70–80 KiB（推断） | 中：切页帧构建卡顿；`ring_quad_entities`/`bar_prog_entity` 开机解析一次（`main.rs:111-112`）需改在 compose 后重解析；碎片随反复拼拆上升 |
| A2 | 编译期裁页：`boot-*` feature 只 compose 出货页（与其说降 demo 堆，不如说 demo 与产品固件分离） | 回到实测过的 81–83 KiB 基线 | 低（功能裁剪，非运行时风险） |
| A3 | LayoutCell 常量 `${}` 绑定改普通 prop：45 条 LayoutCell prop 绑定中 38 条为常量（另 7 条 `val`/`frac` 与 5 条 width 为反应式，保留） | 去掉 38 条常量 effect 订阅，数 KiB（推断，需探针验证） | 低 |
| A4 | CoreDemo 的 13 个 `${}` 指标绑定改 poke 直写（BarProg 已有此模式 `main.rs:308-318`） | 1–3 KiB（推断） | 低中（1 Hz 快照路径） |
| A5 | 去掉 `with_fonts(font_manager())`（`main.rs:90`）：位图字形路径下 FontManager 从不使用 | <1–2 KiB（推断，先探针） | 低（需确认无文本控件复活路径） |
| A6 | shadow 分配按 `flush-shadow` 门控（`surface.rs:259-285`） | 内部 0；省 259,200 B PSRAM（保留 shadow_valid 544 B）；连 valid 与 `invalidate_rect` 调用（`surface.rs:537-538`）一并门控则省 259,744 B | 低 |

### 第二档：fork mirui（需库所有者决策，上游 PR 优先）

| # | 杠杆 | 预期（core） | 风险 |
|---|---|---|---|
| B1 | 公开 exact pre-reserve API（把 `pub(crate)` 的 reserve 提为公开），compose 前按已知实体数预留 Style/Widget/Children/Parent | 3–8 KiB（推导，无瞬态峰值，**首选 fork 形态**） | 低（纯增量 API） |
| B2 | <4 KiB 区间增长改 1.5×/exact（`sparse_set.rs:158-166`） | 2–5 KiB（推导） | 低（仅 compose 期重分配） |
| B3 | compose 后 shrink pass | 4–8 KiB（推导；Style 容量 64→35 单项 ~2.5–3 KiB） | 中：shrink 拷贝有旧+新双份峰值，3 KiB 余量下必须逐 Vec、首帧前做——不如 B1 |
| B4 | BitGraph 行/cap 精确化（`graph.rs:149-155`） | <1 KiB（推断） | 中（图不变量） |
| B5 | sparse 表示改按类型惰性/哈希 | 2–3 KiB（推导） | 高，最后手段 |

### 第三档：只扩余量或只动记账（不降 used，不要冒充收益）

- **扩内部池**：reclaimed 64→96 KiB（`board.rs:185`）→ used 不变、余量 3→35 KiB；代价是与 IRAM 代码预算（fast 档 104 KiB 上限，`build.rs:51-57` 断言）争同一片内部 RAM，须先看链接图 free DRAM。静态池 36→64 KiB 同理但与栈 1:1 抢 DRAM。
- **PSRAM-first 注册**（交换 `board.rs:184-196` 顺序）：`used` 读数 → ~15 KiB（retained 实测参照，core 推断），**总量不变**、热结构落 PSRAM 变慢、HEAP 指标失真；且 esp-alloc 明示不得在 PSRAM 放 `Atomic*`（macros.rs:42-45）——mirui 无 sync 已审计干净，但 esp-hal/rtos/驱动在注册后的堆分配未审计，静默损坏风险类。结论：不作为降堆手段；仅当未来要给 DMA bounce buffer 让路时再议，且须先做驱动原子审计。
- 双缓冲 surface：内部 Δ=0（fb 本就在 PSRAM），纯 PSRAM 账。

### 明确不要做（对 core 无效）

- 删诊断插件：core 未注册（§3.6）。
- `require_text_layout_capacity` 精确预留：core 文本池空置，加了白占。
- 调 `cache_bytes`/`path_capacity` 上限：逻辑天花板非预留，省 ~0。
- 每秒 `handle_memory_warning()`：强制重排抖动，只配空闲/睡眠调用。

## 5. 预期账面

| 路径 | used | 余量 | 性质 |
|---|---|---|---|
| 现状 | 97 KiB（首帧前读数） | ≤3 KiB（首帧后未测） | — |
| A1 按页拼拆（+A3/A4/A5） | ~65–78 KiB（推断） | 22–35 KiB | 真实降堆，应用层 |
| A1 + B1/B2（fork） | ~58–70 KiB（推断；B1 精确预留对已预留集合基本涵盖 B2 增长修正，两者收益重叠、不可简单相加） | 30–42 KiB | 真实降堆 |
| 仅扩池 64→96 | 97 KiB | 35 KiB | 只扩余量 |
| PSRAM-first | 读数 ~15 KiB | — | 仅记账，不推荐 |

## 6. 后续验证实验（本轮未上板，留作下一步）

1. 基线探针切分：用库内新增诊断快照（`World::storage_snapshot` 逐类型条目/活字节/容量字节、`App::diagnostics_snapshot` 聚合实体数+文本缓存+walk 计数，2026-12-21 补齐于 mirui `src/ecs/world.rs` 与 `src/app/diagnostics.rs`，core 固件已在 `walk-probe` 下接线两处打印点）；compose 间分点需在 `lib.rs:55-57` 三个 compose 之间 + try_build 后插入 `used_kib` 打印（现成公式 `main.rs:36-39`）切开 68–70 KiB 残差，另在首个 `Presented` 后补打一针量首帧高水位（现 `[UI1]` 读数为首帧前下限）；`walk-probe` 须关。
2. 消融：注释 `lib.rs:56`（build_pages_extra）→ 预期 ~80 KiB，把 15–16 KiB 从推断坐实为分项实测；注释 `:57`（build_bind）量其常驻成本（目前无人测过）。
3. 对照组：四种 `boot-*` 构建的 `[UI1]` 读数应一致（全常驻、打印在切页之前），不一致即探针位置错误。
4. A1 原型（独立检出）：Tap 切页时 despawn 旧子树根、compose 新页；测各页稳态 used、切页帧峰值与碎片漂移（每 N 秒打 `free_caps`）；650 s soak。
5. 扩池试验：64→96 KiB 后确认 used 不变、fast 档链接断言与 stack 断言仍过。
6. PSRAM-first 仅在完成 esp-hal/rtos 堆原子审计后才允许试，且必须配 BAR/RING 周期复测 + soak 抓静默损坏。

采集纪律沿用既有口径：release 构建、flash-first + 延迟开读口采样，`[UI1]` 一次性行须在复位后及时捕获（runner 的 `--monitor` 挂得晚会丢该行）。

## 7. 证据索引

- 固件侧：`targets/esp32s3-mirui-core/src/board.rs:36-42,184-203`、`main.rs:36-39,88-131,141-156`、`surface.rs:8-22,150-190,239-285,639-643`、`build.rs:51-57`；`app-mirui-core/src/lib.rs:28-58`、`ui.rs:4-5,31-54,243-270,935-941,1281-1291,1400-1565`
- 库侧：`E:/Code/ESP32/mirui/src/app/{config.rs:36-45,215-304,mod.rs:430-456,784-805,1152-1164}`、`ecs/{sparse_set.rs:107-206,world.rs:19,502-574,923-930}`、`text/layout.rs:105-112,336-359,488-501,1223-1309,1742-1771`、`core/reactive/graph.rs:126-155,246-259`、`ui/construction.rs:463-543`、`ui/view/{registry.rs:11-58,catalog.rs:40-47}`、`render/{factory.rs:111-150,budget.rs:56-67,path/store.rs:104-117}`、`core/threading.rs:93-99`、`Cargo.toml:6,32-79`
- 既有实测：`docs/mirui-heap-research.md`（retained 阶段探针全表）、`docs/mirui-core-perpage-optimization.md:39,50`（core 81–83→97/98 增量与 badge 合并）、`docs/three-ui-bar-benchmark.md:73,147,173`（Slint/eg 内存基线）、`docs/lvgl-four-page-benchmark.md:63`（LVGL 池先例）
