//! Adaptor `mivon rtl` — inspect (MHIR) dan validate (elaborasi) —
//! `doc/emulator/09-cli.md`.
//!
//! Inspect memakai jalur `emu` yang sudah ada (dump MHIR/memory map) agar
//! tidak menduplikasi logika ekstraksi. Validate hanya parse + elaborate.

use mivon_core::diagnostics::DiagCode;
use mivon_core::error::SimError;
use mivon_elaboration::elaborator::ElaborateMode;

use super::{dispatch_emu, exit_tool};

pub(crate) fn dispatch_rtl(a: &crate::cli::RtlArgs) -> ! {
    use crate::cli::RtlCmd;

    match &a.cmd {
        RtlCmd::Inspect(i) => {
            let e = crate::cli::EmuArgs {
                targets: i.targets.clone(),
                incdirs: i.incdirs.clone(),
                defines: i.defines.clone(),
                top: i.top.clone(),
                dump_mhir: !i.memory_map,
                dump_memory_map: i.memory_map,
                ..Default::default()
            };
            dispatch_emu(&e)
        }
        RtlCmd::Validate(v) => {
            let result: Result<(), SimError> = (|| {
                if v.targets.is_empty() {
                    return Err(SimError::with_diag(
                        DiagCode::InvalidSyntax,
                        "rtl validate butuh target RTL (.sv/.v/.f)",
                    ));
                }
                let (_session, _design, ir) = mivon_api::tools::open_elaborated(
                    &v.targets,
                    &v.incdirs,
                    &v.defines,
                    v.top.as_deref(),
                    ElaborateMode::StrictSimulation,
                )?;
                // `IrDesign.modules` berisi module selain top; top terpisah.
                let module_count = ir.modules.len() + 1;

                if v.json {
                    let obj = serde_json::json!({
                        "valid": true,
                        "top": ir.top.name.as_str(),
                        "modules": module_count,
                    });
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&obj).map_err(|e| {
                            SimError::with_diag(DiagCode::IoError, format!("JSON: {}", e))
                        })?
                    );
                } else {
                    println!(
                        "RTL valid: top='{}', {} module(s)",
                        ir.top.name.as_str(),
                        module_count
                    );
                }
                Ok(())
            })();
            exit_tool(result)
        }
    }
}
