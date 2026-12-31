//! Hardware-independent parts of the firmware. Run the tests on the build host with `./test_host`.

mod heard;
pub mod mqtt_discovery;
mod multical21;
mod signature;
mod timestamp;
mod wmbus;

pub use heard::{HeardMeter, HeardMeters, MeterHeader};
pub use multical21::{InfoCodes, MeterData};
pub use signature::SignedImage;
pub use timestamp::timestamp_string;
pub use wmbus::parse_frame;
