//! ModRM, alamat efektif, read_op/write_op untuk X86Cpu.

use super::{CpuFault, X86Cpu};
use crate::mem::MemoryPort;

/// ModRM: mod(2) reg(3) rm(3).
#[derive(Debug, Clone, Copy)]
pub(crate) struct ModRm {
    pub(crate) m: u8,
    pub(crate) r: u8,
    pub(crate) rm: u8,
}

/// Alamat efektif.
pub(crate) struct Ea {
    /// Alamat linear.
    #[allow(dead_code)]
    pub(crate) lin: u64,
    /// Segment yang dipakai.
    pub(crate) seg: u16,
    /// Offset.
    pub(crate) off: u32,
    /// mod==3 (register operand).
    pub(crate) is_reg: bool,
    pub(crate) reg: u8,
}

#[inline]
pub(crate) fn sign8(v: u8) -> i32 {
    (v as i8) as i32
}
#[inline]
pub(crate) fn sign16(v: u16) -> i32 {
    (v as i16) as i32
}
#[inline]
pub(crate) fn sign32(v: u32) -> i64 {
    (v as i32) as i64
}

impl X86Cpu {
    /// Decode ModRM + hitung alamat efektif. Real mode → 16-bit; protected
    /// mode → 32-bit (SIB + disp32).
    pub(crate) fn ea16(
        &mut self,
        mem: &mut dyn MemoryPort,
        modrm: ModRm,
        seg_ov: Option<u16>,
    ) -> Result<Ea, CpuFault> {
        if self.pmode {
            return self.ea32(mem, modrm, seg_ov);
        }
        if modrm.m == 3 {
            return Ok(Ea {
                lin: 0,
                seg: 0,
                off: 0,
                is_reg: true,
                reg: modrm.rm,
            });
        }
        // Segmen default: BP-based → SS; sisanya DS. PENTING: mod=0, rm=6
        // (`[disp16]` absolut) BUKAN berbasis BP → harus DS, bukan SS.
        let base_ss = match modrm.rm {
            2 | 3 => true,     // bp+si / bp+di → SS
            6 => modrm.m != 0, // [bp+d8/d16] → SS; mod=0 = disp16 absolut → DS
            _ => false,
        };
        let default_seg = if base_ss { self.ss } else { self.ds };
        let seg = seg_ov.unwrap_or(default_seg);
        let mut off: u32;
        // GPR index: 0=ax 1=cx 2=dx 3=bx 4=sp 5=bp 6=si 7=di
        match modrm.rm {
            0 => off = self.r16(3) as u32 + self.r16(6) as u32, // bx+si
            1 => off = self.r16(3) as u32 + self.r16(7) as u32, // bx+di
            2 => off = self.r16(5) as u32 + self.r16(6) as u32, // bp+si
            3 => off = self.r16(5) as u32 + self.r16(7) as u32, // bp+di
            4 => off = self.r16(6) as u32,                      // si
            5 => off = self.r16(7) as u32,                      // di
            6 => {
                // [bp] — mod 0 berarti disp16 langsung, mod 1/2 = bp + disp
                if modrm.m == 0 {
                    off = self.fetch16(mem)? as u32;
                } else {
                    off = self.r16(5) as u32;
                }
            }
            7 => off = self.r16(3) as u32, // bx
            _ => unreachable!(),
        }
        if modrm.m == 1 {
            off = off.wrapping_add(sign8(self.fetch8(mem)?) as u32);
        } else if modrm.m == 2 {
            off = off.wrapping_add(sign16(self.fetch16(mem)?) as u32);
        }
        let lin = self.lin(seg, off & 0xffff);
        Ok(Ea {
            lin,
            seg,
            off: off & 0xffff,
            is_reg: false,
            reg: modrm.rm,
        })
    }

    /// Alamat efektif 32-bit (protected mode): modrm + SIB + disp8/32.
    pub(crate) fn ea32(
        &mut self,
        mem: &mut dyn MemoryPort,
        modrm: ModRm,
        seg_ov: Option<u16>,
    ) -> Result<Ea, CpuFault> {
        if modrm.m == 3 {
            return Ok(Ea {
                lin: 0,
                seg: 0,
                off: 0,
                is_reg: true,
                reg: modrm.rm,
            });
        }
        let rm = modrm.rm;
        let mut off: u32;
        let mut base_ss = false;
        let mut no_base = false;
        if rm == 4 {
            // SIB: scale(2) index(3) base(3)
            let sib = self.fetch8(mem)?;
            let scale = sib >> 6;
            let index = (sib >> 3) & 7;
            let base = sib & 7;
            let mut addr: u64 = 0;
            if index != 4 {
                addr += (self.r32(index as usize) as u64) << scale;
            }
            if base == 5 && modrm.m == 0 {
                no_base = true; // disp32 saja
            } else {
                addr += self.r32(base as usize) as u64;
                if base == 4 || base == 5 {
                    base_ss = true; // esp/ebp → SS
                }
            }
            off = addr as u32;
        } else {
            if modrm.m == 0 && rm == 5 {
                // mod=0, rm=5 non-SIB.
                // Long mode: RIP-relative (alamat = next_RIP + disp32).
                // Non-long mode: alamat = disp32 SAJA, tanpa base register.
                if self.long_mode_active() {
                    off = self.ip.wrapping_add(4); // next RIP setelah disp32
                } else {
                    off = 0;
                }
            } else {
                off = self.r32(rm as usize);
                if rm == 4 || rm == 5 {
                    base_ss = true; // esp/ebp → SS
                }
            }
        }
        let mut disp: u32 = 0;
        if modrm.m == 1 {
            disp = sign8(self.fetch8(mem)?) as u32;
        } else if modrm.m == 2 {
            disp = sign32(self.fetch32(mem)?) as u32;
        } else if modrm.m == 0 && (rm == 5 || (rm == 4 && no_base)) {
            disp = self.fetch32(mem)?;
        }
        off = off.wrapping_add(disp);
        let default_seg = if base_ss { self.ss } else { self.ds };
        let seg = seg_ov.unwrap_or(default_seg);
        let lin = self.lin(seg, off);
        Ok(Ea {
            lin,
            seg,
            off,
            is_reg: false,
            reg: rm,
        })
    }

    /// Baca operand ModRM (register bila mod=3, memori sebaliknya).
    pub(crate) fn read_op(
        &self,
        mem: &mut dyn MemoryPort,
        ea: &Ea,
        opsz: u8,
        wide: bool,
    ) -> Result<u64, CpuFault> {
        if ea.is_reg {
            let i = self.rex_rm(ea.reg as usize);
            return Ok(if !wide {
                self.r8(i) as u64
            } else if opsz == 32 {
                self.r32(i) as u64
            } else if opsz == 64 {
                self.r64(i)
            } else {
                self.r16(i) as u64
            });
        }
        Ok(if !wide {
            self.read8(mem, ea.seg, ea.off)? as u64
        } else if opsz == 32 {
            self.read32(mem, ea.seg, ea.off)? as u64
        } else if opsz == 64 {
            self.read64(mem, ea.seg, ea.off)?
        } else {
            self.read16(mem, ea.seg, ea.off)? as u64
        })
    }

    /// Tulis operand ModRM.
    pub(crate) fn write_op(
        &mut self,
        mem: &mut dyn MemoryPort,
        ea: &Ea,
        val: u64,
        opsz: u8,
        wide: bool,
    ) -> Result<(), CpuFault> {
        if ea.is_reg {
            let i = self.rex_rm(ea.reg as usize);
            if !wide {
                self.r8_set(i, val as u8);
            } else if opsz == 32 {
                self.r32_set(i, val as u32);
            } else if opsz == 64 {
                self.r64_set(i, val);
            } else {
                self.r16_set(i, val as u16);
            }
            return Ok(());
        }
        if !wide {
            self.write8(mem, ea.seg, ea.off, val as u8)
        } else if opsz == 32 {
            self.write32(mem, ea.seg, ea.off, val as u32)
        } else if opsz == 64 {
            self.write64(mem, ea.seg, ea.off, val)
        } else {
            self.write16(mem, ea.seg, ea.off, val as u16)
        }
    }
}
