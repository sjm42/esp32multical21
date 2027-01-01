//! Stream firmware to the inactive OTA slot on a dedicated thread, and check its signature before booting it.

use std::{
    ffi::{CStr, CString, c_int, c_void},
    sync::atomic::Ordering::SeqCst,
    time::Instant,
};

use anyhow::{Context, ensure};
use axum::body::Bytes;
use esp_idf_svc::{
    http::{
        Method,
        client::{Configuration, FollowRedirectsPolicy},
    },
    ota::EspFirmwareInfoLoad,
};
use esp_idf_sys as sys;
use multical21_core::SignedImage;
use semver::Version;
use sha2::{Digest, Sha256};
use tokio::sync::{mpsc, oneshot};

use crate::*;

pub(crate) type Upload = mpsc::Sender<Option<Bytes>>;
pub(crate) type Outcome = oneshot::Receiver<anyhow::Result<()>>;
/// Public key in DER format from `make_ota_key`. Without one, the device accepts unsigned firmware.
const PUBLIC_KEY: Option<&[u8]> = include!(concat!(env!("OUT_DIR"), "/ota_public_key.rs"));
pub(crate) const SIGNATURE_REQUIRED: bool = PUBLIC_KEY.is_some();
const IMAGE_HEADER_LEN: usize = size_of::<sys::esp_image_header_t>()
    + size_of::<sys::esp_image_segment_header_t>()
    + size_of::<sys::esp_app_desc_t>();
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(200);
// The C3's HTTPS test used about 4.2 KiB at its deepest call.
const WORKER_STACK_BYTES: usize = 8 * 1024;

pub(crate) fn upload(state: Arc<Pin<Box<MyState>>>) -> anyhow::Result<(Upload, Outcome)> {
    let (writer, mut reader) = mpsc::channel(1);
    let result = start(state, move || {
        write(|| reader.blocking_recv().context("Upload interrupted"))
    })?;
    Ok((writer, result))
}

pub(crate) fn download(
    state: Arc<Pin<Box<MyState>>>,
    url: String,
    ca_pem: String,
    insecure: bool,
) -> anyhow::Result<Outcome> {
    start(state, move || {
        let started = Instant::now();
        // Keep the store alive until after the HTTP connection is dropped.
        let ca = CaStore::load(&ca_pem)?;
        let mut connection = open(url, ca.is_some(), insecure)?;
        let mut buffer = vec![0_u8; 4096];
        write(|| {
            ensure!(started.elapsed() < DOWNLOAD_TIMEOUT, "Firmware download timed out");
            let len = connection.read(&mut buffer).context("Firmware download failed")?;
            Ok((len > 0).then(|| Bytes::copy_from_slice(&buffer[..len])))
        })
    })
}

/// Only the update worker enables the ESP-TLS global CA store, and only for one download.
struct CaStore;

impl CaStore {
    fn load(pem: &str) -> anyhow::Result<Option<Self>> {
        if pem.is_empty() {
            return Ok(None);
        }
        let pem = CString::new(pem).context("CA certificate contains a NUL byte")?;
        let bytes = pem.as_bytes_with_nul();
        let store = Self;
        // ESP-TLS parses and owns the certificate data before returning.
        sys::esp!(unsafe { sys::esp_tls_set_global_ca_store(bytes.as_ptr(), bytes.len() as u32) })
            .context("Could not load the firmware server's CA certificate")?;
        Ok(Some(store))
    }
}

impl Drop for CaStore {
    fn drop(&mut self) {
        unsafe { sys::esp_tls_free_global_ca_store() };
    }
}

/// Accept any server certificate on one connection.
///
/// ESP-TLS requires verification just before it calls the `crt_bundle_attach` hook, so the hook can relax it.
/// Firmware downloads and MQTT choose this separately, while `CONFIG_ESP_TLS_SKIP_SERVER_CERT_VERIFY` would change the
/// default for both.
pub(crate) unsafe extern "C" fn skip_verification(conf: *mut c_void) -> sys::esp_err_t {
    unsafe { sys::mbedtls_ssl_conf_authmode(conf.cast(), sys::MBEDTLS_SSL_VERIFY_NONE as c_int) };
    sys::ESP_OK
}

fn open(mut url: String, custom_ca: bool, insecure: bool) -> anyhow::Result<EspHttpConnection> {
    if insecure {
        warn!("TLS certificate verification is disabled for this firmware download");
    }
    for _ in 0..5 {
        let https = url.starts_with("https://");
        ensure!(
            !https || insecure || clock_is_set(),
            "The device clock has not synchronized. Try HTTPS again after time sync or upload the firmware file."
        );
        let mut connection = EspHttpConnection::new(&Configuration {
            timeout: Some(Duration::from_secs(20)),
            follow_redirects_policy: FollowRedirectsPolicy::FollowNone,
            use_global_ca_store: custom_ca,
            crt_bundle_attach: if insecure {
                Some(skip_verification)
            } else if custom_ca {
                None
            } else {
                Some(sys::esp_crt_bundle_attach)
            },
            buffer_size: Some(2048),
            buffer_size_tx: Some(2048),
            ..Default::default()
        })?;
        connection.initiate_request(Method::Get, &url, &[]).with_context(|| {
            if https && !insecure {
                "Could not request firmware over HTTPS. Check the server hostname and trusted certificate."
            } else {
                "Could not request firmware"
            }
        })?;
        connection
            .initiate_response()
            .context("Firmware server did not respond")?;
        match connection.status() {
            200 => {
                info!(
                    "Firmware server responded over {}",
                    if https { "HTTPS" } else { "HTTP" }
                );
                return Ok(connection);
            }
            301 | 302 | 303 | 307 | 308 => {
                let next = connection.header("Location").unwrap_or_default();
                ensure!(
                    next.starts_with("https://") || url.starts_with("http://") && next.starts_with("http://"),
                    "Unsupported firmware redirect"
                );
                url = next.to_owned();
            }
            status => anyhow::bail!("Firmware server returned HTTP {status}"),
        }
    }
    anyhow::bail!("Too many firmware redirects")
}

fn start(
    state: Arc<Pin<Box<MyState>>>,
    work: impl FnOnce() -> anyhow::Result<()> + Send + 'static,
) -> anyhow::Result<Outcome> {
    ensure!(
        !state.updating.swap(true, SeqCst),
        "A firmware update is already running"
    );
    let (done, result) = oneshot::channel();
    let worker_state = state.clone();
    let task = std::thread::Builder::new()
        .name("ota".into())
        .stack_size(WORKER_STACK_BYTES)
        .spawn(move || {
            let started = Instant::now();
            while worker_state.mqtt_active.load(SeqCst) && started.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(50));
            }
            let outcome = if worker_state.mqtt_active.load(SeqCst) {
                Err(anyhow::anyhow!("MQTT session did not pause for the update"))
            } else {
                info!("Firmware update started");
                work()
            };
            let updated = outcome.is_ok();
            let unused_stack = unsafe { sys::uxTaskGetStackHighWaterMark(std::ptr::null_mut()) };
            let lowest_heap = unsafe { sys::esp_get_minimum_free_heap_size() };
            info!("OTA worker: {unused_stack} of {WORKER_STACK_BYTES} stack bytes unused, boot heap minimum {lowest_heap} bytes");
            if let Err(error) = &outcome {
                warn!("OTA failed: {error:#}");
            } else {
                info!("Firmware update complete, rebooting soon");
            }
            let _ = done.send(outcome);
            if updated {
                std::thread::sleep(Duration::from_secs(2));
                *worker_state.reset.blocking_write() = true;
            } else {
                worker_state.updating.store(false, SeqCst);
            }
        });
    if let Err(error) = task {
        state.updating.store(false, SeqCst);
        return Err(error).context("Could not start firmware update");
    }
    Ok(result)
}

fn write(mut next: impl FnMut() -> anyhow::Result<Option<Bytes>>) -> anyhow::Result<()> {
    // The loader borrows the native C descriptor from these bytes.
    #[repr(align(16))]
    struct Header([u8; IMAGE_HEADER_LEN]);
    let mut header = Header([0; IMAGE_HEADER_LEN]);
    let mut used = 0;
    let rest = loop {
        let mut bytes = next()?.context("Incomplete firmware header")?;
        let count = bytes.len().min(header.0.len() - used);
        header.0[used..used + count].copy_from_slice(&bytes.split_to(count));
        used += count;
        if used == header.0.len() {
            break bytes;
        }
    };
    validate_header(&header.0)?;

    let mut ota = EspOta::new()?;
    let mut writer = ota.initiate_update_with_known_size(sys::OTA_WITH_SEQUENTIAL_WRITES as usize)?;
    let mut digest = Sha256::new();
    let mut image = SignedImage::default();
    let mut store = |bytes: &[u8]| {
        digest.update(bytes);
        writer.write(bytes)
    };
    image.push(&header.0, &mut store)?;
    image.push(&rest, &mut store)?;
    drop(rest);
    while let Some(bytes) = next()? {
        image.push(&bytes, &mut store)?;
    }
    let signature = image.finish(&mut store)?;
    if let Err(error) = check_signature(&digest.finalize(), signature.as_deref()) {
        drop(writer);
        erase_rejected_image()?;
        return Err(error);
    }
    writer
        .finish()
        .context("Firmware image is incomplete or invalid")?
        .activate()?;
    Ok(())
}

fn check_signature(digest: &[u8], signature: Option<&[u8]>) -> anyhow::Result<()> {
    let Some(key) = PUBLIC_KEY else {
        info!("This build has no signing key, so the firmware signature was not checked");
        return Ok(());
    };
    let signature = signature.context("Firmware is not signed")?;
    ensure!(
        unsafe { sys::psa_crypto_init() } == 0,
        "Could not start the crypto library"
    );
    let mut context = sys::mbedtls_pk_context::default();
    let valid = unsafe {
        sys::mbedtls_pk_init(&mut context);
        let valid = sys::mbedtls_pk_parse_public_key(&mut context, key.as_ptr(), key.len()) == 0
            && sys::mbedtls_pk_verify(
                &mut context,
                sys::mbedtls_md_type_t_MBEDTLS_MD_SHA256,
                digest.as_ptr(),
                digest.len(),
                signature.as_ptr(),
                signature.len(),
            ) == 0;
        sys::mbedtls_pk_free(&mut context);
        valid
    };
    ensure!(valid, "Firmware signature does not match this device's key");
    info!("Firmware signature is valid");
    Ok(())
}

/// Make sure the bootloader can never fall back to an image that failed the signature check.
fn erase_rejected_image() -> anyhow::Result<()> {
    let slot = unsafe { sys::esp_ota_get_next_update_partition(std::ptr::null()) };
    ensure!(!slot.is_null(), "Could not find the rejected firmware");
    sys::esp!(unsafe { sys::esp_partition_erase_range(slot, 0, 4096) }).context("Could not erase the rejected firmware")
}

fn validate_header(header: &[u8; IMAGE_HEADER_LEN]) -> anyhow::Result<()> {
    let info = EspFirmwareInfoLoad
        .fetch_native(header)
        .context("Invalid firmware header")?;
    ensure!(info.image_header.magic == 0xE9, "Invalid firmware image");
    ensure!(
        info.app_desc.magic_word == sys::ESP_APP_DESC_MAGIC_WORD,
        "Invalid application descriptor"
    );
    let chip = info.image_header.chip_id;
    ensure!(
        u32::from(chip) == sys::CONFIG_IDF_FIRMWARE_CHIP_ID,
        "Firmware targets a different chip"
    );
    let name = CStr::from_bytes_until_nul(&info.app_desc.project_name)?.to_str()?;
    ensure!(
        name == env!("CARGO_PKG_NAME"),
        "Firmware belongs to a different project"
    );
    let version = CStr::from_bytes_until_nul(&info.app_desc.version)?.to_str()?;
    ensure!(
        Version::parse(version)? >= Version::parse(FW_VERSION)?,
        "Firmware is older than {FW_VERSION}"
    );
    Ok(())
}
