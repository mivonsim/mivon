//! Prefix 0f, jcc, syscall/sysret, cpuid, MSR, paging sistem untuk X86Cpu.

use super::ea::{Ea, ModRm};
use super::{CpuFault, X86Cpu, FLAG_CF, FLAG_DF, FLAG_IF, FLAG_OF, FLAG_PF, FLAG_SF, FLAG_ZF};
use crate::mem::MemoryPort;
use crate::x2apic::{APIC_BASE_X2APIC_ENABLE, MSR_IA32_APIC_BASE};

impl X86Cpu {
    /// Prefix 0f: jcc rel16/32 (80-8f), movzx (b6/b7), movsx (be/bf),
    /// bsf/bsr (bc/bd), cmpxchg (b0/b1), xadd (c0/c1), bt/bts/btr/btc,
    /// 0f 01 sistem (sgdt/sidt/lgdt/lidt/smsw/lmsw/swapgs), mov cr,
    /// clts, wrmsr/rdmsr, cpuid, rdtsc, bswap, shld/shrd.
    pub(crate) fn exec_0f_group(
        &mut self,
        opsz: u8,
        mem: &mut dyn MemoryPort,
    ) -> Result<(), CpuFault> {
        let op = self.fetch8(mem)?;
        match op {
            0x05 => {
                if !self.long_mode_active() {
                    return Err(self.fault("syscall di luar long mode".into()));
                }
                self.r64_set(9, self.ip as u64); // RCX = return RIP
                let mut rflags = 0u64;
                if self.flag(FLAG_IF) {
                    rflags |= 1 << 9;
                }
                self.r64_set(11, rflags);
                let lstar = *self.msr.get(&0xC000_0081).unwrap_or(&0) as u32;
                self.ip = lstar;
                self.cs = 0;
                self.cs64 = true;
            }
            0x07 => {
                if !self.long_mode_active() {
                    return Err(self.fault("sysret di luar long mode".into()));
                }
                self.ip = self.r64(9) as u32; // RCX
                let rflags = self.r64(11);
                self.set_flag(FLAG_IF, rflags & (1 << 9) != 0);
            }
            0x80..=0x8f => {
                let disp = if opsz == 32 {
                    crate::cpu::x86::ea::sign32(self.fetch32(mem)?)
                } else {
                    crate::cpu::x86::ea::sign16(self.fetch16(mem)?) as i64
                };
                if self.jcc_taken(op & 0x0f) {
                    self.ip = (self.ip as i64 + disp) as u32;
                }
            }
            0x90..=0x9f => {
                let mr = self.fetch8(mem)?;
                let m = ModRm {
                    m: mr >> 6,
                    r: (mr >> 3) & 7,
                    rm: mr & 7,
                };
                let v = self.jcc_taken(op & 0x0f) as u8;
                if m.m == 3 {
                    self.r8_set(m.rm as usize, v);
                } else {
                    let ea = self.ea16(mem, m, None)?;
                    self.write8(mem, ea.seg, ea.off, v)?;
                }
            }
            0xaf => {
                let mr = self.fetch8(mem)?;
                let m = ModRm {
                    m: mr >> 6,
                    r: (mr >> 3) & 7,
                    rm: mr & 7,
                };
                let ea = self.ea16(mem, m, None)?;
                let b = self.read_op(mem, &ea, opsz, true)?;
                let r = m.r as usize;
                if opsz == 32 {
                    let a = self.r32(r) as i32 as i64;
                    let prod = a.wrapping_mul(b as i32 as i64);
                    self.r32_set(r, prod as u32);
                    let sign = (prod as u32) & 0x8000_0000 != 0;
                    self.set_flag(FLAG_CF, sign && prod != (prod as i32 as i64));
                    self.set_flag(FLAG_OF, self.flag(FLAG_CF));
                } else {
                    let a = self.r16(r) as i16 as i64;
                    let prod = a.wrapping_mul(b as i16 as i64);
                    self.r16_set(r, prod as u16);
                    let sign = (prod as u16) & 0x8000 != 0;
                    self.set_flag(FLAG_CF, sign && prod != (prod as i16 as i64));
                    self.set_flag(FLAG_OF, self.flag(FLAG_CF));
                }
            }
            0xb6 | 0xb7 => {
                let mr = self.fetch8(mem)?;
                let m = ModRm {
                    m: mr >> 6,
                    r: (mr >> 3) & 7,
                    rm: mr & 7,
                };
                let ea = self.ea16(mem, m, None)?;
                let v = self.read_op(mem, &ea, 16, op == 0xb7)?;
                let r = m.r as usize;
                if opsz == 32 {
                    self.r32_set(r, v as u32);
                } else {
                    self.r16_set(r, v as u16);
                }
            }
            0xbe | 0xbf => {
                let mr = self.fetch8(mem)?;
                let m = ModRm {
                    m: mr >> 6,
                    r: (mr >> 3) & 7,
                    rm: mr & 7,
                };
                let ea = self.ea16(mem, m, None)?;
                let v = self.read_op(mem, &ea, 16, op == 0xbf)?;
                let r = m.r as usize;
                let signed: i64 = if op == 0xbf {
                    crate::cpu::x86::ea::sign16(v as u16) as i64
                } else {
                    crate::cpu::x86::ea::sign8(v as u8) as i64
                };
                if opsz == 32 {
                    self.r32_set(r, signed as u32);
                } else {
                    self.r16_set(r, signed as u16);
                }
            }
            0xbc | 0xbd => {
                let wide64 = (self.rex & 0x8) != 0;
                let mr = self.fetch8(mem)?;
                let m = ModRm {
                    m: mr >> 6,
                    r: (mr >> 3) & 7,
                    rm: mr & 7,
                };
                let ea = self.ea16(mem, m, None)?;
                let src = self.read_op(mem, &ea, opsz, true)?;
                let r = self.rex_reg(m.r as usize);
                if src == 0 {
                    self.set_flag(FLAG_ZF, true);
                } else {
                    self.set_flag(FLAG_ZF, false);
                    let mask = if wide64 {
                        u64::MAX
                    } else if opsz == 32 {
                        0xffff_ffff
                    } else {
                        0xffff
                    };
                    let v = src & mask;
                    let bit = if op == 0xbc {
                        v.trailing_zeros() as u64
                    } else {
                        (63 - v.leading_zeros()) as u64
                    };
                    if wide64 {
                        self.r64_set(r, bit);
                    } else if opsz == 32 {
                        self.r32_set(r, bit as u32);
                    } else {
                        self.r16_set(r, bit as u16);
                    }
                }
            }
            0xb0 | 0xb1 => {
                let wide = op == 0xb1;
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
                let ea = self.ea16(mem, m, None)?;
                let dest = self.read_op(mem, &ea, opsz, wide)?;
                let r = self.rex_reg(m.r as usize);
                let comp = if !wide {
                    self.r8(r) as u64
                } else if opsz == 64 {
                    self.r64(r)
                } else if opsz == 32 {
                    self.r32(r) as u64
                } else {
                    self.r16(r) as u64
                };
                if dest == comp {
                    self.set_flag(FLAG_ZF, true);
                    self.write_op(mem, &ea, comp, opsz, wide)?;
                } else {
                    self.set_flag(FLAG_ZF, false);
                    if !wide {
                        self.r8_set(r, dest as u8);
                    } else if opsz == 64 {
                        self.r64_set(r, dest);
                    } else if opsz == 32 {
                        self.r32_set(r, dest as u32);
                    } else {
                        self.r16_set(r, dest as u16);
                    }
                }
                self.set_logic_flags(
                    dest.wrapping_sub(comp),
                    if wide && opsz == 64 {
                        64
                    } else if opsz == 32 {
                        32
                    } else if opsz == 16 {
                        16
                    } else {
                        8
                    },
                );
            }
            0xc0 | 0xc1 => {
                let wide = op == 0xc1;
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
                let ea = self.ea16(mem, m, None)?;
                let dest = self.read_op(mem, &ea, opsz, true)?;
                let r = self.rex_reg(m.r as usize);
                let src = if !wide {
                    self.r8(r) as u64
                } else if opsz == 64 {
                    self.r64(r)
                } else if opsz == 32 {
                    self.r32(r) as u64
                } else {
                    self.r16(r) as u64
                };
                let sum = dest.wrapping_add(src);
                let bits = if !wide {
                    8
                } else if opsz == 64 {
                    64
                } else if opsz == 32 {
                    32
                } else {
                    16
                };
                self.set_logic_flags(sum, bits as u8);
                self.set_flag(
                    FLAG_CF,
                    (dest as u128).wrapping_add(src as u128) > (1u128 << bits),
                );
                self.set_flag(
                    FLAG_OF,
                    (dest ^ src) & (1u64 << (bits - 1)) == 0
                        && (dest ^ sum) & (1u64 << (bits - 1)) != 0,
                );
                self.write_op(mem, &ea, src, opsz, true)?;
                if !wide {
                    self.r8_set(r, dest as u8);
                } else if opsz == 64 {
                    self.r64_set(r, dest);
                } else if opsz == 32 {
                    self.r32_set(r, dest as u32);
                } else {
                    self.r16_set(r, dest as u16);
                }
            }
            0xa3 | 0xab | 0xb3 | 0xbb => {
                let mr = self.fetch8(mem)?;
                let m = ModRm {
                    m: mr >> 6,
                    r: (mr >> 3) & 7,
                    rm: mr & 7,
                };
                let ea = self.ea16(mem, m, None)?;
                let bits = if opsz == 32 { 32u32 } else { 16 };
                let bit = (if opsz == 32 {
                    self.r32(m.r as usize)
                } else {
                    self.r16(m.r as usize) as u32
                }) & (bits - 1);
                let d = self.read_op(mem, &ea, opsz, true)?;
                self.set_flag(FLAG_CF, (d >> bit) & 1 != 0);
                let nd = match op {
                    0xa3 => d,                  // BT
                    0xab => d | (1u64 << bit),  // BTS
                    0xb3 => d & !(1u64 << bit), // BTR
                    _ => d ^ (1u64 << bit),     // BTC
                };
                self.write_op(mem, &ea, nd, opsz, true)?;
            }
            0xba => {
                let mr = self.fetch8(mem)?;
                let m = ModRm {
                    m: mr >> 6,
                    r: (mr >> 3) & 7,
                    rm: mr & 7,
                };
                if !(4..=7).contains(&m.r) {
                    return Err(self.fault(format!("0f ba /{} belum didukung", m.r)));
                }
                let ea = self.ea16(mem, m, None)?;
                let bits = if opsz == 32 { 32u32 } else { 16 };
                let bit = (self.fetch8(mem)? as u32) & (bits - 1);
                let d = self.read_op(mem, &ea, opsz, true)?;
                self.set_flag(FLAG_CF, (d >> bit) & 1 != 0);
                let nd = match m.r {
                    4 => d,                  // bt imm
                    5 => d | (1u64 << bit),  // bts imm
                    6 => d & !(1u64 << bit), // btr imm
                    _ => d ^ (1u64 << bit),  // btc imm
                };
                self.write_op(mem, &ea, nd, opsz, true)?;
            }
            0x01 => {
                let mr = self.fetch8(mem)?;
                let m = ModRm {
                    m: mr >> 6,
                    r: (mr >> 3) & 7,
                    rm: mr & 7,
                };
                if m.m == 3 {
                    match m.r {
                        4 => {
                            let v = self.cr[0] as u16;
                            if m.rm == 0 {
                                self.r16_set(0, v);
                            } else {
                                let ea = Ea {
                                    lin: 0,
                                    seg: 0,
                                    off: 0,
                                    is_reg: true,
                                    reg: m.rm,
                                };
                                self.write_op(mem, &ea, v as u64, 16, true)?;
                            }
                        }
                        6 => {
                            let v = if m.rm == 0 {
                                self.r16(0)
                            } else {
                                let ea = Ea {
                                    lin: 0,
                                    seg: 0,
                                    off: 0,
                                    is_reg: true,
                                    reg: m.rm,
                                };
                                self.read_op(mem, &ea, 16, true)? as u16
                            };
                            self.cr[0] = v as u64;
                        }
                        7 => {
                            let msr_gs = *self.msr.get(&0xC000_0101).unwrap_or(&0);
                            let gs_lama = self.gs as u64;
                            self.gs = msr_gs as u16;
                            self.msr.insert(0xC000_0101, gs_lama);
                        }
                        _ => return Err(self.fault(format!("0f 01 /{} mod11 tak didukung", m.r))),
                    }
                } else {
                    let ea = self.ea16(mem, m, None)?;
                    match m.r {
                        0 => {
                            self.write16(mem, ea.seg, ea.off, self.gdt_limit)?;
                            self.write32(mem, ea.seg, ea.off + 2, self.gdt_base)?;
                        }
                        1 => {
                            self.write16(mem, ea.seg, ea.off, self.idt_limit)?;
                            self.write32(mem, ea.seg, ea.off + 2, self.idt_base)?;
                        }
                        2 => {
                            let limit = self.read16(mem, ea.seg, ea.off)?;
                            let base = self.read32(mem, ea.seg, ea.off + 2)?;
                            self.gdt_limit = limit;
                            self.gdt_base = base;
                            let mut cache = Vec::new();
                            for i in 0..=(limit as usize).min(8191) {
                                let la = base as u64 + i as u64;
                                let pa = self.translate(la, false, mem)?;
                                let b = mem.read(pa, 1).unwrap_or(0) as u8;
                                cache.push(b);
                            }
                            self.gdt_cache = cache;
                        }
                        3 => {
                            let limit = self.read16(mem, ea.seg, ea.off)?;
                            let base = self.read32(mem, ea.seg, ea.off + 2)?;
                            self.idt_limit = limit;
                            self.idt_base = base;
                        }
                        7 => {
                            // invlpg: invalidate satu halaman TLB untuk alamat
                            // linear efektif (invlpg mnemonic). mod harus reg,
                            // rm atau mem — ea.lin sudah berisi linear address.
                            self.invalidate_tlb_page(ea.lin);
                        }
                        _ => {
                            return Err(
                                self.fault(format!("0f 01 /{} mod{} tak didukung", m.r, m.m))
                            )
                        }
                    }
                }
            }
            0x20 | 0x22 => {
                let mr = self.fetch8(mem)?;
                let m = ModRm {
                    m: mr >> 6,
                    r: (mr >> 3) & 7,
                    rm: mr & 7,
                };
                if m.r > 7 {
                    return Err(self.fault(format!("mov cr reg invalid {}", m.r)));
                }
                if op == 0x20 {
                    let v = self.cr[m.r as usize] as u32;
                    self.r32_set(m.rm as usize, v);
                } else {
                    let v = self.r32(m.rm as usize);
                    self.cr[m.r as usize] = v as u64;
                    // TLB harus di-invalidasi saat CR3 (ruang alamat) atau
                    // mode paging (CR0.PG, CR4.PAE) berubah.
                    if m.r == 0 || m.r == 3 || m.r == 4 {
                        self.invalidate_tlb();
                    }
                }
            }
            0x06 => {
                self.cr[0] &= !(1 << 3);
            }
            0x30 => {
                let sel = self.r32(1);
                let v = ((self.r32(2) as u64) << 32) | self.r32(0) as u64;
                if self.msr.contains_key(&sel) || self.msr.len() < 4096 {
                    let v = if sel == 0xC000_0080 {
                        v & !(1 << 10)
                    } else {
                        v
                    };
                    // IA32_APIC_BASE: toggle x2APIC enable (bit 10).
                    if sel == MSR_IA32_APIC_BASE {
                        self.x2apic.set_enabled(v & APIC_BASE_X2APIC_ENABLE != 0);
                    }
                    // x2APIC register MSR (0x800–0x8FF): tulis via x2apic
                    // saat x2APIC aktif, selain menyimpan ke msr map.
                    if sel >= 0x800 && sel <= 0x8FF && self.x2apic.is_enabled() {
                        self.x2apic.write_msr(sel, v as u32);
                    }
                    self.msr.insert(sel, v);
                    // EFER.LME berubah → mode paging berubah → invalidasi TLB.
                    if sel == 0xC000_0080 {
                        self.invalidate_tlb();
                    }
                }
            }
            0x32 => {
                let sel = self.r32(1);
                let mut v = self.msr.get(&sel).copied().unwrap_or(0);
                if sel == 0xC000_0080 {
                    if self.long_mode_active() {
                        v |= 1 << 10;
                    } else {
                        v &= !(1 << 10);
                    }
                }
                // x2APIC register MSR (0x800–0x8FF): baca via x2apic
                // saat x2APIC aktif.
                if sel >= 0x800 && sel <= 0x8FF && self.x2apic.is_enabled() {
                    v = self.x2apic.read_msr(sel) as u64;
                }
                self.r32_set(0, v as u32);
                self.r32_set(2, (v >> 32) as u32);
            }
            0xa2 => {
                let leaf = self.r32(0);
                match leaf {
                    0 => {
                        self.r32_set(1, 0x756e6547); // EBX: 'uneG'
                        self.r32_set(3, 0x49656e69); // EDX: 'ineI'
                        self.r32_set(2, 0x6c65746e); // ECX: 'ntel'
                    }
                    1 => {
                        self.r32_set(0, 0x0006_1A00);
                        self.r32_set(3, 0);
                        self.r32_set(2, 0);
                        self.r32_set(
                            3,
                            (1 << 0)
                                | (1 << 4)
                                | (1 << 5)
                                | (1 << 6)
                                | (1 << 8)
                                | (1 << 25)
                                | (1 << 26),
                        );
                    }
                    0x8000_0001 => {
                        self.r32_set(3, (1 << 20) | (1 << 29));
                        self.r32_set(2, 0);
                    }
                    0x8000_0002..=0x8000_0004 => {
                        let name_parts: [[u32; 4]; 3] = [
                            [0x7261694D, 0x20616C65, 0x75726956, 0x00206C61],
                            [0x20204C50, 0x20202055, 0x20202020, 0x20202020],
                            [0x20202020, 0x20202020, 0x00202020, 0x00000000],
                        ];
                        let idx = (leaf - 0x8000_0002) as usize;
                        if idx < 3 {
                            for (i, &v) in name_parts[idx].iter().enumerate() {
                                self.r32_set(i, v);
                            }
                        }
                    }
                    _ => {
                        self.r32_set(0, 0);
                        self.r32_set(1, 0);
                        self.r32_set(2, 0);
                        self.r32_set(3, 0);
                    }
                }
            }
            0x31 => {
                let ts = self.steps.wrapping_mul(1);
                self.r32_set(0, ts as u32);
                self.r32_set(2, (ts >> 32) as u32);
            }
            0xc8..=0xcf => {
                let r = (op - 0xc8) as usize;
                let v = self.r32(r);
                self.r32_set(r, v.swap_bytes());
            }
            0xa4 | 0xa5 | 0xac | 0xad => {
                self.exec_double_shift(op, opsz, mem)?;
            }
            _ => self.halt(&format!("opcode 0f 0x{:02x} belum didukung", op)),
        }
        Ok(())
    }

    /// Kondisi jcc (op & 0x0f): 0=o 1=no 2=b/c 3=ae/nb 4=e/z 5=ne/nz 6=be 7=a
    /// 8=s 9=ns a=p b=np c=l d=ge e=le f=g.
    pub(crate) fn jcc_taken(&self, cond: u8) -> bool {
        let cf = self.cf();
        let zf = self.flag(FLAG_ZF);
        let sf = self.flag(FLAG_SF);
        let of = self.flag(FLAG_OF);
        let pf = self.flag(FLAG_PF);
        match cond {
            0 => of,
            1 => !of,
            2 => cf,
            3 => !cf,
            4 => zf,
            5 => !zf,
            6 => cf || zf,
            7 => !cf && !zf,
            8 => sf,
            9 => !sf,
            10 => pf,
            11 => !pf,
            12 => sf != of,
            13 => sf == of,
            14 => zf || sf != of,
            15 => !zf && sf == of,
            _ => false,
        }
    }

    // ── string ops helpers ──
    pub(crate) fn dir_step(&self, n: u32) -> i32 {
        if self.flag(FLAG_DF) {
            -(n as i32)
        } else {
            n as i32
        }
    }
    pub(crate) fn si32(&self) -> u32 {
        if self.pmode {
            self.r32(6)
        } else {
            self.si() as u32
        }
    }
    pub(crate) fn di32(&self) -> u32 {
        if self.pmode {
            self.r32(7)
        } else {
            self.di() as u32
        }
    }
    pub(crate) fn si32_set(&mut self, v: u32) {
        if self.pmode {
            self.r32_set(6, v);
        } else {
            self.si_set(v as u16);
        }
    }
    pub(crate) fn di32_set(&mut self, v: u32) {
        if self.pmode {
            self.r32_set(7, v);
        } else {
            self.di_set(v as u16);
        }
    }
    pub(crate) fn rep_cnt(&self) -> u32 {
        if self.pmode {
            self.r32(1)
        } else {
            self.cx() as u32
        }
    }
    pub(crate) fn rep_cnt_set(&mut self, v: u32) {
        if self.pmode {
            self.r32_set(1, v);
        } else {
            self.cx_set(v as u16);
        }
    }
}
