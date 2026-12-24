//! snapshot()/restore() untuk Rv64Cpu (EMULATOR.md §14, R5).

use crate::snapshot::{Reader, Writer};

use super::{Priv, Rv64Cpu, RV64_SNAPSHOT_VER};

impl Rv64Cpu {
    /// Seluruh state register/CSR/irq/priv/paging/timer di-encode fixed-size (LE).
    /// Counter langkah (`cycles`) ikut; tidak ada state host di dalam blob.
    pub(crate) fn snapshot(&self) -> Result<Vec<u8>, String> {
        let mut w = Writer::new();
        w.u8(RV64_SNAPSHOT_VER);
        for r in &self.regs {
            w.u64(*r);
        }
        w.u64(self.pc);
        // M-mode CSR
        w.u64(self.mstatus);
        w.u64(self.mtvec);
        w.u64(self.mepc);
        w.u64(self.mcause);
        w.u64(self.mtval);
        w.u64(self.mscratch);
        w.u64(self.mie);
        w.u64(self.mip);
        // S-mode CSR
        w.u64(self.sstatus);
        w.u64(self.stvec);
        w.u64(self.sepc);
        w.u64(self.scause);
        w.u64(self.stval);
        w.u64(self.sscratch);
        w.u64(self.sie);
        w.u64(self.sip);
        w.u64(self.sedeleg);
        w.u64(self.satp);
        // Privilege mode
        w.u8(self.priv_mode as u8);
        // Interrupt lines
        for l in &self.irq_level {
            w.u8(*l as u8);
        }
        // CLINT timer
        w.u64(self.mtime);
        w.u64(self.mtimecmp);
        // Counter langkah
        w.u64(self.cycles);
        // Halt status
        match self.halt {
            Some((c, t)) => {
                w.u8(1);
                w.u64(c);
                w.u64(t);
            }
            None => w.u8(0),
        }
        Ok(w.buf)
    }

    pub(crate) fn restore(&mut self, blob: &[u8]) -> Result<(), String> {
        let mut r = Reader::new(blob);
        let ver = r.u8()?;
        if ver != RV64_SNAPSHOT_VER {
            return Err(format!(
                "rv64 snapshot: versi {} (didukung {})",
                ver, RV64_SNAPSHOT_VER
            ));
        }
        let mut regs = [0u64; 32];
        for slot in regs.iter_mut() {
            *slot = r.u64()?;
        }
        let pc = r.u64()?;
        let mstatus = r.u64()?;
        let mtvec = r.u64()?;
        let mepc = r.u64()?;
        let mcause = r.u64()?;
        let mtval = r.u64()?;
        let mscratch = r.u64()?;
        let mie = r.u64()?;
        let mip = r.u64()?;
        let sstatus = r.u64()?;
        let stvec = r.u64()?;
        let sepc = r.u64()?;
        let scause = r.u64()?;
        let stval = r.u64()?;
        let sscratch = r.u64()?;
        let sie = r.u64()?;
        let sip = r.u64()?;
        let sedeleg = r.u64()?;
        let satp = r.u64()?;
        let priv_mode = match r.u8()? {
            0 => Priv::U,
            1 => Priv::S,
            3 => Priv::M,
            _ => return Err(format!("rv64 snapshot: priv mode tidak valid")),
        };
        let mut irq_level = [false; 16];
        for slot in irq_level.iter_mut() {
            *slot = r.u8()? != 0;
        }
        let mtime = r.u64()?;
        let mtimecmp = r.u64()?;
        let cycles = r.u64()?;
        let halt = match r.u8()? {
            0 => None,
            _ => Some((r.u64()?, r.u64()?)),
        };
        self.regs = regs;
        self.pc = pc;
        self.mstatus = mstatus;
        self.mtvec = mtvec;
        self.mepc = mepc;
        self.mcause = mcause;
        self.mtval = mtval;
        self.mscratch = mscratch;
        self.mie = mie;
        self.mip = mip;
        self.sstatus = sstatus;
        self.stvec = stvec;
        self.sepc = sepc;
        self.scause = scause;
        self.stval = stval;
        self.sscratch = sscratch;
        self.sie = sie;
        self.sip = sip;
        self.sedeleg = sedeleg;
        self.satp = satp;
        self.priv_mode = priv_mode;
        self.irq_level = irq_level;
        self.mtime = mtime;
        self.mtimecmp = mtimecmp;
        self.cycles = cycles;
        self.halt = halt;
        Ok(())
    }
}
