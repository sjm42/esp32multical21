# Repository Guidelines

## Project Structure & Module Organization
This repository contains Rust firmware for ESP32 + CC1101.

- `src/bin/esp32multical21.rs`: firmware entry point and task orchestration.
- `src/*.rs`: firmware modules (`apiserver`, `wifi`, `mqtt_sender`, `measure`, `ota`, etc.).
- `core/`: hardware-independent code (`wmbus`, `multical21`, `mqtt_discovery`, `broker`) with tests that run on the build host.
- `static/`: the web UI, compressed by `build.rs`. Its look and the password fields follow `esp32clock` and `esp32temp`.
- `.cargo/config.toml`: chip target, runner, and ESP-IDF build settings.
- `partitions.csv`, `sdkconfig.defaults`: flash layout and ESP-IDF defaults.
- Helper scripts: `flash_c3`, `flash_wroom32`, `flash_runner` (the Cargo runner), `make_ota_image_c3`, `make_ota_image_wroom32`, `make_ota_key`, `sign_if_keyed`, `sign_ota_image.py`, and `docker-build.sh`.
- `keys/`: optional OTA signing key pair. Never commit its contents or print the private key.

## Current Firmware Behavior
- The firmware supports both station mode and a fixed AP-mode recovery path.
- AP mode is requested by a short press of the board button and comes up as SSID `esp32multical21` on `10.42.42.1/24`.
- A long press of about 5 seconds performs factory reset; while held, the LED blinks, and once factory reset starts the LED stays on until reboot.
- In AP mode, the local HTTP config UI stays available, while meter reading, MQTT, and ESPHome API are disabled.
- In station mode, the radio can discover nearby meter IDs before a meter ID and key are configured. The HTTP API
  exposes the bounded list at admin-protected `GET /nearby`, and `/meters` serves the web UI tab.
- USB flashing uses the build's rollback-enabled bootloader via `flash_runner`, clears `otadata`, and preserves NVS.
- On boot the firmware reads `cfg_v3` and falls back to `cfg_v2` and `cfg`, which stay in place for a rollback. The field
  order of each is its storage format, so new settings need a new key and a conversion. The MQTT CA is under `mqtt_ca`.
- `GET /conf` leaves out the secrets in `SECRETS`. Only `GET /conf/secrets` returns them, and only once an admin token is set.
- OTA downloads verify HTTPS certificates by default. `insecure=true` on `POST /fw` skips this for one download through
  a per-connection hook in `src/ota.rs`, and MQTT uses the same hook when `mqtt_verify` is off. Keep
  `CONFIG_ESP_TLS_SKIP_SERVER_CERT_VERIFY` off, since it changes the default for both.
- With `keys/ota_public_key.der` present, `build.rs` embeds it and the firmware accepts only signed OTA images. The trailer
  format lives in `core/src/signature.rs` and `sign_ota_image.py`; keep them in step.
- Updates pause MQTT while the admin-protected live log remains available at `GET /log/live`.
- GPIO mappings are feature-gated in `src/bin/esp32multical21.rs`; current LED pins are `GPIO8` active-low on `esp32-c3` and `GPIO2` active-high on `esp-wroom-32`.

## Build, Test, and Development Commands
Run from repository root:

- `source ./env.sh && export WIFI_SSID WIFI_PASS` loads optional Wi-Fi defaults for native builds. The board helpers
  select the target, and HTTP listens on port 80.
- `cargo build`: debug build for configured target.
- `cargo build -r`: release build (size-optimized, LTO enabled).
- `cargo run -r -- --baud 921600`: build, flash, and open monitor via `espflash`.
- `cargo outdated --workspace --root-deps-only`: check whether direct manifest dependencies can be updated.
- `cargo outdated --workspace`: check the full dependency graph, including transitive crates.
- `cargo update --dry-run --verbose`: check lockfile updates without changing `Cargo.lock`.
- `./flash_c3`: shortcut for the default ESP32-C3 release flash flow.
- `./flash_wroom32`: build, flash, and monitor an ESP-WROOM-32 using the configured `esp` toolchain.
- `./make_ota_image_c3`: produce `firmware-c3.bin` for OTA/manual distribution.
- `./make_ota_image_wroom32`: produce `firmware-wroom32.bin` for OTA/manual distribution.
- `./docker-build.sh --c3`: Dockerized ESP32-C3 release build; add `--flash` to flash and monitor on Linux.
- `./docker-build.sh --wroom32`: Dockerized ESP-WROOM-32 release build; add `--flash` to flash and monitor on Linux.
- `./test_host`: run the `core/` and image-tool tests on the build host with the stable toolchain; no ESP32 needed.
- `cargo clippy --all-targets --all-features`: lint before submitting changes.

## Toolchain & ESP-IDF Compatibility
- The configured ESP-IDF version is `v6.1.1` in `.cargo/config.toml`. Both targets use `espidf_picolibc`.
- The published Rust stack is `esp-idf-sys` 0.39.1, `esp-idf-hal` 0.48.1, and `esp-idf-svc` 0.54.3.
- Native commands require `espup` and the exported `esp` toolchain. Docker builds use Espressif's all-target toolchain image.

## Dependency Update Notes
- Prefer ordinary semver-compatible updates through `cargo update`; avoid `[patch]` or dependency overrides unless fixing a concrete issue.
- Check direct dependencies separately from the full graph. Transitive crates can appear behind latest even when no direct manifest update is available.
- Axum pins the transitive `matchit` at `0.8.4`.
- Any change to the Rust ESP-IDF crate stack or ESP-IDF version should be validated on both `esp32-c3` and `esp-wroom-32`; run the Docker WROOM build when local Xtensa tooling is unavailable.

## Coding Style & Naming Conventions
- Rust edition is `2024`; the Espressif `esp` toolchain is selected by `rust-toolchain.toml`.
- Format with `cargo fmt` (configured in `rustfmt.toml`: max width 120, grouped imports).
- Keep modules/files `snake_case`; types/traits `CamelCase`; constants `SCREAMING_SNAKE_CASE`.
- Prefer small async functions and avoid large futures (Clippy threshold configured to 128 bytes).

## Testing Guidelines
Run `./test_host` for every change. Tests inside `src/` compile for the ESP32 and do not run on the build host, so put
new parsing and other pure logic in `core/`.
For firmware changes:

- Run `cargo check` and `cargo clippy --all-targets --all-features`.
- When dependency or toolchain changes may affect Xtensa, also run `./docker-build.sh --wroom32`.
- Validate on hardware when behavior touches radio, Wi-Fi, AP mode, button handling, LED behavior, OTA, MQTT, or ESPHome API.
- Add inline unit tests (`#[cfg(test)]`) next to new code in `core/`.

## Changelog Maintenance

- Update the **Unreleased** section in `CHANGELOG.md` in the same change as any meaningful update to firmware
  behavior, APIs, supported hardware, build or upgrade workflows, or user-facing documentation.
- Check the actual code and documentation diffs as well as the commit messages. Record what changed for users, and
  call out compatibility changes, required upgrade steps, and significant dependency or toolchain updates.
- Group routine `Cargo.lock` refreshes into a short summary. Use commit or comparison links where they help readers
  trace changes.
- When preparing a release, move the relevant **Unreleased** entries into a dated section using the firmware version
  from `Cargo.toml`. Keep the newest release first and leave **Unreleased** ready for the next change.

## Commit & Pull Request Guidelines
Recent history uses short, imperative messages (for example, `cargo update`, `Cleanup & refactoring`).

- Keep commit subjects concise and imperative; one logical change per commit.
- PRs should include: purpose, key technical changes, validation steps/commands, and hardware test notes.
- Link related issues and include API/UI screenshots only when endpoints or the web UI changed.
