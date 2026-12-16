//! snapshot()/restore() untuk Rv32Cpu (EMULATOR.md §14, R5).

use crate::snapshot::{Reader, Writer};

use super::{RV32_SNAPSHOT_VER, Rv32Cpu};

impl Rv32Cpu {
    /// Seluruh state register/CSR/irq di-encode fixed-size (LE). Counter
    /// langkah (`cycles`) ikut; tidak ada state host di dalam blob.
    pub(crate) fn snapshot(&self) -> Result<Vec<u8>, String> {
        let mut w = Writer::new();
        w.u8(RV32_SNAPSHOT_VER);
        for r in &self.regs {
            w.u64(*r);
        }
        w.u64(self.pc);
        w.u32(self.mstatus);
        w.u64(self.mtvec);
        w.u64(self.mepc);
        w.u64(self.mcause);
        w.u64(self.mtval);
        w.u64(self.mscratch);
        w.u32(self.mie);
        w.u32(self.mip);
        for l in &self.irq_level {
            w.u8(*l as u8);
        }
        w.u64(self.cycles);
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
        if ver != RV32_SNAPSHOT_VER {
            return Err(format!(
                "rv32 snapshot: versi {} (didukung {})",
                ver, RV32_SNAPSHOT_VER
            ));
        }
        // Baca SEMUA dulu → state hanya berubah bila blob lengkap (gagal =
        // CPU utuh seperti sebelum restore).
        let mut regs = [0u64; 32];
        for slot in regs.iter_mut() {
            *slot = r.u64()?;
        }
        let pc = r.u64()?;
        let mstatus = r.u32()?;
        let mtvec = r.u64()?;
        let mepc = r.u64()?;
        let mcause = r.u64()?;
        let mtval = r.u64()?;
        let mscratch = r.u64()?;
        let mie = r.u32()?;
        let mip = r.u32()?;
        let mut irq_level = [false; 16];
        for slot in irq_level.iter_mut() {
            *slot = r.u8()? != 0;
        }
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
        self.irq_level = irq_level;
        self.cycles = cycles;
        self.halt = halt;
        Ok(())
    }
}
