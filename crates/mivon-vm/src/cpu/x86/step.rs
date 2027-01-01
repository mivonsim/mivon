//! Satu langkah CPU (`step`) + impl `CpuCore` untuk X86Cup.
//! Dipisah dari `exec.rs` agar satu file = satu tanggung jawab.

use super::X86Cpu;
use crate::cpu::{CpuCore, CpuFault, CpuStep, Isa};
use crate::mem::MemoryPort;

impl X86Cpu {
    fn step(&mut self, mem: &mut dyn MemoryPort) -> Result<CpuStep, CpuFault> {
        if self.halted {
            return Ok(CpuStep::Trap {
                cause: 0,

                tval: self.pc(),
            });
        }

        self.steps += 1;

        // Progress sampling utk boot panjang (MIVON_X86_PROGRESS=1): print

        // state tiap 25M step — deteksi loop copy/relokasi (walk kecil per

        // instruksi) & tahapan boot tanpa gdb.

        if self.steps.is_multiple_of(25_000_000) && std::env::var("MIVON_X86_PROGRESS").is_ok() {
            eprintln!(

                "PROG step={} pc=0x{:08x} cs=0x{:x} ip=0x{:08x} pmode={} cr0={:#x} sp=0x{:08x} eax={:#x} ebx={:#x} ecx={:#x} edx={:#x} esi={:#x} edi={:#x} ebp={:#x}",

                self.steps,

                self.pc(),

                self.cs,

                self.ip,

                self.pmode,

                self.cr[0],

                self.gpr[4],

                self.gpr[0],

                self.gpr[3],

                self.gpr[1],

                self.gpr[2],

                self.gpr[6],

                self.gpr[7],

                self.gpr[5],

            );
        }

        let dbg_step = if let Ok(range) = std::env::var("MIVON_X86_DBG_WIN") {
            let mut it = range.split(':');

            let f = it.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);

            let t = it
                .next()
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(u64::MAX);

            f <= self.steps && self.steps <= t
        } else {
            (8_623_590..=8_623_680).contains(&self.steps)
        };

        if dbg_step && std::env::var("MIVON_X86_DBG").is_ok() {
            // State sebelum instruksi (dipecahkan per-byte, tanpa akses memori

            // tambahan yang bisa salah saat mode campuran).

            let pc = self.pc();

            let mut bs = [0u8; 8];

            for (i, b) in bs.iter_mut().enumerate() {
                *b = self.read8(mem, self.cs, self.ip.wrapping_add(i as u32))?;
            }

            eprintln!(

                "DBG step={} pc=0x{:08x} cs=0x{:x} ip=0x{:08x} pmode={} cr0={:#x} sp=0x{:08x} ax={:#x} bx={:#x} cx={:#x} dx={:#x} si={:#x} di={:#x} bp={:#x} [{}]",

                self.steps, pc, self.cs, self.ip, self.pmode, self.cr[0],

                self.gpr[4], self.gpr[0], self.gpr[3], self.gpr[1], self.gpr[2],

                self.gpr[6], self.gpr[7], self.gpr[5],

                bs.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")

            );
        }

        self.pf_addr.set(None);

        self.pf_err.set(0);

        let instr_ip = self.ip;

        let instr_cs = self.cs;

        if let Err(f) = self.exec_one(mem) {
            // Page fault: kirim #PF (vektor 14) bila IDT menyediakan gate.

            if let Some(la) = self.pf_addr.take() {
                let err = self.pf_err.replace(0);

                self.cr[2] = la;

                // Restart instruksi fault: handler iret kembali ke awal

                // instruksi, bukan ke instruksi berikutnya.

                self.ip = instr_ip;

                self.cs = instr_cs;

                if self.deliver_idt_error(14, err, mem)? {
                    return Ok(CpuStep::InstructionExecuted { cycles: 1 });
                }

                self.halt(&format!("#PF 0x{la:x} tanpa handler IDT"));

                return Ok(CpuStep::Trap {
                    cause: 14,

                    tval: la,
                });
            }

            return Err(f);
        }

        if self.halted {
            return Ok(CpuStep::Trap {
                cause: 0,

                tval: self.pc(),
            });
        }

        // PIT 8254: 1 cycle = 1 instruksi (deterministik). Wrap channel 0

        // menaikkan IRQ0 ke PIC; PIC lalu dikirim lewat IDT bila IF aktif.

        self.pit.tick(1);

        if self.pit.take_irq0() {
            self.pic.raise(0);
        }

        // Local APIC timer: 1 cycle = 1 instruksi guest. Tick memajukan
        // counter dan menetapkan timer_pending bila wrap dan tidak masked.
        // Vektor diambil oleh try_deliver_irq di bawah.

        self.apic.tick(1);

        self.ioapic.tick(1);

        self.x2apic.tick(1);

        self.try_deliver_irq(mem)?;

        Ok(CpuStep::InstructionExecuted { cycles: 1 })
    }
}

impl CpuCore for X86Cpu {
    fn reset(&mut self) {}
    fn step(&mut self, mem: &mut dyn MemoryPort) -> Result<CpuStep, CpuFault> {
        self.step(mem)
    }
    fn pc(&self) -> u64 {
        self.pc()
    }
    fn set_pc(&mut self, addr: u64) {
        self.set_pc(addr)
    }
    fn raise_interrupt(&mut self, irq: u32, level: bool) {
        self.raise_interrupt(irq, level);
    }
    fn read_reg(&self, _idx: usize) -> u64 {
        0
    }
    fn reg_write(&mut self, _idx: usize, _val: u64) {}
    fn isa(&self) -> Isa {
        Isa::X86_64
    }
    fn console_output(&self) -> &[u8] {
        &self.out
    }
    fn serial_output(&self) -> &[u8] {
        &self.uart.out
    }
    fn vga_text_output(&self) -> String {
        let mut s = String::new();
        for i in (0..self.vga.len()).step_by(2) {
            let c = self.vga[i];
            if c == 0 {
                break;
            }
            s.push(c as char);
        }
        s
    }
    fn snapshot(&self) -> Result<Vec<u8>, String> {
        self.snapshot()
    }
    fn restore(&mut self, blob: &[u8]) -> Result<(), String> {
        self.restore(blob)
    }
}
