//! Home Assistant discovery for the meter's existing MQTT state topic.

use serde_json::{Value, json};

struct Sensor {
    component: &'static str,
    field: &'static str,
    name: &'static str,
    unit: &'static str,
    device_class: &'static str,
    state_class: &'static str,
    source: &'static str,
}

const SENSORS: [Sensor; 9] = [
    Sensor {
        component: "sensor",
        field: "total_m3",
        name: "Total water usage",
        unit: "m³",
        device_class: "water",
        state_class: "total_increasing",
        source: "meter",
    },
    Sensor {
        component: "sensor",
        field: "month_start_m3",
        name: "Water usage at month start",
        unit: "m³",
        device_class: "water",
        state_class: "",
        source: "meter",
    },
    Sensor {
        component: "sensor",
        field: "flow_temp",
        name: "Water temperature",
        unit: "°C",
        device_class: "temperature",
        state_class: "measurement",
        source: "meter",
    },
    Sensor {
        component: "sensor",
        field: "ambient_temp",
        name: "Ambient temperature",
        unit: "°C",
        device_class: "temperature",
        state_class: "measurement",
        source: "meter",
    },
    Sensor {
        component: "sensor",
        field: "uptime",
        name: "Uptime",
        unit: "s",
        device_class: "duration",
        state_class: "measurement",
        source: "uptime",
    },
    alarm("leak", "Leak", "moisture"),
    alarm("burst", "Burst", "moisture"),
    alarm("dry", "Dry", "problem"),
    alarm("reverse_flow", "Reverse flow", "problem"),
];

const fn alarm(field: &'static str, name: &'static str, device_class: &'static str) -> Sensor {
    Sensor {
        component: "binary_sensor",
        field,
        name,
        unit: "",
        device_class,
        state_class: "",
        source: "meter",
    }
}

pub fn messages<'a>(
    id: &'a str,
    topic: &'a str,
    version: &'a str,
    enabled: bool,
) -> impl Iterator<Item = (String, String)> + 'a {
    SENSORS.iter().map(move |sensor| {
        let config_topic = format!("homeassistant/{}/{id}/{}/config", sensor.component, sensor.field);
        let payload = if enabled {
            config(id, topic, version, sensor).to_string()
        } else {
            String::new()
        };
        (config_topic, payload)
    })
}

fn config(id: &str, topic: &str, version: &str, sensor: &Sensor) -> Value {
    let mut value = json!({
        "name": sensor.name,
        "unique_id": format!("{id}_{}", sensor.field),
        "state_topic": format!("{topic}/{}", sensor.source),
        "value_template": format!("{{{{ value_json.{} }}}}", sensor.field),
        "availability_topic": format!("{topic}/status"),
        "device_class": sensor.device_class,
        "device": {
            "identifiers": [id],
            "name": "Multical21 Water Meter",
            "model": "esp32multical21",
            "sw_version": version,
        },
    });
    if !sensor.unit.is_empty() {
        value["unit_of_measurement"] = sensor.unit.into();
    }
    if sensor.component == "binary_sensor" {
        value["value_template"] = format!("{{{{ 'ON' if value_json.{} else 'OFF' }}}}", sensor.field).into();
    }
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
        let config = config("board", "watermeter", "2.0.0", &SENSORS[0]);
        assert_eq!(config["unique_id"], "board_total_m3");
        assert_eq!(config["state_topic"], "watermeter/meter");
        assert_eq!(config["state_class"], "total_increasing");
    }

    #[test]
    fn alarms_are_binary_sensors() {
        let messages: Vec<_> = messages("board", "watermeter", "2.0.0", true).collect();
        let payload = |topic: &str| {
            let (_, payload) = messages.iter().find(|(name, _)| name == topic)?;
            serde_json::from_str::<Value>(payload).ok()
        };
        for (field, class) in [
            ("leak", "moisture"),
            ("burst", "moisture"),
            ("dry", "problem"),
            ("reverse_flow", "problem"),
        ] {
            let config = payload(&format!("homeassistant/binary_sensor/board/{field}/config")).unwrap_or_default();
            assert_eq!(config["device_class"], class);
            assert_eq!(
                config["value_template"],
                format!("{{{{ 'ON' if value_json.{field} else 'OFF' }}}}")
            );
            assert_eq!(config.get("unit_of_measurement"), None);
        }
        assert_eq!(messages.len(), SENSORS.len());
    }

    #[test]
    fn disabling_clears_the_same_discovery_topics() {
        let enabled = messages("board", "watermeter", "2.0.0", true);
        let disabled = messages("board", "new-topic", "2.0.0", false);
        for ((topic, _), (cleared_topic, payload)) in enabled.zip(disabled) {
            assert_eq!(topic, cleared_topic);
            assert!(payload.is_empty());
        }
    }
}
