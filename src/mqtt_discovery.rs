//! Home Assistant discovery for the meter's existing MQTT state topic.

use serde_json::{Value, json};

struct Sensor {
    field: &'static str,
    name: &'static str,
    unit: &'static str,
    device_class: &'static str,
    state_class: &'static str,
    source: &'static str,
}

const SENSORS: [Sensor; 5] = [
    Sensor {
        field: "total_m3",
        name: "Total water usage",
        unit: "m³",
        device_class: "water",
        state_class: "total_increasing",
        source: "meter",
    },
    Sensor {
        field: "month_start_m3",
        name: "Water usage at month start",
        unit: "m³",
        device_class: "water",
        state_class: "",
        source: "meter",
    },
    Sensor {
        field: "flow_temp",
        name: "Water temperature",
        unit: "°C",
        device_class: "temperature",
        state_class: "measurement",
        source: "meter",
    },
    Sensor {
        field: "ambient_temp",
        name: "Ambient temperature",
        unit: "°C",
        device_class: "temperature",
        state_class: "measurement",
        source: "meter",
    },
    Sensor {
        field: "uptime",
        name: "Uptime",
        unit: "s",
        device_class: "duration",
        state_class: "measurement",
        source: "uptime",
    },
];

pub(crate) fn messages<'a>(id: &'a str, topic: &'a str, enabled: bool) -> impl Iterator<Item = (String, String)> + 'a {
    SENSORS.iter().map(move |sensor| {
        let config_topic = format!("homeassistant/sensor/{id}/{}/config", sensor.field);
        let payload = if enabled {
            config(id, topic, sensor).to_string()
        } else {
            String::new()
        };
        (config_topic, payload)
    })
}

fn config(id: &str, topic: &str, sensor: &Sensor) -> Value {
    let mut value = json!({
        "name": sensor.name,
        "unique_id": format!("{id}_{}", sensor.field),
        "state_topic": format!("{topic}/{}", sensor.source),
        "value_template": format!("{{{{ value_json.{} }}}}", sensor.field),
        "availability_topic": format!("{topic}/status"),
        "unit_of_measurement": sensor.unit,
        "device_class": sensor.device_class,
        "device": {
            "identifiers": [id],
            "name": "Multical21 Water Meter",
            "model": "esp32multical21",
            "sw_version": env!("CARGO_PKG_VERSION"),
        },
    });
    if !sensor.state_class.is_empty() {
        value["state_class"] = sensor.state_class.into();
    }
    if sensor.field == "uptime" {
        value["entity_category"] = "diagnostic".into();
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn water_total_uses_existing_meter_state_and_stable_unique_id() {
        let config = config("board", "watermeter", &SENSORS[0]);
        assert_eq!(config["unique_id"], "board_total_m3");
        assert_eq!(config["state_topic"], "watermeter/meter");
        assert_eq!(config["state_class"], "total_increasing");
    }

    #[test]
    fn disabling_clears_the_same_discovery_topics() {
        let enabled = messages("board", "watermeter", true);
        let disabled = messages("board", "new-topic", false);
        for ((topic, _), (cleared_topic, payload)) in enabled.zip(disabled) {
            assert_eq!(topic, cleared_topic);
            assert!(payload.is_empty());
        }
    }
}
