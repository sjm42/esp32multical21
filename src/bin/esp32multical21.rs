// bin/esp32multical21.rs

#![warn(clippy::large_futures)]

use esp_idf_svc::{eventloop::EspSystemEventLoop, timer::EspTaskTimerService};
use esp_idf_sys::esp;
use esp32multical21::*;

const CONFIG_RESET_COUNT: i32 = 9;
const BUTTON_POLL_MS: u64 = 500;
const BUTTON_BLINK_MS: u64 = 500;
const BUTTON_COUNTDOWN_STEP_MS: u64 = 500;

mod descriptor {
    #![allow(unexpected_cfgs)]
    esp_idf_sys::esp_app_desc!(true);
}

fn main() {
    esp_idf_sys::link_patches();
    logging::install();
    info!(target: logging::SERIAL_ONLY, "Reset reason: {}", unsafe { esp_idf_sys::esp_reset_reason() });

    if let Err(error) = run() {
        error!(target: logging::SERIAL_ONLY, "Fatal error: {error:#}");
        error!(target: logging::SERIAL_ONLY, "Rebooting...");
        FreeRtos::delay_ms(3000);
        esp_idf_hal::reset::restart();
    }
}

fn run() -> anyhow::Result<()> {
    #[allow(clippy::needless_update)]
    let config = esp_idf_sys::esp_vfs_eventfd_config_t {
        max_fds: 1,
        ..Default::default()
    };
    esp! { unsafe { esp_idf_sys::esp_vfs_eventfd_register(&config) } }?;

    info!("Hello.");
    info!("Starting up.");

    let sysloop = EspSystemEventLoop::take()?;
    let timer = EspTaskTimerService::new()?;
    let nvs_default_partition = nvs::EspDefaultNvsPartition::take()?;

    let ns = env!("CARGO_BIN_NAME");
    let mut nvs = nvs::EspNvs::new(nvs_default_partition.clone(), ns, true)?;
    info!("Got namespace {ns:?} from default partition");

    let config = match MyConfig::from_nvs(&nvs) {
        None => {
            error!("Could not read nvs config, using defaults");
            let c = MyConfig::default();
            c.to_nvs(&mut nvs)?;
            info!("Successfully saved default config to nvs.");
            c
        }
        Some(c) => c,
    };

    let ap_mode = matches!(nvs.get_u8(AP_MODE_NVS_KEY)?, Some(1));
    if ap_mode {
        info!("One-shot AP mode requested for this boot.");
        let _ = nvs.remove(AP_MODE_NVS_KEY)?;
    }

    let ota_slot = {
        let running_slot = EspOta::new()?.get_running_slot()?;
        let slot = format!("{} ({:?})", running_slot.label, running_slot.state);
        info!("OTA slot: {slot}");
        slot
    };

    let peripherals = Peripherals::take()?;
    let pins = peripherals.pins;

    #[cfg(feature = "esp32-c3")]
    #[rustfmt::skip]
    let io_pins = (
        pins.gpio9,  // BOOT
        pins.gpio4,  // SCK
        pins.gpio6,  // MOSI
        pins.gpio5,  // MISO
        pins.gpio7,  // CS
        pins.gpio10, // GDO0
        pins.gpio8,  // LED
    );
    #[cfg(all(not(feature = "esp32-c3"), feature = "esp-wroom-32"))]
    #[rustfmt::skip]
    let io_pins = (
        pins.gpio0,  // BOOT
        pins.gpio18, // SCK
        pins.gpio23, // MOSI
        pins.gpio19, // MISO
        pins.gpio5,  // CS
        pins.gpio4,  // GDO0
        pins.gpio2,  // LED
    );

    let button = PinDriver::input(io_pins.0.degrade_input(), Pull::Up)?;
    let driver = spi::SpiDriver::new(
        peripherals.spi2,
        io_pins.1,
        io_pins.2,
        Some(io_pins.3),
        &spi::SpiDriverConfig::new(),
    )?;
    let spi_cfg = spi::config::Config::new().baudrate(Hertz(4_000_000));
    let dev = spi::SpiDeviceDriver::new(&driver, Some(io_pins.4), &spi_cfg)?;
    let gdo0 = PinDriver::input(io_pins.5.degrade_input(), Pull::Floating)?;
    let led = PinDriver::output(io_pins.6.degrade_output())?;

    // Create CC1101 radio
    let radio = Cc1101Radio::new(dev, gdo0);

    let wifidriver = WifiDriver::new(peripherals.modem, sysloop.clone(), Some(nvs_default_partition))?;

    let state = Box::pin(MyState::new(ap_mode, config, nvs, ota_slot, led));
    let shared_state = Arc::new(state);

    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(Box::pin(async move {
            shared_state.led_off().await.ok();
            let wifi_loop = WifiLoop {
                state: shared_state.clone(),
            };

            if shared_state.ap_mode {
                info!("Entering AP recovery loop...");
                tokio::select! {
                    result = Box::pin(poll_reset(shared_state.clone(), button)) => { error!("poll_reset() ended: {result:?}"); }
                    result = Box::pin(run_api_server(shared_state.clone())) => { error!("run_api_server() ended: {result:?}"); }
                    result = Box::pin(wifi_loop.run(wifidriver, sysloop, timer)) => { error!("wifi_loop.run() ended: {result:?}"); }
                };
            } else {
                info!("Entering main loop...");
                tokio::select! {
                    result = Box::pin(poll_reset(shared_state.clone(), button)) => { error!("poll_reset() ended: {result:?}"); }
                    result = Box::pin(read_meter(shared_state.clone(), radio)) => { error!("poll_sensors() ended: {result:?}"); }
                    result = Box::pin(run_mqtt(shared_state.clone())) => { error!("run_mqtt() ended: {result:?}"); }
                    result = Box::pin(run_api_server(shared_state.clone())) => { error!("run_api_server() ended: {result:?}"); }
                    result = Box::pin(run_esphome_api(shared_state.clone())) => { error!("run_esphome_api() ended: {result:?}"); }
                    result = Box::pin(run_mdns(shared_state.clone())) => { error!("run_mdns() ended: {result:?}"); }
                    result = Box::pin(wifi_loop.run(wifidriver, sysloop, timer)) => { error!("wifi_loop.run() ended: {result:?}"); }
                };
            }
        }));

    info!("main() finished, reboot.");
    FreeRtos::delay_ms(3000);
    esp_idf_hal::reset::restart();
}

async fn poll_reset(mut state: Arc<Pin<Box<MyState>>>, button: PinDriver<'_, Input>) -> AppResult<()> {
    loop {
        sleep(Duration::from_millis(BUTTON_POLL_MS)).await;
        if *state.reset.read().await {
            esp_idf_hal::reset::restart();
        }

        if button.is_low() {
            Box::pin(reset_button(&mut state, &button)).await?;
        }
    }
}

async fn reset_button<'a>(
    state: &mut Arc<std::pin::Pin<Box<MyState>>>,
    button: &PinDriver<'a, Input>,
) -> AppResult<()> {
    let mut reset_cnt = CONFIG_RESET_COUNT;
    let mut blink_on = true;
    let mut blink_elapsed_ms: u64 = 0;
    let mut countdown_elapsed_ms: u64 = 0;

    while button.is_low() {
        if countdown_elapsed_ms == 0 {
            let msg = format!("Reset? {reset_cnt}");
            error!("{msg}");

            if reset_cnt == 0 {
                error!("Factory resetting...");
                state.led_on().await?;

                {
                    let mut nvs = state.nvs.write().await;
                    MyConfig::reset_nvs(&mut nvs)?;
                    let _ = nvs.remove(AP_MODE_NVS_KEY)?;
                }
                sleep(Duration::from_millis(2000)).await;
                esp_idf_hal::reset::restart();
            }

            reset_cnt = reset_cnt.saturating_sub(1);
        }

        if blink_elapsed_ms == 0 {
            state.set_led(blink_on).await?;
            blink_on = !blink_on;
        }

        sleep(Duration::from_millis(BUTTON_POLL_MS)).await;
        blink_elapsed_ms = blink_elapsed_ms.saturating_add(BUTTON_POLL_MS) % BUTTON_BLINK_MS;
        countdown_elapsed_ms = countdown_elapsed_ms.saturating_add(BUTTON_POLL_MS) % BUTTON_COUNTDOWN_STEP_MS;
    }

    if state.ap_mode {
        state.led_on().await?;
    } else {
        state.led_off().await?;
        info!("Short button press, rebooting into AP mode for manual configuration.");
        state.request_ap_mode_on_next_boot().await?;
        sleep(Duration::from_millis(250)).await;
        esp_idf_hal::reset::restart();
    }

    Ok(())
}

async fn run_mdns(state: Arc<Pin<Box<MyState>>>) -> AppResult<()> {
    // Wait for WiFi to be up before starting mDNS
    loop {
        if *state.net_up.read().await {
            break;
        }
        sleep(Duration::from_millis(500)).await;
    }

    let mut mdns = EspMdns::take()?;
    mdns.set_hostname("esp32multical21")?;
    mdns.set_instance_name(format!("Multical21 Water Meter ({})", FW_VERSION))?;
    mdns.add_service(None, "_http", "_tcp", 80, &[])?;
    info!("mDNS started: http://esp32multical21.local/");

    // Keep mDNS alive forever
    loop {
        sleep(Duration::from_secs(60)).await;
    }
}

// EOF
