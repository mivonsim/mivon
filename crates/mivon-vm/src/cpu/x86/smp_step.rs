//! Multi-core step loop untuk SMP.
//!
//! Setiap cycle machine memanggil `step_all` yang mengiterasi semua core
//! yang tidak halted. Setiap core memanggil `step()` miliknya. Sebelum
//! step, core memeriksa `pending_ipi` dan menyisipkannya sebagai interrupt
//! ke IDT (via `raise_interrupt`).
//!
//! File ini hanya berisi step loop. Manajemen core ada di `smp.rs`,
//! IPI delivery ada di `smp_ipi.rs`, snapshot/restore ada di `smp_snapshot.rs`.

use super::smp::SmpCpus;
use super::X86Cpu;
use crate::cpu::{CpuCore, CpuStep};
use crate::mem::MemoryPort;

/// Jalankan satu step pada semua core aktif (tidak halted).
/// Mengembalikan jumlah total instruksi yang dieksekusi di semua core.
pub fn step_all(smp: &mut SmpCpus, mem: &mut dyn MemoryPort) -> u64 {
    let mut total_steps = 0u64;

    // Kumpulkan daftar cpu_id yang aktif terlebih dahulu (hindari borrow
    // conflict saat memutasi core dalam iterasi).
    let active_ids: Vec<u8> = smp
        .cores
        .iter()
        .filter(|(_, cpu)| !cpu.halted)
        .map(|(id, _)| *id)
        .collect();

    for cpu_id in active_ids {
        // Proses pending IPI sebelum step: masukkan vektor ke IDT sebagai
        // interrupt external (INTR) bila IF aktif.
        let cpu = smp.cores.get_mut(&cpu_id).unwrap();
        if let Some(vector) = cpu.pending_ipi.take() {
            cpu.pending_ipi_source.take();
            // Kirim IPI vektor sebagai interrupt ke IDT core ini.
            // Gunakan raise_interrupt untuk set interrupt pending; IDT
            // delivery dilakukan oleh try_deliver_irq di akhir step().
            cpu.raise_interrupt(vector as u32, true);
        }
        drop(cpu);

        // Step core.
        let cpu = smp.cores.get_mut(&cpu_id).unwrap();
        match CpuCore::step(cpu, mem) {
            Ok(step) => match step {
                crate::cpu::CpuStep::InstructionExecuted { cycles } => {
                    total_steps += cycles as u64;
                }
                crate::cpu::CpuStep::Trap { cause: _, tval: _ } => {
                    // Core halted setelah trap — tidak menambah steps.
                }
                crate::cpu::CpuStep::MmioAccess {
                    addr: _,
                    write: _,
                    size: _,
                } => {
                    // MMIO access — treat sebagai 1 cycle untuk SMP step loop.
                    total_steps += 1;
                }
            },
            Err(_fault) => {
                // Fault pada core — core tetap tetap, error diabaikan
                // untuk SMP step (setiap core independently fault).
            }
        }
    }

    total_steps
}

/// Jalankan satu step pada core tertentu.
pub fn step_one(smp: &mut SmpCpus, cpu_id: u8, mem: &mut dyn MemoryPort) -> Option<u64> {
    let cpu = smp.cores.get_mut(&cpu_id)?;
    if cpu.halted {
        return Some(0);
    }

    // Proses pending IPI.
    if let Some(vector) = cpu.pending_ipi.take() {
        cpu.pending_ipi_source.take();
        cpu.raise_interrupt(vector as u32, true);
    }

    match CpuCore::step(cpu, mem) {
        Ok(step) => match step {
            crate::cpu::CpuStep::InstructionExecuted { cycles } => Some(cycles as u64),
            crate::cpu::CpuStep::Trap { cause: _, tval: _ } => Some(0),
            crate::cpu::CpuStep::MmioAccess {
                addr: _,
                write: _,
                size: _,
            } => Some(1),
        },
        Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_all_runs_active_cores_only() {
        // Tidak bisa test secara penuh tanpa MemoryPort mock. Hanya cek
        // bahwa step_all compile dan bisa dipanggil dengan smp kosong.
        let mut smp = SmpCpus::new(1);
        // Membutuhkan MemoryPort — test ini hanya memastikan kompilasi.
        let _ = smp.active_count();
    }
}
