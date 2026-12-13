//! Adaptor `mivon transaction analyze` — analisis transaksi bus
//! (`doc/emulator/10-observability.md`).

use std::path::PathBuf;

use mivon_core::diagnostics::DiagCode;
use mivon_core::error::SimError;

use super::exit_tool;

pub(crate) fn dispatch_transaction(a: &crate::cli::TransactionArgs) -> ! {
    use crate::cli::TransactionCmd;

    let result: Result<(), SimError> = (|| {
        match &a.cmd {
            TransactionCmd::Analyze(an) => {
                let input = PathBuf::from(&an.input);
                let text = std::fs::read_to_string(&input)
                    .map_err(|e| format!("baca '{}': {}", input.display(), e))?;

                // Coba parse sebagai TransactionLog JSON object (export_json).
                // Jika gagal, coba JSON lines (satu transaksi per baris).
                let log: mivon_emu::transaction::TransactionLog = match serde_json::from_str(&text)
                {
                    Ok(log) => log,
                    Err(_) => {
                        let mut transactions = Vec::new();
                        for line in text.lines() {
                            let line = line.trim();
                            if line.is_empty() {
                                continue;
                            }
                            let t: mivon_emu::transaction::BusTransaction =
                                serde_json::from_str(line)
                                    .map_err(|e| format!("parse JSON baris: {}", e))?;
                            transactions.push(t);
                        }
                        mivon_emu::transaction::TransactionLog { transactions }
                    }
                };

                if an.json {
                    let obj = serde_json::json!({
                        "file": an.input,
                        "total_transactions": log.len(),
                        "transactions": log.transactions,
                    });
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&obj).map_err(|e| {
                            SimError::with_diag(DiagCode::IoError, format!("JSON: {}", e))
                        })?
                    );
                } else {
                    let mut reads = 0u64;
                    let mut writes = 0u64;
                    for t in &log.transactions {
                        match t.kind {
                            mivon_emu::transaction::TransactionKind::Read => reads += 1,
                            mivon_emu::transaction::TransactionKind::Write => writes += 1,
                        }
                    }
                    println!("transaction analyze: {}", an.input);
                    println!("  total: {}", log.len());
                    println!("  reads: {}", reads);
                    println!("  writes: {}", writes);
                    if !log.transactions.is_empty() {
                        println!("\n  first 5:");
                        for t in log.transactions.iter().take(5) {
                            let kind = match t.kind {
                                mivon_emu::transaction::TransactionKind::Read => "R",
                                mivon_emu::transaction::TransactionKind::Write => "W",
                            };
                            println!(
                                "  [{}] {} @0x{:08x} size={} value=0x{:08x}",
                                t.seq, kind, t.addr, t.size, t.value
                            );
                        }
                        if log.transactions.len() > 5 {
                            println!("  ... dan {} lagi", log.transactions.len() - 5);
                        }
                    }

                    // Tulis ke file output bila di-specify.
                    if let Some(output) = &an.output {
                        let mut out = String::new();
                        out.push_str(&format!("transaction analyze: {}\n", an.input));
                        out.push_str(&format!("  total: {}\n", log.len()));
                        out.push_str(&format!("  reads: {}\n", reads));
                        out.push_str(&format!("  writes: {}\n", writes));
                        std::fs::write(output, out)
                            .map_err(|e| format!("tulis '{}': {}", output, e))?;
                    }
                }
            }
        }
        Ok(())
    })();

    exit_tool(result);
}
