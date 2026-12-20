# mirui 单帧耗时构成（条形基准）

> `mirui-core` 的最新数据和构建命令见 [BAR 分档实测](#bar-分档实测)；四页逐页重绘优化见 [mirui-core-perpage-optimization.md](mirui-core-perpage-optimization.md)；与 retained app 的四页同板对比见 [core-vs-app-four-page-benchmark.md](core-vs-app-four-page-benchmark.md)。下图是早期完整应用的阶段计时，不是当前 core 固件的周期。

> 适用范围：`targets/esp32s3`（mirui 版）条形测试页 release 稳态的 `FrameTimings` 阶段拆分与深挖子项。
> 事实出处：[fps-optimization-mirui-slint.md](fps-optimization-mirui-slint.md)，测试于 2026-12-19（板上实测，已验证）。环形测试页搁置，不在本图范围内。

顶层数值为 release 最终稳态（wall ~13.73 ms）；深挖小项来自探针期分段计时（对应阶段的旧基线），未在 release 下逐项复测，仅表示构成比例而非与顶层相加。

```mermaid
flowchart LR
    W["mirui 条形测试页单帧<br/>wall 13.73 ms（release 稳态）"]

    subgraph PHASE["阶段拆分（ms · 占 wall）"]
        R["render<br/>3.39 ms · 24.7%"]
        L["layout<br/>2.79 ms · 20.3%"]
        I["input<br/>2.55 ms · 18.6%"]
        F["flush<br/>1.59 ms · 11.6%<br/>112×64B 分块 SPI 推送（无 DMA）"]
        SE["seed_prev<br/>0.89 ms · 6.5%"]
        S["systems<br/>0.66 ms · 4.8%"]
        G["间隙 / 其他<br/>~1.86 ms · 13.5%"]
    end
    W --> R & L & I & F & SE & S & G

    subgraph RD["render 深挖（探针期 4.8–5.5 ms）"]
        R1["draw_prepared_region ~3.2 ms（~75%）"]
        R2["visible_paint_coverage ~1.1 ms"]
        R3["render_views 1.4–2.0 ms<br/>view.paint ×4 / FPS 字形偶发 11.3 ms"]
        R4["其余：clear 0.23 · output_prepare 0.18<br/>prep 0.10 · make 0.30 · after 0.05"]
    end
    R --> R1
    R1 --> R2 & R3 & R4

    subgraph LD["layout 深挖（探针期，命中门控后约 3.55 ms）"]
        L1["头部 reset / invalidate ~0.39 ms"]
        L2["dirty 预检双行走 ~0.74 ms"]
        L3["快照协调 ~0.66 ms<br/>其中文本布局 0.27 ms"]
        L4["collect_dirty_walk 1.44–1.71 ms"]
        L5["hit 几何更新 0.53 ms<br/>（门控前 1.05 ms）"]
        L6["杂项 <0.2 ms"]
    end
    L --> L1 & L2 & L3 & L4 & L5 & L6

    subgraph ID["input 深挖（探针期 3.3 ms）"]
        I1["绑定刷新 demand-flush ~2.2 ms<br/>effect 求值 + 标脏插入"]
        I2["~11 次空转 prepare ~0.35 ms"]
        I3["CST816 I2C 读 ~0.75 ms"]
    end
    I --> I1 & I2 & I3
```

## 结论

- 最大单项为 render（3.39 ms）与 layout（2.79 ms），均为 mirui presented-op 框架固定成本，应用层无开关。
- render 成本在 `draw_prepared_region` 的树遍历/覆盖计算/`view.paint` 分发，不在像素光栅化（填充走对齐 memcpy 快路径）。
- 应用层唯一可动的剩余项是 flush（GDMA 异步推送可再省 ~1ms），当前未实施。

## 2026-12-20：不可见子树绑定税（app-mirui-core）

- 症状：新增 BIND 页子树（`build_bind`，4 个 BindCell 绑定订阅 `anim_pct`）后，bar 页帧延迟 5.7 ms → 6.2 ms；diag 口径 wall 6.31 → 6.85 ms，其中 input 段 +0.39 ms、render +0.08 ms，其余阶段不变。
- 机制：`visible=false` 不退订绑定。anim 每 16 ms 变更使该子树绑定每 tick 求值并冲刷通知，该成本记在 `FramePhase::Input` 内的 `flush_event_notifications`（runner `update_tick_inner`）；`frame.input` span 不覆盖此段（两版 span 均值均为 ~101 µs，不要据此排除 input）。
- 二分验证：仅摘掉 build_bind compose → wall 6.32 ms 全量恢复；绑定值按可见性门控为恒 0 → 6.83 ms 无效，税在绑定求值/通知冲刷机制本身，而非 prop 变更副作用。
- 修复：绑定只订阅派生信号 `bind_anim`——model 新增字段，主循环仅在 `PAGE_BIND` 页时更新（`app-mirui-core/src/model.rs`、`app-mirui-core/src/ui.rs`、`targets/esp32s3-mirui-core/src/main.rs`）。修复后 bar input ~0.36 ms、wall ~6.3 ms、fps 134；BIND 页本身 37.3 ms 不变。
- 通则：隐藏子树只许订阅"在它可见时才变化"的信号，或走 poke 直写（bar 的 `set_bar_anim` 模式）。日志：`.omc/logs/bar-now-6pages.log`、`bar-nobind.log`、`bar-gated.log`、`bar-derived3.log`、`bind-derived.log`。

## 2026-12-20：同步 DMA 实测（app-mirui-core，B2 同步变体）

- 实现：`targets/esp32s3-mirui-core/src/display.rs` 换 `SpiDmaBus`（GDMA CH1、同步等待、静态 DRAM bounce 1024B），整行一发替代 64B FIFO 分块；mirui 核心接口不动。初始化探针/80MHz 切换全程走 DMA bus。
- bar（256×14）：flush 0.809 → 0.848 ms，无收益（小矩形下 DMA 建立开销与扫描占主导）。
- ring（230×230 bbox）：flush 10.25 → 9.11 ms（−1.1 ms），wall 34.68 → 33.60 ms。
- 结论：flush 剩余大头不在 SPI 线上（`FLUSH_MS last` 写段仅 2–3 ms），而在 surface 的 S3 影子扫描 memcmp + 影子拷贝（~106KB PSRAM 两趟）。异步 DMA 至多再隐藏写段；缩小脏 bbox（象限级失效）同时削减扫描/拷贝/写三项，优先级高于异步 DMA。

## 2026-12-20：core 与 eg/Slint 差距归因（diag 实测）

口径：core 为 `app-mirui-core` diag 构建 [PHASE]（30 op 窗）+ PERF span 与干净版 steps；eg/Slint 为同日干净版 MON 复测（`.omc/logs/bar-{core-clean2,slint-now,eg-now}.log`）。**2026-12-20 口径修正**：此前引用的 eg/Slint 5.58/7.25 ms 是 12-19 diag 期数字（旧驱动 + 每帧 1 ms 等待），已失效；同日干净版三方 bar 复测：core 5.95 ms（168 fps）vs Slint 3.40 ms（294 fps）vs eg 3.47 ms（288 fps），差距 1.7×，与用户口径（5.7 vs 3.4）一致（core diag [PHASE] wall 6.45 ms 含诊断开销约 0.5 ms）。

| 页 | mirui-core（干净版） | Slint（干净版） | eg（干净版） |
| --- | --- | --- | --- |
| bar period | 5.95 ms（168 fps） | 3.40 ms（294 fps） | 3.47 ms（288 fps） |

- **归因更正**：上表的干净版周期实测仍有效；早期将差距归为三趟全树遍历的推断不成立。`paint.ack.walk` 已在 `seed_prev` 内部，不能再加一次；mirui 的 `render_region` 与 Slint 的 `render_fn` 边界也不同，不能相减当作遍历成本。下文以分支计数、取指计数和固定时钟下的代码位置对照为准。
- complex 页：core diag wall 39.3 ms（render 19.2 / flush 15.6 DMA）为本次新测（`.omc/logs/complex-core.log`）；eg/Slint 的 18/22 fps 是旧驱动口径，与 core 不可比，待三方同日干净版复测。
- 早期候选：跳过不可见子树、合并 collect 和 seed、将 complex 页的文字预渲染成纹理、按象限刷新 ring。后两项不属于本次 BAR 测试。

### 历史失败案例复核（对三趟 walk 方案的约束）

| 尝试 | 结果（实测） | 机理 |
| --- | --- | --- |
| 跨帧 stamp 缓存（coverage+affine） | 回滚；健全版 seed +0.56ms、render +0.25ms，净亏（render 3.39 vs 3.40ms） | ①seed 直读缓存绕过校验 ②affine 单全局 epoch cell 互相污染 ③key 缺 WidgetTransform/3D 修订与不可复用测量 |
| collect+seed 融合（walkmerge） | 中性（102 vs 104 FPS），回滚 | 成本在逐节点查询/测量不在遍历本身，融合不省查询 |
| S1 changed-index（派生索引+子树剪枝） | 生产禁用：collect 2093→2212µs、ack.walk 511→762µs | 索引构建在 collect/seed 各跑一遍；且 push-list 被架构评审判不健全（直接 insert 绕过钩子） |
| `has_visible_dirty_both` 融合+祖先 memo | 变慢 732→1019µs | memo 分配+线性搜索在小树上不值 |
| `lifecycle::prepare` 跨调用 memo | 语义拒绝（reconcile heartbeat）且 stamp 计算抵消收益（input +0.3ms） | 变异型 prepare 不可跳过 |
| S2 seed recorder-skip | 休眠（bar 页缓存命中率 100%，从未触发） | 测量已被批内缓存覆盖的节点不再走慢路径 |

- 查询地板（ui1 8 实体探针）：`transforms` 9µs×24 次/帧 + `hidden` 11µs×16 次/帧 ≈ 0.4ms——小树三趟 walk 是查询绑定而非遍历绑定。
- `visible_dirty_summary`（9 元组修订缓存）曾在分支落地并修过 follower-removal 漏洞，但当前 upstream 树已无此代码（grep 确认），D3 = 按原修复重新移植而非新设计。
- 对方案的修正：A 保留但重排（先 D2 存储提升打查询地板，再 D1 批内 coverage 预填；跨帧缓存形态明确禁止）；B 保留（探针须含门控检查本身的开销——S1 教训）；C 降级重构（标记点必须落在 `World::record_component_change` 中央钩子而非各调用点，epoch 非 bool，且覆盖从未绘制节点的变更——否则重演 S1 push-list 不健全）；D 降级（地板成本与实体数不成比例，despawn 上界乐观）。

### 大改方案（与 A/B/C/D 增量路线并列，2026-12-20 调研）

- **大改-1 写时中央 epoch 标记**：在 `World::record_component_change`（`../mirui/src/ecs/world.rs:433`）中央钩子统一记账——任意组件写入即把实体加入帧脏列表并沿 Parent 链戳祖先 epoch（已戳即停）；collect/seed 改迭代脏列表，render 靠子树 epoch+单调 overflow bit 跳过干净子树。prepare 变异保留，仅替换“发现脏”的方式。预期走行税 3.38ms→0.5–0.9ms，bar 5.95→~3.3–3.7ms。风险：写入点审计面（中央钩子覆盖 insert/remove/get_mut 后基本收口）、从未绘制节点须追踪、epoch 溢出、fallback 必须全量重绘。
- **大改-2 扁平帧快照（SoA）**：布局后一次性把每实体 (rect/affine/hidden/coverage/epoch) 物化进连续数组，三趟 walk 只读数组（collect 的 prepare 写操作仍走 World）。灭重复探针（每帧每实体每类组件只查一次）。可作大改-1 的第一阶段分步落地。
- **备选大改-3 LVGL 式脏矩形中心**：写入时推 old+new 屏幕矩形进扁平列表（准入时可见性/离屏拒绝），删除 collect/seed 行走，render 单趟裁剪重绘。最激进、健全性故事最简单，但重绘面积保守放大（容器 bbox）。
- 历史失败的针对性对策：F1（读时校验）→ 改写时记账+epoch 按实体存+seed 不再直读缓存；F2（融合无效）→ 不是融合是删除行走；F3（索引每帧重建/push 不健全）→ 脏列表写时增量维护、标记点收口到 World 中央钩子；F5（prepare 不可跳）→ prepare 保留原样。

### 大改-1 epoch 实验结果（2026-12-20，已回滚）

实验链（mirui 分支 `exp/epoch-marking`，板上 diag bar 口径，wall 基线 6.454ms）：S1 影子记账 6.609ms（标记开销 +0.22ms 毛）→ S2 列表 seed 7.264ms（全量重算 coverage）→ S2b 7.227ms（收窄候选集仍重算）→ S2c 7.050ms（恢复 verbatim `visual_dirty_updates` 写）→ S2d 瘦身 6.768ms（seed 365µs/ack.walk 208µs，修订门槛过）→ S3 render 子树扫描跳过 render_region 1743→1976µs，门槛失败回滚。

- 根因（三条）：① 小树（N=28）上记账成本与省下的行走同量级（F3/F4 同型）；② CoreDemo 类不可复用测量视图在任何"重算 coverage"路径上每次 ~290µs，必须用 collect 已算值（`visual_dirty_updates`）；③ paint-only ack 快路径本就是列表式，S2 的可替代空间仅剩全量帧与 collect 门控（后者卡 App 层资源豁免未注册）。S3 的 O(子树）槽位扫描是错的规模：O(1) 跳过须靠写时祖先链戳的 rollup（S1 原案），未获板测验证。
- 净结论：epoch 路线在 bar 尺度上至今全负（最好 S2d 仍比基线 +0.31ms wall）；翻盘点是大树（retained 数百节点）而非本页。实验成果保存在 mirui 仓分支 `exp/epoch-marking`（S2d）与 `exp/epoch-marking-s3`（含 S3），主树已恢复 upstream `0d87894e0` 干净态，板子为实验前干净固件（heap 82KiB）。
- 后续候选：B 增量 A（D2 存储句柄提升 + D1 批内 coverage 预填，不引入记账）；或 S3b 链式 rollup 单点复活（O(1) 跳过，须与 S1 链戳一同恢复）。

### 增量路线 A 结果（2026-12-20，D2 落地/D1' 撤销）

- **D2 存储句柄提升（保留）**：`draw_prepared_region` 入口构建 `DrawStorages`（`VisibilityLookup` + Parent/Style/ScrollOffset/CompositeFallback/Text/TextPath SparseSet 句柄），穿参 draw 链，替换逐节点 `World::get/storage` 探针；新增 `branch::is_hidden_in_tree_with`、`prepared_paint::visibility_with`、`Typography::inherited_with`。板测（bar diag）：render_region 1738→1699µs（−39µs）、wall 6.454→6.385ms（−69µs，噪声级）；host 3001 全绿。收益小的原因：多数探针本就是 PreparedPaint 缓存命中；保留理由是探针节省随节点数线性放大（retained 大树预计 ms 级，[INFERENCE] 未实测）。
- **D1' coverage 植入/复用（已撤销）**：collect 植入 `visual_dirty_updates` coverage 进 PreparedPaint 行 + render 复用已存 `PaintedCoverage`——后者被既有测试 `only_observed_local_measurements_are_reused_within_a_paint_batch` 否决（跨 batch 复用绕过观察分析，Cell 外部状态可无标记变更）；植入单独保留时板测零增益（render_region 1713µs），一并撤销。290µs 的 CoreDemo 重算只发生在 seed_list_entity 的 `preparation=None` 路径（全 registry 扫描），基线 render 走 `matching_views` 位集不受影响。
- mirui 改动当前在主检出工作树未提交（4 文件：`ui/branch.rs`、`ui/render_system/paint.rs`、`ui/render_system/prepared_paint.rs`、`ui/style/typography.rs`，+129/−12）；板上为含 D2 的干净 dashboard 固件（heap 82KiB）。

### BAR steady-state walk-probe follow-up

- Scope: diagnostic-only `walk-probe` feature in `targets/esp32s3-mirui-core/Cargo.toml`; first Presented BAR frame discarded, then 42 windows of 30 Presented frames captured. 34 windows had the steady path; 8 contained additional paint/update work. Raw captures: `.omc/logs/bar-walk-probe-20261220-03.log` and normal-firmware restore `.omc/logs/bar-walk-probe-20261220-normal.log`.
- **Correction to the “three full tree walks” description:** on steady BAR frames, `collect_full_calls` and `ack_full_calls` were both 0, as were their full-node counters. The observed path was paint-only collect/ack, plus a bounded render-region walk; this probe does not establish three full-tree traversals.

| Counter (average per Presented frame, steady windows) | Value |
| --- | ---: |
| visible-dirty candidates / ancestor steps | 34 / 92 |
| paint-only collect: calls / candidates / updates | 1 / 14 / 1 |
| paint-only ack: calls / updates | 1 / 1 |
| render regions / node entries / skipped nodes / `view.paint` calls | 1 / 8 / 0 / 5 |
| instrumented layout-refresh entries | 0 |

`layout_refresh_nodes=0` covers only the two named retained-tree refresh walks; it does not mean the layout phase does no work. Average phase timings (ms/Presented frame; these phase values do not sum to wall time):

| Phase | Steady (34 windows) | Additional-work (8 windows) |
| --- | ---: | ---: |
| input / systems | 0.253 / 0.329 | 0.289 / 0.332 |
| layout | 1.239 | 1.241 |
| render / flush | 1.795 / 0.710 | 2.292 / 1.009 |
| seed_prev | 0.352 | 0.355 |

- The additional-work windows averaged 156 `view.paint` calls per 30 frames (vs 150 steady) and 33.25 paint-only updates (vs 30); trigger not identified. The diagnostic firmware reported roughly 152–154 fps and 83 KiB heap while counters and serial output were enabled, so it is not a clean comparison with the 168 fps baseline.
- After capture, a no-feature release build was flashed. The 8-second serial smoke capture had no `[WALK]` output and reported 82 KiB heap; it was on the default static page, not a BAR rebenchmark. The probe remains opt-in.
- **Recommendation:** continue on mirui core. Next low-risk target is the dirty-collection query path (`damage.rs` `has_visible_dirty` checks and repeated ECS/ancestor lookups), applying the per-frame storage-handle hoisting pattern used by D2. Keep prepare semantics; do not reuse coverage across frames. Do not prioritize collect+seed fusion or a central epoch rewrite for the small BAR tree: earlier runs were neutral or slower. Reconsider a flat snapshot/epoch design only with a representative larger retained tree and board A/B evidence.
- **Model attribution:** probe implementation was delegated to two `default` instances using `opencode/muse-ember-1.1:max` (collect/ack and render lanes). Board build/flash/capture, evidence integration, and this recommendation were performed and checked by the main controller model `wd/gpt-6.3-astra`.

### BAR：固定 DIO80 验证 Flash 取指开销（2026-12-20）

**把一组 mirui 热点代码从 Flash 移到片内指令 RAM（IRAM），稳态 `try_step` 缩短 1.014 ms（18.59%）。** 两组都使用 ESP32-S3、DIO80、PSRAM 80 MHz、32 KiB 指令缓存、release `opt-level="s"` 和 fat LTO。没有改绘制算法、组件树、动画节奏或屏幕驱动。当时结果只适用于本次 BAR 诊断固件，未合入正常固件；其后已实现为正常固件的 opt-in feature `mirui-iram`，并完成无填充复测，见文末「BAR release」一节。

| 同一组代码的位置 | 稳态帧数 | 稳态 `try_step` | IBUS 未命中/稳态帧 | 含刷新和循环开销的平均帧周期 |
| --- | ---: | ---: | ---: | ---: |
| Flash，集中排列 | 1,133 | 5.455 ms | 2,413 | 6.055 ms |
| IRAM | 1,403 | 4.441 ms | 1,909 | 4.997 ms |

- 两组都不启用 `walk-probe`。每 30 个 Presented 帧汇总一次，去掉首个采集窗口。稳态值用 `Σus / Σn`，不计每秒更新指标后的首帧；两组各有 7 个这样的刷新帧。周期用 `Σwall / (30 × 窗数)`，包含刷新、串口和调度，不能拿 `1 / try_step` 当 FPS。只取两组共同且均无刷新的 26 个窗口（各 780 帧），结果仍为 5.452 对 4.437 ms。未集中排列的 Flash 对照为 5.461 ms。
- 对照方法：在 esp-hal 1.1.1 既有 `.rwtext` 和 `.text` 内调换同一组代码及配套 `.literal`。两边都多预留 **24 KiB** 片内空间；按本次链接结果在 Flash 对照补齐 220 B，以抵消链接器对常量池的不同合并。用链接映射和 `xtensa-esp32s3-elf-nm -S` 核对：20 个带大小的函数符号（含两个闭包）改变地址，代码共 19,324 B，IRAM 侧含常量池及对齐为 20,414 B。其余 2,854 个带大小的 `t/T` 符号地址和大小相同，但不能据此声称机器码逐字节相同，也不能把收益分给单个函数。
- 资源代价：两组 `.rwtext` 都从原来的 16 KiB 增至 40 KiB。链接脚本通过 `.rwdata_dummy` 同步占用共享 SRAM，`.stack` 可用区从 269,840 B 减到 245,264 B；注册的 100 KiB 内部堆未缩减。这里是链接空间，不是运行时栈峰值。

本次选取的 18 个函数及连带闭包：

| 路径 | 函数 |
| --- | --- |
| `render_system::paint` | `draw_tree_content`、`draw_visible_tree_offset`（含闭包）、`draw_tree_offset`、`render_views`、`render_region_with`、`draw_prepared_region`、`first_visible_child_opaquely_covers`、`entity_opaque_covers`、`DrawStorages::new`、`prepare_paint_requests` |
| `render_system::damage` | `try_collect_dirty_regions_into`、`acknowledge_painted_frame`、`visible_paint_coverage`（含闭包）、`prepare_dirty_rects`、`needs_geometry_preparation`、`visual_bounds` |
| 视图匹配和观察 | `PreparedPaint::matching_views`、`ViewRegistry::reconcile_observations` |

#### 为什么旧的 Flash 变频实验看不出差别

`espflash --flash-freq` 改的是启动参数。此板初始化八线 PSRAM 时，esp-hal 会按 `PsramConfig.flash_frequency` 再设 Flash 时钟，默认 80 MHz。启动读回 40、初始化后读回 80 的 core 对照仍为 5.461 ms。下表每行使用同一 ELF，在 HAL 初始化时沿用启动频率，并在运行中读回 SPI0 分频；不是只改镜像头后假设生效。

| BAR 固件 | 组内 PSRAM | Flash 80 MHz 稳态工作时间 | Flash 40 MHz 稳态工作时间 | 80 MHz 时 IBUS 未命中/帧 |
| --- | ---: | ---: | ---: | ---: |
| mirui-core | 80 MHz | 5.461 ms | 10.121 ms | 2,418 |
| Slint | 40 MHz | 3.502 ms | 5.236 ms | 942 |
| eg | 80 MHz | 3.404 ms | 3.484 ms | 51 |

各行只做组内变频比较。三者计时边界、绘制和传输工作量不同。降频增量不是 80 MHz 下的绝对等待时间，也不能直接从干净版的 5.95 ms 帧周期里扣除。两次实验共同表明 Flash 取指是可优化的一项，不能据此认定全部差距都来自取指。

#### 分段诊断与建议

- `[COST]`：同一固件交替开关分段计时，两组均保留原有阶段和遍历计数。首次采集 56 窗，去首窗并分离刷新后，稳态 `try_step` 为 6.167 / 6.329 ms。两次可见性检查合计仅 0.150 ms，无法解释约 2.5 ms 的差距。collect 1.301 ms 中，paint-only 收集占 0.485 ms；render 1.932 ms 中，区域绘制占 1.261 ms，包含 3 次 `Style` 绘制共 0.424 ms。另两次绘制为 `CoreDemo` 和 `BarProg`。同一路径重新链接复测，开启分段计时为 6.330 ms。
- **另一个卡顿来源**：首次采集的 12 个指标更新后首帧，平均 31.85 ms，绘制调用从 5 次增到 11 次，更新和回写从 1 项增到 2 或 5 项。固定时钟 IRAM 组的 7 个刷新帧仍平均 30.85 ms。优化常规帧不能替代缩小指标刷新的重绘范围。
- `[IMISS]`：关闭/开启分段读数分别为 2,801 / 2,813 次 IBUS 未命中/帧。后者中 render 854，layout 630（含 collect 599），update 297，布局前准备 280。诊断版比轻量 `[XIP]` 版多执行探针代码，这些分项只说明分布，不能套用到 2,418 次的基线。
**后续验证**：下文 P0 已拆开 `paint` 与 `damage`，比较每 KiB 片内空间的收益。当时无探针固件复测仍未进行；该复测现已在文末「BAR release」一节补齐。

原始记录在本机 `.omc/logs/`：`bar-cost-20261220-{01,02}.log`、`bar-ibus-20261220-01.log`、`bar-xip-{core80,core40,core40hal80,slint80,slint40,eg80,eg40}.log`、`bar-xip-place-{flash,iram}.log`。两份位置对照 ELF 的 SHA-256 前缀分别为 `9c976500de40f2d5`、`02d899083342b704`。已恢复实验前的 dashboard 固件（`759a4666fe7e1148`），8 秒串口记录见 `bar-cost-20261220-normal.log`。

模型分工：`default` 子代理（`opencode/muse-ember-1.1:max`）负责分段探针、采样接入、HAL 和链接布局核查、日志独立复算；主控 GPT-6.3 Astra 负责实验设计、配对链接、实板测量和结论。

### BAR P0：六组固定时钟收益（2026-12-20）

六组共用同一次编译，仅在链接时改变选定代码的位置；每组都预留同样的 24 KiB 槽位，仅作诊断。`f` 表示选定代码均在 Flash，`p` 仅 paint、`d` 仅 damage、`s` 仅 `matching_views`/`reconcile_observations`、`pd` 两组、`all` 三组，均为 DIO80、PSRAM80。payload 为代码区（含对齐）和常量池，不计诊断填充（代码区 p 9595 / d 8397 / s 1354 B）。去首窗；稳态为全部保留窗 `Σus/Σn`（混合窗 `n=29` 的快照帧已由计量器排除，快照另计）；表中与 `f` 的差值由未舍入值相减后舍入；共同无快照子集 16 窗 × 30 帧，与主口径增益差不超过 3 µs。

| 组 | 移入 IRAM 的代码 | 稳态帧 | `try_step` ms | IBUS未命中/帧 | IRAM payload B | 增益 µs/帧 | µs/KiB | 含刷新周期 µs |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `f` | 均在 Flash | 1163 | 5.476 | 2425.26 | 0 | — | — | 6069.0 |
| `p` | paint | 1253 | 5.016 | 2196.37 | 10075 | 459.35 | 46.69 | 5594.7 |
| `d` | damage | 1283 | 4.913 | 2144.41 | 8965 | 562.54 | 64.25 | 5481.5 |
| `pd` | paint+damage | 1373 | 4.467 | 1922.85 | 18940 | 1008.10 | 54.50 | 5034.3 |
| `s` | 匹配/观察 | 1163 | 5.415 | 2395.45 | 1502 | 60.66 | 41.36 | 6000.9 |
| `all` | 三组 | 1403 | 4.414 | 1894.95 | 20410 | 1061.63 | 53.26 | 4972.2 |

- 静态核对：2873 个带大小 `t/T` 符号中 2853 个未选符号地址与大小不变（选定 20 个：paint 11、damage 7、s 2）；地址相同不等于字节相同。链接期 `.stack` 可用区 269872→245296 B 是链接空间，不是运行时栈峰值。前、后两半窗的稳态均值相差不超过 0.11%。
- 边际增益按总 payload 差计算：`d→pd` +445.56 µs / 9975 B（`pd` 中 d 的常量池缩小 100 B，故差值小于 p 单组的 10075 B），`pd→all` +53.53 µs / 1470 B。交互项 `Gpd−Gp−Gd = −13.79 µs`，`Gall−Gpd = +53.53 µs` 对 `Gs = +60.66 µs`（差 −7.13 µs）；每组仅一次启动，不把该残差当作可靠结论。每组 7 个快照帧仍约 28.7–30.9 ms。
- 决策：优先 damage 组，它在时间和空间上都优于单独的 paint；`pd` 已取得约 95% 的总增益，s 优先级低。下一步可拆 `try_collect_dirty_regions_into`（4219 B，占 damage 代码 nm 合计 8392 B 的 50.27%，不含对齐）与该组其余 6 个函数对比，但代码大小不等于实测耗时，单个函数的收益不能由此推断。当时无探针固件复测、逐像素与跨页验证、运行时栈检查都还未做，因此当时不宣称生产收益，也不做全树重写；这些验证现已补齐，结论见文末「BAR release」一节。
- 记录：`.omc/logs/bar-p0-{f,p,d,pd,s,all,normal}.log`、`.omc/logs/bar-p0-stats.log`、`.omc/logs/bar-p0-damage-nm.log` 与 `bar-p0-gate.{log,json}`。实验后恢复 dashboard（SHA-256 前缀 `759a4666fe7e1148`），8 秒正常记录为 82 KiB 堆。
- 模型分工：`default` 子代理（`opencode/muse-ember-1.1:max`）负责代码生成与链接检查、计量器、刷写与恢复、两次独立复算及文稿整理；主控 GPT-6.3 Astra 负责设计、领导和结论决策。

### BAR release：mirui-core 的可选 IRAM 布局（2026-12-20）

同一块 ESP32-S3、同一个 mirui-core 工程，改变的是热点代码的链接位置。在 `targets/esp32s3-mirui-core` 目录用 PowerShell 执行 `cargo build --release --locked --features mirui-iram`，仍从 dashboard 启动。直达 BAR 的对照组用 `--features boot-bar`，实验组用 `--features boot-bar,mirui-iram`。两组均不启用 `walk-probe`，也不使用 P0 的 24 KiB 固定占位。未选代码的地址可能随链接改变。

DIO80、PSRAM 80 MHz。按 `f1 → i1 → f2 → i2 → f3 → i3` 交替启动，每次采集 8 条 `[UI1] steps=` 报告。以首条为时间和帧数起点，取之后的 7 个区间。各组用累计呈现帧数之差的总和除以主机串口时间差的总和，包含 1 Hz 指标刷新与调度。这里测的是软件呈现速率，不是单次 `try_step` 耗时或面板刷新率。

| 组 | Presented 总数 | 窗口总时长 | 速率 | 平均周期 |
| --- | ---: | ---: | ---: | ---: |
| `f`（Flash） | 3546 | 21.069 s | 168.30 FPS | 5.942 ms |
| `i`（IRAM） | 4329 | 21.043 s | 205.72 FPS | 4.861 ms |

周期缩短 18.19%，速率提高 22.23%；IRAM 三次启动分别为 205.73 / 205.67 / 205.76 FPS。

**资源代价**：18 个目标函数和 2 个闭包的代码大小不变，均移入 IRAM 区间 `[0x4037c400, 0x403813be)`，含常量池与内部对齐共 20414 B。`render_views_3d` 仍在 Flash。`.rwtext` 从 16384 增至 36800 B，`.rwdata_dummy` 同步计入 20416 B 共享 SRAM，正常固件的 `.stack` 从 270040 减至 249624 B。BAR 的应用镜像从 1839984 增至 1840448 B（+464 B）。两组 BAR 运行时内部堆均用 81 KiB，PSRAM 均用 1168 KiB。

**隔离固件验收**（不参与计时）：

- 5 次注入触摸样本经应用事件路径依次切页 `0→1→2→3→4→5`。BAR、RING、COMPLEX、IMAGE 各取两帧，8 对 360×360 RGB565 画面在开关前后逐像素一致，且与成功刷写后的影子帧一致。两次采样间各页分别改变 1792、4106、15988、43303 个像素。IMAGE 的第 0、1 帧做全帧比对，随后第 2–5 帧及回到第 0 帧的哈希两组一致。
- 截图中的 123 FPS 是固定输入，不是测量值。该输入下 COMPLEX 页头文字在两组中均有重叠。没有测试真人触摸或面板实物显示；其余页面的性能见下文逐页实测。
- HAL 初始化后填充栈标记，跨页 0–5 观测到的累计栈高水位均为 20428 B；扣除保护区后，最小剩余空间由 249316 B 降至 228900 B，保护字完整。两组在第 5 页的内部堆用量均为 85872/102400 B，这是采样值而非峰值。

**决策**：保留 `mirui-iram`，默认关闭。三次开启后的 BAR 平均速率均超过 200 FPS，不代表每帧都能在 5 ms 内完成。下一步优先缩小每秒刷新指标时的重绘范围。实验结束后已刷回原 dashboard（SHA-256 前缀 `759a4666fe7e1148`），串口显示 `steps=1…8`，内部堆为 82 KiB。

- 本机记录：`.omc/logs/bar-release-` 前缀下的 `gate.log`、`stats.json`、`lab.json`、`pixels-report.txt`、`restore.json` 及 `{f1,i1,f2,i2,f3,i3,vf,vi,normal}.log`。
- 模型分工：`default` 子代理（`opencode/muse-ember-1.1:max`）负责实现、实板测量、像素与独立复算、本文档；主控 GPT-6.3 Astra 负责计划、编译、证据整合与保留决策。

#### 逐页 IRAM 增益（2026-12-20）

同一固件只开关 `mirui-iram`，测其余三页的实际增益。方法：隔离检出里用编译期环境变量 `BOOT_PAGE` 的一次性改动让固件开机直达指定页（不进入生产源码，测后检出已删除），DIO80、PSRAM 80 MHz，每变体单次 9 秒启动、8 条 `[UI1] steps=` 报告取首条之后 7 个区间，口径同上节（含 1 Hz 刷新与调度）。BAR 页同法复测为 168.47→208.87 FPS，与上节三启合并值 168.30→205.72 接近，说明单次启动的离散很小。

| 页面 | Flash 速率 · 周期 | IRAM 速率 · 周期 | 周期缩短 | 速率提升 |
| --- | ---: | ---: | ---: | ---: |
| BAR | 168.47 FPS · 5.936 ms | 208.87 FPS · 4.788 ms | 1.148 ms（19.3%） | +24.0% |
| RING | 30.41 FPS · 32.880 ms | 31.42 FPS · 31.830 ms | 1.050 ms（3.2%） | +3.3% |
| COMPLEX | 25.78 FPS · 38.791 ms | 26.47 FPS · 37.783 ms | 1.008 ms（2.6%） | +2.7% |
| IMAGE | 28.71 FPS · 34.828 ms | 29.53 FPS · 33.867 ms | 0.961 ms（2.8%） | +2.8% |

每页绝对缩短都在 0.96–1.15 ms：省掉的是同一条 collect/render 路径的 Flash 取指开销，与页面无关；相对增益只在帧本身便宜的 BAR 页占大头。RING、COMPLEX、IMAGE 每帧 33–39 ms，主要耗在整片重绘与刷屏，IRAM 只占约 3%。四页内部堆在开关前后相同（81/83/82/82 KiB）。

结论：IRAM 对重绘重的页面不是主要杠杆，下一步应做重绘范围（ring 象限分区、complex/image 分块）和刷屏传输，而不是继续抠取指。逐页测量后板上已刷回 BAR 的 `boot-bar,mirui-iram` 版（SHA-256 前缀 `f247f1b35557`），串口 206–207 FPS、内部堆 81 KiB。

- 本机记录：`.omc/logs/perpage-{p1f,p1i,p2f,p2i,p3f,p3i,p4f,p4i}.log`、`perpage-results.json`、`perpage-restore-bar205.log`。
- 模型分工：本节的逐页构建、烧录、采样与复算由主控直接执行；上节 BAR release 的分工见该节。

### BAR 分档实测

2026-12-20，ESP32-S3，DIO80、PSRAM 80 MHz。**如果只要求平均周期低于 3.4 ms，选 `mirui-iram-frame`；要最快则选 `mirui-iram-fast`。** 在 `targets/esp32s3-mirui-core` 目录用 PowerShell 执行 `cargo build --release --locked --features boot-bar,mirui-iram-fast`。把末项换成 `mirui-iram-frame` 即可用紧凑档；去掉 `boot-bar,` 则从 dashboard 启动。默认不开 IRAM 优化。

正式固件按紧凑 → 高速 → 紧凑 → 高速各采两次独立启动，每次取 9 条 `[UI1] steps=` 的后 8 个区间。平均周期 = 主机串口时间差之和 / `Presented` 增量之和，包含 1 Hz 指标更新和调度。原档沿用上文三次启动的记录。以下 IRAM 含字面量池和对齐，栈为链接预留区，不是实测用量。

| 配置 | 呈现数 / 总时间 | 平均周期 | Presented FPS | 比原档缩短 | 热区 IRAM | 栈预留 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `mirui-iram` | 4329 / 21.043 s | 4.861 ms | 205.72 | — | 19.94 KiB | 243.77 KiB |
| `mirui-iram-frame` | 5630 / 16.019 s | 2.845 ms | 351.46 | 41.47% | 58.92 KiB | 204.79 KiB |
| `mirui-iram-fast` | 12128 / 16.010 s | 1.320 ms | 757.53 | 72.84% | 97.37 KiB | 166.34 KiB |

**为什么会快。** 按 [mirui 移植指南的 IRAM 建议](https://github.com/W-Mai/mirui/blob/0d87894e0/docs/zh/porting.md?plain=1#L906-L921)，在板级链接时将常用代码和字面量池一起移出 Flash，减少小指令缓存反复取指的等待。原档已覆盖部分绘制与脏区计算；紧凑档补上帧调度、ECS 查询、矩形填充和绘制准备，高速档再覆盖脏区处理、绑定、刷屏、SPI 等热点。没有改组件树、动画、触摸或刷屏算法，也不需要改 `mirui` 库。

在原档布局的采样固件上，每 103 µs 采一次程序计数器，16384 次中 14992 次落在 Flash 代码。两档新增的代码分别覆盖其中 4747 次（31.66%）与 9329 次（62.23%）。这是选函数的依据，不是缓存未命中率或提速比例。两档分别比原档多用 38.98、77.44 KiB 共享 SRAM；BAR 内部堆仍为 81 KiB，PSRAM 仍为 1168 KiB。热区上限为 64、104 KiB，栈至少预留 96 KiB。升级编译器或 `mirui` 后应复查链接映射和实测栈水位，符号名和大小都可能变化。

**软件呈现不等于写屏。** BAR 用 1.6 s 扫过 256 像素，填充宽度取整，约每 6.25 ms 才变化一列。另用两个带计数的高速档固件做对照，均含 9 次指标刷新，不计入上表：

| 写屏策略 | 呈现数 / 总时间 | 平均周期 | 有像素写入的帧 | 普通帧 `try_step` 均值 | 指标更新后首帧 `try_step` 均值 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 原有差分写屏 | 6893 / 9.004 s | 1.306 ms | 1418（157.49 次/s） | 1.188 ms | 25.240 ms |
| 保留差分扫描，但每次写完整脏矩形 | 5183 / 9.008 s | 1.738 ms | 5183（575.38 次/s） | 1.585 ms | 35.163 ms |

强制写屏组共发送 38147072 字节像素数据，**5183 帧每帧都至少写了 256 × 14 × 2 = 7168 字节**，仍低于 3.4 ms 目标。作参照，eg 旧日志去掉首窗后，34 个仅写条带的窗口平均 3.364 ms，计入刷新共 42 窗平均 3.418 ms；eg 是设备端帧起点间隔，不是主机时间戳，两套驱动也不同。不能据此推算面板刷新率、触摸到显示的延迟或框架的通用倍速。差分组 9 次指标更新后首帧最长 29.562 ms，下一步应缩小数字重绘范围。

**验证**：默认、原档、紧凑、高速四种 release 均构建通过，后两档链接分别命中 177、326 个目标符号。隔离验证固件各注入 5 次切页，BAR、RING、COMPLEX、IMAGE 各 2 帧与原档 RGB565 逐像素一致。两档栈高水位均为 20428 B，扣除保护区后最少剩余 186932、148172 B。未做真人触摸或光学测量，其他页面只验画面，不外推 BAR 提速。

- 本机汇总：`.omc/logs/barhot-summary.json`、`.omc/logs/barhot-pc-summary.log`。同目录 `barhot-` 前缀的 `shipframe{,2}.log`、`shipfast{,2}.log`、`tailfast.log`、`fullwrite.log`、`lab{frame,fast}.log` 与 `*-gate.log` 为原始记录；eg 对照为 `egwalk-plain.log`。最终板上为 `boot-bar,mirui-iram-fast` 正式固件（ELF SHA-256 前缀 `3f8cb383e9fdcf48`）。
- 模型分工：GPT-6.3 Astra 负责实验设计、热点选择、档位集成和验收；`default` 子代理（`opencode/muse-ember-1.1:max`）负责采样、构建、烧录、链接与画面检查、独立复算。
