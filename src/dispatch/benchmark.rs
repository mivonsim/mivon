//! Adaptor `mivon benchmark run` — benchmark kompilasi dan simulasi
//! (`doc/emulator/09-cli.md`).

use std::time::Instant;

use mivon_core::diagnostics::DiagCode;
use mivon_core::error::SimError;

use super::exit_tool;

pub(crate) fn dispatch_benchmark(a: &crate::cli::BenchmarkArgs) -> ! {
    use crate::cli::BenchmarkCmd;

    let result: Result<(), SimError> = (|| {
        match &a.cmd {
            BenchmarkCmd::Run(r) => {
                let targets = vec![r.target.clone()];
                let runs = r.runs.max(1);

                // Jalankan elaborasi `runs` kali, ambil waktu terbaik.
                let mut best_us: Option<u64> = None;
                let ir = (0..runs)
                    .map(|_| {
                        let t0 = Instant::now();
                        let (_session, _design, ir) =
                            mivon_api::tools::open_elaborated(
                                &targets,
                                &r.incdirs,
                                &r.defines,
                                None,
                                mivon_elaboration::elaborator::ElaborateMode::StrictSimulation,
                            )?;
                        let us = t0.elapsed().as_micros() as u64;
                        best_us = Some(best_us.map_or(us, |b| b.min(us)));
                        Ok(ir)
                    })
                    .collect::<Result<Vec<_>, SimError>>()?
                    .into_iter()
                    .last()
                    .ok_or_else(|| SimError::with_diag(DiagCode::SimulationError, "tidak ada hasil elaborasi"))?;

                let elab_us = best_us.unwrap_or(0);
                let module_count = ir.modules.len() + 1;
                let signal_count: usize = ir
                    .modules
                    .values()
                    .chain(std::iter::once(&ir.top))
                    .map(|m| m.signals.len())
                    .sum();

                if r.json {
                    let obj = serde_json::json!({
                        "target": r.target,
                        "runs": runs,
                        "elab_us": elab_us,
                        "modules": module_count,
                        "signals": signal_count,
                    });
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&obj).map_err(|e| {
                            SimError::with_diag(DiagCode::IoError, format!("JSON: {}", e))
                        })?
                    );
                } else {
                    println!("benchmark: {}", r.target);
                    println!("  runs: {}", runs);
                    println!("  elaborate (best): {} us", elab_us);
                    println!("  modules: {}", module_count);
                    println!("  signals: {}", signal_count);
                }
            }
        }
        Ok(())
    })();

    exit_tool(result);
}
