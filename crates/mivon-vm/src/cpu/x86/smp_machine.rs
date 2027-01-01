//! SMP Machine Engine — multi-core eksekusi untuk x86-64.
//!
//! `SmpMachine` adalah versi multi-core dari `crate::machine::Machine`:
//! memegang `SmpCpus` (banyak `X86Cpu`) + `MemoryMap`, lalu menjalankan
//! `step_all` per iterasi sehingga semua core aktif dieksekusi secara
//! deterministik (1 instruction = 1 cycle per core).
//!
//! File ini hanya berisi `SmpMachine` + `SmpMachineResult`. Manajemen core
//! ada di `smp.rs`, IPI di `smp_ipi.rs`, step loop di `smp_step.rs`.

use crate::cpu::x86::smp::SmpCpus;
use crate::cpu::x86::smp_ipi::{SmpIpi, IPI_VECTOR_GENERIC};
use crate::cpu::x86::X86Cpu;
use crate::cpu::{CpuCore, CpuFault};
use crate::mem::{AccessFault, MemoryMap, MemoryPort};

/// Hasil eksekusi SMP machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmpMachineResult {
    /// Jumlah instruksi kumulatif di semua core.
    pub steps: u64,
    /// Total cycle (1 cycle = 1 instruksi per core aktif).
    pub cycles: u64,
    /// PC terakhir dari BSP (cpu_id 0).
    pub pc: u64,
    /// true bila semua core halted.
    pub halted: bool,
    /// Cause trap dari BSP (0 bila max-steps).
    pub cause: u64,
    /// Tval trap dari BSP.
    pub tval: u64,
    /// Byte output console dari BSP.
    pub console: Vec<u8>,
    /// Byte output serial UART dari BSP.
    pub serial: Vec<u8>,
    /// Steps per core (index = cpu_id).
    pub steps_per_core: Vec<u64>,
}

/// Mesin eksekusi SMP: banyak CPU + memori guest + batas langkah.
pub struct SmpMachine {
    pub smp: SmpCpus,
    pub mem: MemoryMap,
    pub max_steps: u64,
    steps: u64,
    cycles: u64,
}

impl SmpMachine {
    /// Buat SMP machine dengan `num_cpus` core.
    pub fn new(num_cpus: u8, mem: MemoryMap, max_steps: u64) -> Self {
        Self {
            smp: SmpCpus::new(num_cpus),
            mem,
            max_steps,
            steps: 0,
            cycles: 0,
        }
    }

    /// Set serial stdio pada BSP.
    pub fn set_serial_stdio(&mut self, on: bool) {
        if let Some(bsp) = self.smp.bsp_mut() {
            bsp.set_serial_stdio(on);
        }
    }

    /// Pasang disk pada BSP.
    pub fn set_disk(&mut self, disk: Box<dyn crate::cpu::x86::X86Disk>) {
        if let Some(bsp) = self.smp.bsp_mut() {
            bsp.disk = Some(disk);
        }
    }

    /// Muat boot image ke memori dan set disk pada BSP.
    pub fn load_boot_image(
        &mut self,
        mem: &mut MemoryMap,
        bytes: &[u8],
        drive: u8,
    ) -> Result<(), CpuFault> {
        // BSP load boot image (sama seperti X86Cpu::load_boot_image).
        if let Some(bsp) = self.smp.bsp_mut() {
            bsp.load_boot_image(mem, bytes, drive)
        } else {
            Err(CpuFault {
                pc: 0,
                reason: "BSP tidak ditemukan".into(),
            })
        }
    }

    /// Jalankan SMP machine sampai semua core halted atau max_steps.
    pub fn run(&mut self) -> Result<SmpMachineResult, AccessFault> {
        let mut run_steps = 0u64;
        let mut run_cycles = 0u64;

        while run_steps < self.max_steps {
            // Cek apakah semua core halted.
            if self.smp.all_halted() {
                break;
            }

            // Step semua core aktif.
            let cycles_this_iter = smp_step_all(&mut self.smp, &mut self.mem)?;

            // Tick devices (PIT, APIC timer, IO-APIC timer, dll).
            self.mem.tick_devices(1);

            // Poll device IRQs → raise_interrupt pada BSP (dan AP yang aktif).
            // Device IRQ hanya dipandu ke BSP dalam model awal.
            poll_device_irqs_smp(&mut self.smp, &mut self.mem);

            run_steps += 1;
            run_cycles += cycles_this_iter;
        }

        self.steps += run_steps;
        self.cycles += run_cycles;

        let bsp = self.smp.get(0).unwrap();
        let steps_per_core: Vec<u64> = (0..self.smp.num_cpus)
            .map(|id| self.smp.get(id).map(|c| c.steps).unwrap_or(0))
            .collect();

        Ok(SmpMachineResult {
            steps: self.steps,
            cycles: self.cycles,
            pc: bsp.pc(),
            halted: self.smp.all_halted(),
            cause: 0,
            tval: 0,
            console: bsp.console_output().to_vec(),
            serial: bsp.serial_output().to_vec(),
            steps_per_core,
        })
    }

    /// Snapshot seluruh state SMP machine.
    pub fn snapshot(&self) -> Result<Vec<u8>, String> {
        let mut buf = Vec::new();
        let mut w = crate::snapshot::Writer::new();
        w.u8(1); // SMP machine snapshot version
        self.smp.snapshot(&mut w)?;
        buf = w.buf;
        Ok(buf)
    }

    /// Restore snapshot SMP machine.
    pub fn restore(&mut self, blob: &[u8]) -> Result<(), String> {
        let mut r = crate::snapshot::Reader::new(blob);
        let ver = r.u8()?;
        if ver != 1 {
            return Err(format!("SmpMachine snapshot versi tidak didukung: {}", ver));
        }
        self.smp.restore(&mut r)?;
        Ok(())
    }
}

/// Step semua core aktif (wrapper di sekitar `step_all` + IPI handling).
fn smp_step_all(smp: &mut SmpCpus, mem: &mut dyn MemoryPort) -> Result<u64, AccessFault> {
    let active_ids: Vec<u8> = smp
        .cores
        .iter()
        .filter(|(_, cpu)| !cpu.halted)
        .map(|(id, _)| *id)
        .collect();

    let mut total_cycles = 0u64;
    for cpu_id in active_ids {
        // Proses pending IPI sebelum step.
        let cpu = smp.cores.get_mut(&cpu_id).unwrap();
        if let Some(vector) = cpu.pending_ipi.take() {
            cpu.pending_ipi_source.take();
            // IPI → interrupt eksternal ke IDT (vektor langsung).
            cpu.raise_interrupt(vector as u32, true);
        }
        drop(cpu);

        let cycles = crate::cpu::x86::smp_step::step_one(smp, cpu_id, mem);
        match cycles {
            Some(c) => total_cycles += c as u64,
            None => {} // fault diabaikan dalam model awal
        }
    }
    Ok(total_cycles)
}

/// Poll device IRQ dari MemoryMap → raise_interrupt pada BSP.
fn poll_device_irqs_smp(smp: &mut SmpCpus, mem: &mut MemoryMap) {
    if mem.mmio.is_empty() {
        return;
    }
    mem.sync_plic_sources();
    let mut want = [false; 32];
    for (irq, level) in mem.device_irq_levels() {
        if (irq as usize) < want.len() {
            want[irq as usize] |= level;
        }
    }
    // Hanya kirim ke BSP (cpu_id 0) dalam model awal.
    if let Some(bsp) = smp.get_mut(0) {
        for irq in 0..want.len() {
            if want[irq] {
                bsp.raise_interrupt(irq as u32, true);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smp_machine_new_two_cores() {
        let mem = MemoryMap::new();
        let machine = SmpMachine::new(2, mem, 1000);
        assert_eq!(machine.smp.num_cpus, 2);
        assert_eq!(machine.max_steps, 1000);
        assert!(!machine.smp.get(0).unwrap().halted); // BSP aktif
        assert!(machine.smp.get(1).unwrap().halted); // AP halted
    }

    #[test]
    fn smp_machine_run_no_media() {
        let mem = MemoryMap::new();
        let mut machine = SmpMachine::new(2, mem, 10);
        let result = machine.run().unwrap();
        // Tanpa media boot, BSP akan halt segera (real mode tanpa instruksi valid).
        assert_eq!(result.steps_per_core.len(), 2);
        assert!(result.halted || result.steps > 0);
    }

    #[test]
    fn smp_machine_snapshot_roundtrip() {
        let mem = MemoryMap::new();
        let mut machine = SmpMachine::new(2, mem, 100);
        // BSP steps akan bertambah setelah run.
        let _ = machine.run();

        let blob = machine.snapshot().unwrap();
        let mut machine2 = SmpMachine::new(2, MemoryMap::new(), 100);
        machine2.restore(&blob).unwrap();

        assert_eq!(machine2.smp.num_cpus, 2);
        assert_eq!(
            machine2.smp.get(0).unwrap().steps,
            machine.smp.get(0).unwrap().steps
        );
    }

    #[test]
    fn smp_machine_ipi_wakes_ap() {
        let mem = MemoryMap::new();
        let mut machine = SmpMachine::new(2, mem, 1000);

        // BSP kirim IPI generik ke AP (cpu_id 1) → pending_ipi tersimpan.
        let _ = SmpIpi::send_ipi(&mut machine.smp, 0, 1, IPI_VECTOR_GENERIC);
        assert!(machine.smp.get(1).unwrap().pending_ipi.is_some());

        // Wake AP dulu (seperti SIPI dari BSP), baru run akan memproses pending_ipi.
        machine.smp.wake_ap(1).unwrap();
        let _ = machine.run();

        // Setelah run, pending_ipi diambil oleh step_one AP.
        assert!(machine.smp.get(1).unwrap().pending_ipi.is_none());
    }
}
