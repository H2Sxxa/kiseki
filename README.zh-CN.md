<p align="center">
  <img src="docs/art/kiseki.png" alt="Kiseki" width="420" />
</p>

<p align="center">
  <a href="README.md">English</a> | <strong>简体中文</strong>
</p>

<p align="center">
  <strong>纯 Rust 确定性、时间可逆的 3D 弹幕与空间场解析仿真内核。</strong>
</p>

Kiseki 摒弃传统的逐帧运动学积分（`pos += vel * dt`），改用不可变的闭式分段解析轨迹，在任意连续 `f64` 时间戳 $t$ 上直接求值。内核面向百万级 3D 弹幕、体积激光与空间场场景设计，并严格独立于特定游戏引擎、宿主运行时与图形 API。

---

## 核心设计原则

- **零逐帧积分与时间可逆**：每颗弹幕、激光与锚点均由不可变的闭式轨迹段定义（`static`、`linear`、`accel`、`arc`、短视界烘焙 `spline`）。无论正向播放还是任意倒带拖拽时间轴，同一时间戳 `t` 始终给出逐位一致的结果。
- **百万级原型 SoA 列存内核**：无锚点单段弹幕直接存放在 32,768-lane 按轨迹原型分桶的列存块中，配合 Chunk 级时间粗剔除、`AppearanceId` 去重表与 `rayon` 并行求值，零 `SegmentPool` 重复拷贝。
- **Lipschitz 有界连续 3D SDF 碰撞**：基于 Conservative Advancement 对体素网格与解析 3D 刚体（`box`、`sphere`、`capsule`、`plane`）执行连续扫掠，静态验证 Lipschitz 上界 `L`，并按 `RegionVersion` 局部失效缓存。
- **声明式 `.dmk` DSL 与版本化 `.kir` 字节码**：支持符号化契约 `import asset` / `import anchor`、单 `shot` 粒度挂载策略（`follow` / `spawn` / `world`）、编译期分布折叠（`ring`、`fan`、`spiral`、`point`）以及确定性触发器（`on wall_hit: reflect`、`on time(t): homing`）。
- **双层渲染无关提取管道**：内核全程采用世界空间 `f64` 精度，仅在渲染边界转换为相机相对 `f32`——提供 Tier-1 `repr(Rust)` 语义帧 `SemanticRenderFrame` 与 Tier-2 `#[repr(C)] + bytemuck::Pod` 零拷贝导出批 `ExportBatch`。
- **确定性事件回放**：外部输入 `HostEvent` 按三个正交域清晰分层——`Unit`（消弹与时间切分变轨）、`Environment`（地形/碰撞体批量补丁）、`Entity`（宿主实体位姿快照），统一按时间序写入 `ReplayLog` 实现逐位无损复现。

---

## 100 万单位实测基准

在 `--release` 模式下对 1,000,000 活跃单位实测（`crates/kiseki-core` + `crates/kiseki-render`）：

| 流水线阶段（1M 单位） | 耗时 | 吞吐量 |
| :--- | ---: | ---: |
| 并行列存纯位置求值（100% 同时存活） | **584.1 µs** | 1.71 Gelem/s |
| 多阶段 1M 列存求值（10% 活跃，Chunk 时间粗剔除） | **72.0 µs** | 1.39 Gelem/s（活跃） |
| 完整提取 + 视锥剔除 + 无开方 LOD + 剔除后外观求值（分块零拷贝） | **8.50 ms** | 117.7 Melem/s |
| 完整提取 + 并行 64 MB 扁平回填（复用 scratch） | **16.71 ms** | 59.9 Melem/s |

---

## 工作区架构

数据流严格单向，从声明式 `.dmk` 符卡流向任意宿主渲染后端：

```text
.dmk ──▶ kiseki-dsl ──▶ kiseki-ir (.kir) ──▶ kiseki-core ──▶ kiseki-render ──▶ Host / Studio
```

| Crate / 应用 | 职责 |
| :--- | :--- |
| **`crates/kiseki-ir`** | 版本化 `.kir` 二进制格式、闭式轨迹/SDF 原语、`BindingManifest`、`AttachMode`、`TriggerRule`；无任何工作区依赖。 |
| **`crates/kiseki-dsl`** | 行结构 `.dmk` 解析器、静态分布折叠器、Hermite 样条烘焙器与 `.kir` 编译器，提供可操作诊断提示。 |
| **`crates/kiseki-core`** | 纯 Rust 解析仿真内核（`SimulationWorld`）、原型列存、`WallBarrier`、滑动空间哈希、`ReplayLog`；零图形/引擎依赖。 |
| **`crates/kiseki-render`** | 后端无关的 Tier-1 `SemanticRenderFrame` 与 Tier-2 `ExportBatch`（`#[repr(C)] + Pod`）提取、视锥剔除、LOD 与地形耦合存活裁剪。 |
| **`crates/kiseki-world`** | 面向离线与 Studio 预览的声明式 `.world` 仿真测试夹具（解析实体、体素/解析碰撞体、脚本化 `ReplayLog` 事件）。 |
| **`crates/kiseki-lsp`** | `.dmk` 与 `.world` 语言服务器与分析引擎（实时诊断、语义高亮、上下文补全、内联参数标签、富文本悬浮文档）。 |
| **`crates/kiseki-cli`** | 离线命令行工具，支持 `compile`、`check`、`inspect` `.dmk` 与 `.kir` 产物。 |
| **`studio/`** | **Kiseki Studio** — 原生桌面工作台（NSH + `wgpu GpuView`），集成 `.dmk`/`.world`/`.wgsl` 实时编辑、自定义 WGSL 着色器热重载、3D 轨道视口与时间轴回放。 |

---

## `.dmk` 符卡示例

```dmk
import asset {
    beam_rainbow,
    star_5
}

// 持续跟随发射者移动的体积激光束（带无碰撞预警细线与平滑展开/收束）
shot spark_beam {
    attach: follow
    trajectory: static()
    sdf: capsule((0.0, 0.0, 0.6), (0.0, 0.0, 14.0), radius: 0.65)
    lifetime: 4.0
    envelope: (telegraph: 0.85, expand: 0.16, collapse: 0.25)
    color: rgb(255, 255, 255)
    emissive: 2.6
    asset: beam_rainbow
}

// 出生后脱手飞行，并在撞击 SDF 墙体时弹射的星形弹幕
shot spark_star {
    attach: spawn
    trajectory: linear(origin: (0.0, 0.0, 0.5), vel: (0.0, 0.0, 12.0))
    sdf: sphere(0.24)
    lifetime: 4.5
    color: rgb(255, 235, 90)
    emissive: 2.0
    asset: star_5
    on wall_hit: reflect(restitution: 0.9, max_bounces: 2)
}

emitter star_spray {
    repeat 16 fan(spread: 42.0, radius: 0.4, phase: -21.0): spark_star
}

emitter core_beam {
    repeat 1 point(x: 0.0, y: 0.0, z: 0.0): spark_beam
}

spell master_spark_demo {
    duration: 8.0
    phase ignition {
        emit core_beam(at: 0.5)
        emit star_spray(at: 1.4, repeat: 8, every: 0.35, phase_step: 6.0)
    }
}
```

---

## 快速开始

### 环境要求
- **Rust** `1.85+`（Edition 2024）
- **NSH CLI**（可选，仅在运行 `studio/` 桌面工作台时需要）

### 构建与验证核心 Crate

```bash
cargo check --workspace
cargo test -p kiseki-dsl --test dsl_full_smoke
cargo test -p kiseki-core --test replay_log_smoke
cargo test -p kiseki-render --test render_extraction_smoke
```

### 编译与检视 `.dmk` 符卡

```bash
cargo run -p kiseki-cli -- compile assets/spells/master_spark.dmk -o out.kir
cargo run -p kiseki-cli -- inspect out.kir
```

### 启动 Kiseki Studio

```bash
cd studio
nsh dev
```

---

## 目录结构

```text
assets/
├── spells/     # .dmk 符卡脚本
├── worlds/     # .world 仿真测试场景
└── shaders/    # 可选自定义 .wgsl 着色器
crates/         # 核心 Rust crates（ir, dsl, core, render, world, lsp, cli）
studio/         # Kiseki Studio 桌面工作台
extensions/     # VS Code 语法高亮与 LSP 扩展
```

---

## 相关文档

- [`ARCHITECTURE.md`](ARCHITECTURE.md) — v2.2 权威架构公理、不变量与验证约束。
- [`GOAL.md`](GOAL.md) 与 [`docs/archived/`](docs/archived/) — 里程碑索引与已归档的工程检查清单。

---

## 开源协议

采用 **MIT** 许可协议，详见 [`LICENSE`](LICENSE)。
