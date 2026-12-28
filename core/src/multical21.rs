// multical21.rs — Kamstrup Multical 21 water meter data parsing

use log::{info, warn};

use crate::wmbus::crc16_en13757;

/// Values decoded from one telegram.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeterData {
    pub total_l: u32,
    pub month_start_l: u32,
    pub flow_temp: u8,
    pub ambient_temp: u8,
    pub info_codes: InfoCodes,
}

/// The meter's 16-bit status field (DIF/VIF `02 FF20`).
///
/// Bits 0-3 are the active alarms. Bits 4-15 hold a 3-bit duration for each alarm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InfoCodes(pub u16);

impl InfoCodes {
    /// There is no water in the meter.
    pub fn dry(self) -> bool {
        self.0 & 0x1 != 0
    }

    /// Water flows through the meter backwards.
    pub fn reverse_flow(self) -> bool {
        self.0 & 0x2 != 0
    }

    /// Water has not stopped flowing for a continuous hour during the last 24 hours.
    pub fn leak(self) -> bool {
        self.0 & 0x4 != 0
    }

    /// The flow has been high for half an hour.
    pub fn burst(self) -> bool {
        self.0 & 0x8 != 0
    }
}

fn read_u16_le(data: &[u8], offset: usize) -> Option<u16> {
    let end = offset.checked_add(size_of::<u16>())?;
    let bytes = data.get(offset..end)?.try_into().ok()?;
    Some(u16::from_le_bytes(bytes))
}

fn read_u32_le(data: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(size_of::<u32>())?;
    let bytes = data.get(offset..end)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

/// Parse decrypted Multical 21 payload into MeterData.
/// Decrypted data layout (matching C++ reference):
///   [0..2]  = CRC-16 of [2..end]
///   [2]     = CI field (0x79 = compact, 0x78 = long)
///   [3..]   = frame data (offsets below are absolute from data[0])
pub(crate) fn parse_multical21(data: &[u8]) -> Option<MeterData> {
    if data.len() < 3 {
        warn!("Multical21: Decrypted data too short ({} bytes)", data.len());
        return None;
    }

    // Verify CRC: data[0..2] = CRC of data[2..end]
    let crc_bytes = data.get(..2)?.try_into().ok()?;
    let read_crc = u16::from_le_bytes(crc_bytes);
    let calc_crc = crc16_en13757(data.get(2..)?);
    if read_crc != calc_crc {
        warn!("Multical21: CRC mismatch (read={:04X} calc={:04X})", read_crc, calc_crc);
        info!("Multical21: data[{}]: {:02X?}", data.len(), data);
        return None;
    }

    let ci = *data.get(2)?;
    info!("Multical21: CI={:02X} CRC OK", ci);

    let reading = match ci {
        0x79 => {
            info!("Multical21: parsing compact dataframe (CI=0x79)");
            if data.len() < 19 {
                warn!("Multical21: Compact frame too short ({} bytes)", data.len());
                None
            } else {
                // Parse compact frame (CI=0x79).
                // Absolute offsets from decrypted data start:
                //   [3..5]:   format signature (CRC-16 of the long frame's DIF/VIF headers)
                //   [5..7]:   CRC-16 of the corresponding long frame
                //   [7..9]:   info codes (u16 LE)
                //   [9..13]:  total volume (u32 LE, liters)
                //   [13..17]: target volume (u32 LE, liters)
                //   [17]:     flow temperature
                //   [18]:     ambient temperature
                let total_l = read_u32_le(data, 9)?;
                let month_start_l = read_u32_le(data, 13)?;
                Some(MeterData {
                    total_l,
                    month_start_l,
                    flow_temp: *data.get(17)?,
                    ambient_temp: *data.get(18)?,
                    info_codes: InfoCodes(read_u16_le(data, 7)?),
                })
            }
        }
        0x78 => {
            info!("Multical21: parsing long dataframe (CI=0x78)");
            if data.len() < 30 {
                warn!("Multical21: Long frame too short ({} bytes)", data.len());
                None
            } else {
                // Parse long frame (CI=0x78).
                // Absolute offsets from decrypted data start:
                //   [6..8]:   info codes (u16 LE)
                //   [10..14]: total volume (u32 LE, liters)
                //   [16..20]: target volume (u32 LE, liters)
                //   [23]:     flow temperature
                //   [29]:     ambient temperature
                let total_l = read_u32_le(data, 10)?;
                let month_start_l = read_u32_le(data, 16)?;
                Some(MeterData {
                    total_l,
                    month_start_l,
                    flow_temp: *data.get(23)?,
                    ambient_temp: *data.get(29)?,
                    info_codes: InfoCodes(read_u16_le(data, 6)?),
                })
            }
        }
        _ => {
            warn!("Multical21: Unknown CI field 0x{:02X}", ci);
            None
        }
    };
    info!("Multical21 parsed reading: {reading:#?}");
    reading
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Prefix the CRC that the meter sends in front of the decrypted payload.
    fn with_crc(payload: &[u8]) -> Vec<u8> {
        [&crc16_en13757(payload).to_le_bytes(), payload].concat()
    }

    #[test]
    fn compact_frame_from_a_real_dry_meter() {
        // The decrypted payload of a sample telegram published with wmbusmeters, with the meter's own CRC (7F17).
        let data = [
            0x7F, 0x17, 0x79, 0xED, 0xA8, 0x6A, 0xB6, 0x71, 0x00, 0x08, 0x19, 0x00, 0x00, 0x08, 0x19, 0x00, 0x00, 0x7F,
            0x13,
        ];
        let expected = MeterData {
            total_l: 6408,
            month_start_l: 6408,
            flow_temp: 127,
            ambient_temp: 19,
            info_codes: InfoCodes(0x0071),
        };
        assert_eq!(parse_multical21(&data), Some(expected));
    }

    #[test]
    fn compact_info_codes_are_not_the_format_signature() {
        // Format 61EB, whose high byte 1.x releases reported as info code 97.
        let data = with_crc(&[
            0x79, 0xEB, 0x61, 0x12, 0x34, 0x00, 0x00, 0x53, 0xC5, 0x06, 0x00, 0x9C, 0xB4, 0x06, 0x00, 4, 14,
        ]);
        let expected = MeterData {
            total_l: 443_731,
            month_start_l: 439_452,
            flow_temp: 4,
            ambient_temp: 14,
            info_codes: InfoCodes(0),
        };
        assert_eq!(parse_multical21(&data), Some(expected));
    }

    #[test]
    fn long_frame_with_a_leak() {
        let data = with_crc(&[
            0x78, // CI
            0x02, 0xFF, 0x20, 0x04, 0x08, // info codes
            0x04, 0x13, 0x53, 0xC5, 0x06, 0x00, // total
            0x44, 0x13, 0x9C, 0xB4, 0x06, 0x00, // month start
            0xA1, 0x01, 0x5B, 4, // water temperature
            0x81, 0x01, 0xE7, 0xFF, 0x0F, 14, // ambient temperature
        ]);
        let expected = MeterData {
            total_l: 443_731,
            month_start_l: 439_452,
            flow_temp: 4,
            ambient_temp: 14,
            info_codes: InfoCodes(0x0804),
        };
        assert_eq!(parse_multical21(&data), Some(expected));
    }

    #[test]
    fn each_alarm_has_its_own_bit_and_durations_are_ignored() {
        let alarms = |code| {
            let info = InfoCodes(code);
            [info.dry(), info.reverse_flow(), info.leak(), info.burst()]
        };
        assert_eq!(alarms(0xFFF0), [false; 4]);
        assert_eq!(alarms(0x0001), [true, false, false, false]);
        assert_eq!(alarms(0x0002), [false, true, false, false]);
        assert_eq!(alarms(0x0004), [false, false, true, false]);
        assert_eq!(alarms(0x0008), [false, false, false, true]);
    }

    #[test]
    fn rejects_corrupt_short_and_unknown_frames() {
        let mut data = with_crc(&[0x79; 17]);
        assert!(parse_multical21(&data).is_some());
        data[9] ^= 1;
        assert_eq!(parse_multical21(&data), None);
        assert_eq!(parse_multical21(&with_crc(&[0x79; 16])), None);
        assert_eq!(parse_multical21(&with_crc(&[0x78; 27])), None);
        assert_eq!(parse_multical21(&with_crc(&[0x77; 30])), None);
        assert_eq!(parse_multical21(&[]), None);
    }
}
