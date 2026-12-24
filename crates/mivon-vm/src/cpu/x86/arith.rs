//! Grup aritmatika, ALU imm, shift, f6/f7, ff, shld/shrd untuk X86Cpu.

use super::ea::ModRm;
use super::reg::{FLAG_PF, FLAG_SF, FLAG_ZF};
use super::{CpuFault, X86Cpu, FLAG_CF, FLAG_OF};
use crate::mem::MemoryPort;

impl X86Cpu {
    /// Grup add/or/adc/sbb/and/sub/xor/cmp (00-07, 08-0f, 28-2d, 38-3d).
    pub(crate) fn exec_arith_group(
        &mut self,
        op: u8,
        opsz: u8,
        seg_ov: Option<u16>,
        mem: &mut dyn MemoryPort,
    ) -> Result<(), CpuFault> {
        // Bit0 opcode menentukan lebar: 0 = 8-bit SELALU, 1 = 16/32-bit
        // mengikuti opsz. REX.W (long mode) naikkan ke 64-bit untuk instruksi
        // wide; instruksi 8-bit dengan REX.W diabaikan (tetap 8-bit).
        let wide = (op & 1) == 1;
        let opsz = if wide && (self.rex & 0x8) != 0 {
            64
        } else {
            opsz
        };
        let mr = self.fetch8(mem)?;
        let m = ModRm {
            m: mr >> 6,
            r: (mr >> 3) & 7,
            rm: mr & 7,
        };
        let opc = (op >> 3) & 7; // 0=add 1=or 2=adc 3=sbb 4=and 5=sub 6=xor 7=cmp
        let dst_reg = ((op >> 1) & 1) == 1; // bit1: 1 → dest = reg
        let ea = self.ea16(mem, m, seg_ov)?;
        let ea_val = self.read_op(mem, &ea, opsz, wide)?;
        let reg_val = if !wide {
            self.r8(self.rex_reg(m.r as usize)) as u64
        } else if opsz == 64 {
            self.r64(self.rex_reg(m.r as usize))
        } else if opsz == 32 {
            self.r32(self.rex_reg(m.r as usize)) as u64
        } else {
            self.r16(self.rex_reg(m.r as usize)) as u64
        };
        // a = operand sisi dest, b = sumber
        let (a, b) = if dst_reg {
            (reg_val, ea_val)
        } else {
            (ea_val, reg_val)
        };
        let dst = if dst_reg {
            self.rex_reg(m.r as usize)
        } else {
            self.rex_rm(m.rm as usize)
        };
        let r = self.arith_apply(opc, a, b, opsz, wide);
        if opc != 7 {
            if dst_reg {
                if !wide {
                    self.r8_set(dst, r as u8);
                } else if opsz == 64 {
                    self.r64_set(dst, r);
                } else if opsz == 32 {
                    self.r32_set(dst, r as u32);
                } else {
                    self.r16_set(dst, r as u16);
                }
            } else {
                self.write_op(mem, &ea, r, opsz, wide)?;
            }
        }
        Ok(())
    }

    /// Terapkan operasi aritmatika + set flag. Kembalikan hasil.
    pub(crate) fn arith_apply(&mut self, opc: u8, a: u64, b: u64, opsz: u8, wide: bool) -> u64 {
        let bits = if !wide {
            8
        } else if opsz == 64 {
            64
        } else if opsz == 32 {
            32
        } else {
            16
        };
        let mask = if bits == 64 {
            u64::MAX
        } else if bits == 32 {
            0xffff_ffffu64
        } else if bits == 16 {
            0xffff
        } else {
            0xff
        };
        let sign_bit = if bits == 64 {
            0x8000_0000_0000_0000u64
        } else if bits == 32 {
            0x8000_0000u64
        } else if bits == 16 {
            0x8000
        } else {
            0x80
        };
        // Mask operand ke lebar efektif SEBELUM aritmetika. Immediate 0x83
        // di-sign-extend ke u64 (mis. -1 = 0xffff_ffff_ffff_ffff); tanpa
        // mask, `a + b` bisa overflow u64 (panic di debug build).
        let a = a & mask;
        let b = b & mask;
        match opc {
            0 => {
                let r = (a + b) & mask;
                self.set_flag(FLAG_CF, (a + b) > mask);
                self.set_flag(
                    FLAG_OF,
                    (a & sign_bit) == (b & sign_bit) && (r & sign_bit) != (a & sign_bit),
                );
                self.set_logic_flags(r, bits as u8);
                r
            }
            1 => {
                let r = (a | b) & mask;
                self.set_logic_flags(r, bits as u8);
                self.set_flag(FLAG_CF, false);
                self.set_flag(FLAG_OF, false);
                r
            }
            4 => {
                let r = (a & b) & mask;
                self.set_logic_flags(r, bits as u8);
                self.set_flag(FLAG_CF, false);
                self.set_flag(FLAG_OF, false);
                r
            }
            5 => {
                let r = (a.wrapping_sub(b)) & mask;
                self.set_flag(FLAG_CF, a < b);
                self.set_flag(
                    FLAG_OF,
                    (a & sign_bit) != (b & sign_bit) && (r & sign_bit) != (a & sign_bit),
                );
                self.set_logic_flags(r, bits as u8);
                r
            }
            6 => {
                let r = (a ^ b) & mask;
                self.set_logic_flags(r, bits as u8);
                self.set_flag(FLAG_CF, false);
                self.set_flag(FLAG_OF, false);
                r
            }
            7 => {
                let r = (a.wrapping_sub(b)) & mask;
                self.set_flag(FLAG_CF, a < b);
                self.set_flag(
                    FLAG_OF,
                    (a & sign_bit) != (b & sign_bit) && (r & sign_bit) != (a & sign_bit),
                );
                self.set_logic_flags(r, bits as u8);
                r
            }
            2 => {
                let cin = self.cf() as u64;
                let full = a + b + cin;
                let r = full & mask;
                self.set_flag(FLAG_CF, full > mask);
                self.set_flag(
                    FLAG_OF,
                    (a & sign_bit) == (b & sign_bit) && (r & sign_bit) != (a & sign_bit),
                );
                self.set_logic_flags(r, bits as u8);
                r
            }
            3 => {
                let cin = self.cf() as u64;
                let r = a.wrapping_sub(b).wrapping_sub(cin) & mask;
                self.set_flag(FLAG_CF, a < b + cin);
                self.set_flag(
                    FLAG_OF,
                    (a & sign_bit) != (b & sign_bit) && (r & sign_bit) != (a & sign_bit),
                );
                self.set_logic_flags(r, bits as u8);
                r
            }
            _ => 0,
        }
    }

    /// Set ZF/SF/PF untuk hasil (CF/OF tidak disentuh — pemanggil atur).
    pub(crate) fn set_logic_flags(&mut self, r: u64, bits: u8) {
        let mask = if bits == 32 {
            0xffff_ffffu64
        } else if bits == 16 {
            0xffff
        } else {
            0xff
        };
        let sign_bit = if bits == 32 {
            0x8000_0000u64
        } else if bits == 16 {
            0x8000
        } else {
            0x80
        };
        self.set_flag(FLAG_ZF, (r & mask) == 0);
        self.set_flag(FLAG_SF, r & sign_bit != 0);
        self.set_flag(FLAG_PF, (r as u8).count_ones().is_multiple_of(2));
    }

    /// ALU r/m, imm grup 80-83: /0 add /1 or /4 and /5 sub /7 cmp (+/6 xor)
    pub(crate) fn exec_alu_imm_group(
        &mut self,
        op: u8,
        opsz: u8,
        seg_ov: Option<u16>,
        mem: &mut dyn MemoryPort,
    ) -> Result<(), CpuFault> {
        // 0x80 = ALWAYS 8-bit (imm8), 0x81 = 16/32-bit (ikuti opsz),
        // 0x83 = 16/32-bit dengan imm8 sign-extended.
        let wide = op != 0x80;
        let mr = self.fetch8(mem)?;
        let m = ModRm {
            m: mr >> 6,
            r: (mr >> 3) & 7,
            rm: mr & 7,
        };
        let ea = self.ea16(mem, m, seg_ov)?;
        let a = self.read_op(mem, &ea, opsz, wide)?;
        let imm = if op == 0x80 {
            self.fetch8(mem)? as u64
        } else if op == 0x83 {
            crate::cpu::x86::ea::sign8(self.fetch8(mem)?) as u64
        } else if opsz == 32 {
            self.fetch32(mem)? as u64
        } else {
            self.fetch16(mem)? as u64
        };
        let r = self.arith_apply(m.r, a, imm, opsz, wide);
        if m.r != 7 {
            self.write_op(mem, &ea, r, opsz, wide)?;
        }
        Ok(())
    }

    /// Shifts/rotates grup d0-d3: /4 shl /5 shr /6 sal /7 sar (+ /0 rol dll).
    pub(crate) fn exec_shift_group(
        &mut self,
        op: u8,
        opsz: u8,
        seg_ov: Option<u16>,
        mem: &mut dyn MemoryPort,
    ) -> Result<(), CpuFault> {
        let wide = (op & 1) == 1;
        let mr = self.fetch8(mem)?;
        let m = ModRm {
            m: mr >> 6,
            r: (mr >> 3) & 7,
            rm: mr & 7,
        };
        let ea = self.ea16(mem, m, seg_ov)?;
        let a = self.read_op(mem, &ea, opsz, wide)?;
        let cnt = if op >= 0xd2 {
            self.r8(1) as u32 // shift by cl
        } else if op >= 0xd0 {
            1 // shift by 1
        } else {
            (self.fetch8(mem)? & 0x1f) as u32 // c0/c1: shift by imm8
        };
        let bits = if !wide {
            8u32
        } else if opsz == 32 {
            32
        } else {
            16
        };
        let mask = if bits == 32 {
            0xffff_ffffu64
        } else if bits == 16 {
            0xffff
        } else {
            0xff
        };
        let sign_bit = if bits == 32 {
            0x8000_0000u64
        } else if bits == 16 {
            0x8000
        } else {
            0x80
        };
        let r = match m.r {
            4 | 6 => {
                let r = (a << cnt) & mask;
                if cnt > 0 {
                    self.set_flag(FLAG_CF, (a >> (bits - cnt.min(bits))) & 1 != 0);
                }
                r
            }
            5 => {
                let r = (a >> cnt) & mask;
                if cnt > 0 {
                    self.set_flag(FLAG_CF, (a >> (cnt - 1)) & 1 != 0);
                }
                r
            }
            7 => {
                let sign = if a & sign_bit != 0 { mask } else { 0 };
                let r = ((a >> cnt) | (sign & !(mask >> cnt))) & mask;
                if cnt > 0 {
                    self.set_flag(FLAG_CF, (a >> (cnt - 1)) & 1 != 0);
                }
                r
            }
            0 => {
                if cnt == 0 {
                    a
                } else {
                    let c = cnt % bits;
                    let out = (a >> (bits - c)) & 1;
                    let r = ((a << c) | (a >> (bits - c))) & mask;
                    self.set_flag(FLAG_CF, out != 0);
                    r
                }
            }
            1 => {
                if cnt == 0 {
                    a
                } else {
                    let c = cnt % bits;
                    let out = (a >> (c - 1)) & 1;
                    let r = ((a >> c) | (a << (bits - c))) & mask;
                    self.set_flag(FLAG_CF, out != 0);
                    r
                }
            }
            2 => {
                if cnt == 0 {
                    a
                } else {
                    let c = cnt % (bits + 1);
                    let mut v = a;
                    for _ in 0..c {
                        let new_cf = (v >> (bits - 1)) & 1;
                        v = ((v << 1) | self.flag(FLAG_CF) as u64) & mask;
                        self.set_flag(FLAG_CF, new_cf != 0);
                    }
                    v
                }
            }
            3 => {
                if cnt == 0 {
                    a
                } else {
                    let c = cnt % (bits + 1);
                    let mut v = a;
                    for _ in 0..c {
                        let new_cf = v & 1;
                        v = ((v >> 1) | ((self.flag(FLAG_CF) as u64) << (bits - 1))) & mask;
                        self.set_flag(FLAG_CF, new_cf != 0);
                    }
                    v
                }
            }
            _ => a,
        };
        self.set_logic_flags(r, bits as u8);
        self.write_op(mem, &ea, r, opsz, wide)?;
        Ok(())
    }

    /// Grup f6/f7: /0 test /2 not /3 neg /4 mul /6 div (substet).
    /// f6 = SELALU 8-bit, f7 = 16/32-bit (ikuti opsz).
    pub(crate) fn exec_f6_group(
        &mut self,
        op: u8,
        opsz: u8,
        seg_ov: Option<u16>,
        mem: &mut dyn MemoryPort,
    ) -> Result<(), CpuFault> {
        let wide = op == 0xf7;
        let mr = self.fetch8(mem)?;
        let m = ModRm {
            m: mr >> 6,
            r: (mr >> 3) & 7,
            rm: mr & 7,
        };
        let ea = self.ea16(mem, m, seg_ov)?;
        let a = self.read_op(mem, &ea, opsz, wide)?;
        match m.r {
            0 => {
                let imm = if op == 0xf7 {
                    if opsz == 32 {
                        self.fetch32(mem)? as u64
                    } else {
                        self.fetch16(mem)? as u64
                    }
                } else {
                    self.fetch8(mem)? as u64
                };
                let r = a & imm;
                self.set_logic_flags(
                    r,
                    if !wide {
                        8
                    } else if opsz == 32 {
                        32
                    } else {
                        16
                    },
                );
                self.set_flag(FLAG_CF, false);
                self.set_flag(FLAG_OF, false);
            }
            2 => {
                let r = !a;
                self.write_op(mem, &ea, r, opsz, wide)?;
            }
            3 => {
                let bits = if !wide {
                    8u64
                } else if opsz == 32 {
                    32
                } else {
                    16
                };
                let mask = if bits == 32 {
                    0xffff_ffffu64
                } else if bits == 16 {
                    0xffff
                } else {
                    0xff
                };
                let r = (mask.wrapping_sub(a) + 1) & mask;
                self.write_op(mem, &ea, r, opsz, wide)?;
                self.set_logic_flags(r, bits as u8);
                self.set_flag(FLAG_CF, a != 0);
                self.set_flag(FLAG_OF, a == (1u64 << (bits - 1)));
            }
            4 => {
                if !wide {
                    let prod = self.r8(0) as u16 * a as u16;
                    self.r8_set(0, prod as u8);
                    self.r8h_set(0, (prod >> 8) as u8);
                    self.set_flag(FLAG_CF, prod >> 8 != 0);
                    self.set_flag(FLAG_OF, self.flag(FLAG_CF));
                } else if opsz == 32 {
                    let prod = self.r32(0) as u64 * a;
                    self.r32_set(0, prod as u32);
                    self.r32_set(2, (prod >> 32) as u32);
                    self.set_flag(FLAG_CF, prod >> 32 != 0);
                    self.set_flag(FLAG_OF, self.flag(FLAG_CF));
                } else {
                    let prod = self.r16(0) as u32 * a as u32;
                    self.r16_set(0, prod as u16);
                    self.r16_set(2, (prod >> 16) as u16);
                    self.set_flag(FLAG_CF, prod >> 16 != 0);
                    self.set_flag(FLAG_OF, self.flag(FLAG_CF));
                }
            }
            5 => {
                if !wide {
                    let prod = (self.r8(0) as i8 as i64) * (a as i8 as i64);
                    self.r8_set(0, prod as u8);
                    self.r8h_set(0, (prod >> 8) as u8);
                    self.set_flag(FLAG_CF, prod != (prod as i8 as i64));
                    self.set_flag(FLAG_OF, self.flag(FLAG_CF));
                } else if opsz == 32 {
                    let prod = (self.r32(0) as i32 as i64) * (a as i32 as i64);
                    self.r32_set(0, prod as u32);
                    self.r32_set(2, (prod >> 32) as u32);
                    self.set_flag(FLAG_CF, prod != (prod as i32 as i64));
                    self.set_flag(FLAG_OF, self.flag(FLAG_CF));
                } else {
                    let prod = (self.r16(0) as i16 as i64) * (a as i16 as i64);
                    self.r16_set(0, prod as u16);
                    self.r16_set(2, (prod >> 16) as u16);
                    self.set_flag(FLAG_CF, prod != (prod as i16 as i64));
                    self.set_flag(FLAG_OF, self.flag(FLAG_CF));
                }
            }
            6 => {
                if a == 0 {
                    self.halt("div by zero");
                    return Ok(());
                }
                if !wide {
                    let dividend = self.r16(0) as u64;
                    let q = dividend / a;
                    let rem = dividend % a;
                    if q > 0xff {
                        self.halt("div overflow");
                    } else {
                        self.r8_set(0, q as u8);
                        self.r8h_set(0, rem as u8);
                    }
                } else if opsz == 32 {
                    let dividend = ((self.r32(2) as u64) << 32) | self.r32(0) as u64;
                    let q = dividend / a;
                    let rem = dividend % a;
                    if q > 0xffff_ffff {
                        self.halt("div overflow");
                    } else {
                        self.r32_set(0, q as u32);
                        self.r32_set(2, rem as u32);
                    }
                } else {
                    let dividend = ((self.r16(2) as u64) << 16) | self.r16(0) as u64;
                    let q = dividend / a;
                    let rem = dividend % a;
                    if q > 0xffff {
                        self.halt("div overflow");
                    } else {
                        self.r16_set(0, q as u16);
                        self.r16_set(2, rem as u16);
                    }
                }
            }
            7 => {
                if a == 0 {
                    self.halt("idiv by zero");
                    return Ok(());
                }
                if !wide {
                    let divd = self.r16(0) as i16 as i32;
                    let d = a as i8 as i32;
                    let q = divd / d;
                    let rem = divd % d;
                    if !(-128..=127).contains(&q) {
                        self.halt("idiv overflow");
                    } else {
                        self.r8_set(0, q as u8);
                        self.r8h_set(0, rem as u8);
                    }
                } else if opsz == 32 {
                    let hi = self.r32(2);
                    let lo = self.r32(0);
                    let divd = (((hi as i64) << 32) | lo as i64) as i128;
                    let d = a as u32 as i32 as i128;
                    let q = divd / d;
                    let rem = divd % d;
                    if divd != 0 && (q > i64::MAX as i128 || q < i64::MIN as i128) {
                        self.halt("idiv overflow");
                    } else {
                        self.r32_set(0, q as u32);
                        self.r32_set(2, rem as u32);
                    }
                } else {
                    let hi = self.r16(2);
                    let lo = self.r16(0);
                    let divd = (((hi as i32) << 16) | lo as i32) as i64;
                    let d = a as u16 as i16 as i64;
                    let q = divd / d;
                    let rem = divd % d;
                    if !(-32768..=32767).contains(&q) {
                        self.halt("idiv overflow");
                    } else {
                        self.r16_set(0, q as u16);
                        self.r16_set(2, rem as u16);
                    }
                }
            }
            _ => self.halt(&format!("f6/f7 /{} belum didukung", m.r)),
        }
        Ok(())
    }

    /// Grup ff: /0 inc r/m, /1 dec r/m, /2 call near, /4 jmp near,
    /// /5 jmp far [mem], /6 push r/m.
    pub(crate) fn exec_ff_group(
        &mut self,
        op: u8,
        opsz: u8,
        seg_ov: Option<u16>,
        mem: &mut dyn MemoryPort,
    ) -> Result<(), CpuFault> {
        let _wide = opsz == 32;
        let mr = self.fetch8(mem)?;
        let m = ModRm {
            m: mr >> 6,
            r: (mr >> 3) & 7,
            rm: mr & 7,
        };
        let ea = self.ea16(mem, m, seg_ov)?;
        match m.r {
            0 | 1 => {
                let v = self.read_op(mem, &ea, opsz, true)?;
                let bits = if opsz == 32 { 32u32 } else { 16 };
                let r = if m.r == 0 {
                    v.wrapping_add(1)
                } else {
                    v.wrapping_sub(1)
                };
                self.write_op(mem, &ea, r, opsz, true)?;
                self.set_logic_flags(r, bits as u8);
                let sign_bit = if opsz == 32 { 0x8000_0000u64 } else { 0x8000 };
                let ov = if m.r == 0 {
                    r == sign_bit
                } else {
                    r == sign_bit.wrapping_sub(1)
                };
                self.set_flag(FLAG_OF, ov);
            }
            2 => {
                let t = self.read_op(mem, &ea, opsz, true)?;
                if opsz == 32 {
                    self.push32(mem, self.ip)?;
                } else {
                    self.push16(mem, self.ip as u16)?;
                }
                self.ip = t as u32;
            }
            4 => {
                let t = self.read_op(mem, &ea, opsz, true)?;
                self.ip = t as u32;
            }
            3 => {
                let (off, seg) = if opsz == 32 {
                    let eip = self.read32(mem, ea.seg, ea.off)?;
                    let seg = self.read16(mem, ea.seg, ea.off + 4)?;
                    (eip, seg)
                } else {
                    let off = self.read16(mem, ea.seg, ea.off)?;
                    let seg = self.read16(mem, ea.seg, ea.off + 2)?;
                    (off as u32, seg)
                };
                let ret_ip = self.ip;
                let ret_cs = self.cs;
                if opsz == 32 {
                    self.push32(mem, ret_cs as u32)?;
                    self.push32(mem, ret_ip)?;
                } else {
                    self.push16(mem, ret_cs)?;
                    self.push16(mem, ret_ip as u16)?;
                }
                self.ip = off;
                self.cs = seg;
                self.pmode = self.cr[0] & 1 != 0;
            }
            5 => {
                let off = self.read16(mem, ea.seg, ea.off)?;
                let seg = self.read16(mem, ea.seg, ea.off + 2)?;
                self.ip = off as u32;
                self.cs = seg;
                self.pmode = self.cr[0] & 1 != 0;
            }
            6 => {
                let v = self.read_op(mem, &ea, opsz, true)?;
                if opsz == 32 {
                    self.push32(mem, v as u32)?;
                } else {
                    self.push16(mem, v as u16)?;
                }
            }
            _ => self.halt(&format!("ff /{} belum didukung", m.r)),
        }
        let _ = op;
        Ok(())
    }

    /// SHLD/SHRD (double-precision shift): 0F A4/A5 shld, 0F AC/AD shrd.
    pub(crate) fn exec_double_shift(
        &mut self,
        op: u8,
        opsz: u8,
        mem: &mut dyn MemoryPort,
    ) -> Result<(), CpuFault> {
        let mr = self.fetch8(mem)?;
        let m = ModRm {
            m: mr >> 6,
            r: (mr >> 3) & 7,
            rm: mr & 7,
        };
        let is_imm = op == 0xa4 || op == 0xac;
        let is_shrd = op == 0xac || op == 0xad;
        let count = if is_imm {
            self.fetch8(mem)? as u32
        } else {
            self.r8(1) as u32 // CL
        };
        let (bits, mask): (u32, u32) = if opsz == 32 { (32, 31) } else { (16, 15) };
        let x = count & mask;
        let ea = self.ea16(mem, m, None)?;
        let d = self.read_op(mem, &ea, opsz, true)? & ((1u64 << bits) - 1);
        let s = if opsz == 32 {
            self.r32(m.r as usize) as u64
        } else {
            self.r16(m.r as usize) as u64
        };
        let r: u64 = if x == 0 {
            d
        } else if is_shrd {
            (d >> x) | ((s << (bits - x)) & ((1u64 << bits) - 1))
        } else {
            ((d << x) & ((1u64 << bits) - 1)) | (s >> (bits - x))
        };
        if x > 0 {
            let out = if is_shrd { x - 1 } else { bits - x };
            self.set_flag(FLAG_CF, (d >> out) & 1 != 0);
            if x == 1 {
                let msb = bits - 1;
                self.set_flag(FLAG_OF, ((r >> msb) & 1) != ((d >> msb) & 1));
            }
        }
        self.set_logic_flags(r, bits as u8);
        self.write_op(mem, &ea, r, opsz, true)?;
        Ok(())
    }
}
