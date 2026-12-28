//! Meters heard on the radio, decoded from the unencrypted telegram header.

use std::{fmt, time::Instant};

use crate::wmbus::crc16_en13757;

const MAX_METERS: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderError {
    /// The radio holds at most 62 bytes of a telegram.
    TooLong,
    TooShort,
    BadCrc,
    NotAMeter,
}

impl fmt::Display for HeaderError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::TooLong => "telegram too long to check",
            Self::TooShort => "telegram too short",
            Self::BadCrc => "bad CRC",
            Self::NotAMeter => "not a meter reading",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MeterHeader {
    /// Serial number in wire order.
    pub id: [u8; 4],
    manufacturer: [u8; 2],
    version: u8,
    medium: u8,
}

impl MeterHeader {
    /// Check the CRC of a C1 frame in format B and read its header. The L field counts the two CRC bytes.
    pub fn parse(raw: &[u8]) -> Result<Self, HeaderError> {
        let length = usize::from(*raw.first().ok_or(HeaderError::TooShort)?) + 1;
        if length < 13 {
            return Err(HeaderError::TooShort);
        }
        let frame = raw.get(..length).ok_or(HeaderError::TooLong)?;
        let (data, crc) = frame.split_last_chunk::<2>().ok_or(HeaderError::TooShort)?;
        if crc16_en13757(data) != u16::from_be_bytes(*crc) {
            return Err(HeaderError::BadCrc);
        }
        match *data {
            [_, 0x44, m0, m1, id0, id1, id2, id3, version, medium, ..] => Ok(Self {
                id: [id0, id1, id2, id3],
                manufacturer: [m0, m1],
                version,
                medium,
            }),
            _ => Err(HeaderError::NotAMeter),
        }
    }

    /// Serial number as printed on the meter.
    pub fn serial(&self) -> String {
        let [id0, id1, id2, id3] = self.id;
        format!("{id3:02X}{id2:02X}{id1:02X}{id0:02X}")
    }

    /// Three-letter manufacturer code, such as KAM for Kamstrup.
    pub fn manufacturer(&self) -> String {
        let code = u16::from_le_bytes(self.manufacturer);
        [10, 5, 0]
            .map(|shift| char::from(b'@' + ((code >> shift) & 0x1F) as u8))
            .iter()
            .collect()
    }

    pub fn is_multical21(&self) -> bool {
        self.manufacturer == [0x2D, 0x2C] && self.version == 0x1B
    }

    pub fn medium(&self) -> &'static str {
        match self.medium {
            0x02 => "electricity",
            0x03 => "gas",
            0x04 | 0x0C => "heat",
            0x06 => "warm water",
            0x07 => "water",
            0x08 => "heat cost allocator",
            0x0A | 0x0B => "cooling",
            0x0D => "heating and cooling",
            0x15 => "hot water",
            0x16 => "cold water",
            0x28 => "waste water",
            _ => "other",
        }
    }
}

#[derive(Clone, Debug)]
pub struct HeardMeter {
    pub header: MeterHeader,
    pub rssi_dbm: f32,
    pub last_heard: Instant,
    pub packets: u32,
}

/// The latest reception from each meter. When full, the one silent for longest makes room.
#[derive(Default)]
pub struct HeardMeters(Vec<HeardMeter>);

impl HeardMeters {
    pub fn record(&mut self, header: MeterHeader, rssi_dbm: f32, now: Instant) {
        if let Some(meter) = self.0.iter_mut().find(|meter| meter.header.id == header.id) {
            *meter = HeardMeter {
                header,
                rssi_dbm,
                last_heard: now,
                packets: meter.packets.saturating_add(1),
            };
            return;
        }
        if self.0.len() >= MAX_METERS {
            let oldest = self.0.iter().enumerate().min_by_key(|(_, meter)| meter.last_heard);
            if let Some((index, _)) = oldest {
                self.0.remove(index);
            }
        }
        self.0.push(HeardMeter {
            header,
            rssi_dbm,
            last_heard: now,
            packets: 1,
        });
    }

    /// Meters in the order they were first heard.
    pub fn iter(&self) -> impl Iterator<Item = &HeardMeter> {
        self.0.iter()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::wmbus::FRAME;

    fn meter(id: u8) -> MeterHeader {
        MeterHeader {
            id: [id, 0, 0, 0],
            manufacturer: [0x2D, 0x2C],
            version: 0x1B,
            medium: 0x16,
        }
    }

    #[test]
    fn reads_the_header_and_ignores_noise_after_the_frame() {
        let with_noise = [FRAME.as_slice(), &[0xAA; 24]].concat();
        for raw in [FRAME.as_slice(), &with_noise] {
            let header = MeterHeader::parse(raw);
            assert_eq!(header.map(|header| header.serial()), Ok("76348799".to_owned()));
            assert_eq!(header.map(|header| header.manufacturer()), Ok("KAM".to_owned()));
            assert_eq!(header.map(|header| header.medium()), Ok("cold water"));
            assert_eq!(header.map(|header| header.is_multical21()), Ok(true));
        }
    }

    #[test]
    fn rejects_damaged_and_incomplete_frames() {
        for index in 1..FRAME.len() {
            let mut damaged = FRAME;
            damaged[index] ^= 0x10;
            assert_eq!(MeterHeader::parse(&damaged), Err(HeaderError::BadCrc));
            assert_eq!(MeterHeader::parse(&FRAME[..index]), Err(HeaderError::TooLong));
        }
        assert_eq!(MeterHeader::parse(&[]), Err(HeaderError::TooShort));
        assert_eq!(MeterHeader::parse(&[0; 40]), Err(HeaderError::TooShort));
    }

    #[test]
    fn updates_known_meters_in_place() {
        let start = Instant::now();
        let mut heard = HeardMeters::default();
        heard.record(meter(1), -90.0, start);
        heard.record(meter(2), -50.0, start);
        heard.record(meter(1), -60.5, start + Duration::from_secs(9));
        let summary: Vec<_> = heard
            .iter()
            .map(|meter| (meter.header.id[0], meter.rssi_dbm, meter.packets))
            .collect();
        assert_eq!(summary, [(1, -60.5, 2), (2, -50.0, 1)]);
    }

    #[test]
    fn a_full_list_drops_the_meter_silent_for_longest() {
        let start = Instant::now();
        let mut heard = HeardMeters::default();
        for id in 0..MAX_METERS as u8 {
            heard.record(meter(id), -80.0, start + Duration::from_secs(id.into()));
        }
        heard.record(meter(0), -80.0, start + Duration::from_secs(100));
        heard.record(meter(200), -80.0, start + Duration::from_secs(101));
        let ids: Vec<_> = heard.iter().map(|meter| meter.header.id[0]).collect();
        assert_eq!(ids.len(), MAX_METERS);
        assert!(ids.contains(&0) && ids.contains(&200) && !ids.contains(&1));
    }
}
