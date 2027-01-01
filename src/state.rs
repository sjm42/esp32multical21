// state.rs

use std::{sync::atomic::AtomicBool, time::Instant};

use crate::*;

pub const AP_MODE_NVS_KEY: &str = "boot_ap";

pub struct MeterReception {
    pub rssi_dbm: f32,
    pub received_at: Instant,
}

pub struct MyState {
    pub ap_mode: bool,
    pub ota_slot: String,
    pub config: RwLock<MyConfig>,
    boot: Instant,
    pub net_up: RwLock<bool>,
    pub ip_addr: RwLock<net::Ipv4Addr>,
    pub wifi_rssi_dbm: RwLock<Option<i8>>,
    pub updating: AtomicBool,
    pub mqtt_active: AtomicBool,
    pub mqtt_online: AtomicBool,
    pub radio_restarts: AtomicU32,
    pub my_id: RwLock<String>,
    pub my_mac: RwLock<[u8; 6]>,
    pub my_mac_s: RwLock<String>,
    pub latest_data: RwLock<Option<MeterReading>>,
    pub meter_reception: RwLock<Option<MeterReception>>,
    pub heard_meters: RwLock<HeardMeters>,
    pub data_updated: RwLock<bool>,
    pub nvs: RwLock<nvs::EspNvs<nvs::NvsDefault>>,
    pub led: RwLock<PinDriver<'static, Output>>,
    pub reset: RwLock<bool>,
}

impl MyState {
    pub fn new(
        ap_mode: bool,
        config: MyConfig,
        nvs: nvs::EspNvs<nvs::NvsDefault>,
        ota_slot: String,
        led: PinDriver<'static, Output>,
    ) -> Self {
        MyState {
            ap_mode,
            ota_slot,
            config: RwLock::new(config),
            boot: Instant::now(),
            net_up: RwLock::new(false),
            ip_addr: RwLock::new(net::Ipv4Addr::new(0, 0, 0, 0)),
            wifi_rssi_dbm: RwLock::new(None),
            updating: AtomicBool::new(false),
            mqtt_active: AtomicBool::new(false),
            mqtt_online: AtomicBool::new(false),
            radio_restarts: AtomicU32::new(0),
            my_id: RwLock::new("esp32multical_000000000000".into()),
            my_mac: RwLock::new([0, 0, 0, 0, 0, 0]),
            my_mac_s: RwLock::new("00:00:00:00:00:00".into()),
            latest_data: RwLock::new(None),
            meter_reception: RwLock::new(None),
            heard_meters: RwLock::new(HeardMeters::default()),
            data_updated: RwLock::new(false),
            nvs: RwLock::new(nvs),
            led: RwLock::new(led),
            reset: RwLock::new(false),
        }
    }

    pub fn uptime(&self) -> usize {
        self.boot.elapsed().as_secs() as usize
    }

    pub async fn set_led(&self, enabled: bool) -> AppResult<()> {
        let mut led = self.led.write().await;
        if enabled != LED_ACTIVE_LOW {
            led.set_high()?;
        } else {
            led.set_low()?;
        }
        Ok(())
    }

    pub async fn led_on(&self) -> AppResult<()> {
        self.set_led(true).await
    }
    pub async fn led_off(&self) -> AppResult<()> {
        self.set_led(false).await
    }

    pub async fn request_ap_mode_on_next_boot(&self) -> AppResult<()> {
        self.nvs.write().await.set_u8(AP_MODE_NVS_KEY, 1)?;
        Ok(())
    }
}
// EOF
