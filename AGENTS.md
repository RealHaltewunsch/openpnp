# AGENTS.md

## Project

General OpenPnP Windows x64 Rust port on branch `codex/rust-port`. The Rust
CLI (`openpnp`) and desktop (`openpnp-desktop`) replace the Java application.
Port the program structure first (application setup, model/configuration,
SPI/core abstractions and desktop shell), then port individual features.
Legacy Java sources in `src/main/java` stay for reference and compatibility
until their callers, registrations and tests have Rust replacements. Keep
legacy XML class names readable and never rewrite existing machine or job
files just to match Rust.

## Toolchain and checks

- Rust 1.85 (`rust-version = "1.85"`, edition 2024).
- Focused test: `cargo test --locked --all-features --test <name>`.
- Full check before a commit: `cargo test --locked --all-features`,
  `cargo clippy --locked --all-features --all-targets -- -D warnings`,
  `cargo fmt --all --check`.
- Windows validation uses the x64 GNU toolchain; the MSVC MSI build also
  needs an MSVC linker.

## Working rules

- Always spawn 1-3 agents to do the actual work. Split independent parts
  between them and give each agent its own files. Review all agent reports
  before you finish the task.
- Do not optimize the port for Blade10 or any single PCB, machine or user
  profile. Port general OpenPnP behavior and keep machine-specific data out
  of the core design. Use a specific machine only as one compatibility test.
- Reply in the user's language (German here), briefly and to the point.
- After each related package update `todo.md`: number of Java files removed,
  remaining count from `git ls-files '*.java' | wc -l`, commit hash, checks
  and proof, and the next open step. Rust-only work is porting or preparation,
  not Java removal.
- Do not remove Java classes before their callers, registrations and replaced
  tests are switched over. Preserve legacy XML class names in saved configs.
- Live checks: copy `%USERPROFILE%\.openpnp2` and job files to a temporary
  directory; never modify real user data and do not connect a controller
  unless explicitly requested. Use offline preflight with synthetic test
  inputs when possible. Compare hashes of originals and copies and check that
  no job, journal or lock files are written.
- Commit only when asked; do not push unless asked.
- Keep temporary files outside the repository and clean them up when done.

## Layout

- `src/main.rs`: CLI. `src/configuration.rs`: central configuration directory
  catalogs. `src/model/`: shared OpenPnP domain model types (parts, packages,
  boards, panels, placements). `src/spi/`: core machine/hardware trait
  contracts and `src/spi/concrete.rs` config-backed machine types.
  `src/desktop/`: desktop app and
  MainFrame-like shell (`src/desktop/shell.rs`). `src/runtime/`: live job,
  cameras, vision and setup. `src/camera.rs`, `src/camera_image.rs`: camera
  calibration, transforms and advanced lens calibration. `src/controller.rs`,
  `src/gcode.rs`, `src/motion.rs`: controller and motion. `src/feeder.rs`,
  `src/job.rs`, `src/machine.rs`: job and machine data.
- `tests/`: integration tests. Fixtures live in `tests/fixtures/`.
- Camera transforms follow Java/OpenCV semantics, including advanced lens
  calibration (virtual camera matrix, distortion/rectification remap,
  advanced scale at the viewing plane and saved calibrated offsets). Keep
  legacy transforms and fixtures working.
- `vision-service/`: Python vision service; synthetic test models live under
  `vision-service/models/synthetic`.

## Windows notes

- The Windows PC is reachable via SSH alias `windows-pc`.
- Existing check directories, Rustup/Cargo, GNU tools and portable FFmpeg
  live under `C:\Users\julius\openpnp-rust-check-1214-01`.
- Use isolated tarball copies for builds and tests instead of changing the
  production checkout or `.openpnp2`. Open port tasks are tracked in `todo.md`.
