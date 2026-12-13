//! Adaptor `mivon machine` — lifecycle VM (doc/emulator/09-cli.md).
//!
//! Tahap awal: create/list/inspect. Start/stop/snapshot menyusul dan akan
//! memakai `mivon_machine::Manager` yang sama.

use mivon_core::diagnostics::DiagCode;
use mivon_core::error::SimError;

use super::exit_tool;

pub(crate) fn dispatch_machine(a: &crate::cli::MachineArgs) -> ! {
    use crate::cli::MachineCmd;

    let result: Result<(), SimError> = (|| {
        // Root: --root > MIVON_MACHINES_DIR > ./machines.
        let root = a
            .root
            .clone()
            .or_else(|| std::env::var("MIVON_MACHINES_DIR").ok())
            .unwrap_or_else(|| "machines".to_string());
        let mgr = mivon_machine::Manager::new(&root);

        match &a.cmd {
            MachineCmd::Create(c) => {
                let details = mgr
                    .create(
                        &c.name,
                        c.config.as_deref().map(std::path::Path::new),
                        c.arch.as_deref(),
                        c.profile.as_deref(),
                    )
                    .map_err(|e| SimError::with_diag(DiagCode::IoError, e))?;
                println!(
                    "machine '{}' dibuat di {}",
                    details.state.name,
                    mgr.machine_dir(&details.state.name).display()
                );
                println!("  status: {}", details.state.status.label());
                if let Some(arch) = &details.architecture {
                    println!("  architecture: {}", arch);
                }
                if let Some(profile) = &details.profile {
                    println!("  profile: {}", profile);
                }
            }
            MachineCmd::List(l) => {
                let list = mgr
                    .list()
                    .map_err(|e| SimError::with_diag(DiagCode::IoError, e))?;
                if l.json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&list).map_err(|e| {
                            SimError::with_diag(DiagCode::IoError, format!("JSON: {}", e))
                        })?
                    );
                } else if list.is_empty() {
                    println!("belum ada machine di {}", mgr.root().display());
                } else {
                    println!(
                        "{:<20} {:<10} {:<10} {:<10} RAM",
                        "NAME", "STATUS", "ARCH", "PROFILE"
                    );
                    for d in list {
                        println!(
                            "{:<20} {:<10} {:<10} {:<10} {}",
                            d.state.name,
                            d.state.status.label(),
                            d.architecture.as_deref().unwrap_or("-"),
                            d.profile.as_deref().unwrap_or("-"),
                            fmt_ram(d.ram_base, d.ram_size),
                        );
                    }
                }
            }
            MachineCmd::Inspect(i) => {
                let d = mgr
                    .details(&i.name)
                    .map_err(|e| SimError::with_diag(DiagCode::IoError, e))?;
                if i.json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&d).map_err(|e| {
                            SimError::with_diag(DiagCode::IoError, format!("JSON: {}", e))
                        })?
                    );
                } else {
                    println!("name:         {}", d.state.name);
                    println!("status:       {}", d.state.status.label());
                    println!("config:       {}", d.state.config);
                    println!("created_at:   {}", d.state.created_at);
                    println!("updated_at:   {}", d.state.updated_at);
                    println!("architecture: {}", d.architecture.as_deref().unwrap_or("-"));
                    println!("profile:      {}", d.profile.as_deref().unwrap_or("-"));
                    println!("ram:          {}", fmt_ram(d.ram_base, d.ram_size));
                }
            }
            MachineCmd::Start(s) => {
                let dir = mgr.machine_dir(&s.name);
                // Tandai running dulu: kegagalan run tetap mengembalikan status.
                mgr.set_status(&s.name, mivon_machine::MachineStatus::Running)
                    .map_err(|e| SimError::with_diag(DiagCode::IoError, e))?;

                let opts = mivon_machine::RunOptions {
                    load_elf: s.load_elf.as_deref().map(std::path::PathBuf::from),
                    boot_iso: s.boot_iso.as_deref().map(std::path::PathBuf::from),
                    max_steps: s.max_steps,
                    serial: s.serial,
                };
                let outcome = mivon_machine::runner::run(&dir, &opts);

                // Run foreground: setelah selesai/gagal, machine tidak running.
                let _ = mgr.set_status(&s.name, mivon_machine::MachineStatus::Stopped);
                let outcome =
                    outcome.map_err(|e| SimError::with_diag(DiagCode::SimulationError, e))?;

                println!("\n{}", outcome.summary);
                if s.serial {
                    let mut text = String::new();
                    text.push_str(&String::from_utf8_lossy(&outcome.console));
                    text.push_str(&String::from_utf8_lossy(&outcome.serial));
                    if !text.is_empty() {
                        println!("\n{}", text);
                    }
                }
                println!(
                    "\nmachine '{}' selesai: {} instr / {} cycle, halted={}",
                    s.name, outcome.steps, outcome.cycles, outcome.halted
                );
            }
            MachineCmd::Stop(s) => {
                let state = mgr
                    .set_status(&s.name, mivon_machine::MachineStatus::Stopped)
                    .map_err(|e| SimError::with_diag(DiagCode::IoError, e))?;
                println!(
                    "machine '{}' dihentikan (status: {})",
                    state.name,
                    state.status.label()
                );
            }
            MachineCmd::Reset(s) => {
                let state = mgr
                    .set_status(&s.name, mivon_machine::MachineStatus::Stopped)
                    .map_err(|e| SimError::with_diag(DiagCode::IoError, e))?;
                println!(
                    "machine '{}' di-reset (status: {})",
                    state.name,
                    state.status.label()
                );
            }
        }
        Ok(())
    })();

    exit_tool(result);
}

fn fmt_ram(base: Option<u64>, size: Option<u64>) -> String {
    match (base, size) {
        (Some(b), Some(s)) => format!("0x{:x} ({} byte)", b, s),
        _ => "-".to_string(),
    }
}
