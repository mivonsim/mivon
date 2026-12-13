//! Adaptor `mivon machine` — lifecycle VM (doc/emulator/09-cli.md).
//!
//! `create/list/inspect/start/stop/reset` + checkpoint (`snapshot/restore`).
//! Semua operasi memakai `mivon_machine::Manager`; eksekusi diserahkan ke
//! `mivon_machine::runner` (yang memakai RTL Runtime `mivon-emu`).

use std::path::PathBuf;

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
                let opts = mivon_machine::RunOptions {
                    load_elf: s.load_elf.as_deref().map(PathBuf::from),
                    boot_iso: s.boot_iso.as_deref().map(PathBuf::from),
                    max_steps: s.max_steps,
                    serial: s.serial,
                    snapshot_load: s.snapshot_load.as_deref().map(PathBuf::from),
                    snapshot_save: s.snapshot_save.as_deref().map(PathBuf::from),
                    record_transactions: s.record_transactions.as_deref().map(PathBuf::from),
                };
                let outcome = run_machine(&mgr, &s.name, opts)?;
                print_outcome(&s.name, &outcome, s.serial);
                if let Some(path) = &outcome.transactions_exported {
                    println!("  transaksi bus diekspor: {}", path.display());
                }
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
            MachineCmd::Snapshot(s) => {
                let dir = mgr.machine_dir(&s.name);
                // Validasi machine ada sebelum menulis apa pun.
                mgr.details(&s.name)
                    .map_err(|e| SimError::with_diag(DiagCode::IoError, e))?;
                let output = s
                    .output
                    .clone()
                    .map(PathBuf::from)
                    .unwrap_or_else(|| dir.join("snapshots").join("snapshot.mivsnap"));
                let opts = mivon_machine::RunOptions {
                    load_elf: s.load_elf.as_deref().map(PathBuf::from),
                    boot_iso: s.boot_iso.as_deref().map(PathBuf::from),
                    max_steps: Some(s.at_steps),
                    snapshot_save: Some(output.clone()),
                    ..Default::default()
                };
                let outcome = mivon_machine::runner::run(&dir, &opts)
                    .map_err(|e| SimError::with_diag(DiagCode::SimulationError, e))?;
                println!("snapshot '{}' disimpan: {}", s.name, output.display());
                println!("  step: {} / cycle: {}", outcome.steps, outcome.cycles);
            }
            MachineCmd::Restore(s) => {
                let opts = mivon_machine::RunOptions {
                    load_elf: s.load_elf.as_deref().map(PathBuf::from),
                    boot_iso: s.boot_iso.as_deref().map(PathBuf::from),
                    max_steps: s.max_steps,
                    serial: s.serial,
                    snapshot_load: Some(PathBuf::from(&s.input)),
                    ..Default::default()
                };
                let outcome = run_machine(&mgr, &s.name, opts)?;
                print_outcome(&s.name, &outcome, s.serial);
            }
            MachineCmd::Clone(c) => {
                let d = mgr
                    .clone_machine(&c.source, &c.destination)
                    .map_err(|e| SimError::with_diag(DiagCode::IoError, e))?;
                println!(
                    "machine '{}' di-clone dari '{}' (status: {})",
                    d.state.name,
                    c.source,
                    d.state.status.label()
                );
            }
            MachineCmd::Export(e) => {
                mgr.export_machine(&e.name, std::path::Path::new(&e.output))
                    .map_err(|err| SimError::with_diag(DiagCode::IoError, err))?;
                println!("machine '{}' diekspor ke {}", e.name, e.output);
            }
            MachineCmd::Import(i) => {
                let d = mgr
                    .import_machine(std::path::Path::new(&i.path), &i.name)
                    .map_err(|e| SimError::with_diag(DiagCode::IoError, e))?;
                println!(
                    "machine '{}' diimpor dari {} (status: {})",
                    d.state.name,
                    i.path,
                    d.state.status.label()
                );
            }
        }
        Ok(())
    })();

    exit_tool(result);
}

/// Jalankan foreground: status `running` selama run, `stopped` setelahnya.
fn run_machine(
    mgr: &mivon_machine::Manager,
    name: &str,
    opts: mivon_machine::RunOptions,
) -> Result<mivon_machine::RunOutcome, SimError> {
    let dir = mgr.machine_dir(name);
    mgr.set_status(name, mivon_machine::MachineStatus::Running)
        .map_err(|e| SimError::with_diag(DiagCode::IoError, e))?;
    let outcome = mivon_machine::runner::run(&dir, &opts);
    // Run foreground: setelah selesai/gagal, machine tidak running.
    let _ = mgr.set_status(name, mivon_machine::MachineStatus::Stopped);
    outcome.map_err(|e| SimError::with_diag(DiagCode::SimulationError, e))
}

fn print_outcome(name: &str, outcome: &mivon_machine::RunOutcome, serial: bool) {
    println!("\n{}", outcome.summary);
    if serial {
        let mut text = String::new();
        text.push_str(&String::from_utf8_lossy(&outcome.console));
        text.push_str(&String::from_utf8_lossy(&outcome.serial));
        if !text.is_empty() {
            println!("\n{}", text);
        }
    }
    if let Some(snap) = &outcome.snapshot_saved {
        println!("\nsnapshot disimpan: {}", snap.display());
    }
    println!(
        "\nmachine '{}' selesai: {} instr / {} cycle, halted={}",
        name, outcome.steps, outcome.cycles, outcome.halted
    );
}

fn fmt_ram(base: Option<u64>, size: Option<u64>) -> String {
    match (base, size) {
        (Some(b), Some(s)) => format!("0x{:x} ({} byte)", b, s),
        _ => "-".to_string(),
    }
}
