use std::{convert::Infallible, sync::atomic::Ordering::Relaxed};

use anyhow::Context;
use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::{
        DefaultBodyLimit, Form, Request, State,
        rejection::{FormRejection, JsonRejection},
    },
    http::{HeaderMap, Response, StatusCode, header},
    middleware::{self, Next},
    response::IntoResponse,
    routing::{get, post},
};
use embedded_svc::ota::SlotState;
use http_body_util::BodyExt;
use hyper::server::conn::http1;
use hyper_util::{
    rt::{TokioIo, TokioTimer},
    service::TowerToHyperService,
};
use multical21_core::{broker, is_certificate};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use tokio::{net::TcpListener, sync::Semaphore};

use crate::*;

const HTTP_BODY_LIMIT: usize = 8 * 1024;
const MAX_CONNECTIONS: usize = 3;
const MAX_CA_PEM_BYTES: usize = 4096;
const MAX_FIRMWARE_URL_BYTES: usize = 512;
const HEADER_TIMEOUT: Duration = Duration::from_secs(10);
const BODY_TIMEOUT: Duration = Duration::from_secs(20);
const CONNECTION_TIMEOUT: Duration = Duration::from_secs(240);
const REBOOT_DELAY: Duration = Duration::from_secs(2);
static CONNECTIONS: Semaphore = Semaphore::const_new(MAX_CONNECTIONS);
static LIVE_LOG_READER: Semaphore = Semaphore::const_new(1);

type SharedState = Arc<Pin<Box<MyState>>>;
type ApiResult<T> = Result<T, ApiError>;

#[derive(Debug, thiserror::Error)]
enum ApiError {
    #[error("{1}")]
    Request(StatusCode, String),
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

impl ApiError {
    fn bad_request(message: impl ToString) -> Self {
        Self::Request(StatusCode::BAD_REQUEST, message.to_string())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response<Body> {
        let (status, message) = match self {
            Self::Request(status, message) => (status, message),
            Self::Internal(error) => {
                error!("HTTP handler failed: {error:#}");
                (StatusCode::INTERNAL_SERVER_ERROR, "Internal server error".into())
            }
        };
        (status, Json(serde_json::json!({"ok": false, "message": message}))).into_response()
    }
}

fn schedule_reboot(state: SharedState) {
    tokio::spawn(async move {
        sleep(REBOOT_DELAY).await;
        *state.reset.write().await = true;
    });
}

macro_rules! static_handler {
    ($name:ident, $content_type:literal, $file:literal) => {
        async fn $name() -> impl IntoResponse {
            (
                [
                    (header::CONTENT_TYPE, $content_type),
                    (header::CONTENT_ENCODING, "gzip"),
                    // The parts of the page must come from the same firmware.
                    (header::CACHE_CONTROL, "no-cache"),
                ],
                Bytes::from_static(include_bytes!(concat!(env!("OUT_DIR"), "/", $file))),
            )
        }
    };
}

static_handler!(get_index, "text/html; charset=utf-8", "index.html.gz");
static_handler!(get_logo, "image/svg+xml", "logo.svg.gz");
static_handler!(get_form_js, "text/javascript; charset=utf-8", "form.js.gz");
static_handler!(get_index_css, "text/css; charset=utf-8", "index.css.gz");

pub async fn run_api_server(state: SharedState) -> AppResult<()> {
    let pending = EspOta::new()?.get_running_slot()?.state == SlotState::Unverified;
    let wait = async {
        while !*state.net_up.read().await {
            sleep(Duration::from_millis(250)).await;
        }
    };
    if pending {
        Box::pin(timeout(Duration::from_secs(90), wait)).await.map_err(|_| {
            AppError::Message("New firmware did not bring up the network before its rollback deadline".into())
        })?;
    } else {
        wait.await;
    }

    let app = Router::new()
        .route("/", get(get_index))
        // Each tab of the web UI has its own address. The script shows the tab that the address names.
        .route("/meters", get(get_index))
        .route("/settings", get(get_index))
        .route("/maintenance", get(get_index))
        .route("/live-log", get(get_index))
        .route("/logo.svg", get(get_logo))
        // Browsers ask for this path when a page has no icon link, such as the JSON endpoints.
        .route("/favicon.ico", get(get_logo))
        .route("/form.js", get(get_form_js))
        .route("/index.css", get(get_index_css))
        .route("/uptime", get(get_uptime))
        .route("/status", get(get_status))
        .route("/log", get(get_log))
        .route("/log/live", get(get_live_log))
        .route("/conf", get(get_conf).post(set_conf))
        .route("/conf/secrets", get(get_secrets))
        .route("/meter", get(get_meter))
        .route("/nearby", get(get_nearby))
        .route("/reset_conf", post(reset_conf))
        .route("/fw", post(update_fw))
        .route("/fw/upload", post(upload_fw))
        .layer(DefaultBodyLimit::max(HTTP_BODY_LIMIT))
        .layer(middleware::from_fn_with_state(state.clone(), during_update))
        .with_state(state);

    let listener = TcpListener::bind((net::Ipv4Addr::UNSPECIFIED, HTTP_API_PORT)).await?;
    info!("HTTP server listening on port {HTTP_API_PORT}");
    if pending {
        EspOta::new()?.mark_running_slot_valid()?;
        info!("Confirmed new firmware");
    }

    let mut http = http1::Builder::new();
    http.timer(TokioTimer::new())
        .header_read_timeout(HEADER_TIMEOUT)
        .max_buf_size(8192)
        .keep_alive(false);
    loop {
        let permit = CONNECTIONS
            .acquire()
            .await
            .map_err(|error| AppError::Message(error.to_string()))?;
        let (stream, _) = match listener.accept().await {
            Ok(connection) => connection,
            Err(error) => {
                warn!("HTTP accept failed: {error}");
                sleep(Duration::from_secs(1)).await;
                continue;
            }
        };
        let (http, app) = (http.clone(), app.clone());
        tokio::spawn(async move {
            let _permit = permit;
            let connection = http.serve_connection(TokioIo::new(stream), TowerToHyperService::new(app));
            let _ = Box::pin(timeout(CONNECTION_TIMEOUT, connection)).await;
        });
    }
}

async fn during_update(State(state): State<SharedState>, request: Request, next: Next) -> Response<Body> {
    if state.updating.load(Relaxed) && !matches!(request.uri().path(), "/status" | "/log" | "/log/live") {
        return ApiError::Request(StatusCode::SERVICE_UNAVAILABLE, "Firmware update in progress".into())
            .into_response();
    }
    Box::pin(next.run(request)).await
}

pub async fn get_uptime(State(state): State<SharedState>) -> Json<Uptime> {
    Json(Uptime { uptime: state.uptime() })
}

async fn get_status(State(state): State<SharedState>, headers: HeaderMap) -> impl IntoResponse {
    let wifi_rssi_dbm = *state.wifi_rssi_dbm.read().await;
    let meter = state.meter_reception.read().await.as_ref().map(
        |sample| serde_json::json!({"rssi_dbm": sample.rssi_dbm, "age_s": sample.received_at.elapsed().as_secs()}),
    );
    let device = state.my_id.read().await.clone();
    let config = state.config.read().await;
    let mqtt_enabled = config.settings.mqtt_enable && !state.ap_mode;
    let mqtt_tls = mqtt_enabled && broker::tls(&config.settings.mqtt_url).unwrap_or_default();
    (
        [(header::CACHE_CONTROL, "no-store")],
        Json(serde_json::json!({
            "device": device,
            "firmware": FW_VERSION,
            "hardware": HW_TARGET,
            "ota_slot": state.ota_slot,
            "wifi_rssi_dbm": wifi_rssi_dbm,
            "wmbus": meter,
            "setup": state.ap_mode,
            "admin": may_configure(&state, &config, &headers).is_ok(),
            "admin_token_set": config.admin_token_hash.is_some(),
            "mqtt_enabled": mqtt_enabled,
            "mqtt_online": state.mqtt_online.load(Relaxed),
            "mqtt_tls": mqtt_tls,
            "mqtt_verified": mqtt_tls && config.settings.mqtt_verify,
            "signed_updates_only": SIGNED_UPDATES_ONLY,
            "updating": state.updating.load(Relaxed),
            "uptime_s": state.uptime(),
            "radio_restarts": state.radio_restarts.load(Relaxed),
            "reset_reason": unsafe { esp_idf_sys::esp_reset_reason() },
            "heap_free": unsafe { esp_idf_sys::esp_get_free_heap_size() },
            "heap_low_water": unsafe { esp_idf_sys::esp_get_minimum_free_heap_size() },
        })),
    )
}

async fn get_log(State(state): State<SharedState>, headers: HeaderMap) -> ApiResult<impl IntoResponse> {
    require_admin(&state.config.read().await.admin_token_hash, &headers)?;
    Ok((log_headers(), logging::snapshot()))
}

async fn get_live_log(State(state): State<SharedState>, headers: HeaderMap) -> ApiResult<impl IntoResponse> {
    require_admin(&state.config.read().await.admin_token_hash, &headers)?;
    let permit = LIVE_LOG_READER
        .try_acquire()
        .map_err(|_| ApiError::Request(StatusCode::CONFLICT, "A live log reader is already connected".into()))?;
    let stream = futures_util::stream::unfold((permit, 0), |(permit, mut position)| async move {
        loop {
            if let Some(bytes) = logging::read(&mut position, 1024) {
                return Some((Ok::<_, Infallible>(Bytes::from(bytes)), (permit, position)));
            }
            sleep(Duration::from_millis(250)).await;
        }
    });
    Ok((log_headers(), Body::from_stream(stream)))
}

fn log_headers() -> [(header::HeaderName, &'static str); 2] {
    [
        (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
        (header::CACHE_CONTROL, "no-store"),
    ]
}

async fn get_conf(State(state): State<SharedState>, headers: HeaderMap) -> ApiResult<impl IntoResponse> {
    let config = state.config.read().await;
    may_configure(&state, &config, &headers)?;
    let mut redacted = serde_json::to_value(&config.settings).context("Could not serialize settings")?;
    if let Some(fields) = redacted.as_object_mut() {
        for secret in SECRETS {
            fields.remove(secret);
        }
        fields.insert("mqtt_discovery".into(), config.mqtt_discovery.into());
    }
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(serde_json::json!({
            "ok": true, "config": redacted,
            "wifi_password_set": !config.settings.wifi_pass.is_empty(),
            "meter_key_set": !config.settings.meter_key.is_empty(),
            "mqtt_password_set": !config.settings.mqtt_password.is_empty(),
            "enroll": config.admin_token_hash.is_none(),
        })),
    ))
}

/// The secrets that `get_conf` leaves out. Before an admin token is set, nobody gets them.
async fn get_secrets(State(state): State<SharedState>, headers: HeaderMap) -> ApiResult<impl IntoResponse> {
    let config = state.config.read().await;
    may_configure(&state, &config, &headers)?;
    if config.admin_token_hash.is_none() {
        return Err(ApiError::Request(
            StatusCode::FORBIDDEN,
            "Saved passwords can be shown only after an admin token has been set".into(),
        ));
    }
    let mut secrets = serde_json::to_value(&config.settings).context("Could not serialize settings")?;
    if let Some(fields) = secrets.as_object_mut() {
        fields.retain(|name, _| SECRETS.contains(&name.as_str()));
    }
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(secrets)))
}

pub async fn get_meter(State(state): State<SharedState>) -> Response<Body> {
    match &*state.latest_data.read().await {
        Some(reading) => Json(reading.clone()).into_response(),
        None => Json(serde_json::json!({"status": "no reading"})).into_response(),
    }
}

#[derive(Deserialize)]
struct SettingsRequest {
    #[serde(flatten)]
    settings: DeviceSettings,
    #[serde(default)]
    mqtt_discovery: bool,
    #[serde(default)]
    admin_token: String,
    #[serde(default)]
    clear_wifi_pass: bool,
    #[serde(default)]
    clear_mqtt_password: bool,
    #[serde(default)]
    clear_meter_key: bool,
}

/// The configured meter's ID and reading, and all meters heard since boot. They may belong to neighbors, so only the administrator can list them.
async fn get_nearby(State(state): State<SharedState>, headers: HeaderMap) -> ApiResult<impl IntoResponse> {
    let config = state.config.read().await;
    require_admin(&config.admin_token_hash, &headers)?;
    let own_id = config
        .settings
        .meter_id_bytes()
        .map(|_| config.settings.meter_id.to_ascii_uppercase());
    drop(config);
    let reading = state.latest_data.read().await.clone();
    let meters: Vec<_> = state
        .heard_meters
        .read()
        .await
        .iter()
        .map(|meter| {
            let header = &meter.header;
            serde_json::json!({
                "id": header.serial(),
                "manufacturer": header.manufacturer(),
                "multical21": header.is_multical21(),
                "medium": header.medium(),
                "rssi_dbm": meter.rssi_dbm,
                "age_s": meter.last_heard.elapsed().as_secs(),
                "packets": meter.packets,
            })
        })
        .collect();
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(serde_json::json!({"setup": state.ap_mode, "own_id": own_id, "reading": reading, "meters": meters})),
    ))
}

fn token_hash(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

fn require_admin(expected: &Option<[u8; 32]>, headers: &HeaderMap) -> ApiResult<()> {
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|header| header.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "));
    if expected
        .as_ref()
        .zip(token)
        .is_some_and(|(expected, token)| bool::from(expected.ct_eq(&token_hash(token))))
    {
        return Ok(());
    }
    let message = if expected.is_none() {
        "Use the BOOT button to enter the setup network and set an admin token"
    } else {
        "A valid admin token is required"
    };
    Err(ApiError::Request(StatusCode::UNAUTHORIZED, message.into()))
}

/// The setup network needs no token until one has been set.
fn may_configure(state: &MyState, config: &MyConfig, headers: &HeaderMap) -> ApiResult<()> {
    if state.ap_mode && config.admin_token_hash.is_none() {
        return Ok(());
    }
    require_admin(&config.admin_token_hash, headers)
}

async fn set_conf(
    State(state): State<SharedState>,
    headers: HeaderMap,
    payload: Result<Json<SettingsRequest>, JsonRejection>,
) -> ApiResult<impl IntoResponse> {
    let Json(request) =
        payload.map_err(|error| ApiError::bad_request(format!("Invalid settings JSON: {}", error.status())))?;
    let mut settings = request.settings;
    let mut nvs = state.nvs.write().await;
    let mut current = state.config.write().await;
    may_configure(&state, &current, &headers)?;
    let mut admin_token_hash = current.admin_token_hash;
    if !request.admin_token.is_empty() || admin_token_hash.is_none() {
        let token = request.admin_token;
        if !(16..=128).contains(&token.len()) || !token.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err(ApiError::bad_request(
                "Use an admin token of 16 to 128 characters without spaces",
            ));
        }
        admin_token_hash = Some(token_hash(&token));
    }

    if request.clear_wifi_pass {
        settings.wifi_pass.clear();
    } else if settings.wifi_pass.is_empty() {
        settings.wifi_pass.clone_from(&current.settings.wifi_pass);
    }
    if request.clear_meter_key {
        settings.meter_key.clear();
    } else if settings.meter_key.is_empty() {
        settings.meter_key.clone_from(&current.settings.meter_key);
    }
    if settings.mqtt_url.is_empty() {
        settings.mqtt_url.clone_from(&current.settings.mqtt_url);
    }
    // Never send the password of one broker to another.
    if request.clear_mqtt_password {
        settings.mqtt_password.clear();
    } else if settings.mqtt_password.is_empty()
        && broker::host(&settings.mqtt_url) == broker::host(&current.settings.mqtt_url)
    {
        settings.mqtt_password.clone_from(&current.settings.mqtt_password);
    }
    settings.validate_mqtt().map_err(ApiError::bad_request)?;
    if settings.v4mask > 30 {
        return Err(ApiError::bad_request("IPv4 mask bits must be between 0 and 30"));
    }
    if !settings.wifi_wpa2ent {
        settings.wifi_username.clear();
    }
    if settings.v4dhcp {
        settings.v4addr = net::Ipv4Addr::UNSPECIFIED;
        settings.v4mask = 0;
        settings.v4gw = net::Ipv4Addr::UNSPECIFIED;
        settings.dns1 = net::Ipv4Addr::UNSPECIFIED;
        settings.dns2 = net::Ipv4Addr::UNSPECIFIED;
    }

    let config = MyConfig {
        settings,
        mqtt_discovery: request.mqtt_discovery,
        admin_token_hash,
    };
    config
        .to_nvs(&mut nvs)
        .map_err(|error| ApiError::bad_request(format!("{error:#}")))?;
    *current = config;
    drop(current);
    drop(nvs);
    schedule_reboot(state);
    Ok(Json(
        serde_json::json!({"ok": true, "message": "Settings saved, rebooting"}),
    ))
}

async fn reset_conf(State(state): State<SharedState>, headers: HeaderMap) -> ApiResult<impl IntoResponse> {
    let mut nvs = state.nvs.write().await;
    let mut current = state.config.write().await;
    require_admin(&current.admin_token_hash, &headers)?;
    let config = MyConfig::reset_nvs(&mut nvs).context("Could not reset settings")?;
    *current = config;
    drop(current);
    drop(nvs);
    schedule_reboot(state);
    Ok(Json(
        serde_json::json!({"ok": true, "message": "Settings reset, rebooting"}),
    ))
}

async fn update_fw(
    State(state): State<SharedState>,
    headers: HeaderMap,
    payload: Result<Form<UpdateFirmware>, FormRejection>,
) -> ApiResult<Response<Body>> {
    require_admin(&state.config.read().await.admin_token_hash, &headers)?;
    let Form(request) =
        payload.map_err(|error| ApiError::bad_request(format!("Invalid firmware URL form: {}", error.status())))?;
    let url = request.url.trim();
    let ca_pem = request.ca_pem.trim();
    let https = url.starts_with("https://");
    if url.len() > MAX_FIRMWARE_URL_BYTES || !https && !url.starts_with("http://") {
        return Err(ApiError::bad_request(
            "Use an HTTP(S) firmware URL of at most 512 bytes",
        ));
    }
    if !ca_pem.is_empty() && !(https && is_certificate(ca_pem, MAX_CA_PEM_BYTES)) {
        return Err(ApiError::bad_request(
            "Use HTTPS and a PEM CA certificate of at most 4096 bytes",
        ));
    }
    if request.insecure && !ca_pem.is_empty() {
        return Err(ApiError::bad_request(
            "Either provide a CA certificate or skip certificate verification, not both",
        ));
    }
    let result = ota::download(state, url.to_owned(), ca_pem.to_owned(), request.insecure).map_err(update_conflict)?;
    Box::pin(update_result(result)).await
}

async fn upload_fw(State(state): State<SharedState>, request: Request) -> ApiResult<Response<Body>> {
    require_admin(&state.config.read().await.admin_token_hash, request.headers())?;
    let (writer, result) = ota::upload(state).map_err(update_conflict)?;
    let mut body = request.into_body();
    loop {
        match Box::pin(timeout(BODY_TIMEOUT, body.frame())).await {
            Ok(Some(Ok(frame))) => {
                if let Ok(bytes) = frame.into_data()
                    && writer.send(Some(Bytes::copy_from_slice(&bytes))).await.is_err()
                {
                    break;
                }
            }
            Ok(None) => {
                let _ = writer.send(None).await;
                break;
            }
            _ => break,
        }
    }
    drop(writer);
    Box::pin(update_result(result)).await
}

fn update_conflict(error: anyhow::Error) -> ApiError {
    ApiError::Request(StatusCode::CONFLICT, error.to_string())
}

async fn update_result(result: ota::Outcome) -> ApiResult<Response<Body>> {
    result
        .await
        .context("Update worker did not report a result")?
        .map_err(|error| ApiError::bad_request(format!("{error:#}")))?;
    Ok(Json(serde_json::json!({"ok": true, "message": "Firmware updated, rebooting"})).into_response())
}
