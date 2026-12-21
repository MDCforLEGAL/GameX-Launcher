# Changelog

All notable changes to GameX Launcher are listed here.
This project uses [Semantic Versioning](https://semver.org/) and release
channels: `alpha`, `beta` and `latest` (stable).

## [v0.1.0-alpha] - 2026-12-21

**Release Channel:** Alpha — early core architecture, experimental test build.
No APK yet: this milestone is the Rust workspace and the scripting sandbox.

### Added

- Cargo workspace with four crates: `core`, `scripting`, `overlay`, `ui`.
- Sandboxed Rhai script engine in `scripting`:
  - Whitelist HUD API: `hud.draw_text`, `hud.draw_rect`.
  - Shared run timer: `timer.start`, `timer.reset`, `timer.elapsed_ms`.
  - Read-only telemetry: `telemetry.fps`, `telemetry.battery`,
    `telemetry.time`.
  - One entry point per mod: `fn render()`.
- Game profile model in `core`: `profiles/*.json` with schema version 1,
  package matching fields, widget list and overlay preferences.
- First game profile: `profiles/subway_surfers_city.json`
  (`com.sybogames.subway.surfers.game`).
- Placeholder crates for the floating overlay and the launcher UI.
- Android NDK cross-compilation settings, including 16 KiB page alignment for
  Android 15 and newer.

### Changed

- `README.md` now documents the fair-play rules, project layout, build steps
  and the script API.

### Removed

- Nothing yet.

### Security & Fair-Play

- Scripts get no file, network, process, FFI or Android access. The engine
  registers only the whitelist API above.
- No input injection: touch, gesture, key and accessibility APIs do not exist
  in the sandbox.
- `engine.set_max_operations(5000)` per frame stops runaway loops. Call depth,
  expression depth, string, array, map and variable limits are also set and
  can only be lowered by the host.
- The engine caps draw commands at 128 per frame and checks numbers before
  they reach the renderer.
- A name audit rejects cheat-style identifiers (`tap`, `inject`, `ptrace`, ...)
  after it removes strings and comments.
- `LICENSE` now carries the trademark and anti-cheat disclaimer.

[v0.1.0-alpha]: https://github.com/MDCforLEGAL/GameX-Launcher/releases/tag/v0.1.0-alpha
