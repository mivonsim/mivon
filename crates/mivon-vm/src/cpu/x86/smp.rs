//! SMP (Symmetric Multi-Processing) support untuk x86-64.
//!
//! Mengelola multiple `X86Cpu` instances (core), masing-masing dengan
//! `cpu_id` unik (0 = BSP, 1..N = AP). Setiap core punya Local APIC / x2APIC
//! sendiri dengan APIC ID unik. IPI (Inter-Processor Interrupt) dikirim
//! melalui x2APIC ICR dari satu core ke core lain.
//!
//! Model eksekusi: setiap cycle machine memanggil `step_all` yang mengiterasi
//! semua core yang tidak halted. IPI antre di `pending_ipi` dan diproses
//! saat core tujuan memanggil `take_ipi` di awal step-nya.
//!
//! File ini hanya berisi struktur data `SmpCpus` + manajemen core life-cycle.
//! IPI delivery ada di `smp_ipi.rs`, step loop ada di `smp_step.rs`,
//! snapshot/restore ada di `smp.rs` (method pada SmpCpus).

use std::collections::BTreeMap;

use super::X86Cpu;
use crate::snapshot::{Reader, Writer};

/// SMP snapshot version.
const SMP_SNAPSHOT_VER: u8 = 1;

/// Koleksi core CPU untuk SMP. Setiap core adalah `X86Cpu` lengkap dengan
/// `cpu_id` unik (0 = BSP, 1..N = AP). `cores` di-key oleh cpu_id.
pub struct SmpCpus {
    /// core[key = cpu_id] = instance X86Cpu. BSP selalu cpu_id = 0.
    pub cores: BTreeMap<u8, X86Cpu>,
    /// Jumlah total core yang terkonfigurasi.
    pub num_cpus: u8,
    /// cpu_id dari Bootstrap Processor (biasanya 0).
    pub bsp_id: u8,
}

impl SmpCpus {
    /// Buat SMP dengan `num_cpus` core. Core 0 (BSP) di-init penuh, core
    /// lainnya (AP) di-init dalam state halted menunggu SIPI.
    pub fn new(num_cpus: u8) -> Self {
        let mut cores = BTreeMap::new();
        for id in 0..num_cpus {
            let mut cpu = X86Cpu::new();
            cpu.cpu_id = id;
            if id == 0 {
                // BSP aktif segera.
                cpu.halted = false;
            } else {
                // AP mulai dalam state halted, menunggu SIPI dari BSP.
                cpu.halted = true;
                cpu.halt_reason = format!("AP cpu{} awaiting SIPI", id);
            }
            cores.insert(id, cpu);
        }
        Self {
            cores,
            num_cpus,
            bsp_id: 0,
        }
    }

    /// Dapatkan referensi immutable ke core dengan `cpu_id`.
    pub fn get(&self, cpu_id: u8) -> Option<&X86Cpu> {
        self.cores.get(&cpu_id)
    }

    /// Dapatkan referensi mutable ke core dengan `cpu_id`.
    pub fn get_mut(&mut self, cpu_id: u8) -> Option<&mut X86Cpu> {
        self.cores.get_mut(&cpu_id)
    }

    /// Dapatkan referensi mutable ke BSP.
    pub fn bsp_mut(&mut self) -> Option<&mut X86Cpu> {
        self.cores.get_mut(&self.bsp_id)
    }

    /// Iterasi semua core yang belum halted (siap dieksekusi).
    pub fn active_cores_mut(&mut self) -> impl Iterator<Item = (u8, &mut X86Cpu)> {
        self.cores
            .iter_mut()
            .filter(|(_, cpu)| !cpu.halted)
            .map(|(id, cpu)| (*id, cpu))
    }

    /// Iterasi semua core (termasuk halted).
    pub fn all_cores_mut(&mut self) -> impl Iterator<Item = (u8, &mut X86Cpu)> {
        self.cores.iter_mut().map(|(id, cpu)| (*id, cpu))
    }

    /// Lepaskan halt pada AP dengan `cpu_id` (dipanggil setelah SIPI diterima).
    pub fn wake_ap(&mut self, cpu_id: u8) -> Result<(), String> {
        match self.cores.get_mut(&cpu_id) {
            Some(cpu) => {
                cpu.halted = false;
                cpu.halt_reason = String::new();
                Ok(())
            }
            None => Err(format!("cpu_id {} tidak ditemukan", cpu_id)),
        }
    }

    /// Hentikan semua core (untuk shutdown / reset).
    pub fn halt_all(&mut self) {
        for cpu in self.cores.values_mut() {
            cpu.halted = true;
        }
    }

    /// Cek apakah semua core halted.
    pub fn all_halted(&self) -> bool {
        self.cores.values().all(|cpu| cpu.halted)
    }

    /// Jumlah core yang aktif (tidak halted).
    pub fn active_count(&self) -> u32 {
        self.cores.values().filter(|cpu| !cpu.halted).count() as u32
    }

    /// Total steps yang dieksekusi oleh semua core.
    pub fn total_steps(&self) -> u64 {
        self.cores.values().map(|cpu| cpu.steps).sum()
    }
}

impl Default for SmpCpus {
    fn default() -> Self {
        Self::new(1)
    }
}

impl SmpCpus {
    /// Simpan state semua core ke snapshot writer.
    pub fn snapshot(&self, w: &mut Writer) -> Result<(), String> {
        w.u8(SMP_SNAPSHOT_VER);
        w.u8(self.num_cpus);
        w.u8(self.bsp_id);
        w.u8(self.cores.len() as u8);
        for (id, cpu) in &self.cores {
            w.u8(*id);
            cpu.snapshot_raw(w)?;
        }
        Ok(())
    }

    /// Restore state semua core dari snapshot reader.
    pub fn restore(&mut self, r: &mut Reader) -> Result<(), String> {
        let ver = r.u8()?;
        if ver != SMP_SNAPSHOT_VER {
            return Err(format!("SMP snapshot versi tidak didukung: {}", ver));
        }
        self.num_cpus = r.u8()?;
        self.bsp_id = r.u8()?;
        let core_count = r.u8()? as usize;
        let mut cores = BTreeMap::new();
        for _ in 0..core_count {
            let id = r.u8()?;
            let mut cpu = X86Cpu::new();
            cpu.restore_raw(r)?;
            cpu.cpu_id = id;
            cores.insert(id, cpu);
        }
        self.cores = cores;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smp_new_creates_bsp_and_aps() {
        let smp = SmpCpus::new(4);
        assert_eq!(smp.num_cpus, 4);
        assert_eq!(smp.bsp_id, 0);
        assert_eq!(smp.cores.len(), 4);

        // BSP (id 0) aktif, AP (id 1..3) halted.
        assert!(!smp.get(0).unwrap().halted);
        assert!(smp.get(1).unwrap().halted);
        assert!(smp.get(2).unwrap().halted);
        assert!(smp.get(3).unwrap().halted);
        assert_eq!(smp.active_count(), 1);
    }

    #[test]
    fn smp_wake_ap_activates_core() {
        let mut smp = SmpCpus::new(2);
        smp.wake_ap(1).unwrap();
        assert!(!smp.get(1).unwrap().halted);
        assert_eq!(smp.active_count(), 2);
    }

    #[test]
    fn smp_all_halted_after_halt_all() {
        let mut smp = SmpCpus::new(2);
        smp.halt_all();
        assert!(smp.all_halted());
        assert_eq!(smp.active_count(), 0);
    }

    #[test]
    fn smp_total_steps_sums_all_cores() {
        let smp = SmpCpus::new(2);
        // BSP steps = 0 (belum di-step), AP steps = 0.
        assert_eq!(smp.total_steps(), 0);
    }

    #[test]
    fn smp_default_is_single_core() {
        let smp = SmpCpus::default();
        assert_eq!(smp.num_cpus, 1);
        assert_eq!(smp.bsp_id, 0);
        assert_eq!(smp.cores.len(), 1);
        assert!(!smp.get(0).unwrap().halted);
    }

    #[test]
    fn smp_snapshot_roundtrip() {
        let mut smp = SmpCpus::new(2);
        smp.wake_ap(1).unwrap();
        // Set beberapa state agar terdeteksi perbedaan.
        if let Some(cpu) = smp.get_mut(0) {
            cpu.steps = 12345;
            cpu.ip = 0x1000;
        }
        if let Some(cpu) = smp.get_mut(1) {
            cpu.steps = 67890;
            cpu.ip = 0x2000;
        }

        let mut buf = Vec::new();
        let mut w = Writer::new();
        smp.snapshot(&mut w).unwrap();
        buf = w.buf.clone();

        let mut smp2 = SmpCpus::new(1);
        let mut r = Reader::new(&buf);
        smp2.restore(&mut r).unwrap();

        assert_eq!(smp2.num_cpus, 2);
        assert_eq!(smp2.bsp_id, 0);
        assert_eq!(smp2.get(0).unwrap().steps, 12345);
        assert_eq!(smp2.get(0).unwrap().ip, 0x1000);
        assert_eq!(smp2.get(1).unwrap().steps, 67890);
        assert_eq!(smp2.get(1).unwrap().ip, 0x2000);
        assert_eq!(smp2.get(1).unwrap().cpu_id, 1);
    }
}
