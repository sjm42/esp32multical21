//! Hardware-independent parts of the firmware. Run the tests on the build host with `./test_host`.

pub mod broker;
mod heard;
pub mod mqtt_discovery;
mod multical21;
mod pem;
mod signature;
mod timestamp;
mod wmbus;

pub use heard::{HeardMeter, HeardMeters, MeterHeader};
pub use multical21::{InfoCodes, MeterData};
pub use pem::is_certificate;
pub use signature::SignedImage;
pub use timestamp::timestamp_string;
pub use wmbus::parse_frame;
