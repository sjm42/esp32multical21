# ESP32 Multical21

A Rust embedded firmware for ESP32-C3 and ESP32-WROOM32 that receives encrypted wireless M-Bus (wMBus)
telegrams from Kamstrup Multical 21 water meters via a CC1101 sub-GHz RF module.
Decoded meter readings are exposed through a web UI, REST API, MQTT, and optional ESPHome native API.
The firmware also provides a fixed AP-mode recovery/configuration path for local setup from a phone.

Runs on Tokio async runtime on top of FreeRTOS.

Firmware changes and upgrade milestones are recorded in the [changelog](CHANGELOG.md).

![Kamstrup Multical 21 meter](images/multical-21.png)

## Web UI

The **Overview** tab shows the current meter reading, station Wi-Fi RSSI, the wMBus RSSI and age of the last
successfully decoded reading from the configured meter, and whether MQTT is connected. Unlock with your admin token to
open the other tabs:

- **Meters**: your meter and the other meters nearby, updated live
- **Settings**: Wi-Fi, meter, MQTT, and ESPHome settings
- **Maintenance**: firmware update and factory reset
- **Log**: the live log

Each tab has its own address. The browser keeps the token through reloads until you close its tab or select **Lock**.

The eye button in a password field shows its content. Saved passwords and the meter key appear as dots, and the browser
fetches them only when you press the eye.

The page follows the light or dark mode of the browser and looks like those of `esp32temp` and `esp32clock`. `build.rs`
compresses the files in `static/` and embeds them in the firmware so the device can serve them with
`Content-Encoding: gzip`.

## Hardware

### Components

- **ESP32-C3** (RISC-V)
- **ESP-WROOM-32** (Xtensa ESP32)
- **CC1101** sub-GHz RF transceiver module (configured to 868.950 MHz, 2-FSK)

### Pinout (ESP32-C3 build, feature `esp32-c3`)

| Pin    | Function                             |
|--------|--------------------------------------|
| GPIO4  | SPI SCK                              |
| GPIO5  | SPI MISO                             |
| GPIO6  | SPI MOSI                             |
| GPIO7  | SPI CS (CC1101)                      |
| GPIO10 | CC1101 GDO0                          |
| GPIO8  | Onboard LED (active low)             |
| GPIO9  | Factory settings button (active low) |

### Pinout (ESP-WROOM-32 build, feature `esp-wroom-32`)

| Pin    | Function                             |
|--------|--------------------------------------|
| GPIO18 | SPI SCK                              |
| GPIO19 | SPI MISO                             |
| GPIO23 | SPI MOSI                             |
| GPIO5  | SPI CS (CC1101)                      |
| GPIO4  | CC1101 GDO0                          |
| GPIO2  | Onboard LED (active high)            |
| GPIO0  | Factory settings button (active low) |

The CC1101 receives wMBus C1 telegrams at 868.949708 MHz with 2-FSK modulation and sync word `0x543D`.
The firmware polls `GDO0`. With `IOCFG0=0x01` and `FIFOTHR=0x01`, it rises when the RX FIFO reaches its threshold.
The firmware then reads the packet and validates the sync bytes.

## Building & Flashing

### Upgrade to 2.2

Update from 2.x [over the air](#ota-firmware-update). The settings carry over and are saved in a new format from then on.
A return to 2.1 finds them as they were before the update. Scripts that read `mqtt_url_set` from `GET /conf` need
`mqtt_url` or `mqtt_password_set` instead.

### Upgrade to 2.0

Version 2.0 corrects `info_codes` and adds alarm flags. Update any automation that uses `info_codes`, as described
under [Meter Reading Response](#meter-reading-response). Devices running 1.9.0 or 1.10.0 can install 2.0
[over the air](#ota-firmware-update) and keep their settings.

If you last flashed over USB with a version before 1.10.0, do it once more with `./flash_c3` or `./flash_wroom32` to
install this project's rollback-enabled bootloader. Since 1.10.0, the helpers pass the build's `bootloader.bin`
explicitly. The bootloader bundled with `espflash` 4.7.0 reports `v6.1-829-g9a97f6c54ec`. The project's bootloader
reports `ESP-IDF v6.1.1`.

The flash helpers write the firmware and existing partition table, clear `otadata` to reset slot selection, and
preserve the separate NVS settings partition.

The firmware loads settings from `cfg_v3`, or converts those of 2.x in `cfg_v2` or of 1.x in `cfg`.
If you have yet to set an admin token, briefly press BOOT after flashing, open the
[setup access point](#ap-mode-recovery--local-setup), and save a token. Leave credential fields blank in the form
to keep their current values.

### Docker Build and Flash (no local Rust required)

This is the shortest setup path. Install [Docker Engine](https://docs.docker.com/engine/install/) on a Linux host,
then run the helper from the repository root. It creates the appropriate official `espressif/idf-rust` builder
image for the selected board; do not change Cargo features manually.

```bash
# ESP32-C3 (the default board)
./docker-build.sh --c3                 # build only
./docker-build.sh --c3 --flash         # build, flash, and monitor

# ESP-WROOM-32 / original Xtensa ESP32
./docker-build.sh --wroom32            # build only
./docker-build.sh --wroom32 --flash    # build, flash, and monitor
```

Flashing from the container is supported on Linux. The helper passes a host serial device through to Docker and
defaults to `/dev/ttyACM0`. Specify another device when needed:

```bash
ESP_PORT=/dev/ttyUSB0 ./docker-build.sh --wroom32 --flash
ESP_PORT=/dev/ttyUSB0 ./docker-build.sh --wroom32 --monitor
```

The serial device must exist on the host, and the current user must be able to run Docker. This direct `--device`
serial passthrough path is not supported by this helper on Docker Desktop for macOS or Windows; building still works,
but flashing requires a Linux Docker host or separately configured USB/serial forwarding.

The build caches Cargo downloads in the named Docker volume `esp32-cargo-cache`. ESP-IDF-managed tools remain in
the ignored workspace directory `.embuild/`. If present, `docker-build.sh` sources `env.sh` and passes
`WIFI_SSID` and `WIFI_PASS` into the build container. The Docker image otherwise defaults to `WIFI_SSID=internet`
and an empty `WIFI_PASS`.

### Native Toolchain Setup (Debian/Ubuntu)

Use this path to run `flash_c3`, `flash_wroom32`, or the OTA-image scripts directly on the host. Installation
details for other operating systems are available in the official
[Rust on ESP Book](https://docs.espressif.com/projects/rust/book/getting-started/toolchain.html).

Install host packages and Rust using `rustup`:

```bash
sudo apt-get update
sudo apt-get install -y build-essential curl git cmake ninja-build clang libclang-dev \
    libssl-dev libudev-dev pkg-config python3 python3-venv

curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
. "$HOME/.cargo/env"

cargo install --locked espup
espup install --targets esp32,esp32c3
. "$HOME/export-esp.sh"       # repeat in each new shell, or add it to shell startup
cargo install --locked espflash cargo-espflash ldproxy

./flash_c3
./make_ota_image_c3
./flash_wroom32
./make_ota_image_wroom32
```

### ESP-IDF Version Compatibility

The firmware builds against ESP-IDF `v6.1.1`. Both targets use `espidf_picolibc` to match ESP-IDF's C library.
The Rust bindings are `esp-idf-sys` `0.39.1`, `esp-idf-hal` `0.48.1`, and `esp-idf-svc` `0.54.3`.

### Dependency Maintenance

Dependency checks should keep both the direct manifest requirements and the locked transitive graph in view:

```bash
cargo outdated --workspace --root-deps-only
cargo outdated --workspace
cargo update --dry-run --verbose
```

Axum currently requires `matchit` `0.8.4`. To refresh ESP-IDF managed components, regenerate `components_esp32.lock`
and `components_esp32c3.lock`.

### Utility Scripts

If you use an `env.sh` file for native builds, load and export the Wi-Fi defaults before running the helpers:

```bash
. ./env.sh
export WIFI_SSID WIFI_PASS
```

The repository provides hardware-specific helpers:

```bash
./flash_c3                             # Build+flash+monitor for ESP32-C3
./flash_wroom32                        # Build+flash+monitor for ESP-WROOM-32

./make_ota_image_c3                    # Build release OTA image -> firmware-c3.bin
./make_ota_image_wroom32               # Build release OTA image -> firmware-wroom32.bin
```

Run `./test_host` to test the hardware-independent Rust code and Python image tools with the stable Rust toolchain
and Python 3.

## Configuration

Device configuration is persisted in NVS (Non-Volatile Storage) as a Postcard-serialized blob with CRC-32 integrity
checking under key `cfg_v3`, and the MQTT CA certificate under `mqtt_ca`. The firmware reads settings in the previous
formats and leaves that copy in place. After a return to older firmware, the settings are as they were before the
update. An erased board starts with defaults.

| Parameter        | Description                           | Default                  |
|------------------|---------------------------------------|--------------------------|
| `wifi_ssid`      | Wi-Fi SSID                            | `WIFI_SSID` or `internet` |
| `wifi_pass`      | Wi-Fi password                        | `WIFI_PASS` or empty     |
| `wifi_wpa2ent`   | Use WPA2-Enterprise auth              | false                    |
| `wifi_username`  | WPA2-Enterprise username/identity     | (empty)                  |
| `v4dhcp`         | Use DHCP                              | true                     |
| `v4addr`         | Static IPv4 address                   | 0.0.0.0                  |
| `v4mask`         | Subnet mask bits (0-30)               | 0                        |
| `v4gw`           | Gateway                               | 0.0.0.0                  |
| `dns1`/`dns2`    | DNS servers                           | 0.0.0.0                  |
| `esphome_enable` | Enable ESPHome native API listener    | false                    |
| `mqtt_enable`    | Enable MQTT publishing                | false                    |
| `mqtt_discovery` | Publish Home Assistant discovery      | false                    |
| `mqtt_url`       | MQTT broker URL, `mqtt://` or `mqtts://` | `mqtt://mqtt.local:1883` |
| `mqtt_topic`     | MQTT topic prefix                     | `watermeter`             |
| `mqtt_username`  | MQTT username, optional               | (empty)                  |
| `mqtt_password`  | MQTT password, optional               | (empty)                  |
| `mqtt_verify`    | Check the broker's TLS certificate    | true                     |
| `mqtt_ca`        | Private CA or self-signed certificate of the broker, PEM | (empty) |
| `meter_id`       | Target meter serial (8 hex chars)     | (empty)                  |
| `meter_key`      | AES-128 decryption key (32 hex chars) | (empty)                  |

For first-time setup, briefly press BOOT, join `esp32multical21`, and open `http://10.42.42.1/`. Choose an admin
token of 16 to 128 printable ASCII characters without spaces, enter your settings, and save. The board reboots
into station mode. Use the same token to unlock administration at `http://<device-ip>/` or on the setup network.
Select **Open network, no password** to remove a saved Wi-Fi password. Empty the field to remove a saved meter key or
MQTT password. The admin interface uses plain HTTP, and the eye buttons send saved passwords over it, so use it on a
trusted network.

To find your meter, connect the board to Wi-Fi in station mode, unlock administration, and open **Meters**. The tab
shows the configured meter with its reading and refreshes the list of heard meters every three seconds while the tab
is visible. The radio tracks up to 20 meter IDs and drops the least recently heard entry when a new one arrives and
the list is full. Discovery works before you save a meter ID and key. Select **Use this** to copy an ID to Settings,
then enter that meter's key and save.

Environment variables `WIFI_SSID` and `WIFI_PASS` provide build-time defaults.

## AP Mode Recovery / Local Setup

The firmware includes a fixed AP mode intended for local reconfiguration when the normal station-mode WiFi
credentials are not usable.

- AP SSID: `esp32multical21`
- AP IP address: `10.42.42.1/24`
- Web UI: `http://10.42.42.1/`
- The AP is open (no password)

AP mode is entered by a short press of the board button (`GPIO9` on ESP32-C3, `GPIO0` on ESP32-WROOM-32).
The button request is stored in NVS as a one-shot boot flag and the firmware reboots into AP mode.
On the next normal reboot, AP mode is not retained unless requested again.

In AP mode, the local HTTP configuration UI stays available, but meter reading, MQTT publishing, and ESPHome
native API are disabled.

## LED Behavior

- Normal boot: LED is turned off at async startup
- Valid meter reading: LED turns on for 2 seconds
- Button held down: LED blinks while the button remains pressed
- AP mode: LED stays on continuously
- Factory reset trigger reached: LED stays on until reboot

## Home Assistant integration via MQTT

Set the MQTT broker URL and enable **MQTT enabled** and **Home Assistant MQTT discovery** in Settings. Home
Assistant's MQTT integration can then discover total water usage, the month-start reading, water and ambient
temperatures, uptime, and binary sensors for the leak, burst, dry, and reverse-flow alarms. Use a distinct MQTT topic
prefix for each board sharing a broker. Leaving discovery off avoids duplicate entities when using the ESPHome
integration for the same board.

## HTTP API

Axum serves the UI and API on port 80, including in AP mode. Send `Authorization: Bearer <token>` for
administration. During first-time AP setup, `GET /conf` and `POST /conf` also work before the token is set.
Include `admin_token` in the first settings submission.

| Method | Path | Purpose | Admin |
|--------|------|---------|-------|
| GET | `/`, `/meters`, `/settings`, `/maintenance`, `/live-log` | Web UI, one address for each tab | |
| GET | `/uptime` | Uptime in seconds | |
| GET | `/status` | Firmware, Wi-Fi RSSI, last valid wMBus RSSI and age, MQTT state, and whether the token is valid (`admin`) | |
| GET | `/meter` | Last decoded reading | |
| GET | `/nearby` | Configured meter's reading and up to 20 heard meters, with signal strength | Yes |
| GET | `/conf` | Settings with secrets omitted | Yes |
| GET | `/conf/secrets` | Wi-Fi password, MQTT password, and meter key, once an admin token has been set | Yes |
| POST | `/conf` | Save JSON settings and reboot | Yes |
| GET | `/log` | Recent firmware log | Yes |
| GET | `/log/live` | Recent log followed by new lines as they arrive | Yes |
| POST | `/reset_conf` | Restore defaults and reboot | Yes |
| POST | `/fw` | Download firmware from form field `url`, with optional HTTPS trust from `ca_pem`, or `insecure=true` to accept any certificate | Yes |
| POST | `/fw/upload` | Write a firmware image supplied as the raw request body | Yes |

`POST /conf` takes all settings. An empty `wifi_pass`, `mqtt_password`, or `meter_key` keeps the saved one, and
`clear_wifi_pass`, `clear_mqtt_password`, or `clear_meter_key` set to `true` removes it. The MQTT password is also
removed if the broker's host changes and the request has no new password.

### Meter Reading Response

```json
{
  "total_l": 362705,
  "month_start_l": 360093,
  "total_m3": 362.705,
  "month_start_m3": 360.093,
  "flow_temp": 1,
  "ambient_temp": 10,
  "info_codes": 0,
  "dry": false,
  "reverse_flow": false,
  "leak": false,
  "burst": false,
  "timestamp": 1771439618,
  "timestamp_s": "2026-02-18T18:33:38Z"
}
```

`info_codes` is the meter's raw 16-bit status, and the four flags are its alarms:

| Field          | Bit | Meaning                                                                    |
|----------------|-----|----------------------------------------------------------------------------|
| `dry`          | 0   | There is no water in the meter                                             |
| `reverse_flow` | 1   | Water flows through the meter backwards                                    |
| `leak`         | 2   | Water has not stopped flowing for one continuous hour in the last 24 hours |
| `burst`        | 3   | The flow has been high for half an hour                                    |

Bits 4-15 hold a 3-bit duration for each alarm. Version 1.x reported part of the frame's format signature as
`info_codes`, usually a constant such as 97. Update any automation that uses that number.

The web UI polls `/meter` every 30 seconds, `/status` every 10 seconds, and `/nearby` every 3 seconds while the
**Meters** tab is open and visible.

## OTA Firmware Update

Use `./make_ota_image_c3` or `./make_ota_image_wroom32` to create an image and check that it fits both 1,984 KiB
OTA slots. In the **Maintenance** tab, upload the binary or enter its HTTP(S) URL. The device checks the image's chip
and project and requires a version equal to or newer than the running firmware before writing to the inactive slot.
MQTT pauses to free memory during the update and resumes if the update fails. The status and both log endpoints
stay available during the update.

For HTTPS, the device verifies the server certificate using its public CA bundle by default. If you run a local
server with your own CA, paste its PEM certificate under **Private CA** to use it in place of the public bundle for that
download. The device clock must be synchronized for verified HTTPS downloads.
Use an image upload from the browser when the device is offline in the recovery network.

For a development server with a self-signed or otherwise unverifiable certificate, select **Skip the TLS
certificate check**. The device then accepts any certificate for that one download and does not need a synchronized
clock. The choice is not saved, and MQTT has its own setting for this.

> **Warning:** Without verification, HTTPS protects the download no better than plain HTTP against someone who can
> intercept the connection. The chip, project, and version checks do not prove where an image came from. Use
> [signed updates](#signed-updates), or use this option only on a network you trust.

After the [USB bootloader upgrade](#upgrade-to-20), the firmware confirms an OTA image once the network and HTTP
listener come up. If it restarts before confirmation, the bootloader returns to the previous image.

### Signed updates

Signing is optional. The signing tools use the `openssl` command. Once the running firmware contains your public
key, it accepts only OTA images signed with your private key, including browser uploads and downloads over HTTP or
HTTPS.

1. Run `./make_ota_key` once. It creates `keys/ota_signing_key.pem` and `keys/ota_public_key.der`, which Git ignores.
2. Back up the private key somewhere safe. If you lose it, you need USB flashing to install new firmware.
3. Run `./make_ota_image_c3` or `./make_ota_image_wroom32`. The build embeds the public key and the script signs the
   image.
4. Install the image over OTA or USB-flash the keyed build with `./flash_c3` or `./flash_wroom32`. The Overview
   then shows that the OTA signature is required.

To keep the private key elsewhere, move it and set `OTA_SIGNING_KEY` to its path when making images. Signed images also
install on firmware without a key, including 1.x.

The signature is ECDSA P-256 over the SHA-256 of the image, in an 80-byte trailer. The device checks it after
writing the inactive slot and before selecting it, and erases the start of a rejected image. USB flashing does not check
signatures.

#### Going back to unsigned images

The requirement is part of the firmware, so there is no switch for it in the web UI. Anyone who captured the admin
token could otherwise turn it off. To remove it, install a build without a key. The device must accept that build one
last time, so sign it with the current key or flash it over USB.

Over the air, for an ESP32-C3:

```bash
mkdir -p ~/old-ota-key
mv keys/ota_signing_key.pem keys/ota_public_key.der ~/old-ota-key/
./make_ota_image_c3                    # Reports "Unsigned image", and the build contains no key
python3 sign_ota_image.py firmware-c3.bin ~/old-ota-key/ota_signing_key.pem ~/old-ota-key/ota_public_key.der
```

Install `firmware-c3.bin` in the **Maintenance** tab as usual. For an ESP-WROOM-32, use `./make_ota_image_wroom32` and
`firmware-wroom32.bin`. The Overview then shows that the OTA signature is not required, and later images need none.
Keep the old key until every device that requires it has been updated.

If you lost the private key, move the public key out of `keys/` and run `./flash_c3` or `./flash_wroom32`. USB
flashing keeps your settings.

To switch to a new key, first go back to unsigned images as above. Then run `./make_ota_key`, make a new image, and
install it.

### Live log

Unlock administration, open the **Log** tab, and select **Start live log**, or follow it from a terminal.

```bash
curl --no-buffer -H "Authorization: Bearer $TOKEN" http://esp32multical21.local/log/live
```

One live reader can connect at a time for up to four minutes. The stream starts with up to 6 KiB of recent
firmware and ESP-IDF logs. It ends on reboot, and the next connection starts from the new runtime's log. Panic
output goes to serial.

### Partition Table

```
nvs,      data, nvs,   0x9000,  0x4000   (16 KB)
otadata,  data, ota,   0xd000,  0x2000   (8 KB)
phy_init, data, phy,   0xf000,  0x1000   (4 KB)
ota_0,    app,  ota_0, ,        1984K
ota_1,    app,  ota_1, ,        1984K
```

## mDNS

After WiFi connects the device registers itself in mDNS as `esp32multical21.local` and
announces an `_http._tcp` service on port 80.
The device is then reachable at `http://esp32multical21.local/` on the local network
without knowing its IP address.

The same hostname is also sent in DHCP requests so most routers assign a named lease.

## Watchdogs & Recovery

- **Reset / setup button**:
  - Short press: reboot into AP mode for local manual configuration
  - Long press: hold for about 5 seconds to factory-reset configuration and reboot
  - While held, the LED blinks; once factory reset starts, the LED stays on until reboot
  - Button GPIO is `GPIO9` on ESP32-C3 and `GPIO0` on ESP32-WROOM-32
- **Wi-Fi recovery**: Association and address acquisition retry with backoff. HTTP is available once the device has an address.
- **Time sync**: SNTP runs in the background. The wMBus signal age uses elapsed time from reception.
- **Radio watchdog**: If no packet is received for 10 minutes, the CC1101 is reinitialized
- **OTA rollback**: If new firmware fails to mark itself valid, the bootloader reverts to the previous slot

## Build Configuration

- **Rust edition**: 2024 (Espressif `esp` toolchain)
- **Hardware features**:
    - `esp32-c3` (default)
    - `esp-wroom-32`
- **Conditional compilation**:
    - GPIO mapping is selected with `#[cfg(feature = "...")]` in `src/bin/esp32multical21.rs`
    - `esp32-c3` maps button/SPI/GDO0/LED to GPIO9/4/6/5/7/10/8
    - `esp-wroom-32` maps button/SPI/GDO0/LED to GPIO0/18/23/19/5/4/2
    - LED polarity is target-specific: active low on `esp32-c3`, active high on `esp-wroom-32`
- **Release profile**: `opt-level = "z"` (size-optimized), fat LTO, single codegen unit
- **ESP-IDF**: v6.1.1, main task stack 32 KB, system event task stack 8 KB, FreeRTOS tick rate 1 kHz
- **Wi-Fi memory**: `sdkconfig.defaults` reduces Wi-Fi buffers and IRAM use to leave heap for HTTPS updates. The log
  reports the OTA worker's unused stack and the lowest free heap after each update
- **Clippy**: `future-size-threshold = 128` to catch oversized futures

## MQTT

When enabled, the device publishes the latest available meter reading on connection and when a new reading arrives.
It checks for new readings every two seconds and publishes uptime on connection and once per minute thereafter.

- **`{topic}/uptime`** — `{"uptime": <seconds>}`
- **`{topic}/meter`** —
  `{"total_l": <u32>, "month_start_l": <u32>, "total_m3": <f32>, "month_start_m3": <f32>, "flow_temp": <u8>, "ambient_temp": <u8>, "info_codes": <u16>, "dry": <bool>, "reverse_flow": <bool>, "leak": <bool>, "burst": <bool>, "timestamp": <i64>, "timestamp_s": <String>}`

Volumes are published both in liters and cubic meters.
MQTT uses QoS 1 and retains `{topic}/meter`. With discovery enabled, it also retains uptime, discovery messages,
and the device availability at `{topic}/status`.
For `mqtts://`, the device checks the broker's certificate against the public CA bundle, or against the saved
certificate if there is one (at most 3,072 characters), and waits for time sync before connecting. The certificate must
name the host or address in the broker URL. With **Check the broker's TLS certificate** off, the connection is encrypted,
but anyone able to intercept it can pose as the broker and read the password. Firmware older than 2.2 took a login from
the broker URL (`mqtt://user:password@host`). Such a login moves to the username and password settings.
The MQTT client ID is derived from the device MAC address: `esp32multical21_XXXXXXXXXXXX`.
MQTT is disabled in AP mode.

## ESPHome Native API

When `esphome_enable=true`, the firmware opens an ESPHome-compatible native API listener on TCP port `6053`.

- Plaintext-only implementation (Noise encryption key setup is rejected)
- Responds to hello/device-info/list-entities/subscribe-states/ping/disconnect flows
- Exposes `uptime` plus meter fields (`total_l`, `month_start_l`, `total_m3`, `month_start_m3`, temperatures, info
  codes, timestamps)
- `timestamp_s` is exported as a text sensor, the alarms as binary sensors, and numeric fields as sensors

ESPHome native API is disabled in AP mode.

## wMBus Protocol

The CC1101 radio listens for wireless M-Bus C1 mode telegrams at 868.949708 MHz. When a packet arrives:

1. **FIFO threshold signal** — Firmware polls `GDO0` and detects packet-ready state when FIFO reaches threshold
2. **Sync validation** — Firmware checks the first bytes are the C1 sync `0x54 0x3D`
3. **Nearby meter discovery** — The firmware checks the outer telegram CRC and records the meter ID and signal
   strength from valid meter telegrams. Discovery uses the unencrypted header and works without a meter key.
4. **Meter ID filtering** — The firmware selects packets matching the configured meter serial for decoding.
5. **AES-128-CTR decryption** — The 16-byte IV is constructed from the frame header fields (manufacturer, address,
   communication control, session number)
6. **Payload CRC-16 validation** — EN 13757 polynomial `0x3D65` verifies the decrypted payload.
7. **Payload parsing** — Multical 21 compact (CI `0x79`) or long (CI `0x78`) frame format extracts volume, temperature,
   and status data

### Frame Structure

```
Over the air:
[Preamble 0x543D] [L] [C] [M-field 2B] [A-field 6B] [CI] [CC] [ACC] [SN 4B] [Encrypted Payload] [CRC]

After decryption:
Compact (CI 0x79):
[CRC-16 2B] [CI] [Format signature 2B] [Long-frame CRC 2B] [Info codes 2B] [Total Volume 4B] [Month-start Volume 4B]
[Flow Temp] [Ambient Temp]
Long (CI 0x78): the same values from the info codes on, each preceded by its DIF/VIF header
```

The meter ID is encoded in little-endian BCD on the wire
— a meter printing serial `12345678` transmits bytes `[0x78, 0x56, 0x34, 0x12]`.

## Architecture

The binary entry point (`src/bin/esp32multical21.rs`) initializes hardware, loads config and AP-mode boot flags from
NVS, and runs the normal-mode tasks below under `tokio::select!` (service tasks wait until networking is up):

```
┌─────────────────────────────────────────────────────────────────┐
│                    Tokio Runtime (single-threaded)               │
│                                                                 │
│  poll_reset()     AP/factory button handler                    │
│  read_meter()     CC1101 RX → wMBus decrypt → meter parse       │
│                   (disabled in AP mode)                         │
│  run_mqtt()       Publish readings and MQTT discovery           │
│                   (disabled in AP mode)                         │
│  run_api_server() Axum HTTP server (port 80)                    │
│  run_esphome_api() ESPHome native API server (port 6053)         │
│                   (disabled in AP mode)                         │
│  run_mdns()       mDNS advertisement (esp32multical21.local)    │
│  wifi_loop.run()  WiFi station/AP-mode manager                  │
└─────────────────────────────────────────────────────────────────┘
                              │
              ┌───────────────┴───────────────┐
              │  Shared State (Arc<MyState>)   │
              │  Mostly RwLock fields for      │
              │  config/wifi/meter + atomic    │
              │  status counters and flags     │
              └───────────────────────────────┘
```

Tasks share a `MyState` instance. Firmware writes run on a dedicated thread.

AP recovery mode runs the button handler, HTTP server, and the Wi-Fi access point.

### Source Modules

| File                         | Purpose                                                    |
|------------------------------|------------------------------------------------------------|
| `build.rs`                   | Build metadata plus gzip compression of embedded static assets |
| `static/`                    | Web UI (`index.html`, `form.js`, `index.css`, `logo.svg`)     |
| `src/bin/esp32multical21.rs` | Entry point, hardware init, task orchestration             |
| `src/lib.rs`                 | Re-exports, common types, firmware/AP/LED constants        |
| `src/state.rs`               | `MyState` struct — shared concurrent state and LED control |
| `src/config.rs`              | `MyConfig` struct — NVS serialization/deserialization      |
| `src/radio.rs`               | CC1101 SPI driver — register config, packet RX             |
| `core/src/wmbus.rs`          | wMBus C1 frame parsing, AES-128-CTR decryption             |
| `core/src/heard.rs`          | List of meters nearby from unencrypted frame headers     |
| `core/src/multical21.rs`     | Kamstrup Multical 21 payload parser and alarm flags        |
| `src/measure.rs`             | Radio RX loop — waits for networking and parses meter frames |
| `src/mqtt_sender.rs`         | MQTT client lifecycle and publishing                       |
| `core/src/mqtt_discovery.rs` | Home Assistant discovery payloads                         |
| `core/src/broker.rs`         | MQTT broker URL: scheme, host, and login                  |
| `core/src/pem.rs`            | Check of pasted certificates                              |
| `src/apiserver.rs`           | Axum HTTP routes and web administration                   |
| `src/logging.rs`             | Serial logging and the bounded live log                    |
| `src/ota.rs`                 | Firmware and signature validation, streaming OTA worker   |
| `core/src/signature.rs`      | OTA image signature trailer                               |
| `src/esphome_api.rs`         | ESPHome native API implementation                          |
| `src/wifi.rs`                | WiFi station/AP-mode state machine                         |

### Startup Sequence

1. Initialize ESP-IDF (logging, eventfd VFS, system event loop)
2. Load `MyConfig` from NVS (or save defaults if first boot)
3. Read and clear the one-shot AP-mode boot flag from NVS
4. Read the running OTA slot
5. Configure SPI bus and CC1101 radio, set up GPIO for reset button and onboard LED
6. Create WiFi driver and shared `MyState`
7. Launch the Tokio runtime
8. Enter station mode or AP mode depending on the boot flag, then start only the corresponding services

## License

MIT

Author: Sami J. Mäkinen <sjm@iki.fi>

This is originally based on C++ code here: https://github.com/pthalin/esp32-multical21

Thanks to __pthalin__ for the effort.
