# mirui ESP32-S3 运行时 HEAP 占用调研（2026-12-19）

结论先行：稳态内部堆 99/100 KiB 不是泄漏，而是整棵 UI 树（约 100 个实体、4 个页面全常驻）+
诊断插件 + 首帧布局高水位共同吃满。最大头是 `compose` 建树（约 78 KiB），其次首帧文本/渲染
足迹（约 78 KiB，内部满后溢出 PSRAM）。不删页面时，纯配置手段现实目标约 80–85 KiB；
只保留产品页（dashboard + 图片页）可降到约 50–60 KiB。Slint 级别的 13 KiB 在 `App` 架构内不可达。

## 1. 实测归因（板上阶段打点，release，COM3）

方法：在 `targets/esp32s3/src/main.rs` 临时插入 `HEAPSTAGE` 检查点（`free_caps(Internal/External)`），
release 构建后烧录抓启动日志，逐级差分；测毕全部回滚并重烧恢复（ELF sha256 与探针前一致，
`6c4f479f…`，日志 `.omc/logs/heapstage-restore.log` 无打点残留）。

| 阶段 | 做什么 | 内部堆变化 | 外部(PSRAM)变化 |
| --- | --- | ---: | ---: |
| S0 | `board::init`（堆注册/RTOS/面板/触摸/surface） | ≈0（free 102,388 / 102,400） | 0 |
| S1 | `App::try_build` + `mcu_standard` | **-6,928 B** | 0 |
| S2a | 默认系统 8 个 + BoardClockPlugin | -1,208 B | 0 |
| S2b | PerfReportPlugin + PhaseLogPlugin | **-8,168 B** | 0 |
| S3a | `install` 非树部分（model/FrameCache/4×widget 注册/spawn_root） | -4,616 B | -607,500 B（帧数据精确命中 PSRAM） |
| S3b | `compose` 整棵树（dashboard+FPS 测试列：ring/bar/complex/image 四页全建） | **≈-78,428 B** | ≈0 |
| S5 | 首帧（布局+渲染） | -2,368 B（填满至剩 672 B） | **-75,612 B** |

拆分依据是三个变体构建的 A/B 差分（均为临时改动后回滚）：

- V1 关两个诊断插件：S2 增量从 9,376 B 降到 1,208 B → 插件组合占 8,168 B。
  PhaseLogPlugin 本身只有 8 个计数器字段（`board.rs:116`），大头在 PerfReportPlugin 的
  计时管道初始化（`SystemPerfSnapshot`/perf 事件缓冲，`../mirui/src/app/plugins/perf_report.rs:55`）。
- V2 关 `compose`：S3 增量仅 4,616 B，且外部堆增量恰为 607,500 B（6 帧 × 225×225×2），
  证明非树部分几乎不吃内部堆，整树构建吃约 78 KiB；无树首帧仅 6,696 B（渲染器缓冲）。
- V3 dashboard 开机页（替默认图片页）：稳态 HEAP 同为 99/100 KiB，PSRAM 939 vs 929 KiB（+10 KiB）。
  开机页选择基本不影响占用——布局在首帧已按全树高水位分配。

稳态：内部 free 仅约 672 B。此后页面切换的文本增长因内部堆耗尽而溢出到 PSRAM（能跑，但慢）；
任何 Internal-cap 限定分配（原子量、部分驱动缓冲）在此后有失败风险。这是降堆的主要价值，不只是数字好看。

## 2. 为什么 compose 吃 78 KiB

- `build_dashboard` 把 4 个页面全部 compose 进一棵树，靠 `visible` 绑定切换；隐藏页的实体、
  组件、绑定全额常驻。文本节点约 30 个（dashboard 14 + FPS 列 16），实体总数约 100。
- ECS SparseSet 按组件类型逐个存储，Vec 容量按 2 倍增长到 ≥100（即 128），约 22% 是容量过剩；
  每个实体还带 Style/Layout/Visibility/绑定等十余种组件与响应式值缓冲（`format!` 的 capacity 16/32 等）。
- 容量类旋钮（`cache_bytes`、`path_capacity`）只是逻辑上限不是预留，调低对稳态占用 ≈0
  （`AppConfig::mcu_standard` 本就已是嵌入式预设，见 `../mirui/src/app/config.rs:36`）。

## 3. 降堆方案（按收益/风险排序）

### 方案 1（最大）：按页构建/销毁，只常驻当前页 —— 预计省 35–45 KiB 内部堆

- 依据：`App::compose` 可重复调用往同一 parent 下挂子树（`../mirui/src/app/mod.rs:1149`），
  `World::despawn` 存在（`../mirui/src/ecs/world.rs:587`）。tap 切页时销毁旧页子树、compose 新页，
  绑定订阅随实体生命周期清理。
- 产品固件更简单：编译期只 compose dashboard+图片页子��，整段不建 FPS 测试列。
  实体数约从 100 降到 45，compose 内部占用按比例约 35–40 KiB。
- 风险：切页首帧有构建卡顿（当前首帧布局约已在 ms 级）；子��销毁需收集后代实体列表。
  保留全部测试页的 demo 固件不适用此方案。

### 方案 2（零风险）：量产构建去掉两个诊断插件 —— 实测省 8,168 B

- `PerfReportPlugin` + `PhaseLogPlugin` 仅输出 `[PERF]`/`[PHASE]` 诊断日志，删除 `add_plugin`
  两行即可（V1 已实测）。做性能调研时再临时加回。

### 方案 3（mirui 源码补丁）：ECS 存储容量紧缩 —— 预计省 5–12 KiB

- compose 完成后对各 SparseSet 做 `shrink_to_fit`，或把增长因子从 2 降到 1.5 并精确预留。
  mirui 无公开容量预留 API（`World::with_capacity` 不存在），`try_build` 的 6.8 KiB 也属此类成因。
- 与方案 1 是同一池子（都吃 compose 占用），部分重叠，取其一即可；
  若保留四页全常驻，此项是主要手段。

### 方案 4（文本缓存）：精确预留 TextLayoutCapacity —— 主要省 PSRAM 10–20 KiB

- 首帧足迹约 78 KiB 中，渲染器仅约 6.5 KiB（V2 实测），其余约 71 KiB 是文本布局
  workspace + 保留缓存 + 字体栅格缓存（内部满后落在 PSRAM）。
- `App::require_text_layout_capacity`（`../mirui/src/app/mod.rs:430`）按实测槽位/行/游程/字形数
  声明，消除 Vec 倍增过剩。必须 ≥ 全树高水位，欠额会每帧报 CacheBudget/布局错误。
  当前内部堆耗尽时文本已溢出 PSRAM，故此项的内部堆收益在方案 1/2 落地前很小，落地后用于封顶。

### 方案 5（仅扩容，不是降占用）：加大内部堆总量

- 现在是 `heap_allocator!(#[ram(reclaimed)] 64KiB)` + 静态 36 KiB（`board.rs:184`）。
  加大静态块只抬高分母（MON 的 total），used 不变；DRAM 余量需查链接映射确认。
  只在内部 free 逼近 0 且短期不能删页面时用作止血。

### 明确不推荐

- **PSRAM-first 注册顺序**：HEAP 读数会降到约 15 KiB，但总内存不变、热点结构变慢且指标失真；
  board.rs 注释已论证内部优先对早期原子分配的必要性。
- **调低 `cache_bytes`/`path_capacity`**：逻辑上限非预留，稳态占用不变，还可能引入布局错误；
  `with_path_capacity(0)`、`MotionPolicy::Reduced` 仅作防增长的护栏（≈0 当前收益）。
- 指望配置达到 Slint 的 13 KiB：那是即时模式与 ECS+保留布局的架构差距；
  绕开 `App` 的 raw SwRenderer 档（见 `mirui-lightweight-modes` 技能）才是对等量级，但等于放弃 UI 框架。

## 4. 预期账面

| 组合 | 稳态内部 HEAP（used） | 说明 |
| --- | ---: | --- |
| 现状 | 99 KiB（free 0.7 KiB） | 四页全常驻 + 诊断插件 |
| 仅方案 2 | ≈91 KiB | demo 固件可直接落地 |
| 方案 2 + 3 | ≈80–85 KiB | 四页全常驻的现实下限 |
| 方案 1 + 2（产品页） | ≈50–60 KiB | free 约 40 KiB，页面切换文本增长回归内部堆 |

以上为内部堆 used 的估算（总量恒定 100 KiB）。任何方案落地后的验证沿用本次方法：
阶段打点差分 + 两版各 45 s `MON` 对比 + 手工 tap 循环四页确认无布局错误/缺字 + 650 s soak。

## 5. 证据与复现

- 日志：`.omc/logs/heapstage-image.log`（全量打点）、`heapstage-v1-noplugins.log`、
  `heapstage-v2-nocompose.log`、`heapstage-dashboard.log`、`heapstage-restore.log`；均在 `.omc/logs/` 下。
- 打点方法：`esp_alloc::HEAP.free_caps(Internal/External)`，检查点在 board 初始化后、
  `try_build` 后、插件/系统后、install 后、spawn 后、首帧 Presented 后各一处。
- 相关代码：`targets/esp32s3/src/main.rs`（构建流程）、`targets/esp32s3/src/board.rs:184`（堆注册）、
  `app/src/ui.rs:74`（整树 compose）、`../mirui/src/app/config.rs:36`（mcu_standard）、
  `../mirui/src/text/layout.rs:105`（EMBEDDED 文本限额，cache_bytes 32 KiB）。
- 本次探针固件已全部回滚；板上运行恢复版（ELF sha256 `6c4f479f…`，与探针前裁剪版一致）。
