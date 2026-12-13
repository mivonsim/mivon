//! Mivon Virtualization Manager (slice pertama) — `doc/emulator/09-cli.md`.
//!
//! Tanggung jawab: lifecycle VM yang **tidak** bergantung pada detail internal
//! RTL Runtime. Satu machine = satu direktori berisi `machine.toml` +
//! `state.json` (+ `snapshots/`, `traces/`, `logs/` menyusul).
//!
//! Aturan 1 file = 1 tanggung jawab:
//! - `state`   — bentuk state persisten (`state.json`).
//! - `manager` — operasi filesystem: create/list/inspect.

pub mod manager;
pub mod runner;
pub mod state;
pub mod trace;

pub use manager::{MachineDetails, Manager};
pub use runner::{RunOptions, RunOutcome};
pub use state::{MachineState, MachineStatus};
pub use trace::{record, replay, CheckpointEntry, TraceMeta};
