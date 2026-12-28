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
    match &meter {
        Some(([id0, id1, id2, id3], _)) => info!("Meter ID: {id3:02X}{id2:02X}{id1:02X}{id0:02X}, key configured"),
        None => warn!("No valid meter ID and key are configured. Listening only to list nearby meters"),
    }

    let configured = meter.is_some();
    let result = Box::pin(receive(&state, &mut radio, meter)).await;
    if configured {
        return result;
    }
    // A board without a working radio must stay reachable until it has been set up.
    warn!("Radio idle until a valid meter ID and key are configured: {result:?}");
    std::future::pending().await
}

async fn receive(state: &MyState, radio: &mut Cc1101Radio<'_>, meter: Option<([u8; 4], [u8; 16])>) -> AppResult<()> {
    radio.init()?;
    if meter.is_none() && !radio.is_present()? {
        return Err(AppError::Message("no CC1101 radio found".into()));
    }

    info!("Waiting for wMBus packets...");
    loop {
        let Some((payload, rssi_dbm)) = radio.wait_for_packet(RADIO_WAIT_SECS).await? else {
            // Watchdog timeout, restart radio
            warn!("No packets received in {RADIO_WAIT_SECS} s, restarting radio...");
            radio.restart_radio()?;
            state.radio_restarts.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            continue;
        };
        let received_at = Instant::now();
        match MeterHeader::parse(&payload) {
            Ok(header) => {
                info!(
                    "wMBus: meter {} ({}, {}), {rssi_dbm:.1} dBm",
                    header.serial(),
                    header.manufacturer(),
                    header.medium()
                );
                state.heard_meters.write().await.record(header, rssi_dbm, received_at);
            }
            Err(error) => info!("wMBus: packet ignored, {error}, {rssi_dbm:.1} dBm"),
        }
        let Some(data) = meter.as_ref().and_then(|(id, key)| parse_frame(&payload, id, key)) else {
            continue;
        };
        let reading = MeterReading::new(&data, Utc::now());
        info!("Meter reading: {reading:?}");
        *state.latest_data.write().await = Some(reading);
        *state.meter_reception.write().await = Some(MeterReception { rssi_dbm, received_at });
        *state.data_updated.write().await = true;
        // The next packet will not come very soon, so we can sleep here safely
        state.led_on().await?;
        sleep(Duration::from_millis(2000)).await;
        state.led_off().await?;
    }
}
// EOF
