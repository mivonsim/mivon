//! Prefetch & baca instruksi untuk X86Cpu.

use super::{CpuFault, X86Cpu};
use crate::mem::MemoryPort;

impl X86Cpu {
    pub(crate) fn fetch8(&mut self, mem: &mut dyn MemoryPort) -> Result<u8, CpuFault> {
        // Paging: prefetch 16 byte bisa melewati batas page / mapping berbeda.
        // Baca per byte lewat translasi (lebih lambat, tapi benar).
        if self.paging_enabled() {
            let b = self.read8(mem, self.cs, self.ip)?;
            self.ip = self.ip.wrapping_add(1);
            return Ok(b);
        }
        // Prefetch cache: reload 16 byte bila lompatan / di luar buffer.
        if !self.pf_valid
            || self.pf_cs != self.cs
            || !(self.ip >= self.pf_base && self.ip < self.pf_base + self.pf_len as u32)
        {
            let a = self.lin(self.cs, self.ip);
            if (0xbdc0..=0xbe30).contains(&a) && std::env::var("MIVON_X86_TRACE").is_ok() {
                eprintln!(
                    "FETCH @0x{a:x} ip={} cs=0x{:x} pmode={}",
                    self.ip, self.cs, self.pmode
                );
            }
            // Jangan baca melewati batas offset 16-bit (real mode).
            let cap = if self.pmode {
                16
            } else {
                (0x10000 - (self.ip as usize & 0xffff)).min(16)
            };
            let got = match mem.read_exact(a, &mut self.pf_data[..cap]) {
                Ok(()) => cap,
                Err(_) => {
                    // Region terpotong / keluar peta: baca 1 byte saja.
                    let b = mem
                        .read(a, 1)
                        .map_err(|e| self.fault(format!("fetch @0x{a:x}: {}", e)))?
                        as u8;
                    self.pf_valid = true;
                    self.pf_cs = self.cs;
                    self.pf_base = self.ip;
                    self.pf_len = 1;
                    self.pf_data[0] = b;
                    let r = b;
                    self.ip = self.ip.wrapping_add(1);
                    return Ok(r);
                }
            };
            self.pf_valid = true;
            self.pf_cs = self.cs;
            self.pf_base = self.ip;
            self.pf_len = got;
        }
        let idx = (self.ip - self.pf_base) as usize;
        let b = self.pf_data[idx];
        self.ip = self.ip.wrapping_add(1);
        Ok(b)
    }
    pub(crate) fn fetch16(&mut self, mem: &mut dyn MemoryPort) -> Result<u16, CpuFault> {
        let lo = self.fetch8(mem)? as u16;
        let hi = self.fetch8(mem)? as u16;
        Ok(lo | (hi << 8))
    }
    pub(crate) fn fetch32(&mut self, mem: &mut dyn MemoryPort) -> Result<u32, CpuFault> {
        let b0 = self.fetch8(mem)? as u32;
        let b1 = self.fetch8(mem)? as u32;
        let b2 = self.fetch8(mem)? as u32;
        let b3 = self.fetch8(mem)? as u32;
        Ok(b0 | (b1 << 8) | (b2 << 16) | (b3 << 24))
    }
    pub(crate) fn fetch64(&mut self, mem: &mut dyn MemoryPort) -> Result<u64, CpuFault> {
        let lo = self.fetch32(mem)? as u64;
        let hi = self.fetch32(mem)? as u64;
        Ok(lo | (hi << 32))
    }
}
