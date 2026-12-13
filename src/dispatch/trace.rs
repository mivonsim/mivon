//! Adaptor `mivon trace` — record/replay eksekusi machine
//! (`doc/emulator/09-cli.md`, `10-observability.md`).

use std::path::{Path, PathBuf};

use mivon_core::diagnostics::DiagCode;
use mivon_core::error::SimError;

use super::exit_tool;

pub(crate) fn dispatch_trace(a: &crate::cli::TraceArgs) -> ! {
    use crate::cli::TraceCmd;

    let result: Result<(), SimError> = (|| {
        let root = a
            .root
            .clone()
            .or_else(|| std::env::var("MIVON_MACHINES_DIR").ok())
            .unwrap_or_else(|| "machines".to_string());
        let mgr = mivon_machine::Manager::new(&root);

        match &a.cmd {
            TraceCmd::Record(r) => {
                let output = r
                    .output
                    .clone()
                    .map(PathBuf::from)
                    .unwrap_or_else(|| mgr.machine_dir(&r.name).join("traces").join("trace"));
                let meta = mivon_machine::trace::record(
                    &mgr,
                    &r.name,
                    &output,
                    r.interval,
                    r.load_elf.as_deref().map(Path::new),
                    r.boot_iso.as_deref().map(Path::new),
                    r.max_steps,
                )
                .map_err(|e| SimError::with_diag(DiagCode::SimulationError, e))?;
                println!(
                    "trace '{}' merekam {} checkpoint, {} step / {} cycle",
                    r.name,
                    meta.checkpoints.len(),
                    meta.total_steps,
                    meta.total_cycles
                );
                println!("  output: {}", output.display());
            }
            TraceCmd::Replay(r) => {
                let input = PathBuf::from(&r.input);
                let outcome = mivon_machine::trace::replay(
                    &mgr,
                    &r.name,
                    &input,
                    r.from,
                    r.load_elf.as_deref().map(Path::new),
                    r.boot_iso.as_deref().map(Path::new),
                    r.max_steps,
                )
                .map_err(|e| SimError::with_diag(DiagCode::SimulationError, e))?;
                println!(
                    "\nreplay '{}': {} instr / {} cycle, halted={}",
                    r.name, outcome.steps, outcome.cycles, outcome.halted
                );
                if !outcome.summary.is_empty() {
                    println!("{}", outcome.summary);
                }
            }
        }
        Ok(())
    })();

    exit_tool(result);
}
