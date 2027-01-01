use std::{
    ffi::{CString, c_void},
    sync::atomic::Ordering::{Relaxed, SeqCst},
};

use embedded_svc::mqtt::client::EventPayload;
use esp_idf_svc::tls::X509;
use multical21_core::{broker, mqtt_discovery};
use tokio::sync::watch;

use crate::*;

const DISCOVERY_NVS_KEY: &str = "mqtt_discovery";
const PUBLISH_INTERVAL: Duration = Duration::from_secs(60);
/// A TLS handshake runs on this stack.
const TASK_STACK_BYTES: usize = 8 * 1024;

/// How to check the broker's certificate.
#[derive(Clone, Copy, Default)]
struct Tls {
    ca: Option<X509<'static>>,
    attach: Option<unsafe extern "C" fn(*mut c_void) -> esp_idf_sys::esp_err_t>,
}

impl Tls {
    fn new(settings: &DeviceSettings) -> Self {
        if !settings.mqtt_verify {
            warn!("MQTT: the broker's TLS certificate will not be checked");
            return Self {
                ca: None,
                attach: Some(ota::skip_verification),
            };
        }
        if let Ok(pem) = CString::new(settings.mqtt_ca.as_str())
            && !pem.is_empty()
        {
            // ESP-IDF keeps a pointer to it. This happens once after a restart, so leaking it does no harm.
            return Self {
                ca: Some(X509::pem(Box::leak(pem.into_boxed_c_str()))),
                attach: None,
            };
        }
        Self {
            ca: None,
            attach: Some(esp_idf_sys::esp_crt_bundle_attach),
        }
    }
}

pub async fn run_mqtt(state: Arc<Pin<Box<MyState>>>) -> AppResult<()> {
    let config = state.config.read().await.clone();
    if !config.settings.mqtt_enable {
        std::future::pending::<()>().await;
    }

    let uses_tls = broker::tls(&config.settings.mqtt_url).unwrap_or_default();
    let tls = if uses_tls {
        Tls::new(&config.settings)
    } else {
        Tls::default()
    };
    // The dates of a certificate cannot be checked without the time.
    let needs_clock = uses_tls && config.settings.mqtt_verify;
    let mut backoff = 1;
    loop {
        if state.updating.load(SeqCst) || !*state.net_up.read().await || needs_clock && !clock_is_set() {
            sleep(Duration::from_secs(2)).await;
            continue;
        }
        state.mqtt_active.store(true, SeqCst);
        let result = tokio::select! {
            biased;
            () = Box::pin(wait_for_update(&state)) => None,
            result = Box::pin(session(&state, &config, tls)) => Some(result),
        };
        state.mqtt_active.store(false, SeqCst);
        state.mqtt_online.store(false, Relaxed);
        let Some(result) = result else {
            info!("MQTT paused for firmware update");
            while state.updating.load(SeqCst) {
                sleep(Duration::from_millis(250)).await;
            }
            backoff = 1;
            continue;
        };
        if let Err(error) = result {
            warn!("MQTT session ended: {error}");
        }
        sleep(Duration::from_secs(backoff)).await;
        backoff = (backoff * 2).min(60);
    }
}

async fn wait_for_update(state: &MyState) {
    while !state.updating.load(SeqCst) {
        sleep(Duration::from_millis(250)).await;
    }
}

async fn session(state: &MyState, config: &MyConfig, tls: Tls) -> AppResult<()> {
    let settings = &config.settings;
    // MQTT 3.1.1 does not allow a password without a username.
    let username = Some(settings.mqtt_username.as_str()).filter(|username| !username.is_empty());
    let password = username.and(Some(settings.mqtt_password.as_str()).filter(|password| !password.is_empty()));
    let id = state.my_id.read().await.clone();
    let status_topic = format!("{}/status", config.settings.mqtt_topic);
    let (client, conn) = mqtt::client::EspAsyncMqttClient::new(
        &config.settings.mqtt_url,
        &mqtt::client::MqttClientConfiguration {
            client_id: Some(&id),
            keep_alive_interval: Some(Duration::from_secs(25)),
            username,
            password,
            server_certificate: tls.ca,
            crt_bundle_attach: tls.attach,
            task_stack: TASK_STACK_BYTES,
            lwt: config.mqtt_discovery.then_some(mqtt::client::LwtConfiguration {
                topic: &status_topic,
                payload: b"offline",
                qos: mqtt::client::QoS::AtLeastOnce,
                retain: true,
            }),
            ..Default::default()
        },
    )?;

    let (link, events) = watch::channel(false);
    tokio::select! {
        result = Box::pin(data_sender(state, config, &id, &status_topic, client, events)) => result,
        result = Box::pin(event_loop(state, conn, link)) => result,
    }
}

async fn data_sender(
    state: &MyState,
    config: &MyConfig,
    id: &str,
    status_topic: &str,
    mut client: mqtt::client::EspAsyncMqttClient,
    mut events: watch::Receiver<bool>,
) -> AppResult<()> {
    let uptime_topic = format!("{}/uptime", config.settings.mqtt_topic);
    let meter_topic = format!("{}/meter", config.settings.mqtt_topic);
    let mut announced = false;
    let mut last_uptime = None;

    loop {
        let changed = events.has_changed().unwrap_or(false);
        let connected = *events.borrow_and_update();
        if !connected || changed {
            announced = false;
            last_uptime = None;
        }
        if connected {
            if !announced {
                Box::pin(announce(state, config, id, status_topic, &mut client)).await?;
            }
            let uptime = state.uptime();
            if last_uptime.is_none_or(|last| uptime.saturating_sub(last) >= PUBLISH_INTERVAL.as_secs() as usize) {
                let payload = serde_json::json!({"uptime": uptime}).to_string();
                Box::pin(publish(&mut client, &uptime_topic, config.mqtt_discovery, &payload)).await?;
                last_uptime = Some(uptime);
            }
            let updated = std::mem::take(&mut *state.data_updated.write().await);
            if !announced || updated {
                let reading = state.latest_data.read().await.clone();
                if let Some(reading) = reading {
                    let payload = serde_json::to_string(&reading)?;
                    Box::pin(publish(&mut client, &meter_topic, true, &payload)).await?;
                }
            }
            announced = true;
        }
        tokio::select! {
            _ = sleep(Duration::from_secs(2)) => {}
            change = events.changed() => {
                if change.is_err() {
                    return Ok(());
                }
                announced = false;
                last_uptime = None;
            }
        }
    }
}

async fn announce(
    state: &MyState,
    config: &MyConfig,
    id: &str,
    status_topic: &str,
    client: &mut mqtt::client::EspAsyncMqttClient,
) -> AppResult<()> {
    let enabled = config.mqtt_discovery;
    let was_enabled = state.nvs.read().await.get_u8(DISCOVERY_NVS_KEY)? == Some(1);
    if enabled && !was_enabled {
        state.nvs.write().await.set_u8(DISCOVERY_NVS_KEY, 1)?;
    }
    if enabled || was_enabled {
        for (topic, payload) in mqtt_discovery::messages(id, &config.settings.mqtt_topic, FW_VERSION, enabled) {
            Box::pin(publish(client, &topic, true, &payload)).await?;
        }
        Box::pin(publish(client, status_topic, true, if enabled { "online" } else { "" })).await?;
    }
    if !enabled && was_enabled {
        state.nvs.write().await.remove(DISCOVERY_NVS_KEY)?;
    }
    Ok(())
}

async fn publish(
    client: &mut mqtt::client::EspAsyncMqttClient,
    topic: &str,
    retain: bool,
    payload: &str,
) -> AppResult<()> {
    client
        .publish(topic, mqtt::client::QoS::AtLeastOnce, retain, payload.as_bytes())
        .await?;
    Ok(())
}

async fn event_loop(
    state: &MyState,
    mut conn: mqtt::client::EspAsyncMqttConnection,
    link: watch::Sender<bool>,
) -> AppResult<()> {
    loop {
        match Box::pin(conn.next()).await?.payload() {
            EventPayload::Connected(_) => {
                info!("MQTT connected, {} bytes of memory free", unsafe {
                    esp_idf_sys::esp_get_free_heap_size()
                });
                state.mqtt_online.store(true, Relaxed);
                link.send_replace(true);
            }
            EventPayload::Disconnected => {
                // Also follows every failed attempt to connect.
                warn!("MQTT disconnected");
                state.mqtt_online.store(false, Relaxed);
                link.send_replace(false);
            }
            EventPayload::Error(error) => warn!("MQTT: {error}"),
            _ => {}
        }
    }
}
