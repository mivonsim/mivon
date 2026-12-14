//! Trace record/replay — `doc/emulator/09-cli.md` dan `10-observability.md`.
//!
//! Trace adalah kumpulan checkpoint (`MIVSNAP1`) yang diambil selama eksekusi
//! machine, dengan metadata untuk replay deterministik. Format:
//!
//! ```text
//! <trace_dir>/
//!   trace.json        — metadata (machine, interval, checkpoints)
//!   checkpoints/
//!     checkpoint_000.mivsnap
//!     checkpoint_001.mivsnap
//!     ...
//! ```

use std::path::{Path, PathBuf};

use crate::manager::Manager;
use crate::runner::{run, RunOptions};

/// Metadata satu checkpoint dalam trace.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CheckpointEntry {
    pub index: u64,
    pub step: u64,
    pub cycle: u64,
    pub file: String,
}

/// Metadata trace lengkap.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TraceMeta {
    pub machine: String,
    pub interval: u64,
    pub checkpoints: Vec<CheckpointEntry>,
    pub total_steps: u64,
    pub total_cycles: u64,
}

/// Rekam eksekusi machine ke direktori trace. Setiap `interval` langkah
/// disimpan checkpoint. Bisa di-replay nanti dari checkpoint mana pun.
pub fn record(
    mgr: &Manager,
    name: &str,
    output: &Path,
    interval: u64,
    load_elf: Option<&Path>,
    boot_iso: Option<&Path>,
    max_steps: Option<u64>,
) -> Result<TraceMeta, String> {
    if interval == 0 {
        return Err("interval harus >= 1".into());
    }
    let dir = mgr.machine_dir(name);
    mgr.details(name)
        .map_err(|e| format!("machine '{}': {}", name, e))?;

    std::fs::create_dir_all(output)
        .map_err(|e| format!("buat direktori trace '{}': {}", output.display(), e))?;
    let ckpt_dir = output.join("checkpoints");
    std::fs::create_dir_all(&ckpt_dir)
        .map_err(|e| format!("buat direktori checkpoints '{}': {}", ckpt_dir.display(), e))?;

    let mut step = 0u64;
    let mut cycle = 0u64;
    let mut snap_path: Option<PathBuf> = None;
    let mut checkpoints: Vec<CheckpointEntry> = Vec::new();
    let mut index = 0u64;

    loop {
        let remaining = max_steps
            .map(|m| m.saturating_sub(step))
            .unwrap_or(u64::MAX);
        let chunk = remaining.min(interval);
        if chunk == 0 {
            break;
        }

        let ckpt_file = ckpt_dir.join(format!("checkpoint_{:05}.mivsnap", index));

        let outcome = run(
            &dir,
            &RunOptions {
                load_elf: load_elf.map(Path::to_path_buf),
                boot_iso: boot_iso.map(Path::to_path_buf),
                max_steps: Some(chunk),
                serial: false,
                snapshot_load: snap_path.clone(),
                snapshot_save: Some(ckpt_file.clone()),
                record_transactions: None,
            },
        )
        .map_err(|e| format!("run chunk {}: {}", index, e))?;

        step += outcome.steps;
        cycle += outcome.cycles;

        checkpoints.push(CheckpointEntry {
            index,
            step,
            cycle,
            file: ckpt_file
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string(),
        });

        snap_path = Some(ckpt_file);
        index += 1;

        if outcome.steps < chunk {
            // Machine halted before interval reached.
            break;
        }
        if let Some(max) = max_steps {
            if step >= max {
                break;
            }
        }
    }

    let meta = TraceMeta {
        machine: name.to_string(),
        interval,
        checkpoints,
        total_steps: step,
        total_cycles: cycle,
    };

    let meta_path = output.join("trace.json");
    let json =
        serde_json::to_string_pretty(&meta).map_err(|e| format!("encode trace metadata: {}", e))?;
    std::fs::write(&meta_path, json)
        .map_err(|e| format!("tulis trace metadata '{}': {}", meta_path.display(), e))?;

    Ok(meta)
}

/// Replay trace: pulihkan dari checkpoint indeks `from` lalu lanjutkan eksekusi.
pub fn replay(
    mgr: &Manager,
    name: &str,
    input: &Path,
    from: u64,
    load_elf: Option<&Path>,
    boot_iso: Option<&Path>,
    max_steps: Option<u64>,
) -> Result<crate::runner::RunOutcome, String> {
    let meta_path = input.join("trace.json");
    let text = std::fs::read_to_string(&meta_path)
        .map_err(|e| format!("baca trace metadata '{}': {}", meta_path.display(), e))?;
    let meta: TraceMeta =
        serde_json::from_str(&text).map_err(|e| format!("parse trace metadata: {}", e))?;

    let ckpt_index = if from == u64::MAX {
        meta.checkpoints.last().map(|c| c.index).unwrap_or(0)
    } else {
        from
    };

    let entry = meta
        .checkpoints
        .iter()
        .find(|c| c.index == ckpt_index)
        .ok_or_else(|| {
            format!(
                "checkpoint index {} tidak ditemukan dalam trace",
                ckpt_index
            )
        })?;

    let ckpt_path = input.join("checkpoints").join(&entry.file);

    let dir = mgr.machine_dir(name);
    let outcome = run(
        &dir,
        &RunOptions {
            load_elf: load_elf.map(Path::to_path_buf),
            boot_iso: boot_iso.map(Path::to_path_buf),
            max_steps,
            serial: false,
            snapshot_load: Some(ckpt_path),
            snapshot_save: None,
            record_transactions: None,
        },
    )
    .map_err(|e| format!("replay run: {}", e))?;

    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mivon_trace_{}_{}_{:?}",
            tag,
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn rv32_elf_words(entry: u32, words: &[u32]) -> Vec<u8> {
        let bytes = (words.len() as u32) * 4;
        let mut b = vec![0u8; 0x100 + bytes as usize];
        b[0..4].copy_from_slice(&[0x7f, b'E', b'L', b'F']);
        b[4] = 1;
        b[5] = 1;
        b[6] = 1;
        b[16..18].copy_from_slice(&2u16.to_le_bytes());
        b[18..20].copy_from_slice(&243u16.to_le_bytes());
        b[20..24].copy_from_slice(&1u32.to_le_bytes());
        b[24..28].copy_from_slice(&entry.to_le_bytes());
        b[28..32].copy_from_slice(&52u32.to_le_bytes());
        b[40..42].copy_from_slice(&52u16.to_le_bytes());
        b[42..44].copy_from_slice(&32u16.to_le_bytes());
        b[44..46].copy_from_slice(&1u16.to_le_bytes());
        let ph = 52;
        b[ph..ph + 4].copy_from_slice(&1u32.to_le_bytes());
        b[ph + 4..ph + 8].copy_from_slice(&0x100u32.to_le_bytes());
        b[ph + 8..ph + 12].copy_from_slice(&entry.to_le_bytes());
        b[ph + 12..ph + 16].copy_from_slice(&entry.to_le_bytes());
        b[ph + 16..ph + 20].copy_from_slice(&(words.len() as u32 * 4).to_le_bytes());
        b[ph + 20..ph + 24].copy_from_slice(&(words.len() as u32 * 4).to_le_bytes());
        b[ph + 24..ph + 28].copy_from_slice(&5u32.to_le_bytes());
        b[ph + 28..ph + 32].copy_from_slice(&0x1000u32.to_le_bytes());
        for (i, w) in words.iter().enumerate() {
            let off = 0x100 + i * 4;
            b[off..off + 4].copy_from_slice(&w.to_le_bytes());
        }
        b
    }

    #[test]
    fn record_then_replay_from_first_checkpoint() {
        let root = temp_dir("record");
        let mgr = Manager::new(&root);
        let cfg = root.join("tracevm.meu");
        std::fs::write(
            &cfg,
            "[machine]\narchitecture = \"riscv32\"\n[memory]\nram = \"1MiB\"\n",
        )
        .unwrap();
        mgr.create("tracevm", Some(&cfg), None, None).unwrap();

        let elf = root.join("prog.elf");
        // addi x1,x0,1 ; addi x1,x1,1 ; ebreak  (3 instr)
        std::fs::write(
            &elf,
            rv32_elf_words(0x8000_0000, &[0x0010_0093, 0x0010_8093, 0x0010_0073]),
        )
        .unwrap();

        let trace_dir = root.join("mytrace");
        let meta =
            record(&mgr, "tracevm", &trace_dir, 1, Some(&elf), None, Some(3)).expect("record");

        assert_eq!(meta.total_steps, 3);
        assert!(!meta.checkpoints.is_empty());
        assert!(trace_dir.join("trace.json").is_file());
        assert!(trace_dir.join("checkpoints").is_dir());

        // Replay dari checkpoint pertama (index 0).
        let outcome =
            replay(&mgr, "tracevm", &trace_dir, 0, Some(&elf), None, Some(10)).expect("replay");
        assert!(outcome.halted);
    }

    #[test]
    fn record_replay_from_last_checkpoint() {
        let root = temp_dir("record_last");
        let mgr = Manager::new(&root);
        let cfg = root.join("tracevm2.meu");
        std::fs::write(
            &cfg,
            "[machine]\narchitecture = \"riscv32\"\n[memory]\nram = \"1MiB\"\n",
        )
        .unwrap();
        mgr.create("tracevm2", Some(&cfg), None, None).unwrap();

        let elf = root.join("prog2.elf");
        std::fs::write(
            &elf,
            rv32_elf_words(0x8000_0000, &[0x0010_0093, 0x0010_8093, 0x0010_0073]),
        )
        .unwrap();

        let trace_dir = root.join("tracelast");
        let _meta =
            record(&mgr, "tracevm2", &trace_dir, 2, Some(&elf), None, Some(3)).expect("record");

        // Replay dari checkpoint terakhir (from = u64::MAX).
        let outcome = replay(
            &mgr,
            "tracevm2",
            &trace_dir,
            u64::MAX,
            Some(&elf),
            None,
            Some(10),
        )
        .expect("replay");
        assert!(outcome.halted);
    }

    #[test]
    fn replay_missing_checkpoint_index_errors() {
        let root = temp_dir("replay_bad");
        let mgr = Manager::new(&root);
        let cfg = root.join("tracevm3.meu");
        std::fs::write(
            &cfg,
            "[machine]\narchitecture = \"riscv32\"\n[memory]\nram = \"1MiB\"\n",
        )
        .unwrap();
        mgr.create("tracevm3", Some(&cfg), None, None).unwrap();

        let elf = root.join("prog3.elf");
        std::fs::write(&elf, rv32_elf_words(0x8000_0000, &[0x0010_0073])).unwrap();

        let trace_dir = root.join("tracebad");
        let _ = record(&mgr, "tracevm3", &trace_dir, 1, Some(&elf), None, Some(1)).expect("record");

        let err = replay(
            &mgr,
            "tracevm3",
            &trace_dir,
            999,
            Some(&elf),
            None,
            Some(10),
        )
        .unwrap_err();
        assert!(err.contains("tidak ditemukan"), "pesan: {}", err);
    }
}
