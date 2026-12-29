<p align="center">
  <img src="docs/art/kiseki.png" alt="Kiseki" width="420" />
</p>

<p align="center">
  <a href="README.md">English</a> | <strong>简体中文</strong>
</p>

<p align="center">
  纯 Rust 编写的 3D 弹幕与空间场解析仿真内核。
</p>

Kiseki 用不可变的闭式分段 `f64` 轨迹取代传统的逐帧积分（`pos += vel * dt`），在任意连续时间戳 `t` 上直接求值。仿真内核不依赖任何游戏引擎或图形 API。

---

## 示例（`.dmk`）

```dmk
extern {
    asset { beam_rainbow, star_5 }
}

shot spark_beam {
    attach: follow
    trajectory: static()
    sdf: beam(length: 14.0, radius: 0.65)
    lifetime: envelope(4.0, telegraph: 0.85, expand: 0.16, collapse: 0.25)
    color: rgb(255, 255, 255)
    emissive: 2.6
    asset: beam_rainbow
    hit: pierce
}

shot spark_star(hue = 52.0) {
    attach: spawn
    trajectory: linear(origin: (0.0, 0.0, 0.5), vel: (0.0, 0.0, 12.0))
    sdf: sphere(0.24)
    lifetime: 4.5
    color: hsv(hue, 0.85, 1.0)
    emissive: 2.0
    asset: star_5
}

behavior wall_bounce(restitution = 0.9, bounces = 2) {
    on wall_hit {
        reflect(restitution, bounces)
    }
}

emitter star_spray(b) {
    repeat 16 fan(spread: 42.0, radius: 0.4, phase: -21.0): spark_star() with b
}

@pose(look)
main {
    phase ignition {
        emit(spark_beam, at: 0.5)
        emit(star_spray(wall_bounce()), at: 1.4, repeat: 8, every: 0.35, phase_step: 6.0)
    }
}
```

---

## 工作区结构

```text
.dmk ──▶ kiseki-dsl ──▶ kiseki-ir (.kir) ──▶ kiseki-core ──▶ kiseki-render ──▶ Host / Studio
```

| 路径 | 职责 |
| :--- | :--- |
| `crates/kiseki-ir` | `.kir` 二进制格式、轨迹/SDF 原语、`BindingManifest`、`TriggerRule`。 |
| `crates/kiseki-dsl` | `.dmk` 解析器、编译期求值（列表、模块导入、内联覆写）、样条烘焙与 `.kir` 编译器。 |
| `crates/kiseki-core` | 解析仿真内核、列存分桶、3D SDF 碰撞与 `ReplayLog`。 |
| `crates/kiseki-render` | 相机相对 `f32` 提取、视锥剔除、LOD 与 `#[repr(C)]` 导出批。 |
| `crates/kiseki-world` | 面向离线测试与 Studio 预览的 `.world` 场景运行器。 |
| `crates/kiseki-lsp` | `.dmk`/`.world` 诊断、语义高亮、补全、签名提示、悬浮文档与跨文件跳转定义。 |
| `crates/kiseki-mcp` | 无头 `.dmk`/`.world` 校验与仿真检视 MCP 服务。 |
| `crates/kiseki-cli` | 离线编译、校验与检视 `.dmk`/`.kir` 的命令行工具。 |
| `studio/` | 桌面工作台（NSH + `wgpu`），用于实时编辑、3D 预览与时间轴拖拽。 |
| `extensions/vscode/` | VS Code `.dmk` / `.world` 语法高亮、代码片段与 LSP 扩展。 |

---

## 快速开始

需要 **Rust 1.85+**（Edition 2024）。

```bash
# 构建工作区
cargo check --workspace

# 运行相关测试
cargo test -p kiseki-dsl -p kiseki-lsp -p kiseki-world

# 编译与检视符卡
cargo run -p kiseki-cli -- compile assets/spells/master_spark.dmk -o out.kir
cargo run -p kiseki-cli -- inspect out.kir

# 启动 Kiseki Studio（可选，需安装 NSH CLI）
cd studio && nsh dev
```

---

## 文档导航

| 文档 | 职责 |
| :--- | :--- |
| [`ARCHITECTURE.md`](ARCHITECTURE.md) | 架构公理、精度/ABI 边界与验证不变量。 |
| [`docs/dsl/02-dsl-v02.md`](docs/dsl/02-dsl-v02.md) | `.dmk` v0.2 语言规范。 |
| [`crates/kiseki-mcp/guides/spells.md`](crates/kiseki-mcp/guides/spells.md) | `.dmk` 编写参考（原语、列表、模块导入、触发器、阵型）。 |
| [`GOAL.md`](GOAL.md) | 里程碑索引（`goals/` 进行中，`docs/archived/` 已归档）。 |

---

## 开源协议

MIT — 详见 [`LICENSE`](LICENSE)。
