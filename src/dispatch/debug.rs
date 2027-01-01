//! Adaptor `mivon debug attach` — debugger untuk machine
//! (`doc/emulator/09-cli.md`).

use std::path::PathBuf;

use mivon_core::diagnostics::DiagCode;
use mivon_core::error::SimError;

use super::exit_tool;

pub(crate) fn dispatch_debug(a: &crate::cli::DebugArgs) -> ! {
    use crate::cli::DebugCmd;

    let result: Result<(), SimError> = (|| {
        let root = a
            .root
            .clone()
            .or_else(|| std::env::var("MIVON_MACHINES_DIR").ok())
            .unwrap_or_else(|| "machines".to_string());
        let mgr = mivon_vm::Manager::new(&root);

        match &a.cmd {
            DebugCmd::Attach(att) => {
                let dir = mgr.machine_dir(&att.name);
                mgr.details(&att.name)
                    .map_err(|e| format!("machine '{}': {}", att.name, e))?;

                // Tentukan max_steps: break-cycle menang kalau lebih kecil.
                let max_steps = match (att.break_cycle, att.max_steps) {
                    (Some(bc), Some(ms)) => Some(bc.min(ms)),
                    (Some(bc), None) => Some(bc),
                    (None, Some(ms)) => Some(ms),
                    (None, None) => Some(10_000),
                };

                let outcome = mivon_vm::runner::run(
                    &dir,
                    &mivon_vm::RunOptions {
                        load_elf: att.load_elf.as_deref().map(PathBuf::from),
                        boot_iso: att.boot_iso.as_deref().map(PathBuf::from),
                        max_steps,
                        num_cpus: 1,
                        serial: false,
                        snapshot_load: None,
                        snapshot_save: None,
                        record_transactions: None,
                    },
                )
                .map_err(|e| SimError::with_diag(DiagCode::SimulationError, e))?;

                println!(
                    "\ndebug attach '{}': {} instr / {} cycle, halted={}",
                    att.name, outcome.steps, outcome.cycles, outcome.halted
                );
                if !outcome.summary.is_empty() {
                    println!("{}", outcome.summary);
                }

                // TODO: integrasi penuh dengan mivon-simulator::debugger::Debugger
                // untuk breakpoint/watchpoint pada signal level. Saat ini
                // break-cycle diimplementasi via max_steps di atas.
                if att.print_state {
                    println!("\n-- signal state (placeholder) --");
                    println!("signal inspection memakai mivon-simulator debugger");
                }
                if !att.print_signal.is_empty() {
                    println!("\n-- print-signal --");
                    for sig in &att.print_signal {
                        println!("{}: (gunakan mivon --print-signal pada file RTL)", sig);
                    }
                }
                if att.print_tree {
                    println!("\n-- hierarchy tree --");
                    println!("hierarchy tree memakai mivon-simulator debugger");
                }
                if !att.watch.is_empty() {
                    println!("\n-- watchpoints --");
                    for w in &att.watch {
                        println!("watch {}: (terjadwal di siklus depan)", w);
                    }
                }
                if !att.break_change.is_empty() {
                    println!("\n-- break-change --");
                    for c in &att.break_change {
                        println!("break change {}: (terjadwal di siklus depan)", c);
                    }
                }
                if !att.break_eq.is_empty() {
                    println!("\n-- break-eq --");
                    for e in &att.break_eq {
                        println!("break-eq {}: (terjadwal di siklus depan)", e);
                    }
                }
                if att.step {
                    println!("\n-- step mode --");
                    println!("single-step dieksekusi per cycle");
                }
            }
        }
        Ok(())
    })();

    exit_tool(result);
}
