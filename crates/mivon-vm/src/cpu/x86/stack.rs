//! Push/pop stack (16/32/64-bit) untuk X86Cpu.
//! Real mode: SP 16-bit (wrap 64K); protected mode: ESP 32-bit penuh.
//! Long mode: RSP 64-bit (tidak wrap 64K).

use super::{CpuFault, X86Cpu};
use crate::mem::MemoryPort;

impl X86Cpu {
    pub(crate) fn push16(&mut self, mem: &mut dyn MemoryPort, v: u16) -> Result<(), CpuFault> {
        if self.pmode {
            self.gpr[4] = self.gpr[4].wrapping_sub(2);
            self.write16(mem, self.ss, self.gpr[4] as u32, v)
        } else {
            let sp = (self.gpr[4] as u16).wrapping_sub(2);
            self.gpr[4] = sp as u64;
            self.write16(mem, self.ss, sp as u32, v)
        }
    }
    pub(crate) fn pop16(&mut self, mem: &mut dyn MemoryPort) -> Result<u16, CpuFault> {
        if self.pmode {
            let v = self.read16(mem, self.ss, self.gpr[4] as u32)?;
            self.gpr[4] = self.gpr[4].wrapping_add(2);
            Ok(v)
        } else {
            let sp = self.gpr[4] as u16;
            let v = self.read16(mem, self.ss, sp as u32)?;
            self.gpr[4] = sp.wrapping_add(2) as u64;
            Ok(v)
        }
    }
    pub(crate) fn push32(&mut self, mem: &mut dyn MemoryPort, v: u32) -> Result<(), CpuFault> {
        if self.pmode {
            self.gpr[4] = self.gpr[4].wrapping_sub(4);
            self.write32(mem, self.ss, self.gpr[4] as u32, v)
        } else {
            let sp = (self.gpr[4] as u16).wrapping_sub(4);
            self.gpr[4] = sp as u64;
            self.write32(mem, self.ss, sp as u32, v)
        }
    }
    pub(crate) fn pop32(&mut self, mem: &mut dyn MemoryPort) -> Result<u32, CpuFault> {
        if self.pmode {
            let v = self.read32(mem, self.ss, self.gpr[4] as u32)?;
            self.gpr[4] = self.gpr[4].wrapping_add(4);
            Ok(v)
        } else {
            let sp = self.gpr[4] as u16;
            let v = self.read32(mem, self.ss, sp as u32)?;
            self.gpr[4] = sp.wrapping_add(4) as u64;
            Ok(v)
        }
    }
    /// Push/pop 64-bit (long mode). RSP 64-bit (tidak wrap 64K).
    pub(crate) fn push64(&mut self, mem: &mut dyn MemoryPort, v: u64) -> Result<(), CpuFault> {
        self.gpr[4] = self.gpr[4].wrapping_sub(8);
        self.write64(mem, self.ss, self.gpr[4] as u32, v)
    }
    pub(crate) fn pop64(&mut self, mem: &mut dyn MemoryPort) -> Result<u64, CpuFault> {
        let v = self.read64(mem, self.ss, self.gpr[4] as u32)?;
        self.gpr[4] = self.gpr[4].wrapping_add(8);
        Ok(v)
    }
}
