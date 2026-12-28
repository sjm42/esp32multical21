// lib.rs

#![warn(clippy::large_futures)]

pub use std::{
    any::Any,
    net,
    pin::Pin,
    sync::{Arc, atomic::AtomicU32},
};

pub use anyhow::bail;
pub use askama::Template;
pub use chrono::*;
pub use esp_idf_hal::{
    delay::FreeRtos,
    gpio::{AnyInputPin, Input, InputPin, Output, PinDriver, Pull},
    peripherals::Peripherals,
    spi,
    units::Hertz,
};
pub use esp_idf_svc::{
    eventloop::{EspEventLoop, System},
    http::client::EspHttpConnection,
    io, ipv4,
    mdns::EspMdns,
    mqtt,
    netif::{self, EspNetif},
    nvs,
    ota::EspOta,
    sntp,
    timer::{EspTimerService, Task},
    wifi::{AsyncWifi, EspWifi, WifiDriver},
};
pub use esp_idf_sys::EspError;
pub use log::*;
pub use serde::{Deserialize, Serialize};
pub use tokio::{
    sync::RwLock,
    time::{Duration, sleep, timeout},
};

pub const FW_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const AP_MODE_SSID: &str = "esp32multical21";
pub const AP_MODE_IP_ADDR: net::Ipv4Addr = net::Ipv4Addr::new(10, 42, 42, 1);
pub const AP_MODE_IP_MASK: u8 = 24;

#[cfg(feature = "esp32-c3")]
pub const HW_TARGET: &str = "ESP32-C3";
#[cfg(all(not(feature = "esp32-c3"), feature = "esp-wroom-32"))]
pub const HW_TARGET: &str = "ESP32-WROOM";

#[cfg(feature = "esp32-c3")]
pub const LED_ACTIVE_LOW: bool = true;
#[cfg(all(not(feature = "esp32-c3"), feature = "esp-wroom-32"))]
pub const LED_ACTIVE_LOW: bool = false;

pub type AppResult<T> = Result<T, AppError>;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("ESP-IDF error: {0}")]
    Esp(#[from] esp_idf_sys::EspError),
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Address parse error: {0}")]
    AddrParse(#[from] std::net::AddrParseError),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Radio error: {0}")]
    Radio(#[from] crate::radio::Cc1101RadioError),
    #[error("{0}")]
    Message(String),
}

#[derive(Clone, Debug, Serialize)]
pub struct MeterReading {
    pub total_l: u32,
    pub month_start_l: u32,
    pub total_m3: f32,
    pub month_start_m3: f32,
    pub flow_temp: u8,
    pub ambient_temp: u8,
    pub info_codes: u8,
    pub timestamp: i64,
    pub timestamp_s: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Uptime {
    pub uptime: usize,
}

#[derive(Debug, Deserialize)]
pub struct UpdateFirmware {
    pub url: String,
    #[serde(default)]
    pub ca_pem: String,
    /// Accept any TLS certificate for this download.
    #[serde(default)]
    pub insecure: bool,
}

pub(crate) fn clock_is_set() -> bool {
    Utc::now().year() > 2020
}

pub mod radio;
pub use radio::Cc1101Radio;

mod wmbus;
pub use wmbus::*;

mod multical21;
pub use multical21::*;

mod config;
pub use config::*;

mod state;
pub use state::*;

mod measure;
pub use measure::*;

mod mqtt_sender;
pub use mqtt_sender::*;
mod mqtt_discovery;

pub mod logging;
mod ota;

mod apiserver;
pub use apiserver::*;

mod esphome_api;
pub use esphome_api::*;

mod wifi;
pub use wifi::*;

// EOF
