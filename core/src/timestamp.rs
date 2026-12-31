use jiff::{Timestamp, tz::Offset};

/// UTC time in whole seconds, as in the `timestamp_s` field of a reading.
pub fn timestamp_string(time: Timestamp) -> String {
    // strftime() would make the firmware 25 KB larger.
    let t = Offset::UTC.to_datetime(time);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        t.year(),
        t.month(),
        t.day(),
        t.hour(),
        t.minute(),
        t.second()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_whole_seconds_in_utc() {
        for (millis, expected) in [
            (0, "1970-01-01T00:00:00Z"),
            (1_628_419_062_000, "2021-08-08T10:37:42Z"),
            (1_792_484_100_987, "2026-10-20T08:15:00Z"),
            (1_830_297_599_999, "2027-12-31T23:59:59Z"),
        ] {
            let time = Timestamp::from_millisecond(millis).unwrap_or_default();
            assert_eq!(timestamp_string(time), expected);
        }
    }
}
