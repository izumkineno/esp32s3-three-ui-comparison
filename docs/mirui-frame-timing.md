# mirui 单帧耗时构成（条形基准）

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
