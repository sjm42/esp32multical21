// wmbus.rs — wMBus frame decoding, CRC-16, AES-128-CTR decryption

use aes::Aes128;
use ctr::{
    Ctr128BE,
    cipher::{KeyIvInit, StreamCipher},
};
use log::{info, warn};

use crate::multical21::{MeterData, parse_multical21};

/// CRC-16 EN 13757 (polynomial 0x3D65, init 0x0000, final XOR 0xFFFF, no reflection)
pub(crate) fn crc16_en13757(data: &[u8]) -> u16 {
    let mut crc: u16 = 0x0000;
    for &byte in data {
        crc ^= (byte as u16) << 8;
        for _ in 0..8 {
            if crc & 0x8000 != 0 {
                crc = (crc << 1) ^ 0x3D65;
            } else {
                crc <<= 1;
            }
        }
    }
    crc ^ 0xFFFF
}

/// Check if payload meter ID matches expected meter ID.
/// Meter serial is at payload[4..8] in little-endian BCD, reversed vs printed serial.
fn check_meter_id(payload: &[u8], meter_id: &[u8; 4]) -> bool {
    // Compare bytes directly — meter_id should already be in wire order
    payload.get(4..8) == Some(meter_id.as_slice())
}

/// Construct AES-128-CTR IV for ELL-II (CI=0x8D) from wMBus frame header.
/// IV layout (16 bytes):
///   [0..2]   = manufacturer (M-field, raw[2..4])
///   [2..8]   = address (A-field: serial[4] + version + type, raw[4..10])
///   [8]      = CC (Communication Control, raw[11])
///   [9..13]  = SN (Session Number, raw[13..17])
///   [13..16] = 0x00 (padding)
fn build_iv(raw: &[u8]) -> Option<[u8; 16]> {
    let mut iv = [0u8; 16];
    iv.get_mut(0..2)?.copy_from_slice(raw.get(2..4)?); // M-field
    iv.get_mut(2..8)?.copy_from_slice(raw.get(4..10)?); // A-field (serial + version + type)
    *iv.get_mut(8)? = *raw.get(11)?; // CC
    iv.get_mut(9..13)?.copy_from_slice(raw.get(13..17)?); // SN
    Some(iv)
}

/// Decrypt ELL-II wMBus payload using AES-128-CTR.
/// For CI=0x8D: encrypted data starts at raw[17], length = L - 2 - 16 bytes.
fn decrypt_payload(raw: &[u8], key: &[u8; 16]) -> Option<Vec<u8>> {
    let l_field = usize::from(*raw.first()?);
    // Encrypted data: raw[17..L-1] (skip 17-byte header, exclude 2 trailing bytes)
    // Matches reference: cipherLength = length - 2 - 16
    let encrypted_start = 17;
    let encrypted_end = l_field.checked_sub(1)?;

    if encrypted_start >= encrypted_end || encrypted_end > raw.len() {
        warn!(
            "wMBus: No encrypted data (start={}, end={}, len={})",
            encrypted_start,
            encrypted_end,
            raw.len()
        );
        return None;
    }

    let iv = build_iv(raw)?;
    let mut decrypted = raw.get(encrypted_start..encrypted_end)?.to_vec();

    let mut cipher = Ctr128BE::<Aes128>::new(key.into(), &iv.into());
    cipher.apply_keystream(&mut decrypted);

    Some(decrypted)
}

/// Full wMBus frame parsing pipeline: check meter ID → decrypt → parse.
pub fn parse_frame(raw: &[u8], meter_id: &[u8; 4], key: &[u8; 16]) -> Option<MeterData> {
    if raw.len() < 18 {
        warn!("wMBus: Frame too short ({} bytes)", raw.len());
        return None;
    }

    let c_field = *raw.get(1)?;
    if c_field != 0x44 {
        return None;
    }

    if !check_meter_id(raw, meter_id) {
        let &[id0, id1, id2, id3] = raw.get(4..8)? else {
            return None;
        };
        info!("wMBus: Ignoring meter {id3:02X}{id2:02X}{id1:02X}{id0:02X}");
        return None;
    }

    // CI=0x8D: ELL-II (encrypted)
    //   [10] CI  [11] CC  [12] ACC  [13..17] SN (4 bytes)  [17+] encrypted
    let ci = *raw.get(10)?;
    if ci != 0x8D {
        warn!("wMBus: Unsupported CI field: 0x{ci:02X}");
        return None;
    }

    let decrypted = decrypt_payload(raw, key)?;
    parse_multical21(&decrypted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::InfoCodes;

    const METER_ID: [u8; 4] = [0x99, 0x87, 0x34, 0x76];
    const KEY: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];

    /// A radio frame whose payload was encrypted with `openssl enc -aes-128-ctr`. L counts the two CRC bytes.
    const FRAME: [u8; 38] = [
        0x25, 0x44, 0x2D, 0x2C, 0x99, 0x87, 0x34, 0x76, 0x1B, 0x16, 0x8D, 0x20, 0x87, 0xD1, 0x9E, 0xAD,
        0x21, // header
        0xDB, 0x3B, 0x91, 0xCF, 0xC1, 0xD7, 0x48, 0xFA, 0x90, 0x47, 0x89, 0x43, 0x9E, 0xF6, 0x9A, 0x1D, 0x37, 0x05,
        0x2C, // encrypted payload
        0x00, 0x00, // CRC, not checked here
    ];

    #[test]
    fn crc_matches_the_en13757_check_value() {
        assert_eq!(crc16_en13757(b"123456789"), 0xC2B7);
    }

    #[test]
    fn decrypts_and_parses_a_frame() {
        let expected = MeterData {
            total_l: 6408,
            month_start_l: 6408,
            flow_temp: 127,
            ambient_temp: 19,
            info_codes: InfoCodes(0x0071),
        };
        assert_eq!(parse_frame(&FRAME, &METER_ID, &KEY), Some(expected));
    }

    #[test]
    fn rejects_other_meters_wrong_keys_and_truncated_frames() {
        assert_eq!(parse_frame(&FRAME, &[0; 4], &KEY), None);
        assert_eq!(parse_frame(&FRAME, &METER_ID, &[0; 16]), None);
        for length in 0..36 {
            assert_eq!(parse_frame(&FRAME[..length], &METER_ID, &KEY), None);
        }
    }
}
