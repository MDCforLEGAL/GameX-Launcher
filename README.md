# GameX Launcher

An open-source (MIT) Android game hub with a floating, fair-play HUD overlay.
Written in Rust. A mod shows FPS, run times, device data and a crosshair above
the game. It never changes the game, never reads game memory and never presses
buttons for you.

Status: **step 1**. The workspace, the sandboxed scripting engine and the
first game profile are done. The Android service, overlay renderer and UI
land next.

## Fair play and anti-ban

GameX is a HUD, not a cheat. These rules are in the code, not only in this
text:

- **No game modification.** GameX never edits an APK, never loads
  `libil2cpp.so` and never attaches to another process (`ptrace`).
- **No input automation.** GameX has no auto-clicker, macro, gesture or
  accessibility click API. Scripts cannot get one either.
- **Whitelist-only scripting.** A mod can draw text and rectangles and read
  the timer, FPS, battery and clock. Nothing else exists in the engine.
- **Hard budget per frame.** A script stops after 5000 operations, so a bug
  cannot freeze the phone.
- **User content warning.** Custom `.gamexmod` files are user-generated. The
  UI shows a warning before import, and each game's Terms of Service still
  apply.

## Layout

```text
gamex-launcher/
├── core/        # profiles + (next) package scan, JNI launch
├── scripting/   # sandboxed Rhai engine, whitelist API, limits
├── overlay/     # (next) SYSTEM_ALERT_WINDOW service and HUD renderer
├── ui/          # (next) launcher hub and "Create Mod" studio
├── profiles/    # game definitions, one JSON file per game
├── Cargo.toml   # workspace
└── LICENSE      # MIT + disclaimer
```

## Build

```bash
cargo build --workspace          # desktop check
cargo test --workspace           # unit tests
```

## Android app

The small app in `android/` proves the link: it shows the core build string and
the game profiles that Rust loaded. The full launcher hub comes later.

```bash
# 1. Build the Rust library for a device ABI
cargo install cargo-ndk
rustup target add aarch64-linux-android
cargo ndk -t arm64-v8a -o ./android/app/src/main/jniLibs build --release

# 2. Build the APK
cd android && ./gradlew assembleDebug
```

You need the Android SDK with platform 34. A phone or emulator on x86_64 needs
an `x86_64-linux-android` build too, because the app loads `libgamex_core.so`.

### Releases

Push a tag such as `v0.2.0-beta`. The GitHub Actions workflow builds the APK
and publishes a release. The channel comes from the tag name: `alpha`, `beta`,
`test` or `rc`, and anything else is a stable release.

Android NDK cross-compilation, for example with `cargo-ndk`:

```bash
cargo install cargo-ndk
rustup target add aarch64-linux-android
cargo ndk -t arm64-v8a -o app/src/main/jniLibs build --release -p gamex-core
```

`.cargo/config.toml` already sets the 16 KiB page alignment that Android 15+
needs.

## Script API

A mod is one Rhai script with `fn render()`:

```rhai
fn render() {
    hud.draw_rect(16.0, 16.0, 220.0, 64.0, 0xCC000000, 12.0);
    hud.draw_text(28.0, 40.0, "FPS " + telemetry.fps(), 0xFFFFFFFF, 18.0);
    hud.draw_text(28.0, 64.0, "Run " + timer.elapsed_ms() + " ms", 0xFF66CCFF, 14.0);
}
```

| Call | Meaning |
| --- | --- |
| `hud.draw_text(x, y, text, color, size)` | Draw text at the top-left corner |
| `hud.draw_rect(x, y, w, h, color, radius)` | Draw a rounded rectangle |
| `timer.start()` / `timer.reset()` / `timer.elapsed_ms()` | Run stopwatch |
| `telemetry.fps()` / `telemetry.battery()` / `telemetry.time()` | Read-only data |

`color` is `0xAARRGGBB`. There is no file, network, process, FFI or input API.

## Profiles

`profiles/*.json` names the game package and the widgets to show:

```json
{
  "schema_version": 1,
  "id": "subway_surfers_city",
  "package_name": "com.sybogames.subway.surfers.game",
  "display_name": "Subway Surfers City",
  "default_widgets": ["fps", "stopwatch", "device", "crosshair", "notes"]
}
```

## Not affiliated

GameX Launcher is not made by, endorsed by or connected with SYBO Games, Kiloo,
Supercell, Mojang, Roblox or any other game company. Game names and trademarks
belong to their owners.

## License

MIT. See [LICENSE](LICENSE).
