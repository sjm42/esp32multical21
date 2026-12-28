//! Hardware-independent parts of the firmware. Run the tests on the build host with `./test_host`.

pub mod mqtt_discovery;
mod multical21;
mod wmbus;

pub use multical21::{InfoCodes, MeterData};
pub use wmbus::parse_frame;
