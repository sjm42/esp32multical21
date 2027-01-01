// config.rs

use anyhow::{Context, ensure};
use crc::{CRC_32_ISCSI, Crc};
use multical21_core::{broker, is_certificate};

use crate::*;

pub const NVS_BUF_SIZE: usize = 1024;
pub const HTTP_API_PORT: u16 = 80;
/// `MyConfig` is kept here, but for the CA certificate.
const CONFIG_NAME: &str = "cfg_v3";
/// The CA certificate has a place of its own. Lack of space for it must not put the other settings at risk.
const CA_NAME: &str = "mqtt_ca";
/// Firmware 2.0 and 2.1 stored `OldConfig` here. It is read until new settings are saved, and stays for a rollback.
const V2_CONFIG_NAME: &str = "cfg_v2";
/// Firmware 1 stored `OldSettings` alone here, which is treated likewise.
const V1_CONFIG_NAME: &str = "cfg";
/// Most of the NVS partition is taken, and has to hold this next to two copies of the settings.
const MAX_MQTT_CA_BYTES: usize = 3072;
const MAX_MQTT_LOGIN_BYTES: usize = 128;
/// The API shows these only on request.
pub(crate) const SECRETS: [&str; 3] = ["wifi_pass", "mqtt_password", "meter_key"];

/// The field order is the storage format. Store new settings under a new NVS key.
#[derive(Clone, Serialize, Deserialize)]
pub struct DeviceSettings {
    pub wifi_ssid: String,
    pub wifi_pass: String,
    pub wifi_wpa2ent: bool,
    pub wifi_username: String,

    pub v4dhcp: bool,
    pub v4addr: net::Ipv4Addr,
    pub v4mask: u8,
    pub v4gw: net::Ipv4Addr,
    pub dns1: net::Ipv4Addr,
    pub dns2: net::Ipv4Addr,

    pub esphome_enable: bool,
    pub mqtt_enable: bool,
    pub mqtt_url: String,
    pub mqtt_topic: String,
    #[serde(default)]
    pub mqtt_username: String,
    #[serde(default)]
    pub mqtt_password: String,
    /// Check the broker's certificate, against `mqtt_ca` if there is one and the public CAs otherwise.
    #[serde(default = "yes")]
    pub mqtt_verify: bool,
    /// In PEM format.
    #[serde(default)]
    pub mqtt_ca: String,

    pub meter_id: String,
    pub meter_key: String,
}

fn yes() -> bool {
    true
}

/// The settings up to firmware 2.1. Their order is a storage format, so this must not change.
#[derive(Deserialize)]
struct OldSettings {
    wifi_ssid: String,
    wifi_pass: String,
    wifi_wpa2ent: bool,
    wifi_username: String,
    v4dhcp: bool,
    v4addr: net::Ipv4Addr,
    v4mask: u8,
    v4gw: net::Ipv4Addr,
    dns1: net::Ipv4Addr,
    dns2: net::Ipv4Addr,
    esphome_enable: bool,
    mqtt_enable: bool,
    mqtt_url: String,
    mqtt_topic: String,
    meter_id: String,
    meter_key: String,
}

impl From<OldSettings> for DeviceSettings {
    fn from(old: OldSettings) -> Self {
        let mut settings = Self {
            wifi_ssid: old.wifi_ssid,
            wifi_pass: old.wifi_pass,
            wifi_wpa2ent: old.wifi_wpa2ent,
            wifi_username: old.wifi_username,
            v4dhcp: old.v4dhcp,
            v4addr: old.v4addr,
            v4mask: old.v4mask,
            v4gw: old.v4gw,
            dns1: old.dns1,
            dns2: old.dns2,
            esphome_enable: old.esphome_enable,
            mqtt_enable: old.mqtt_enable,
            mqtt_url: old.mqtt_url,
            mqtt_topic: old.mqtt_topic,
            meter_id: old.meter_id,
            meter_key: old.meter_key,
            ..Self::default()
        };
        settings.take_url_login();
        settings
    }
}

impl Default for DeviceSettings {
    fn default() -> Self {
        Self {
            wifi_ssid: option_env!("WIFI_SSID").unwrap_or("internet").into(),
            wifi_pass: option_env!("WIFI_PASS").unwrap_or("").into(),
            wifi_wpa2ent: false,
            wifi_username: String::new(),

            esphome_enable: false,
            v4dhcp: true,
            v4addr: net::Ipv4Addr::new(0, 0, 0, 0),
            v4mask: 0,
            v4gw: net::Ipv4Addr::new(0, 0, 0, 0),
            dns1: net::Ipv4Addr::new(0, 0, 0, 0),
            dns2: net::Ipv4Addr::new(0, 0, 0, 0),

            mqtt_enable: false,
            mqtt_url: "mqtt://mqtt.local:1883".into(),
            mqtt_topic: "watermeter".into(),
            mqtt_username: String::new(),
            mqtt_password: String::new(),
            mqtt_verify: true,
            mqtt_ca: String::new(),

            meter_id: String::new(),
            meter_key: String::new(),
        }
    }
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn parse_hex<const N: usize>(hex: &str) -> Option<[u8; N]> {
    let bytes = hex.as_bytes();
    if bytes.len() != N.checked_mul(2)? {
        return None;
    }

    let mut output = [0_u8; N];
    let (pairs, _) = bytes.as_chunks::<2>();
    for (destination, &[high, low]) in output.iter_mut().zip(pairs) {
        *destination = (hex_nibble(high)? << 4) | hex_nibble(low)?;
    }

    Some(output)
}

impl DeviceSettings {
    /// Parse meter_id hex string (8 hex chars) to 4 bytes in wire order.
    /// The meter ID is entered as printed on the meter (big-endian),
    /// but the wire format is little-endian, so we reverse the bytes.
    pub fn meter_id_bytes(&self) -> Option<[u8; 4]> {
        let mut bytes = parse_hex::<4>(&self.meter_id)?;
        bytes.reverse();
        Some(bytes)
    }

    /// Parse meter_key hex string (32 hex chars) to 16 bytes.
    pub fn meter_key_bytes(&self) -> Option<[u8; 16]> {
        parse_hex::<16>(&self.meter_key)
    }

    /// The URL is no secret, so a login in it moves to the settings for it.
    fn take_url_login(&mut self) {
        if let Some(login) = broker::take_login(&mut self.mqtt_url) {
            (self.mqtt_username, self.mqtt_password) = login;
        }
    }

    /// Tidies up the MQTT settings and checks them.
    pub(crate) fn validate_mqtt(&mut self) -> anyhow::Result<()> {
        self.mqtt_url = self.mqtt_url.trim().to_owned();
        self.take_url_login();
        ensure!(
            !self.mqtt_enable || broker::tls(&self.mqtt_url).is_some(),
            "The MQTT broker must be like mqtt://broker.example:1883 or mqtts://broker.example:8883"
        );
        for text in [&self.mqtt_username, &self.mqtt_password] {
            ensure!(
                text.len() <= MAX_MQTT_LOGIN_BYTES && !text.contains('\0'),
                "The MQTT username and password must have at most {MAX_MQTT_LOGIN_BYTES} bytes and no NUL characters"
            );
        }
        self.mqtt_ca = self.mqtt_ca.trim().to_owned();
        ensure!(
            self.mqtt_ca.is_empty() || is_certificate(&self.mqtt_ca, MAX_MQTT_CA_BYTES),
            "The MQTT CA certificate must be in PEM format and have at most {MAX_MQTT_CA_BYTES} characters"
        );
        Ok(())
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct MyConfig {
    pub settings: DeviceSettings,
    pub mqtt_discovery: bool,
    pub admin_token_hash: Option<[u8; 32]>,
}

/// What firmware 2.0 and 2.1 stored.
#[derive(Deserialize)]
struct OldConfig {
    settings: OldSettings,
    mqtt_discovery: bool,
    admin_token_hash: Option<[u8; 32]>,
}

fn read_config<T: serde::de::DeserializeOwned>(nvs: &nvs::EspNvs<nvs::NvsDefault>, key: &str) -> Option<T> {
    let mut buffer = [0; NVS_BUF_SIZE];
    let bytes = match nvs.get_blob(key, &mut buffer) {
        Ok(bytes) => bytes?,
        Err(error) => {
            warn!("Could not read settings in {key}: {error}");
            return None;
        }
    };
    let crc = Crc::<u32>::new(&CRC_32_ISCSI);
    match postcard::from_bytes_crc32(bytes, crc.digest()) {
        Ok(value) => Some(value),
        Err(error) => {
            warn!("Could not decode settings in {key}: {error}");
            None
        }
    }
}

impl MyConfig {
    pub fn from_nvs(nvs: &nvs::EspNvs<nvs::NvsDefault>) -> Option<Self> {
        // Keep the original value untouched so the previous OTA slot can still boot.
        let mut config: Self = read_config(nvs, CONFIG_NAME)
            .or_else(|| {
                let old: OldConfig = read_config(nvs, V2_CONFIG_NAME)?;
                info!("Using the settings of firmware 2.1 or older");
                Some(Self {
                    settings: old.settings.into(),
                    mqtt_discovery: old.mqtt_discovery,
                    admin_token_hash: old.admin_token_hash,
                })
            })
            .or_else(|| {
                let old: OldSettings = read_config(nvs, V1_CONFIG_NAME)?;
                info!("Using the settings of firmware 1");
                Some(Self {
                    settings: old.into(),
                    ..Self::default()
                })
            })?;
        config.settings.mqtt_ca = read_ca(nvs).unwrap_or_else(|error| {
            error!("Could not read the MQTT CA certificate: {error:#}");
            String::new()
        });
        Some(config)
    }

    /// Restore the defaults, and forget everything that older firmware stored.
    pub fn reset_nvs(nvs: &mut nvs::EspNvs<nvs::NvsDefault>) -> anyhow::Result<Self> {
        let config = Self::default();
        config.to_nvs(nvs)?;
        nvs.remove(V2_CONFIG_NAME)?;
        nvs.remove(V1_CONFIG_NAME)?;
        Ok(config)
    }

    pub fn to_nvs(&self, nvs: &mut nvs::EspNvs<nvs::NvsDefault>) -> anyhow::Result<()> {
        let mut config = self.clone();
        let ca = std::mem::take(&mut config.settings.mqtt_ca);
        let crc = Crc::<u32>::new(&CRC_32_ISCSI);
        let data = postcard::to_allocvec_crc32(&config, crc.digest())?;
        ensure!(data.len() <= NVS_BUF_SIZE, "The settings are too long");
        write_ca(nvs, &ca).context("Could not save the MQTT CA certificate")?;
        nvs.set_blob(CONFIG_NAME, &data)
            .context("Could not save the settings")?;
        info!("Saved {} bytes of settings to nvs", data.len());
        Ok(())
    }
}

fn read_ca(nvs: &nvs::EspNvs<nvs::NvsDefault>) -> anyhow::Result<String> {
    let Some(len) = nvs.blob_len(CA_NAME)? else {
        return Ok(String::new());
    };
    let mut buffer = vec![0_u8; len];
    let data = nvs.get_blob(CA_NAME, &mut buffer)?.unwrap_or_default();
    Ok(std::str::from_utf8(data)?.to_owned())
}

fn write_ca(nvs: &mut nvs::EspNvs<nvs::NvsDefault>, ca: &str) -> anyhow::Result<()> {
    if ca.is_empty() {
        nvs.remove(CA_NAME)?;
    } else if !read_ca(nvs).is_ok_and(|saved| saved == ca) && nvs.set_blob(CA_NAME, ca.as_bytes()).is_err() {
        // There may not be space for the old and the new one at once.
        nvs.remove(CA_NAME)?;
        nvs.set_blob(CA_NAME, ca.as_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::parse_hex;

    #[test]
    fn parse_hex_accepts_upper_and_lower_case() {
        assert_eq!(parse_hex::<4>("01aBfe90"), Some([0x01, 0xab, 0xfe, 0x90]));
    }

    #[test]
    fn parse_hex_rejects_wrong_length_and_invalid_characters() {
        assert_eq!(parse_hex::<4>("1234"), None);
        assert_eq!(parse_hex::<4>("1234567g"), None);
    }

    #[test]
    fn parse_hex_rejects_non_ascii_without_panicking() {
        assert_eq!(parse_hex::<4>("€aaaaa"), None);
    }
}

// EOF
