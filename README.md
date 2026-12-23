# PopCraft

Open-source, cross-platform 180° Paper Engineering (Pop-Up Cards & Books) software written in pure Rust — inspired by the engine-first architecture of **FoldCraft**.

## Workspace Architecture

| Crate | Role |
|---|---|
| `crates/popcraft-math` | 2D/3D vector math, `BBox2`/`BBox3`, closed-form 1-DOF kinematics solvers for `ParallelBox` (5-fold rigid box), `ParallelTent` (3-fold riser/gable), and symmetric `VFold` (spherical trigonometry) |
| `crates/popcraft-core` | Pure-data `Document`, `CardSpec`, `Mechanism` list, 3D scene evaluation across `0°..=180°`, flat 2D `CutPiece2D` generation, base-card `GlueTarget2D` footprints, flat-foldability & overhang validator, `CommandEngine` with Undo/Redo |
| `crates/popcraft-io` | Millimeter-accurate `.svg` exporter with plotter-friendly layers (`base-card`, `glue-targets`, `cut-lines`, `mountain-folds`, `valley-folds`, `annotations`, 50 mm calibration bar) and pure-Rust 2-page 1:1 `.pdf` exporter |
| `crates/popcraft-viewport` | 3D orbit camera and headless animated SVG preview renderer |
| `crates/popcraft-cli` | Zero-dependency offline CLI (`inspect`, `export`, `preview`) |
| `crates/popcraft-app` | Standalone native cross-platform desktop GUI (`eframe` 0.37 / `egui` + `wgpu`, `rfd`) with Split-View (3D animated card left, 2D pattern sheet right), `0°–180°` slider + Play/Pause animation, live Inspector, and PDF/SVG export dialogs |

## Quick Start

### 1. Native Desktop GUI (Windows / macOS / Linux)
```bash
cargo run --manifest-path crates/popcraft-app/Cargo.toml --release
```

### 2. Core Workspace Tests & Headless CLI (100% Zero-Dependency Offline)
```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings

cargo run -p popcraft-cli -- inspect
cargo run -p popcraft-cli -- export examples/stage_card.svg
cargo run -p popcraft-cli -- export examples/stage_card.pdf
cargo run -p popcraft-cli -- preview 135 examples/stage_preview_135.svg
cargo run -p popcraft-cli -- preview 180 examples/stage_preview_180.svg
```
