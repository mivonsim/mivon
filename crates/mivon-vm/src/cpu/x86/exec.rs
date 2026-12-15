//! Eksekusi instruksi (exec_loop, dispatch opcode) untuk X86Cpu.

use crate::cpu::{CpuCore, CpuFault, CpuStep, Isa};
use crate::mem::MemoryPort;
use super::{FLAG_AF, FLAG_CF, FLAG_DF, FLAG_IF, FLAG_OF, FLAG_PF, FLAG_SF, FLAG_TF, FLAG_ZF, X86Cpu, w_trace_window};
use super::ea::{Ea, ModRm, sign8, sign16, sign32};

impl X86Cpu {
    pub fn exec_one(&mut self, mem: &mut dyn MemoryPort) -> Result<(), CpuFault> {

        let mut opsz = if self.pmode { 32u8 } else { 16u8 };

        let mut seg_ov: Option<u16> = None;

        let mut rep = false;

        self.rex = 0;

        loop {

            let op = self.fetch8(mem)?;

            match op {

                0x66 => {

                    opsz = if opsz == 16 { 32 } else { 16 };

                    continue;

                }

                0x67 => continue, // addr-size 16 di pmode: abaikan (offset 32 cukup)

                0x2e => {

                    seg_ov = Some(self.cs);

                    continue;

                }

                0x36 => {

                    seg_ov = Some(self.ss);

                    continue;

                }

                0x3e => {

                    seg_ov = Some(self.ds);

                    continue;

                }

                0x26 => {

                    seg_ov = Some(self.es);

                    continue;

                }

                0x64 => {

                    seg_ov = Some(self.fs);

                    continue;

                }

                0x65 => {

                    seg_ov = Some(self.gs);

                    continue;

                }

                0xf3 | 0xf2 => {

                    rep = true;

                    continue;

                }

                0xf0 => continue, // lock: abaikan

                0x40..=0x4f if self.long_mode_active() => {

                    // REX prefix (hanya valid di long mode). Simpan bit W/R/X/B

                    // untuk instruksi berikutnya; direset tiap instruksi.

                    self.rex = op;

                    continue;

                }

                _ => {

                    let a = self.lin(self.cs, self.ip);

                    if (0xc7e0..=0xc7f8).contains(&a) && std::env::var("MIVON_X86_TRACE").is_ok() {

                        eprintln!(

                            "OP @0x{a:x} op=0x{op:02x} opsz={opsz} rep={rep} ip={} cs=0x{:x}",

                            self.ip, self.cs

                        );

                    }

                    self.exec_op(op, opsz, seg_ov, rep, mem)?;

                    return Ok(());

                }

            }

        }

    }

    fn exec_op(

        &mut self,

        op: u8,

        opsz: u8,

        seg_ov: Option<u16>,

        rep: bool,

        mem: &mut dyn MemoryPort,

    ) -> Result<(), CpuFault> {

        let _wide = opsz == 32 || (op & 1) == 1; // default lebar dari bit LSB opcode

        match op {

            // ── mov r/m, r8/16/32/64 (88/89) ──

            0x88 | 0x89 => {

                let wide = op == 0x89;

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

                let ea = self.ea16(mem, m, seg_ov)?;

                let reg_idx = self.rex_reg(m.r as usize);

                let src = if op == 0x88 {

                    self.r8(reg_idx) as u64

                } else if opsz == 64 {

                    self.r64(reg_idx)

                } else if opsz == 32 {

                    self.r32(reg_idx) as u64

                } else {

                    self.r16(reg_idx) as u64

                };

                self.write_op(mem, &ea, src, opsz, wide)?;

            }

            // ── mov r8/16/32/64, r/m (8a/8b) ──

            0x8a | 0x8b => {

                let wide = op == 0x8b;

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

                let ea = self.ea16(mem, m, seg_ov)?;

                let v = self.read_op(mem, &ea, opsz, wide)?;

                let r = self.rex_reg(m.r as usize);

                if op == 0x8a {

                    self.r8_set(r, v as u8);

                } else if opsz == 64 {

                    self.r64_set(r, v);

                } else if opsz == 32 {

                    self.r32_set(r, v as u32);

                } else {

                    self.r16_set(r, v as u16);

                }

            }

            // ── mov r/m, imm (c6 /0, c7 /0) ──

            0xc6 | 0xc7 => {

                let mr = self.fetch8(mem)?;

                let m = ModRm {

                    m: mr >> 6,

                    r: (mr >> 3) & 7,

                    rm: mr & 7,

                };

                if m.r != 0 {

                    return Err(self.fault(format!("mov imm grup /{} tak didukung", m.r)));

                }

                let ea = self.ea16(mem, m, seg_ov)?;

                // c6 = mov r/m8,imm8 (selalu 8-bit); c7 = mov r/m16/32, imm (ikuti opsz).

                let v = if op == 0xc6 {

                    self.fetch8(mem)? as u64

                } else if opsz == 32 {

                    self.fetch32(mem)? as u64

                } else {

                    self.fetch16(mem)? as u64

                };

                self.write_op(mem, &ea, v, opsz, op == 0xc7)?;

            }

            // ── mov reg, imm (b0-bf) ──

            0xb0..=0xbf => {

                let r = (op & 7) as usize;

                if op >= 0xb8 {

                    // mov r16/32/64, imm. REX.W (long mode) → imm64 + reg 64-bit.

                    let wide64 = (self.rex & 0x8) != 0;

                    if wide64 {

                        let v = self.fetch64(mem)?;

                        self.r64_set(r, v);

                    } else if opsz == 32 {

                        let v = self.fetch32(mem)?;

                        self.r32_set(r, v);

                    } else {

                        let v = self.fetch16(mem)?;

                        self.r16_set(r, v);

                    }

                } else if op >= 0xb0 {

                    let v = self.fetch8(mem)?;

                    self.r8_set(r, v);

                }

            }

            // ── mov sreg, r/m (8e) ──

            0x8e => {

                let mr = self.fetch8(mem)?;

                let m = ModRm {

                    m: mr >> 6,

                    r: (mr >> 3) & 7,

                    rm: mr & 7,

                };

                let ea = self.ea16(mem, m, seg_ov)?;

                let v = self.read_op(mem, &ea, 16, true)? as u16;

                match m.r {

                    0 => self.es = v,

                    1 => self.cs = v,

                    2 => self.ss = v,

                    3 => self.ds = v,

                    4 => self.fs = v,

                    5 => self.gs = v,

                    _ => return Err(self.fault("mov sreg invalid".into())),

                }

            }

            // ── mov r/m16, sreg (8c) ──

            0x8c => {

                let mr = self.fetch8(mem)?;

                let m = ModRm {

                    m: mr >> 6,

                    r: (mr >> 3) & 7,

                    rm: mr & 7,

                };

                let v = match m.r {

                    0 => self.es,

                    1 => self.cs,

                    2 => self.ss,

                    3 => self.ds,

                    4 => self.fs,

                    5 => self.gs,

                    _ => return Err(self.fault("mov sreg invalid".into())),

                } as u64;

                let ea = self.ea16(mem, m, seg_ov)?;

                self.write_op(mem, &ea, v, 16, true)?;

            }

            _ => self.exec_op2(op, opsz, seg_ov, rep, mem)?,

        }

        Ok(())

    }

    fn exec_op2(

        &mut self,

        op: u8,

        opsz: u8,

        seg_ov: Option<u16>,

        rep: bool,

        mem: &mut dyn MemoryPort,

    ) -> Result<(), CpuFault> {

        let _wide = opsz == 32 || (op & 1) == 1;

        match op {

            // ── prefix 0f (jcc rel32, movzx/movsx) — HARUS sebelum 0x00..=0x3f ──

            0x0f => self.exec_0f_group(opsz, mem)?,

            // ── push/pop seg (06/0e/16/1e push, 07/17/1f pop) — JANGAN sampai

            // tertangkap grup aritmatika 00-3f ──

            0x06 => self.push16(mem, self.es)?,

            0x0e => self.push16(mem, self.cs)?,

            0x16 => self.push16(mem, self.ss)?,

            0x1e => self.push16(mem, self.ds)?,

            0x07 => self.es = self.pop16(mem)?,

            0x17 => self.ss = self.pop16(mem)?,

            0x1f => self.ds = self.pop16(mem)?,

            // ── accumulator-immediate 8-bit (04/0c/14/1c/24/2c/34/3c) ──

            // SELALU AL, imm8 — ukuran operand 8-bit tidak berubah oleh opsz.

            0x04 | 0x0c | 0x14 | 0x1c | 0x24 | 0x2c | 0x34 | 0x3c => {

                let opc = (op >> 3) & 7;

                let imm = self.fetch8(mem)? as u64;

                let a = self.r8(0) as u64;

                let r = self.arith_apply(opc, a, imm, 8, false);

                if opc != 7 {

                    self.r8_set(0, r as u8);

                }

            }

            // ── accumulator-immediate 16/32-bit (05/0d/15/1d/25/2d/35/3d) ──

            0x05 | 0x0d | 0x15 | 0x1d | 0x25 | 0x2d | 0x35 | 0x3d => {

                let opc = (op >> 3) & 7;

                let imm = if opsz == 32 {

                    self.fetch32(mem)? as u64

                } else {

                    self.fetch16(mem)? as u64

                };

                let a = if opsz == 32 {

                    self.r32(0) as u64

                } else {

                    self.r16(0) as u64

                };

                let r = self.arith_apply(opc, a, imm, opsz, true);

                if opc != 7 {

                    if opsz == 32 {

                        self.r32_set(0, r as u32);

                    } else {

                        self.r16_set(0, r as u16);

                    }

                }

            }

            // ── aritmatika/logika grup ModRM (00-3f) ──

            0x00..=0x3f => self.exec_arith_group(op, opsz, seg_ov, mem)?,

            // ── inc/dec reg (40-4f) ──

            0x40..=0x47 => {

                let r = (op & 7) as usize;

                if opsz == 32 {

                    let v = self.r32(r).wrapping_add(1);

                    self.r32_set(r, v);

                    self.set_logic_flags(v as u64, 32);

                    self.set_flag(FLAG_OF, v == 0x8000_0000);

                } else {

                    let v = self.r16(r).wrapping_add(1);

                    self.r16_set(r, v);

                    self.set_logic_flags(v as u64, 16);

                    self.set_flag(FLAG_OF, v == 0x8000);

                }

            }

            0x48..=0x4f => {

                let r = (op & 7) as usize;

                if opsz == 32 {

                    let v = self.r32(r).wrapping_sub(1);

                    self.r32_set(r, v);

                    self.set_logic_flags(v as u64, 32);

                    self.set_flag(FLAG_OF, v == 0x7fff_ffff);

                } else {

                    let v = self.r16(r).wrapping_sub(1);

                    self.r16_set(r, v);

                    self.set_logic_flags(v as u64, 16);

                    self.set_flag(FLAG_OF, v == 0x7fff);

                }

            }

            // ── push/pop reg (50-5f) ──

            0x50..=0x57 => {

                let r = self.rex_rm((op & 7) as usize);

                let wide64 = (self.rex & 0x8) != 0;

                if wide64 {

                    self.push64(mem, self.r64(r))?;

                } else if opsz == 32 {

                    self.push32(mem, self.r32(r))?;

                } else {

                    self.push16(mem, self.r16(r))?;

                }

            }

            0x58..=0x5f => {

                let r = self.rex_rm((op & 7) as usize);

                let wide64 = (self.rex & 0x8) != 0;

                if wide64 {

                    let v = self.pop64(mem)?;

                    self.r64_set(r, v);

                } else if opsz == 32 {

                    let v = self.pop32(mem)?;

                    self.r32_set(r, v);

                } else {

                    let v = self.pop16(mem)?;

                    self.r16_set(r, v);

                }

            }

            0x68 => {

                // push imm16 (real mode) / imm32 (pmode opsz 32) / imm64 (REX.W long mode)

                let wide64 = (self.rex & 0x8) != 0;

                if wide64 {

                    let v = self.fetch32(mem)? as i32 as i64 as u64;

                    self.push64(mem, v)?;

                } else if opsz == 32 {

                    let v = self.fetch32(mem)?;

                    self.push32(mem, v)?;

                } else {

                    let v = self.fetch16(mem)?;

                    self.push16(mem, v)?;

                }

            }

            0x6a => {

                // push imm8 sign-extended; lebar push mengikuti opsz

                let v = sign8(self.fetch8(mem)?);

                let wide64 = (self.rex & 0x8) != 0;

                if wide64 {

                    self.push64(mem, v as u64)?;

                } else if opsz == 32 {

                    self.push32(mem, v as u32)?;

                } else {

                    self.push16(mem, v as u16)?;

                }

            }

            // ── imul r, r/m, imm (69/6b) ──

            0x69 | 0x6b => {

                let mr = self.fetch8(mem)?;

                let m = ModRm {

                    m: mr >> 6,

                    r: (mr >> 3) & 7,

                    rm: mr & 7,

                };

                let ea = self.ea16(mem, m, seg_ov)?;

                let b = self.read_op(mem, &ea, opsz, true)?;

                let r = m.r as usize;

                if opsz == 32 {

                    let imm = if op == 0x69 {

                        self.fetch32(mem)? as i32 as i64

                    } else {

                        sign8(self.fetch8(mem)?) as i64

                    };

                    let rv = (b as i32 as i64).wrapping_mul(imm);

                    self.r32_set(r, rv as u32);

                    let cf = (rv as u32) & 0x8000_0000 != 0 && rv != (rv as i32 as i64);

                    self.set_flag(FLAG_CF, cf);

                    self.set_flag(FLAG_OF, cf);

                } else {

                    let imm = if op == 0x69 {

                        self.fetch16(mem)? as i16 as i64

                    } else {

                        sign8(self.fetch8(mem)?) as i64

                    };

                    let rv = (b as i16 as i64).wrapping_mul(imm);

                    self.r16_set(r, rv as u16);

                    let cf = (rv as u16) & 0x8000 != 0 && rv != (rv as i16 as i64);

                    self.set_flag(FLAG_CF, cf);

                    self.set_flag(FLAG_OF, cf);

                }

            }

            // ── pusha/popad (60/61) ──

            0x60 => {

                // pusha 16-bit / pushad 32-bit. SP di tengah (slot 5) sesuai

                // spec — bukan terakhir.

                if opsz == 32 {

                    let esp_save = self.gpr[4];

                    for r in [0, 1, 2, 3] {

                        self.push32(mem, self.gpr[r] as u32)?;

                    }

                    self.push32(mem, esp_save as u32)?;

                    for r in [5, 6, 7] {

                        self.push32(mem, self.gpr[r] as u32)?;

                    }

                } else {

                    let sp_save = self.sp();

                    for r in [0, 1, 2, 3] {

                        self.push16(mem, self.r16(r))?;

                    }

                    self.push16(mem, sp_save)?;

                    for r in [5, 6, 7] {

                        self.push16(mem, self.r16(r))?;

                    }

                }

            }

            0x61 => {

                // popa 16-bit / popad 32-bit

                if opsz == 32 {

                    let edi = self.pop32(mem)?;

                    let esi = self.pop32(mem)?;

                    let ebp = self.pop32(mem)?;

                    let _ = self.pop32(mem)?; // esp

                    let ebx = self.pop32(mem)?;

                    let edx = self.pop32(mem)?;

                    let ecx = self.pop32(mem)?;

                    let eax = self.pop32(mem)?;

                    self.r32_set(7, edi);

                    self.r32_set(6, esi);

                    self.r32_set(5, ebp);

                    self.r32_set(3, ebx);

                    self.r32_set(2, edx);

                    self.r32_set(1, ecx);

                    self.r32_set(0, eax);

                } else {

                    let di = self.pop16(mem)?;

                    let si = self.pop16(mem)?;

                    let bp = self.pop16(mem)?;

                    let _ = self.pop16(mem)?; // sp

                    let bx = self.pop16(mem)?;

                    let dx = self.pop16(mem)?;

                    let cx = self.pop16(mem)?;

                    let ax = self.pop16(mem)?;

                    self.r16_set(7, di);

                    self.r16_set(6, si);

                    self.r16_set(5, bp);

                    self.r16_set(3, bx);

                    self.r16_set(2, dx);

                    self.r16_set(1, cx);

                    self.r16_set(0, ax);

                }

            }

            // ── jcc pendek (70-7f) ──

            0x70..=0x7f => {

                let disp = sign8(self.fetch8(mem)?);

                if self.jcc_taken(op & 0x0f) {

                    self.ip = (self.ip as i64 + disp as i64) as u32;

                }

            }

            // ── alu r/m, r grup (80-83) ──

            0x80..=0x83 => self.exec_alu_imm_group(op, opsz, seg_ov, mem)?,

            // ── test al/ax/eax, imm (a8/a9) ──

            0xa8 | 0xa9 => {

                let v = if op == 0xa8 {

                    self.r8(0) as u64

                } else if opsz == 32 {

                    self.r32(0) as u64

                } else {

                    self.r16(0) as u64

                };

                let imm = if op == 0xa8 {

                    self.fetch8(mem)? as u64

                } else if opsz == 32 {

                    self.fetch32(mem)? as u64

                } else {

                    self.fetch16(mem)? as u64

                };

                let r = v & imm;

                let bits = if op == 0xa8 {

                    8

                } else if opsz == 32 {

                    32

                } else {

                    16

                };

                self.set_logic_flags(r, bits);

                self.set_flag(FLAG_CF, false);

                self.set_flag(FLAG_OF, false);

            }

            // ── test r/m, r (84/85) ──

            0x84 | 0x85 => {

                let mr = self.fetch8(mem)?;

                let m = ModRm {

                    m: mr >> 6,

                    r: (mr >> 3) & 7,

                    rm: mr & 7,

                };

                let ea = self.ea16(mem, m, seg_ov)?;

                let a = self.read_op(mem, &ea, opsz, op == 0x85)?;

                let b = if op == 0x84 {

                    self.r8(m.r as usize) as u64

                } else if opsz == 32 {

                    self.r32(m.r as usize) as u64

                } else {

                    self.r16(m.r as usize) as u64

                };

                let r = a & b;

                let bits = if op == 0x84 {

                    8

                } else if opsz == 32 {

                    32

                } else {

                    16

                };

                self.set_logic_flags(r, bits);

            }

            // ── xchg (86/87) ──

            0x86 | 0x87 => {

                let mr = self.fetch8(mem)?;

                let m = ModRm {

                    m: mr >> 6,

                    r: (mr >> 3) & 7,

                    rm: mr & 7,

                };

                let ea = self.ea16(mem, m, seg_ov)?;

                let a = self.read_op(mem, &ea, opsz, op == 0x87)?;

                let b = if op == 0x86 {

                    self.r8(m.r as usize) as u64

                } else if opsz == 32 {

                    self.r32(m.r as usize) as u64

                } else {

                    self.r16(m.r as usize) as u64

                };

                self.write_op(mem, &ea, b, opsz, op == 0x87)?;

                if op == 0x86 {

                    self.r8_set(m.r as usize, a as u8);

                } else if opsz == 32 {

                    self.r32_set(m.r as usize, a as u32);

                } else {

                    self.r16_set(m.r as usize, a as u16);

                }

            }

            // ── nop (90) / xchg ax,reg (90-97) ──

            0x90 => {}

            0x91..=0x97 => {

                let r = (op & 7) as usize;

                let a = self.r16(0);

                self.r16_set(0, self.r16(r));

                self.r16_set(r, a);

            }

            // ── cbw/cwde (98), cwd/cdq (99) ──

            0x98 => {

                if opsz == 32 {

                    self.r32_set(0, (self.r16(0) as i16) as i32 as u32);

                } else {

                    self.r8h_set(0, if self.r8(0) & 0x80 != 0 { 0xff } else { 0 });

                }

            }

            0x99 => {

                if opsz == 32 {

                    // cdq: edx = sign(eax)

                    self.r32_set(

                        2,

                        if self.r32(0) & 0x8000_0000 != 0 {

                            0xffff_ffff

                        } else {

                            0

                        },

                    );

                } else {

                    self.r16_set(2, if self.r16(0) & 0x8000 != 0 { 0xffff } else { 0 });

                }

            }

            // ── mov moffs (a0-a3) — ukuran moffs mengikuti ADDRESS size,

            //    bukan operand size: real mode = moffs16 SELALU (prefix 66 hanya

            //    mengubah operand), protected mode = moffs32. ──

            0xa0 => {

                let off = if self.pmode {

                    self.fetch32(mem)?

                } else {

                    self.fetch16(mem)? as u32

                };

                let v = self.read8(mem, self.ds, off)?;

                self.r8_set(0, v);

            }

            0xa1 => {

                let off = if self.pmode {

                    self.fetch32(mem)?

                } else {

                    self.fetch16(mem)? as u32

                };

                if opsz == 32 {

                    let v = self.read32(mem, self.ds, off)?;

                    self.r32_set(0, v);

                } else {

                    let v = self.read16(mem, self.ds, off)?;

                    self.r16_set(0, v);

                }

            }

            0xa2 => {

                let off = if self.pmode {

                    self.fetch32(mem)?

                } else {

                    self.fetch16(mem)? as u32

                };

                self.write8(mem, self.ds, off, self.r8(0))?;

            }

            0xa3 => {

                let off = if self.pmode {

                    self.fetch32(mem)?

                } else {

                    self.fetch16(mem)? as u32

                };

                if opsz == 32 {

                    self.write32(mem, self.ds, off, self.r32(0))?;

                } else {

                    self.write16(mem, self.ds, off, self.r16(0))?;

                }

            }

            // ── pushf/pushfd (9c), popf/popfd (9d) ──

            0x9c => {

                if opsz == 32 {

                    self.push32(mem, self.flags as u32)?;

                } else {

                    self.push16(mem, self.flags)?;

                }

            }

            0x9d => {

                if opsz == 32 {

                    self.flags = self.pop32(mem)? as u16;

                } else {

                    self.flags = self.pop16(mem)?;

                }

            }

            // ── sahf (9e) / lahf (9f): transfer FLAGS ↔ AH ──

            0x9e => {

                // sahf: load SF/ZF/AF/PF/CF dari AH (bit 7/6/4/2/0).

                let ah = self.r8h(0);

                let keep = self.flags & !(FLAG_CF | FLAG_PF | FLAG_AF | FLAG_ZF | FLAG_SF);

                self.flags = keep

                    | if ah & 0x80 != 0 { FLAG_SF } else { 0 }

                    | if ah & 0x40 != 0 { FLAG_ZF } else { 0 }

                    | if ah & 0x10 != 0 { FLAG_AF } else { 0 }

                    | if ah & 0x04 != 0 { FLAG_PF } else { 0 }

                    | if ah & 0x01 != 0 { FLAG_CF } else { 0 };

            }

            0x9f => {

                // lahf: AH = SF ZF x AF x x PF x CF (bit1 selalu 1).

                let f = self.flags;

                let ah = (if f & FLAG_SF != 0 { 0x80 } else { 0 })

                    | (if f & FLAG_ZF != 0 { 0x40 } else { 0 })

                    | (if f & FLAG_AF != 0 { 0x10 } else { 0 })

                    | (if f & FLAG_PF != 0 { 0x04 } else { 0 })

                    | (if f & FLAG_CF != 0 { 0x01 } else { 0 })

                    | 0x02;

                self.r8h_set(0, ah as u8);

            }

            // ── mov string (a4-a7) ──

            0xa4 => self.movs(mem, 1, rep, seg_ov)?,

            0xa5 => self.movs(mem, if opsz == 32 { 4 } else { 2 }, rep, seg_ov)?,

            0xa6 => self.cmps(mem, 1, rep, seg_ov)?,

            0xa7 => self.cmps(mem, if opsz == 32 { 4 } else { 2 }, rep, seg_ov)?,

            // ── stos (aa/ab) ──

            0xaa => self.stos(mem, 1, rep, seg_ov)?,

            0xab => self.stos(mem, if opsz == 32 { 4 } else { 2 }, rep, seg_ov)?,

            // ── lods (ac/ad) ──

            0xac => self.lods(mem, 1)?,

            0xad => self.lods(mem, if opsz == 32 { 4 } else { 2 })?,

            // ── ret (c3), retf (cb), ret imm (c2/ca) — pop 16-bit real / 32-bit pmode ──

            0xc9 => {

                // leave: mov esp, ebp; pop ebp

                let new_esp = self.r32(5);

                self.r32_set(4, new_esp);

                let saved = self.pop32(mem)?;

                self.r32_set(5, saved);

            }

            0xc3 => {

                let popped = if opsz == 32 {

                    self.pop32(mem)?

                } else {

                    self.pop16(mem)? as u32

                };

                if (8_548_000..=8_626_000).contains(&self.steps)

                    && std::env::var("MIVON_X86_CALLS").is_ok()

                {

                    eprintln!(

                        "RET  step={} @0x{:08x} pop=0x{:08x} sp_after=0x{:08x} cs=0x{:x}",

                        self.steps,

                        self.pc(),

                        popped,

                        self.sp(),

                        self.cs

                    );

                }

                self.ip = popped;

            }

            0xc2 => {

                let n = if opsz == 32 {

                    self.fetch32(mem)?

                } else {

                    self.fetch16(mem)? as u32

                };

                self.ip = if opsz == 32 {

                    self.pop32(mem)?

                } else {

                    self.pop16(mem)? as u32

                };

                self.sp_set(self.sp().wrapping_add(n as u16));

            }

            0xcb => {

                if opsz == 32 {

                    self.ip = self.pop32(mem)?;

                } else {

                    self.ip = self.pop16(mem)? as u32;

                }

                self.cs = self.pop16(mem)?;

            }

            0xca => {

                let n = if opsz == 32 {

                    self.fetch32(mem)?

                } else {

                    self.fetch16(mem)? as u32

                };

                if opsz == 32 {

                    self.ip = self.pop32(mem)?;

                } else {

                    self.ip = self.pop16(mem)? as u32;

                }

                self.cs = self.pop16(mem)?;

                self.sp_set(self.sp().wrapping_add(n as u16));

            }

            // ── shifts grup (c0/c1 imm8, d0/d1 by 1, d2/d3 by cl) ──

            0xc0..=0xc1 | 0xd0..=0xd3 => self.exec_shift_group(op, opsz, seg_ov, mem)?,

            // ── in/out imm (e4-e7) ──

            // ── loop/loope/loopne (e0-e2) ──

            0xe0..=0xe2 => {

                let disp = sign8(self.fetch8(mem)?);

                let dec = if opsz == 32 {

                    let v = self.gpr[1].wrapping_sub(1);

                    self.gpr[1] = v;

                    v != 0

                } else {

                    let v = self.r16(1).wrapping_sub(1);

                    self.r16_set(1, v);

                    v != 0

                };

                let zf = self.flag(FLAG_ZF);

                let take = match op {

                    0xe0 => dec && !zf, // loopne

                    0xe1 => dec && zf,  // loope

                    _ => dec,           // loop

                };

                if take {

                    self.ip = (self.ip as i64 + disp as i64) as u32;

                }

            }

            0xe4 => {

                // in al, imm8

                let port = self.fetch8(mem)? as u16;

                let v = self.port_in(port, 1) as u8;

                self.r8_set(0, v);

            }

            0xe5 => {

                // in ax/eax, imm8

                let port = self.fetch8(mem)? as u16;

                if opsz == 32 {

                    let v = self.port_in(port, 4) as u32;

                    self.r32_set(0, v);

                } else {

                    let v = self.port_in(port, 2) as u16;

                    self.r16_set(0, v);

                }

            }

            0xe6 => {

                // out imm8, al

                let port = self.fetch8(mem)? as u16;

                let v = self.r8(0) as u64;

                self.port_out(port, 1, v);

            }

            0xe7 => {

                // out imm8, ax/eax

                let port = self.fetch8(mem)? as u16;

                let v = if opsz == 32 {

                    self.r32(0) as u64

                } else {

                    self.r16(0) as u64

                };

                self.port_out(port, if opsz == 32 { 4 } else { 2 }, v);

            }

            // ── call near (e8) / jmp near (e9) / jmp far (ea) / jmp short (eb) ──

            0xe8 => {

                // call rel: rel16 real mode, rel32 dengan opsz 32 (prefix 66 / pmode)

                let disp = if opsz == 32 {

                    sign32(self.fetch32(mem)?)

                } else {

                    sign16(self.fetch16(mem)?) as i64

                };

                let ret = self.ip;

                if opsz == 32 {

                    self.push32(mem, self.ip)?;

                } else {

                    self.push16(mem, self.ip as u16)?;

                }

                if (8_548_000..=8_626_000).contains(&self.steps)

                    && std::env::var("MIVON_X86_CALLS").is_ok()

                {

                    eprintln!(

                        "CALL step={} @0x{:08x} ret=0x{:08x} target=0x{:08x} sp=0x{:08x}",

                        self.steps,

                        self.pc(),

                        ret,

                        (ret as i64 + disp) as u32,

                        self.sp()

                    );

                }

                self.ip = (self.ip as i64 + disp) as u32;

            }

            0xe9 => {

                let disp = if opsz == 32 {

                    sign32(self.fetch32(mem)?)

                } else {

                    sign16(self.fetch16(mem)?) as i64

                };

                self.ip = (self.ip as i64 + disp) as u32;

            }

            0xea => {

                // Far jump. 66 ea → off32 + sel16; ea → off16 + sel16.

                // Bila PE (CR0 bit 0) aktif: transisi ke protected mode 32-bit.

                if opsz == 32 {

                    let off = self.fetch32(mem)?;

                    let seg = self.fetch16(mem)?;

                    self.ip = off;

                    self.cs = seg;

                    // Mode operan di-flush oleh far jump: PE (CR0 bit 0) aktif →

                    // protected mode 32-bit; PE clear → real mode 16-bit

                    // (transisi prot→real via `mov cr0` + `jmp 0:off`, GRUB prot_to_real).

                    self.pmode = self.cr[0] & 1 != 0;

                    if self.long_mode_active() {

                        self.cs64 = true;

                    }

                } else {

                    let off = self.fetch16(mem)? as u32;

                    let seg = self.fetch16(mem)?;

                    // Far jump real mode (normalisasi CS, umum di boot code).

                    self.ip = off;

                    self.cs = seg;

                    self.pmode = self.cr[0] & 1 != 0;

                    if self.long_mode_active() {

                        self.cs64 = true;

                    }

                }

            }

            0xeb => {

                let disp = sign8(self.fetch8(mem)?);

                self.ip = (self.ip as i64 + disp as i64) as u32;

            }

            // ── in/out dx (ec-ef) ──

            0xec => {

                // in al, dx

                let port = self.r16(2);

                let v = self.port_in(port, 1) as u8;

                self.r8_set(0, v);

            }

            0xed => {

                // in ax/eax, dx

                let port = self.r16(2);

                if opsz == 32 {

                    let v = self.port_in(port, 4) as u32;

                    self.r32_set(0, v);

                } else {

                    let v = self.port_in(port, 2) as u16;

                    self.r16_set(0, v);

                }

            }

            0xee => {

                // out dx, al

                let port = self.r16(2);

                let v = self.r8(0) as u64;

                self.port_out(port, 1, v);

            }

            0xef => {

                // out dx, ax/eax

                let port = self.r16(2);

                let v = if opsz == 32 {

                    self.r32(0) as u64

                } else {

                    self.r16(0) as u64

                };

                self.port_out(port, if opsz == 32 { 4 } else { 2 }, v);

            }

            // ── cld/fd, cli/fb, sti, hlt, int ──

            0xfc => self.set_flag(FLAG_DF, false),

            0xfd => self.set_flag(FLAG_DF, true),

            0xfa => self.set_flag(FLAG_IF, false),

            0xfb => self.set_flag(FLAG_IF, true),

            0xf5 => self.set_flag(FLAG_CF, !self.flag(FLAG_CF)), // cmc

            0xf8 => self.set_flag(FLAG_CF, false),               // clc

            0xf9 => self.set_flag(FLAG_CF, true),                // stc

            0xf4 => self.halt("hlt"),

            0xf6 | 0xf7 => self.exec_f6_group(op, opsz, seg_ov, mem)?,

            // ── grup fe: inc/dec r/m8 ──

            0xfe => {

                let mr = self.fetch8(mem)?;

                let m = ModRm {

                    m: mr >> 6,

                    r: (mr >> 3) & 7,

                    rm: mr & 7,

                };

                if m.r > 1 {

                    self.halt(&format!("fe /{} belum didukung", m.r));

                    return Ok(());

                }

                let ea = self.ea16(mem, m, seg_ov)?;

                let v = self.read_op(mem, &ea, 8, false)?;

                let r = if m.r == 0 {

                    v.wrapping_add(1)

                } else {

                    v.wrapping_sub(1)

                };

                self.write_op(mem, &ea, r, 8, false)?;

                self.set_logic_flags(r, 8);

                // 8-bit INC/DEC OF: hasil == INT_MIN (INC) / INT_MAX (DEC).

                self.set_flag(FLAG_OF, if m.r == 0 { r == 0x80 } else { r == 0x7f });

            }

            // ── grup ff: inc/dec/call/jmp/push r/m ──

            0xff => self.exec_ff_group(op, opsz, seg_ov, mem)?,

            0xcd => {

                let n = self.fetch8(mem)?;

                self.exec_int(n, mem)?;

            }

            0xcc => self.exec_int(3, mem)?,

            // ── lea (8d) ──

            0x8d => {

                let mr = self.fetch8(mem)?;

                let m = ModRm {

                    m: mr >> 6,

                    r: (mr >> 3) & 7,

                    rm: mr & 7,

                };

                let ea = self.ea16(mem, m, seg_ov)?;

                let r = m.r as usize;

                if opsz == 32 {

                    self.r32_set(r, ea.off);

                } else {

                    self.r16_set(r, ea.off as u16);

                }

            }

            // ── pop r/m (8f /0) ──

            0x8f => {

                let mr = self.fetch8(mem)?;

                let m = ModRm {

                    m: mr >> 6,

                    r: (mr >> 3) & 7,

                    rm: mr & 7,

                };

                if m.r != 0 {

                    self.halt(&format!("8f /{} belum didukung", m.r));

                    return Ok(());

                }

                let ea = self.ea16(mem, m, seg_ov)?;

                let v = if opsz == 32 {

                    self.pop32(mem)?

                } else {

                    self.pop16(mem)? as u32

                };

                self.write_op(mem, &ea, v as u64, opsz, true)?;

            }

            // ── iret (cf) ──

            0xcf => {

                if self.pmode {

                    // Frame interrupt 32-bit (pasangan deliver_idt).

                    self.ip = self.pop32(mem)?;

                    let cs = self.pop32(mem)?;

                    self.cs = cs as u16;

                    let fl = self.pop32(mem)?;

                    self.flags = fl as u16;

                } else {

                    self.ip = self.pop16(mem)? as u32;

                    self.cs = self.pop16(mem)?;

                    self.flags = self.pop16(mem)?;

                }

            }

            _ => {

                self.halt(&format!("opcode 0x{:02x} belum didukung", op));

            }

        }

        Ok(())

    }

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

        self.try_deliver_irq(mem)?;

        Ok(CpuStep::InstructionExecuted { cycles: 1 })

    }

}

impl CpuCore for X86Cpu {
    fn reset(&mut self) {}
    fn step(&mut self, mem: &mut dyn MemoryPort) -> Result<CpuStep, CpuFault> { self.step(mem) }
    fn pc(&self) -> u64 { self.pc() }
    fn set_pc(&mut self, addr: u64) { self.set_pc(addr) }
    fn raise_interrupt(&mut self, irq: u32, level: bool) { self.raise_interrupt(irq, level); }
    fn read_reg(&self, _idx: usize) -> u64 { 0 }
    fn isa(&self) -> Isa { Isa::X86_64 }
    fn console_output(&self) -> &[u8] { &self.out }
    fn serial_output(&self) -> &[u8] { &self.uart.out }
    fn vga_text_output(&self) -> String {
        let mut s = String::new();
        for i in (0..self.vga.len()).step_by(2) {
            let c = self.vga[i];
            if c == 0 { break; }
            s.push(c as char);
        }
        s
    }
    fn snapshot(&self) -> Result<Vec<u8>, String> { self.snapshot() }
    fn restore(&mut self, blob: &[u8]) -> Result<(), String> { self.restore(blob) }
}
