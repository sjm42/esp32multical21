# Changelog

Firmware versions come from `Cargo.toml`, and dates come from the corresponding commits. The history starts with
the repository setup in September 2024. Routine `Cargo.lock` updates are summarized alongside the changes they
accompanied.

## Unreleased

## 2.2.0 — 2027-01-02

- The web UI has the look of `esp32temp` and `esp32clock`, including dark mode, with the settings grouped into cards.
- Password fields, the meter key, and the admin token have a button that shows their content. Saved ones are fetched
  only when asked for, from the new `GET /conf/secrets`, which needs an admin token to be set.
- MQTT has settings for a username and password, `mqtt_username` and `mqtt_password`. A login in the broker URL moves to
  them. The URL is therefore no longer a secret: `GET /conf` returns it, and `mqtt_password_set` replaces `mqtt_url_set`.
- MQTT over TLS can check the broker against a saved private CA or self-signed certificate (`mqtt_ca`), or skip the check
  (`mqtt_verify`). Before, it accepted only publicly trusted certificates.
- The Overview and `GET /status` tell whether MQTT is connected. The status also has the device ID, firmware version,
  hardware, and OTA slot, and `admin` tells whether the token sent with the request is valid.
- Settings are saved in a new format. Those of older firmware carry over, and stay in place for a return to it. Changes
  made with this version are then lost, such as a new Wi-Fi password.
- The page is a static file now, and the askama dependency is gone.
- Removed the `libc` pin. `esp-idf-sys` 0.39.1 builds with the current version, 0.2.192.

## 2.1.2 — 2027-01-01

- Updated dependencies, including the ESP-IDF Rust crates (`esp-idf-svc` 0.54.3) and jiff 1.2.

## 2.1.1 — 2026-12-31

- Refreshed the dependency lockfile after 2.1.0, including `hyper-util`, `thiserror`, `syn`, and the `wasm-bindgen`
  family. [Changes since 2.1.0](https://github.com/sjm42/esp32multical21/compare/e369960...655ad64)
- Clarified native build defaults, initial setup, nearby-meter discovery, MQTT publishing, and OTA requirements
  in the [README](README.md).
- The build needs no git checkout, and no longer runs `git` for values that the firmware never used.
- Replaced the unmaintained date and time library chrono with jiff. The readings look the same as before.

## 2.1.0 — 2026-12-28

### Meter discovery and web UI

- Added a live **Meters** tab. It shows the configured meter with its decoded reading and tracks up to 20 meters
  heard since boot. Cards show the meter ID, signal strength, last-heard time, and packet count. The radio checks
  each telegram's CRC before adding it to the list and can discover meters in station mode before an ID and key
  are set. **Use this** copies a discovered ID into Settings. [Meter discovery](https://github.com/sjm42/esp32multical21/commit/438f443)
- Gave **Overview**, **Meters**, **Settings**, **Maintenance**, and **Log** their own addresses for bookmarks, reloads,
  and browser navigation. The admin token survives reloads in the same browser tab. **Lock** clears it. The settings
  form stays disabled until the saved settings have loaded. [Web UI changes](https://github.com/sjm42/esp32multical21/commit/47db6d2)
- Made `/meters` the address of the Meters tab and exposed the admin-protected JSON list at `GET /nearby`. The README
  documents the tabs, nearby-meter setup, and polling intervals. [API and documentation](https://github.com/sjm42/esp32multical21/compare/8a56976...e369960)
- Reduced routine radio, decoder, and ESPHome log noise while keeping a per-packet summary with signal strength.
  [Logging changes](https://github.com/sjm42/esp32multical21/commit/438f443)

## 2.0.1 — 2026-12-28

- Replaced the browser-tab icon with a water-drop SVG. Both `/logo.svg` and `/favicon.ico` serve the new icon.
  [Changes in 2.0.1](https://github.com/sjm42/esp32multical21/compare/bd788de...8a56976)

## 2.0.0 — 2026-12-28

### Meter telemetry compatibility

- Corrected `info_codes` to report the meter's 16-bit status field in compact and long telegrams. The 1.x value
  came from the frame's format signature and was commonly `97`. Update automations that depend on the old value.
  [Meter decoding changes](https://github.com/sjm42/esp32multical21/commit/47382d6)
- Added `dry`, `reverse_flow`, `leak`, and `burst` to the HTTP and MQTT readings and the web UI. Home Assistant MQTT
  discovery and the ESPHome native API expose the alarms as binary sensors. The README documents the status bits and
  updated payloads. [Alarm telemetry and documentation](https://github.com/sjm42/esp32multical21/commit/47382d6)

### OTA and upgrade

- Added optional signed OTA for browser uploads and URL downloads. Builds with an embedded public key verify the
  signature before activating the image. Builds without a key continue to accept unsigned images. The image helpers
  append a signature trailer compatible with 1.x OTA. [OTA signing](https://github.com/sjm42/esp32multical21/commit/a0a50ee)
- Devices running 1.9.0 or 1.10.0 can install 2.0 over the air and keep their settings. If your last USB
  flash used helpers older than 1.10.0, flash once with the current helpers to install the rollback-enabled bootloader.
  The README also covers key rotation, key loss, and returning to unsigned images. [Upgrade to 2.0](README.md#upgrade-to-20) · [Signed updates](README.md#signed-updates)

### Development

- Moved wMBus and Multical 21 parsing and MQTT discovery into the hardware-independent `core` crate. Added `./test_host`
  for Rust core tests and Python image-tool tests. A GitHub Actions workflow for host tests and both board builds was
  added during development and removed at the 2.0.0 release. [Development history](https://github.com/sjm42/esp32multical21/compare/eb90ee3...bd788de)

## 1.10.0 — 2026-12-28

- Added an opt-in `insecure=true` form field on `POST /fw` and a matching **Skip TLS certificate verification** control.
  Verification stays on by default. The opt-out applies to one OTA download, leaves MQTT certificate verification
  intact, and lets that download proceed without a synchronized clock. The README covers the trade-off and the private
  CA option. [HTTPS OTA changes](https://github.com/sjm42/esp32multical21/commit/dee700c)
- Added `flash_runner` for native and Docker USB flashing. It explicitly passes the build's rollback-enabled
  bootloader to `espflash`, clears `otadata`, and preserves NVS. Reduced Wi-Fi memory use and OTA worker stack allocation
  to leave more room for HTTPS. The upgrade instructions explain how to identify the project bootloader.
  [Changes in 1.10.0](https://github.com/sjm42/esp32multical21/compare/6a70080...eb90ee3)

## 1.9.0 — 2026-12-27

### Setup and diagnostics

- Added token-protected administration for settings, firmware updates, factory reset, and logs. First-time token
  enrollment takes place in recovery AP mode. Settings responses omit saved secrets, and blank credential fields
  preserve their values. Web factory reset changed from `GET` to `POST`.
- Introduced `cfg_v2` in NVS and kept `cfg` readable for migration and available to the previous OTA slot.
- Added `GET /status` and dashboard indicators for Wi-Fi RSSI and the strength and age of the last decoded wMBus
  reading. Added recent and streaming logs at `GET /log` and `GET /log/live`.

### Connectivity and firmware updates

- Added optional Home Assistant MQTT discovery for water usage, temperatures, and uptime, with device availability.
  MQTT over TLS verifies the broker with the public CA bundle after time sync.
- Replaced the gateway ping watchdog with Wi-Fi reconnect backoff. HTTP becomes available once the device has an
  address, and SNTP runs in the background.
- Added browser image uploads and verified HTTPS URL downloads, including support for a private CA. OTA validates
  the target chip, project, and version, writes to the inactive slot on a worker thread, and pauses MQTT to free
  memory. Status and logs stay available during the update.
- Enabled bootloader rollback and delayed image confirmation until networking and the HTTP listener are up. The
  per-board image helpers check that the binary fits both 1,984 KiB OTA slots, with host tests for the size checker.

### Builds and documentation

- Moved both targets to ESP-IDF 6.1.1 with Picolibc and pinned `libc` to `0.2.191` for compatibility with the Rust
  ESP-IDF bindings. The README and contributor notes gained setup, USB upgrade, settings retention, HTTP API,
  Home Assistant, and logging instructions. [Changes in 1.9.0](https://github.com/sjm42/esp32multical21/compare/7c57880...6a70080)

## 1.8.0 — 2026-10-11

- Moved from ESP-IDF 5.5.4 to 6.1 and added Espressif's managed MQTT component for both boards. Later lockfile updates
  in the 1.8.0 series moved `esp-idf-sys`, `esp-idf-hal`, and `esp-idf-svc` to `0.39.0`, `0.48.0`, and `0.54.2`,
  respectively. [ESP-IDF upgrade](https://github.com/sjm42/esp32multical21/commit/7c57880) · [Rust bindings](https://github.com/sjm42/esp32multical21/compare/7c57880...b078d46)

## 1.7.0 — 2026-10-11

- Added bounded reads and checked lengths across radio, wMBus, meter settings, and ESPHome frame parsing. Startup
  failures are logged before reboot. HTTP settings and OTA handlers return structured errors and send success
  responses before scheduling a reboot. Brought the browser's firmware URL validation into line with the HTTP-only
  updater at the time. [Changes in 1.7.0](https://github.com/sjm42/esp32multical21/compare/ab60208...2804afb)

## 1.6.4–1.6.5 — 2026-08-29

- Standardized native builds on the Espressif `esp` Rust toolchain for both boards and switched Docker to
  Espressif's all-target image. Updated the WROOM-32 scripts and installation guide accordingly.
- Added inline progress and error messages to settings and firmware update forms, including confirmation before an
  update. HTTPS URLs were briefly supported during 1.6.4. The updater became HTTP-only again in 1.6.5, and verified
  HTTPS returned in 1.9.0.
- Relaxed several Cargo version requirements. Subsequent 1.6.5 lockfile updates picked up `esp-idf-sys` `0.38.1`,
  `esp-idf-hal` `0.47.0`, and `esp-idf-svc` `0.53.0`. [August changes](https://github.com/sjm42/esp32multical21/compare/3578617...ab60208) · [September bindings](https://github.com/sjm42/esp32multical21/compare/ab60208...df823be)

## 1.6.3 — 2026-07-28

- Bumped the firmware version after routine dependency refreshes, including Tokio 1.53.
  [Changes through the 1.6.3 bump](https://github.com/sjm42/esp32multical21/compare/c951e1a...3578617)

## 1.6.2 — 2026-05-26

- Gave recovery AP mode its own task loop with Wi-Fi, HTTP, and button handling. The LED stays on in AP mode after
  releasing the button. Docker now forwards settings from `env.sh` to the container.
- Documented the AP task layout. The June documentation update also recorded how to check direct and transitive Cargo
  dependencies and validate ESP-IDF updates on both boards. [Firmware changes](https://github.com/sjm42/esp32multical21/commit/8c1fa60) · [June documentation](https://github.com/sjm42/esp32multical21/commit/c951e1a)

## 1.6.1 — 2026-05-25

- Added ESP-WROOM-32 to the Docker build, flash, and monitor helper with `--wroom32`. Added `ESP_PORT` for selecting
  the serial device. The README expanded its Linux Docker and native Xtensa setup instructions and documented
  the ESP-IDF 5.5.4 compatibility requirements at the time.
- Updated Askama to 0.16 and the AES and CTR dependencies to 0.9 and 0.10. [Changes in 1.6.1](https://github.com/sjm42/esp32multical21/commit/5a4a1b9)

## 1.6.0 — 2026-04-26

- Updated Tokio to 1.52 and checked in ESP-IDF component lockfiles for ESP32-C3 and ESP-WROOM-32. Updated the build
  and dependency guidance to match. [Version bump and component lockfiles](https://github.com/sjm42/esp32multical21/compare/23890f7...1d2f678)

## 1.5.0 — 2026-04-03

- Added one-shot recovery AP mode. A short press of the board button reboots into the open `esp32multical21`
  network at `10.42.42.1` for local HTTP setup. Meter reading, MQTT, and ESPHome are disabled in AP mode. A long
  press of about five seconds still performs a factory reset.
- Added board-specific LED behavior for valid readings, button holds, factory reset, and recovery AP mode. Documented
  both boards' LED pins and how to enter recovery mode. [Recovery and LED changes](https://github.com/sjm42/esp32multical21/commit/ea0a925)
- Later in April, added `esp32multical21.local` via mDNS and set the DHCP hostname. Improved Wi-Fi compatibility with
  mixed WPA2/WPA3 networks, logged disconnect reasons, and applied the initial IP acquisition timeout to the IP wait.
- Introduced the ESP32-C3 Docker build helper with Clippy and optional USB flashing and monitoring. The README
  gained Docker and mDNS setup instructions. [April networking and Docker changes](https://github.com/sjm42/esp32multical21/compare/ea0a925...ceaa48e)

## 1.4.5–1.4.8 — 2026-03-14 to 2026-03-28

- **1.4.5** moved to ESP-IDF 5.5.3 with the `esp-idf-sys` 0.37, `esp-idf-hal` 0.46, and `esp-idf-svc` 0.52 lines.
  Moved initial time synchronization into Wi-Fi startup and switched NVS settings access to the blob API.
- **1.4.6** disabled Wi-Fi modem power saving. **1.4.7** compressed and embedded the web UI's static assets at build
  time. The README documented the gzip asset routes and the HTTP-only OTA workflow at the time.
- **1.4.8** bumped ESP-IDF to 5.5.4. [March changes](https://github.com/sjm42/esp32multical21/compare/b3764d5...519b026)

## 1.4.0–1.4.4 — 2026-02-20 to 2026-02-21

- **1.4.0** added the optional plaintext ESPHome native API on port 6053 and fixed the HTTP port at 80. Aligned HTTP,
  MQTT, and ESPHome telemetry around total and month-start volume in liters and cubic meters, and documented the
  new field names. The MQTT client ID became `esp32multical21_` followed by the device MAC address.
- **1.4.2** made CC1101 reception more reliable by polling for the receive FIFO threshold and improved ESPHome
  idle handling. **1.4.3** added a responsive web layout and included meter and UI screenshots in the README.
- **1.4.4** added explicit ESP-WROOM-32 board support alongside ESP32-C3, with separate GPIO mappings and flash and OTA
  image helpers for each board. The README expanded the pinouts, toolchain setup, and API examples.
  [February changes](https://github.com/sjm42/esp32multical21/compare/abcf98f...76f0d1c)

## 1.1.0–1.3.0 — 2026-02-19 to 2026-02-20

- **1.1.0** rewrote the radio driver using the `cc1101` crate, introduced typed firmware errors, and set the default
  MQTT prefix to `watermeter`. Added `AGENTS.md` with repository and build guidance.
- **1.2.0** added WPA2-Enterprise and open Wi-Fi, applied configured DNS servers to static IPv4, and introduced
  structured JSON responses for reading, saving, and resetting settings. **1.3.0** refreshed dependencies and bumped
  the firmware version. [Changes from 1.1.0 through 1.3.0](https://github.com/sjm42/esp32multical21/compare/7273e87...abcf98f)

## 0.1.0–1.0.2 — 2026-02-17 to 2026-02-18

- **0.1.0** introduced working ESP32-C3 firmware on ESP-IDF 5.4.3 and Rust 2024. It received Multical 21 wMBus C1
  telegrams through the CC1101, exposed readings over HTTP and MQTT, stored settings in NVS, and included an
  Askama configuration page, two OTA slots, and HTTP OTA. The first README described the hardware, architecture,
  API, and protocol.
- **0.1.1** made MQTT retain meter readings. **1.0.0** added an OTA image build helper and stripped release builds to
  reduce their size. Generated binaries were subsequently removed from Git and ignored.
- **1.0.2** unified the meter JSON used by HTTP and MQTT, added Unix and formatted UTC timestamps, and improved radio
  watchdog handling. The README updated the response examples, units, and polling intervals.
  [First firmware and follow-up changes](https://github.com/sjm42/esp32multical21/compare/d3a718c...7273e87)

## Project setup — 2024-09 to 2026-02

- Started with an MIT license and a Rust 2021 Cargo manifest at `0.0.1`. Added the CC1101 dependency and tracked Cargo
  updates before the first firmware sources were committed, including Axum 0.8, Askama 0.15, and Tokio 1.49.
  [Initial commit](https://github.com/sjm42/esp32multical21/commit/ff16318) · [Early dependency history](https://github.com/sjm42/esp32multical21/compare/ff16318...d3a718c)
