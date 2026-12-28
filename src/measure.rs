// measure.rs — Radio reception + wMBus data pipeline

use std::time::Instant;

use crate::*;

// Radio watchdog timeout: restart if no packet in set time
const RADIO_WAIT_SECS: u64 = 600;

pub async fn read_meter(state: Arc<Pin<Box<MyState>>>, mut radio: Cc1101Radio<'_>) -> AppResult<()> {
    loop {
        if *state.net_up.read().await {
            break;
        }
        sleep(Duration::from_secs(5)).await;
    }
    info!("Network is up.");

    // Parse meter config
    let meter = {
        let config = state.config.read().await;
        config.settings.meter_id_bytes().zip(config.settings.meter_key_bytes())
    };
    let Some((meter_id, meter_key)) = meter else {
        warn!("Radio idle until a valid meter ID and key are configured");
        return std::future::pending().await;
    };

    info!(
        "Meter ID: {:02X}{:02X}{:02X}{:02X}, key configured. Initializing radio...",
        meter_id[0], meter_id[1], meter_id[2], meter_id[3]
    );

    radio.init()?;

    info!("Waiting for wMBus packets...");
    loop {
        match radio.wait_for_packet(RADIO_WAIT_SECS).await? {
            Some((payload, rssi_dbm)) => {
                let received_at = Instant::now();
                info!("Got wMBus packet ({} bytes), parsing...", payload.len());
                match parse_frame(&payload, &meter_id, &meter_key) {
                    Some(data) => {
                        let reading = MeterReading::new(&data, Utc::now());
                        info!("Meter reading: {:?}", reading);
                        *state.latest_data.write().await = Some(reading);
                        *state.meter_reception.write().await = Some(MeterReception { rssi_dbm, received_at });
                        *state.data_updated.write().await = true;
                        // The next packet will not come very soon, so we can sleep here safely
                        state.led_on().await?;
                        sleep(Duration::from_millis(2000)).await;
                        state.led_off().await?;
                    }
                    None => {
                        info!("Packet did not yield a valid reading");
                    }
                }
            }
            None => {
                // Watchdog timeout, restart radio
                warn!("No packets received in {RADIO_WAIT_SECS} s, restarting radio...");
                radio.restart_radio()?;
                state.radio_restarts.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }
    }
}
// EOF
