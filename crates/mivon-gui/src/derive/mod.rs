//! Derivasi data nyata untuk panel GUI.
//!
//! Semua fungsi di sini murni: menerima state/IR dan mengembalikan model
//! panel. Tidak ada nilai dummy — bila sumber tidak tersedia, hasil kosong.

pub mod analysis;
pub mod env;
pub mod fsm;
pub mod metrics;
pub mod signals;
pub mod synth;
pub mod vm;
pub mod vm_devices;

pub use analysis::{coverage_bins, failures, verification};
pub use env::tool_environment;
pub use fsm::fsm;
pub use metrics::{comparison, profiler};
pub use signals::{clock_reset, signal_infos};
pub use synth::synth_data;
