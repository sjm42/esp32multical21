//! Bounded, volatile log of normal firmware activity.

use std::{
    collections::VecDeque,
    ffi::{c_char, c_int},
    fmt::Write,
    sync::Mutex,
    time::Instant,
};

use esp_idf_svc::log::{EspIdfLogFilter, EspLogger};
use esp_idf_sys as sys;
use log::{Log, Metadata, Record};

const MAX_BYTES: usize = 6 * 1024;
const MAX_LINE_BYTES: usize = 384;
pub const SERIAL_ONLY: &str = "esp32multical21::serial_only";

struct Tail {
    bytes: VecDeque<u8>,
    written: u64,
}

impl Tail {
    const fn new() -> Self {
        Self {
            bytes: VecDeque::new(),
            written: 0,
        }
    }

    fn push(&mut self, data: &[u8]) {
        self.written += data.len() as u64;
        let data = &data[data.len().saturating_sub(MAX_BYTES)..];
        let excess = (self.bytes.len() + data.len()).saturating_sub(MAX_BYTES);
        self.bytes.drain(..excess);
        self.bytes.extend(data);
    }

    fn read(&self, position: &mut u64, limit: usize) -> Option<Vec<u8>> {
        if *position >= self.written {
            return None;
        }
        let oldest = self.written - self.bytes.len() as u64;
        let missed = oldest.saturating_sub(*position);
        let mut output = if *position != 0 && missed != 0 {
            format!("\n[Skipped {missed} bytes of earlier log]\n").into_bytes()
        } else {
            Vec::new()
        };
        *position = (*position).max(oldest);
        let offset = (*position - oldest) as usize;
        let count = (self.bytes.len() - offset).min(limit);
        output.extend(self.bytes.iter().skip(offset).take(count));
        *position += count as u64;
        Some(output)
    }
}

static TAIL: Mutex<Tail> = Mutex::new(Tail::new());
static STARTED: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
static SERIAL: EspLogger = EspLogger::new(EspIdfLogFilter::new());
static LOGGER: Logger = Logger;

unsafe extern "C" {
    fn vsnprintf(buffer: *mut c_char, size: usize, format: *const c_char, args: sys::va_list) -> c_int;
}

fn remember(data: &[u8]) {
    // Logging can also happen inside other ESP-IDF tasks. Keep it nonblocking.
    if let Ok(mut tail) = TAIL.try_lock() {
        tail.push(data);
    }
}

/// The regular ESP-IDF log callback. Panic output goes to the panic handler's serial path.
unsafe extern "C" fn native_log(format: *const c_char, args: sys::va_list) -> c_int {
    if format.is_null() {
        return 0;
    }
    let mut buffer = [0; MAX_LINE_BYTES];
    let written = unsafe { vsnprintf(buffer.as_mut_ptr().cast(), buffer.len(), format, args) };
    if written > 0 {
        let length = (written as usize).min(buffer.len() - 1);
        if written as usize >= buffer.len() {
            buffer[length - 1] = b'\n';
        }
        remember(&buffer[..length]);
        unsafe { sys::printf(c"%s".as_ptr(), buffer.as_ptr().cast::<c_char>()) };
    }
    written
}

struct Logger;

impl Log for Logger {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        SERIAL.enabled(metadata)
    }

    fn log(&self, record: &Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        if record.target() != SERIAL_ONLY {
            let uptime = STARTED.get_or_init(Instant::now).elapsed().as_secs();
            let mut line = LimitedLine(String::new());
            let _ = write!(
                line,
                "{uptime}s {} {}: {}",
                record.level(),
                record.target(),
                record.args()
            );
            line.0.push('\n');
            remember(line.0.as_bytes());
        }
        SERIAL.log(record);
    }

    fn flush(&self) {
        SERIAL.flush();
    }
}

struct LimitedLine(String);

impl Write for LimitedLine {
    fn write_str(&mut self, value: &str) -> std::fmt::Result {
        let room = (MAX_LINE_BYTES - 1).saturating_sub(self.0.len());
        let end = value.floor_char_boundary(value.len().min(room));
        self.0.push_str(&value[..end]);
        Ok(())
    }
}

pub fn install() {
    if let Ok(mut tail) = TAIL.lock() {
        tail.bytes.reserve_exact(MAX_BYTES);
    }
    if log::set_logger(&LOGGER).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
    unsafe { sys::esp_log_set_vprintf(Some(native_log)) };
}

pub(crate) fn read(position: &mut u64, max_bytes: usize) -> Option<Vec<u8>> {
    TAIL.lock().ok()?.read(position, max_bytes)
}

pub(crate) fn snapshot() -> Vec<u8> {
    read(&mut 0, MAX_BYTES).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{MAX_BYTES, Tail};

    #[test]
    fn reader_gets_existing_and_new_bytes_in_order() {
        let mut tail = Tail::new();
        let mut cursor = 0;
        tail.push(b"first\n");
        assert_eq!(tail.read(&mut cursor, 3).as_deref(), Some(&b"fir"[..]));
        tail.push(b"next\n");
        assert_eq!(tail.read(&mut cursor, 32).as_deref(), Some(&b"st\nnext\n"[..]));
        assert_eq!(tail.read(&mut cursor, 32), None);
    }

    #[test]
    fn slow_reader_gets_a_gap_marker_and_new_reader_gets_the_tail() {
        let mut tail = Tail::new();
        tail.push(b"old\n");
        let mut cursor = 2;
        tail.push(&[b'x'; MAX_BYTES]);
        assert_eq!(
            tail.read(&mut cursor, 2).as_deref(),
            Some(&b"\n[Skipped 2 bytes of earlier log]\nxx"[..])
        );
        assert_eq!(tail.read(&mut 0, 2).as_deref(), Some(&b"xx"[..]));
        assert_eq!(tail.bytes.len(), MAX_BYTES);
    }
}
