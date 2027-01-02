//! JIT CPU Engine untuk x86-64 — EMULATOR.md §7.2 R3.
//!
//! Kompilasi basic block x86-64 ke kode native via Cranelift untuk
//! percepat eksekusi interpreter. Mengikuti pola yang sama dengan
//! `cpu/jit.rs` (RISC-V64 JIT) namun disesuaikan untuk arsitektur x86-64.
//!
//! Di-fitur-gate di belakang `jit` (memerlukan cranelift). Saat fitur
//! tidak aktif, semua kode di sini tidak dikompilasi dan interpreter
//! (`step.rs`) tetap digunakan.
//!
//! Arsitektur:
//! - `X86JitCpu` — wrapper CPU core yang mencoba jalur JIT dulu,
//!   fallback ke interpreter bila blok belum dikompilasi.
//! - `DecodedInsn` — instruksi x86 yang sudah didekode.
//! - `decode_insn` — dekoder instruksi x86-64 subset (register-only).
//! - `codegen_block` — terjemahan blok instruksi ke Cranelift IR → native code.
//! - Deteksi basic block: block diakhiri oleh jmp/jcc/call/ret/int.
//!
//! Instruksi yang didukung (awalan):
//! - `mov r64, r64` (0x48 0x89/0x8B /r, mod=3)
//! - `mov r64, imm32` (0x48 0xB8+r imm32)
//! - `add r64, r64` / `sub r64, r64` (0x48 0x01/0x29 /r, mod=3)
//! - `cmp r64, r64` (0x48 0x39/0x3B /r, mod=3)
//! - `jmp rel32` (0xE9), `jmp rel8` (0xEB), `ret` (0xC3)
//! - `je/jz` / `jne/jnz` rel8/rel32 (0x74/0x75, 0x0F 0x84/0x85)
//! - Instruksi lain → fallback ke interpreter.

#![cfg_attr(not(feature = "jit"), allow(dead_code))]

use std::collections::HashMap;
use std::ptr::addr_of;

#[cfg(feature = "jit")]
use cranelift::codegen::ir::MemFlags;
#[cfg(feature = "jit")]
use cranelift::codegen::ir::{Function, SigRef, UserFuncName};
#[cfg(feature = "jit")]
use cranelift::codegen::Context;
#[cfg(feature = "jit")]
use cranelift::prelude::*;
#[cfg(feature = "jit")]
use cranelift::prelude::{types, AbiParam, InstBuilder, IntCC};
#[cfg(feature = "jit")]
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
#[cfg(feature = "jit")]
use cranelift_jit::{JITBuilder, JITModule};
#[cfg(feature = "jit")]
use cranelift_module::{Linkage, Module};

use crate::cpu::x86::X86Cpu;
use crate::cpu::{CpuCore, CpuFault, CpuStep};
use crate::mem::MemoryPort;

/// Maksimal instruksi per basic block sebelum forced exit (kembali ke interpreter).
const MAX_INSNS_PER_BLOCK: usize = 64;

// Register mapping x86-64: RAX=0 ... R15=15.
const REG_RAX: usize = 0;
const REG_RCX: usize = 1;
const REG_RDX: usize = 2;
const REG_RBX: usize = 3;
const REG_RSP: usize = 4;
const REG_RBP: usize = 5;
const REG_RSI: usize = 6;
const REG_RDI: usize = 7;
const REG_R8: usize = 8;
const REG_R9: usize = 9;
const REG_R10: usize = 10;
const REG_R11: usize = 11;
const REG_R12: usize = 12;
const REG_R13: usize = 13;
const REG_R14: usize = 14;
const REG_R15: usize = 15;

// Opcode x86-64.
const OP_MOV_RM64_R64: u8 = 0x89; // MOV r/m64, r64
const OP_MOV_R64_RM64: u8 = 0x8B; // MOV r64, r/m64
const OP_MOV_R64_IMM32: u8 = 0xB8; // MOV r64, imm32 (REX.W, B8+r)
const OP_ADD_RM64_R64: u8 = 0x01; // ADD r/m64, r64
const OP_ADD_R64_RM64: u8 = 0x03; // ADD r64, r/m64
const OP_SUB_RM64_R64: u8 = 0x29; // SUB r/m64, r64
const OP_SUB_R64_RM64: u8 = 0x2B; // SUB r64, r/m64
const OP_CMP_RM64_R64: u8 = 0x39; // CMP r/m64, r64
const OP_CMP_R64_RM64: u8 = 0x3B; // CMP r64, r/m64
const OP_JMP_REL8: u8 = 0xEB; // JMP rel8
const OP_JMP_REL32: u8 = 0xE9; // JMP rel32
const OP_RET: u8 = 0xC3; // RET
const OP_JCC_REL8_BASE: u8 = 0x70; // JCC rel8 (70-7F)
const OP_GROUP0F: u8 = 0x0F; // Two-byte opcode

// JCC rel32 opcodes (0F 80-8F).
const JCC_REL32_JE: u8 = 0x84;
const JCC_REL32_JNE: u8 = 0x85;

// JCC rel8 opcodes.
const JCC_REL8_JE: u8 = 0x74;
const JCC_REL8_JNE: u8 = 0x75;

// Additional opcodes.
const OP_PUSH_R64: u8 = 0x50; // PUSH r64 (50+r)
const OP_POP_R64: u8 = 0x58; // POP r64 (58+r)
const OP_INC_R64: u8 = 0xFF; // INC r64/m64 /0 (0xFF with modrm reg=0)
const OP_DEC_R64: u8 = 0xFF; // DEC r64/m64 /1 (0xFF with modrm reg=1)
const OP_AND_R64: u8 = 0x21; // AND r/m64, r64
const OP_AND_R64_R: u8 = 0x23; // AND r64, r/m64
const OP_OR_R64: u8 = 0x09; // OR r/m64, r64
const OP_OR_R64_R: u8 = 0x0B; // OR r64, r/m64
const OP_XOR_R64: u8 = 0x31; // XOR r/m64, r64
const OP_XOR_R64_R: u8 = 0x33; // XOR r64, r/m64
const OP_SHL_IMM8: u8 = 0xC1; // SHL r/m64, imm8 /4
const OP_SHR_IMM8: u8 = 0xC1; // SHR r/m64, imm8 /5
const OP_CMP_IMM32: u8 = 0x81; // CMP r/m64, imm32 /7
const OP_TEST_R64: u8 = 0x85; // TEST r/m64, r64
const OP_LEA_R64: u8 = 0x8D; // LEA r64, m
const OP_NEG_R64: u8 = 0xFF; // NEG r64/m64 /3
const OP_NOT_R64: u8 = 0xFF; // NOT r64/m64 /2
const OP_SHL_CL: u8 = 0xD3; // SHL r/m64, CL /4
const OP_SHR_CL: u8 = 0xD3; // SHR r/m64, CL /5
const OP_MUL_R64: u8 = 0xF7; // MUL r/m64 /4
const OP_IMUL_R64: u8 = 0xF7; // IMUL r/m64 /5

// ModRM reg field values for 0xFF group.
const MODRM_REG_INC: u8 = 0;
const MODRM_REG_DEC: u8 = 1;
const MODRM_REG_NOT: u8 = 2;
const MODRM_REG_NEG: u8 = 3;
// ModRM reg field values for 0xC1 group.
const MODRM_REG_SHL: u8 = 4;
const MODRM_REG_SHR: u8 = 5;
// ModRM reg field values for 0xD3 group.
const MODRM_REG_SHL_CL: u8 = 4;
const MODRM_REG_SHR_CL: u8 = 5;
// ModRM reg field values for 0x81 group.
const MODRM_REG_CMP: u8 = 7;
const MODRM_REG_ADD: u8 = 0;
const MODRM_REG_SUB: u8 = 5;
const MODRM_REG_AND: u8 = 4;
const MODRM_REG_OR: u8 = 1;
const MODRM_REG_XOR: u8 = 6;
// ModRM reg field values for 0xF7 group.
const MODRM_REG_MUL: u8 = 4;
const MODRM_REG_IMUL: u8 = 5;

// REX prefix range (long mode only).
const REX_BASE: u8 = 0x40;
const REX_W: u8 = 0x08;
const REX_R: u8 = 0x04;
const REX_X: u8 = 0x02;
const REX_B: u8 = 0x01;

// ModRM mod values.
const MOD_REG_DIRECT: u8 = 0x3; // mod=3: register direct

/// Mode alamat memori untuk instruksi ModRM.
#[derive(Debug, Clone)]
enum AddrMode {
    /// [reg] — register indirekt tanpa displacement.
    RegIndirect { base: u8 },
    /// [reg + disp8] — displacement 8-bit (sign-extended).
    RegDisp8 { base: u8, disp: i8 },
    /// [reg + disp32] — displacement 32-bit (sign-extended).
    RegDisp32 { base: u8, disp: i32 },
    /// [disp32] — addressing absolut tanpa base register (mod=00, rm=5).
    Disp32 { disp: i32 },
}

/// Instruksi x86 yang sudah didekode.
#[derive(Debug, Clone)]
enum DecodedInsn {
    /// MOV dst_reg, src_reg
    MovRegReg { dst: u8, src: u8 },
    /// MOV dst_reg, imm32 (zero-extended to 64-bit)
    MovRegImm { dst: u8, imm: u32 },
    /// MOV dst_reg, [mem]
    MovRegMem { dst: u8, addr: AddrMode },
    /// MOV [mem], src_reg
    MovMemReg { addr: AddrMode, src: u8 },
    /// ADD dst_reg, src_reg
    AddRegReg { dst: u8, src: u8 },
    /// ADD dst_reg, [mem]
    AddRegMem { dst: u8, addr: AddrMode },
    /// ADD [mem], src_reg
    AddMemReg { addr: AddrMode, src: u8 },
    /// SUB dst_reg, src_reg
    SubRegReg { dst: u8, src: u8 },
    /// SUB dst_reg, [mem]
    SubRegMem { dst: u8, addr: AddrMode },
    /// SUB [mem], src_reg
    SubMemReg { addr: AddrMode, src: u8 },
    /// CMP dst_reg, src_reg (sets flags only)
    CmpRegReg { dst: u8, src: u8 },
    /// CMP dst_reg, [mem]
    CmpRegMem { dst: u8, addr: AddrMode },
    /// CMP [mem], src_reg
    CmpMemReg { addr: AddrMode, src: u8 },
    /// AND dst_reg, src_reg
    AndRegReg { dst: u8, src: u8 },
    /// AND dst_reg, [mem]
    AndRegMem { dst: u8, addr: AddrMode },
    /// AND [mem], src_reg
    AndMemReg { addr: AddrMode, src: u8 },
    /// OR dst_reg, src_reg
    OrRegReg { dst: u8, src: u8 },
    /// OR dst_reg, [mem]
    OrRegMem { dst: u8, addr: AddrMode },
    /// OR [mem], src_reg
    OrMemReg { addr: AddrMode, src: u8 },
    /// XOR dst_reg, src_reg
    XorRegReg { dst: u8, src: u8 },
    /// XOR dst_reg, [mem]
    XorRegMem { dst: u8, addr: AddrMode },
    /// XOR [mem], src_reg
    XorMemReg { addr: AddrMode, src: u8 },
    /// TEST dst_reg, src_reg
    TestRegReg { dst: u8, src: u8 },
    /// TEST dst_reg, [mem]
    TestRegMem { dst: u8, addr: AddrMode },
    /// TEST [mem], src_reg
    TestMemReg { addr: AddrMode, src: u8 },
    /// JMP rel32
    JmpRel32 { target: u64 },
    /// JMP rel8
    JmpRel8 { target: u64 },
    /// RET
    Ret,
    /// JCC rel8 (conditional jump)
    JccRel8 { cond: JccCond, target: u64 },
    /// JCC rel32 (conditional jump)
    JccRel32 { cond: JccCond, target: u64 },
    /// Tidak didukung → fallback interpreter.
    Unsupported,
    /// PUSH r64.
    PushReg { reg: u8 },
    /// POP r64.
    PopReg { reg: u8 },
    /// INC r64.
    IncReg { reg: u8 },
    /// DEC r64.
    DecReg { reg: u8 },
    /// SHL r64, imm8.
    ShlRegImm8 { reg: u8, imm: u8 },
    /// SHR r64, imm8.
    ShrRegImm8 { reg: u8, imm: u8 },
    /// CMP r64, imm32.
    CmpRegImm { reg: u8, imm: u32 },
    /// ADD r64, imm8 (0x83 /0).
    AddRegImm8 { reg: u8, imm: i8 },
    /// SUB r64, imm8 (0x83 /5).
    SubRegImm8 { reg: u8, imm: i8 },
    /// AND r64, imm8 (0x83 /4).
    AndRegImm8 { reg: u8, imm: i8 },
    /// OR r64, imm8 (0x83 /1).
    OrRegImm8 { reg: u8, imm: i8 },
    /// XOR r64, imm8 (0x83 /6).
    XorRegImm8 { reg: u8, imm: i8 },
    /// CMP r64, imm8 (0x83 /7).
    CmpRegImm8 { reg: u8, imm: i8 },
    /// LEA dst_reg, [src_reg].
    LeaRegReg { dst: u8, src: u8 },
    /// NEG r64.
    NegRegReg { reg: u8 },
    /// NOT r64.
    NotRegReg { reg: u8 },
    /// SHL r64, CL.
    ShlRegCL { reg: u8 },
    /// SHR r64, CL.
    ShrRegCL { reg: u8 },
    /// MUL r64 (unsigned).
    MulRegReg { reg: u8 },
    /// IMUL r64 (signed).
    IMulRegReg { reg: u8 },
}

/// Kondisi percabangan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JccCond {
    Equal,    // ZF=1
    NotEqual, // ZF=0
}

/// Offset field dalam struct X86Cpu (dihitung saat runtime).
#[derive(Clone, Copy)]
struct CpuLayout {
    gpr_offset: usize,   // Offset array gpr [u64; 16]
    flags_offset: usize, // Offset field flags (u64)
}

impl CpuLayout {
    fn new() -> Self {
        // Hitung offset field menggunakan alamat field pada instance valid.
        // addr_of! hanya menghitung alamat tanpa membaca nilai.
        let cpu = X86Cpu::new();
        let base = &cpu as *const X86Cpu as usize;
        let gpr_off = addr_of!(cpu.gpr) as usize - base;
        let flags_off = addr_of!(cpu.flags) as usize - base;
        Self {
            gpr_offset: gpr_off,
            flags_offset: flags_off,
        }
    }
}

/// Statistik eksekusi JIT.
#[derive(Default, Clone, Debug)]
pub struct JitStats {
    pub jit_compiled_blocks: usize,
    pub jit_executed_blocks: usize,
    pub jit_exits_to_interpreter: usize,
}

/// Wrapper CPU core x86-64 dengan dukungan JIT.
#[cfg(feature = "jit")]
pub struct X86JitCpu {
    cpu: X86Cpu,
    /// Engine Cranelift untuk code generation.
    jit: JITModule,
    /// Context builder untuk function.
    ctx: FunctionBuilderContext,
    /// Cache basic block yang sudah dikompilasi: start_pc -> code pointer.
    bb_cache: HashMap<u64, *const u8>,
    /// Layout struct X86Cpu untuk akses field via pointer.
    layout: CpuLayout,
    /// Maksimal instruksi per basic block.
    max_insns_per_block: usize,
    /// Statistik eksekusi.
    pub stats: JitStats,
    /// Base address guest memory (diset oleh caller sebelum step).
    pub mem_base: u64,
}

#[cfg(feature = "jit")]
impl X86JitCpu {
    /// Buat JIT CPU baru berbasis state `X86Cpu`.
    pub fn new(mut cpu: X86Cpu) -> Result<Self, String> {
        let builder = JITBuilder::new(cranelift_module::default_libcall_names())
            .map_err(|e| format!("JITBuilder gagal: {e}"))?;
        let module = JITModule::new(builder);
        let ctx = FunctionBuilderContext::new();

        Ok(Self {
            cpu,
            jit: module,
            ctx,
            bb_cache: HashMap::new(),
            layout: CpuLayout::new(),
            max_insns_per_block: MAX_INSNS_PER_BLOCK,
            stats: JitStats::default(),
            mem_base: 0,
        })
    }

    /// Set base address guest memory (diset oleh caller sebelum step).
    pub fn set_mem_base(&mut self, base: u64) {
        self.mem_base = base;
    }

    /// Ambil referensi ke CPU inti.
    pub fn cpu(&self) -> &X86Cpu {
        &self.cpu
    }

    /// Ambil mutabel referensi ke CPU inti.
    pub fn cpu_mut(&mut self) -> &mut X86Cpu {
        &mut self.cpu
    }

    /// Statistik eksekusi JIT.
    pub fn stats(&self) -> &JitStats {
        &self.stats
    }

    /// Set maksimal instruksi per basic block.
    pub fn set_max_insns_per_block(&mut self, n: usize) {
        self.max_insns_per_block = n;
    }

    /// Eksekusi satu instruksi. Coba jalur JIT dulu, fallback ke interpreter.
    pub fn step(&mut self, mem: &mut dyn MemoryPort) -> Result<CpuStep, CpuFault> {
        let pc = self.cpu.ip as u64;

        // Coba dapatkan atau kompile basic block mulai dari `pc`.
        if let Some(code_ptr) = self.get_or_compile_block(mem, pc)? {
            // Siapkan argument fungsi native: fn(cpu_ptr, mem_base, pc) -> u64
            let cpu_ptr = &mut self.cpu as *mut X86Cpu as *mut u8 as u64;

            let result = unsafe {
                let exec_fn: unsafe fn(u64, u64, u64) -> u64 = std::mem::transmute(code_ptr);
                exec_fn(cpu_ptr, self.mem_base, pc)
            };

            self.stats.jit_executed_blocks += 1;

            if result == 0 {
                // Blok meminta exit ke interpreter (branch, interrupt, dll.).
                self.stats.jit_exits_to_interpreter += 1;
                return self.cpu.step(mem);
            }

            // Update IP dari hasil JIT.
            self.cpu.ip = result as u32;
            return Ok(CpuStep::InstructionExecuted { cycles: 1 });
        }

        // Fallback ke interpreter.
        self.cpu.step(mem)
    }

    /// Dapatkan atau kompile code pointer untuk basic block mulai dari `pc`.
    fn get_or_compile_block(
        &mut self,
        mem: &mut dyn MemoryPort,
        pc: u64,
    ) -> Result<Option<*const u8>, CpuFault> {
        // Cek cache.
        if let Some(&code_ptr) = self.bb_cache.get(&pc) {
            return Ok(Some(code_ptr));
        }

        // Dekode instruksi dalam block.
        let mut insns: Vec<(u64, DecodedInsn, usize)> = Vec::new();
        let mut cur_pc = pc;
        let mut count = 0;

        while count < self.max_insns_per_block {
            match decode_insn(mem, cur_pc)? {
                Some((insn, len)) => {
                    let is_block_end = matches!(
                        insn,
                        DecodedInsn::JmpRel32 { .. }
                            | DecodedInsn::JmpRel8 { .. }
                            | DecodedInsn::Ret
                            | DecodedInsn::JccRel8 { .. }
                            | DecodedInsn::JccRel32 { .. }
                    );
                    insns.push((cur_pc, insn, len));
                    cur_pc = cur_pc.wrapping_add(len as u64);
                    count += 1;
                    if is_block_end {
                        break;
                    }
                }
                None => {
                    // Tidak bisa didekode → hentikan blok.
                    break;
                }
            }
        }

        if insns.is_empty() {
            return Ok(None);
        }

        // Filter: jika ada instruksi Unsupported, kompilasi hanya hingga instruksi tersebut.
        let compile_count = insns
            .iter()
            .position(|(_, insn, _)| matches!(insn, DecodedInsn::Unsupported))
            .unwrap_or(insns.len());
        let compile_insns = &insns[..compile_count];

        if compile_insns.is_empty() {
            return Ok(None);
        }

        // Code generate via Cranelift.
        let code_ptr = self.codegen_block(compile_insns)?;

        self.stats.jit_compiled_blocks += 1;
        self.bb_cache.insert(pc, code_ptr);
        Ok(Some(code_ptr))
    }

    /// Code generation basic block via Cranelift IR.
    fn codegen_block(
        &mut self,
        insns: &[(u64, DecodedInsn, usize)],
    ) -> Result<*const u8, CpuFault> {
        let start_pc = insns[0].0;
        let func_name = format!("jit_block_0x{:x}", start_pc);

        // Signature: fn(u64 cpu_ptr, u64 mem_base, u64 pc) -> u64
        let mut sig = self.jit.make_signature();
        sig.params.push(AbiParam::new(types::I64)); // cpu_ptr
        sig.params.push(AbiParam::new(types::I64)); // mem_base (guest RAM base address)
        sig.params.push(AbiParam::new(types::I64)); // pc
        sig.returns.push(AbiParam::new(types::I64)); // next pc

        let name = UserFuncName::user(0, 0);
        let mut func = Function::with_name_signature(name, sig);

        let mut builder = FunctionBuilder::new(&mut func, &mut self.ctx);
        let entry_block = builder.create_block();
        builder.append_block_params_for_function_params(entry_block);
        builder.switch_to_block(entry_block);
        builder.seal_block(entry_block);

        let cpu_ptr = builder.block_params(entry_block)[0];
        let mem_base = builder.block_params(entry_block)[1];
        let mut next_pc = builder.block_params(entry_block)[2];

        let gpr_offset = self.layout.gpr_offset as i64;
        let flags_offset = self.layout.flags_offset as i64;
        let trusted = MemFlags::trusted();

        // Helper: load register value dari CPU struct.
        macro_rules! load_reg {
            ($b:expr, $reg:expr) => {{
                let reg_off = $b.ins().iconst(types::I64, ($reg as i64) * 8 + gpr_offset);
                let addr = $b.ins().iadd(cpu_ptr, reg_off);
                let offset: i32 = 0;
                $b.ins().load(types::I64, trusted, addr, offset)
            }};
        }

        // Helper: store register value ke CPU struct.
        macro_rules! store_reg {
            ($b:expr, $reg:expr, $val:expr) => {{
                let reg_off = $b.ins().iconst(types::I64, ($reg as i64) * 8 + gpr_offset);
                let addr = $b.ins().iadd(cpu_ptr, reg_off);
                let offset: i32 = 0;
                $b.ins().store(trusted, $val, addr, offset)
            }};
        }

        // Helper: load value dari guest memory (mem_base + offset).
        macro_rules! load_mem {
            ($b:expr, $addr:expr) => {{
                $b.ins().load(types::I64, trusted, $addr, 0)
            }};
        }

        // Helper: store value ke guest memory (mem_base + offset).
        macro_rules! store_mem {
            ($b:expr, $addr:expr, $val:expr) => {{
                $b.ins().store(trusted, $val, $addr, 0)
            }};
        }

        // Helper: load flags dari CPU struct.
        macro_rules! load_flags {
            ($b:expr) => {{
                let flags_off = $b.ins().iconst(types::I64, flags_offset);
                let addr = $b.ins().iadd(cpu_ptr, flags_off);
                let offset: i32 = 0;
                $b.ins().load(types::I64, trusted, addr, offset)
            }};
        }

        // Helper: store flags ke CPU struct.
        macro_rules! store_flags {
            ($b:expr, $val:expr) => {{
                let flags_off = $b.ins().iconst(types::I64, flags_offset);
                let addr = $b.ins().iadd(cpu_ptr, flags_off);
                let offset: i32 = 0;
                $b.ins().store(trusted, $val, addr, offset)
            }};
        }

        // Helper: compute effective address = mem_base + [base_reg] + [disp].
        macro_rules! compute_addr {
            ($b:expr, $cpu_ptr:expr, $mem_base:expr, $addr:expr) => {{
                match $addr {
                    AddrMode::RegIndirect { base } => {
                        let base_val = load_reg!($b, *base);
                        $b.ins().iadd($mem_base, base_val)
                    }
                    AddrMode::RegDisp8 { base, disp } => {
                        let base_val = load_reg!($b, *base);
                        let disp_val = $b.ins().iconst(types::I64, *disp as i64);
                        let tmp = $b.ins().iadd(base_val, disp_val);
                        $b.ins().iadd($mem_base, tmp)
                    }
                    AddrMode::RegDisp32 { base, disp } => {
                        let base_val = load_reg!($b, *base);
                        let disp_val = $b.ins().iconst(types::I64, *disp as i64);
                        let tmp = $b.ins().iadd(base_val, disp_val);
                        $b.ins().iadd($mem_base, tmp)
                    }
                    AddrMode::Disp32 { disp } => {
                        let disp_val = $b.ins().iconst(types::I64, *disp as i64);
                        $b.ins().iadd($mem_base, disp_val)
                    }
                }
            }};
        }

        let mut current_block = entry_block;
        builder.switch_to_block(entry_block);

        for (i, (insn_pc, insn, insn_len)) in insns.iter().enumerate() {
            let is_last = i == insns.len() - 1;
            let is_branch = matches!(
                insn,
                DecodedInsn::JmpRel32 { .. }
                    | DecodedInsn::JmpRel8 { .. }
                    | DecodedInsn::Ret
                    | DecodedInsn::JccRel8 { .. }
                    | DecodedInsn::JccRel32 { .. }
            );

            match insn {
                DecodedInsn::MovRegReg { dst, src } => {
                    let src_val = load_reg!(&mut builder, *src);
                    store_reg!(&mut builder, *dst, src_val);
                }
                DecodedInsn::MovRegMem { dst, addr } => {
                    // Memory access: exit to interpreter (mem_base is guest
                    // address, not host pointer, so Cranelift load/store would
                    // segfault).
                    let zero = builder.ins().iconst(types::I64, 0);
                    builder.ins().return_(&[zero]);
                    break;
                }
                DecodedInsn::MovMemReg { addr, src } => {
                    let zero = builder.ins().iconst(types::I64, 0);
                    builder.ins().return_(&[zero]);
                    break;
                }
                DecodedInsn::MovRegImm { dst, imm } => {
                    let imm_val = builder.ins().iconst(types::I64, *imm as i64);
                    store_reg!(&mut builder, *dst, imm_val);
                }
                DecodedInsn::AddRegReg { dst, src } => {
                    let dst_val = load_reg!(&mut builder, *dst);
                    let src_val = load_reg!(&mut builder, *src);
                    let result = builder.ins().iadd(dst_val, src_val);
                    store_reg!(&mut builder, *dst, result);
                }
                DecodedInsn::AddRegMem { dst, addr } => {
                    let zero = builder.ins().iconst(types::I64, 0);
                    builder.ins().return_(&[zero]);
                    break;
                }
                DecodedInsn::AddMemReg { addr, src } => {
                    let zero = builder.ins().iconst(types::I64, 0);
                    builder.ins().return_(&[zero]);
                    break;
                }
                DecodedInsn::SubRegReg { dst, src } => {
                    let dst_val = load_reg!(&mut builder, *dst);
                    let src_val = load_reg!(&mut builder, *src);
                    let result = builder.ins().isub(dst_val, src_val);
                    store_reg!(&mut builder, *dst, result);
                }
                DecodedInsn::SubRegMem { dst, addr } => {
                    let zero = builder.ins().iconst(types::I64, 0);
                    builder.ins().return_(&[zero]);
                    break;
                }
                DecodedInsn::SubMemReg { addr, src } => {
                    let zero = builder.ins().iconst(types::I64, 0);
                    builder.ins().return_(&[zero]);
                    break;
                }
                DecodedInsn::CmpRegReg { dst, src } => {
                    let dst_val = load_reg!(&mut builder, *dst);
                    let src_val = load_reg!(&mut builder, *src);
                    // Hitung ZF: 1 jika sama, 0 jika berbeda.
                    let eq = builder.ins().icmp(IntCC::Equal, dst_val, src_val);
                    let one = builder.ins().iconst(types::I64, 1);
                    let zero = builder.ins().iconst(types::I64, 0);
                    let zf = builder.ins().select(eq, one, zero);
                    // Simpan ZF ke bit 0 dari flags (sederhana: flags = ZF).
                    store_flags!(&mut builder, zf);
                }
                DecodedInsn::CmpRegMem { dst, addr } => {
                    let zero = builder.ins().iconst(types::I64, 0);
                    builder.ins().return_(&[zero]);
                    break;
                }
                DecodedInsn::CmpMemReg { addr, src } => {
                    let zero = builder.ins().iconst(types::I64, 0);
                    builder.ins().return_(&[zero]);
                    break;
                }
                DecodedInsn::JmpRel32 { target } => {
                    let target_val = builder.ins().iconst(types::I64, *target as i64);
                    builder.ins().return_(&[target_val]);
                    // Tidak ada instruksi setelah jmp.
                    break;
                }
                DecodedInsn::JmpRel8 { target } => {
                    let target_val = builder.ins().iconst(types::I64, *target as i64);
                    builder.ins().return_(&[target_val]);
                    break;
                }
                DecodedInsn::Ret => {
                    // Kembali ke interpreter (result = 0).
                    let zero = builder.ins().iconst(types::I64, 0);
                    builder.ins().return_(&[zero]);
                    break;
                }
                DecodedInsn::JccRel8 { cond, target } | DecodedInsn::JccRel32 { cond, target } => {
                    let target_val = builder.ins().iconst(types::I64, *target as i64);
                    let flags_val = load_flags!(&mut builder);
                    // Ambil ZF (bit 0 dari flags).
                    let one = builder.ins().iconst(types::I64, 1);
                    let zf = builder.ins().band(flags_val, one);
                    let is_zero = builder.ins().icmp(IntCC::Equal, zf, one);
                    let is_nonzero = builder.ins().icmp(IntCC::NotEqual, zf, one);

                    let taken = match cond {
                        JccCond::Equal => is_zero,
                        JccCond::NotEqual => is_nonzero,
                    };

                    // Buat block untuk taken dan fallthrough.
                    let taken_block = builder.create_block();
                    let next_block = builder.create_block();
                    builder.seal_block(taken_block);
                    builder.seal_block(next_block);

                    builder.ins().brif(taken, taken_block, &[], next_block, &[]);

                    // Taken block: return target.
                    builder.switch_to_block(taken_block);
                    builder.seal_block(taken_block);
                    builder.ins().return_(&[target_val]);

                    // Next block: fallthrough ke instruksi berikut atau return PC.
                    builder.switch_to_block(next_block);
                    builder.seal_block(next_block);

                    if is_last {
                        // JCC adalah instruksi terakhir: return PC setelah instruksi ini.
                        let next_pc_val = builder
                            .ins()
                            .iconst(types::I64, insn_pc.wrapping_add(*insn_len as u64) as i64);
                        builder.ins().return_(&[next_pc_val]);
                    } else {
                        // Ada instruksi berikutnya: fallthrough ke current_block berikutnya.
                        // current_block akan di-switch di iterasi berikutnya.
                    }
                }
                DecodedInsn::Unsupported => {
                    // Tidak boleh terjadi (filter di atas), tapi jaga-jaga.
                    let zero = builder.ins().iconst(types::I64, 0);
                    builder.ins().return_(&[zero]);
                    break;
                }
                DecodedInsn::PushReg { reg } => {
                    // PUSH: decrement RSP by 8, then write reg value to [mem_base + RSP].
                    let rsp_val = load_reg!(&mut builder, REG_RSP);
                    let eight = builder.ins().iconst(types::I64, 8);
                    let new_rsp = builder.ins().isub(rsp_val, eight);
                    store_reg!(&mut builder, REG_RSP, new_rsp);

                    let reg_val = load_reg!(&mut builder, *reg);
                    // mem_addr = mem_base + new_rsp
                    let addr = builder.ins().iadd(mem_base, new_rsp);
                    store_mem!(&mut builder, addr, reg_val);
                }
                DecodedInsn::PopReg { reg } => {
                    // POP: read value from [mem_base + RSP], then increment RSP by 8.
                    let rsp_val = load_reg!(&mut builder, REG_RSP);
                    // mem_addr = mem_base + rsp_val
                    let addr = builder.ins().iadd(mem_base, rsp_val);
                    let val = load_mem!(&mut builder, addr);

                    store_reg!(&mut builder, *reg, val);

                    let eight = builder.ins().iconst(types::I64, 8);
                    let new_rsp = builder.ins().iadd(rsp_val, eight);
                    store_reg!(&mut builder, REG_RSP, new_rsp);
                }
                DecodedInsn::IncReg { reg } => {
                    let val = load_reg!(&mut builder, *reg);
                    let one = builder.ins().iconst(types::I64, 1);
                    let result = builder.ins().iadd(val, one);
                    store_reg!(&mut builder, *reg, result);
                    // Set ZF based on result.
                    let zero_val = builder.ins().iconst(types::I64, 0);
                    let eq = builder.ins().icmp(IntCC::Equal, result, zero_val);
                    let one = builder.ins().iconst(types::I64, 1);
                    let zero = builder.ins().iconst(types::I64, 0);
                    let zf = builder.ins().select(eq, one, zero);
                    store_flags!(&mut builder, zf);
                }
                DecodedInsn::DecReg { reg } => {
                    let val = load_reg!(&mut builder, *reg);
                    let one = builder.ins().iconst(types::I64, 1);
                    let result = builder.ins().isub(val, one);
                    store_reg!(&mut builder, *reg, result);
                    let zero_val = builder.ins().iconst(types::I64, 0);
                    let eq = builder.ins().icmp(IntCC::Equal, result, zero_val);
                    let one = builder.ins().iconst(types::I64, 1);
                    let zero = builder.ins().iconst(types::I64, 0);
                    let zf = builder.ins().select(eq, one, zero);
                    store_flags!(&mut builder, zf);
                }
                DecodedInsn::AndRegReg { dst, src } => {
                    let dst_val = load_reg!(&mut builder, *dst);
                    let src_val = load_reg!(&mut builder, *src);
                    let result = builder.ins().band(dst_val, src_val);
                    store_reg!(&mut builder, *dst, result);
                    let zero_val = builder.ins().iconst(types::I64, 0);
                    let eq = builder.ins().icmp(IntCC::Equal, result, zero_val);
                    let one = builder.ins().iconst(types::I64, 1);
                    let zero = builder.ins().iconst(types::I64, 0);
                    let zf = builder.ins().select(eq, one, zero);
                    store_flags!(&mut builder, zf);
                }
                DecodedInsn::AndRegMem { dst, addr } => {
                    let zero = builder.ins().iconst(types::I64, 0);
                    builder.ins().return_(&[zero]);
                    break;
                }
                DecodedInsn::AndMemReg { addr, src } => {
                    let zero = builder.ins().iconst(types::I64, 0);
                    builder.ins().return_(&[zero]);
                    break;
                }
                DecodedInsn::OrRegReg { dst, src } => {
                    let dst_val = load_reg!(&mut builder, *dst);
                    let src_val = load_reg!(&mut builder, *src);
                    let result = builder.ins().bor(dst_val, src_val);
                    store_reg!(&mut builder, *dst, result);
                    let zero_val = builder.ins().iconst(types::I64, 0);
                    let eq = builder.ins().icmp(IntCC::Equal, result, zero_val);
                    let one = builder.ins().iconst(types::I64, 1);
                    let zero = builder.ins().iconst(types::I64, 0);
                    let zf = builder.ins().select(eq, one, zero);
                    store_flags!(&mut builder, zf);
                }
                DecodedInsn::OrRegMem { dst, addr } => {
                    let zero = builder.ins().iconst(types::I64, 0);
                    builder.ins().return_(&[zero]);
                    break;
                }
                DecodedInsn::OrMemReg { addr, src } => {
                    let zero = builder.ins().iconst(types::I64, 0);
                    builder.ins().return_(&[zero]);
                    break;
                }
                DecodedInsn::XorRegReg { dst, src } => {
                    let dst_val = load_reg!(&mut builder, *dst);
                    let src_val = load_reg!(&mut builder, *src);
                    let result = builder.ins().bxor(dst_val, src_val);
                    store_reg!(&mut builder, *dst, result);
                    let zero_val = builder.ins().iconst(types::I64, 0);
                    let eq = builder.ins().icmp(IntCC::Equal, result, zero_val);
                    let one = builder.ins().iconst(types::I64, 1);
                    let zero = builder.ins().iconst(types::I64, 0);
                    let zf = builder.ins().select(eq, one, zero);
                    store_flags!(&mut builder, zf);
                }
                DecodedInsn::XorRegMem { dst, addr } => {
                    let zero = builder.ins().iconst(types::I64, 0);
                    builder.ins().return_(&[zero]);
                    break;
                }
                DecodedInsn::XorMemReg { addr, src } => {
                    let zero = builder.ins().iconst(types::I64, 0);
                    builder.ins().return_(&[zero]);
                    break;
                }
                DecodedInsn::ShlRegImm8 { reg, imm } => {
                    let val = load_reg!(&mut builder, *reg);
                    let imm_val = builder.ins().iconst(types::I64, *imm as i64);
                    let result = builder.ins().ishl(val, imm_val);
                    store_reg!(&mut builder, *reg, result);
                    let zero_val = builder.ins().iconst(types::I64, 0);
                    let eq = builder.ins().icmp(IntCC::Equal, result, zero_val);
                    let one = builder.ins().iconst(types::I64, 1);
                    let zero = builder.ins().iconst(types::I64, 0);
                    let zf = builder.ins().select(eq, one, zero);
                    store_flags!(&mut builder, zf);
                }
                DecodedInsn::ShrRegImm8 { reg, imm } => {
                    let val = load_reg!(&mut builder, *reg);
                    let imm_val = builder.ins().iconst(types::I64, *imm as i64);
                    let result = builder.ins().ushr(val, imm_val);
                    store_reg!(&mut builder, *reg, result);
                    let zero_val = builder.ins().iconst(types::I64, 0);
                    let eq = builder.ins().icmp(IntCC::Equal, result, zero_val);
                    let one = builder.ins().iconst(types::I64, 1);
                    let zero = builder.ins().iconst(types::I64, 0);
                    let zf = builder.ins().select(eq, one, zero);
                    store_flags!(&mut builder, zf);
                }
                DecodedInsn::CmpRegImm { reg, imm } => {
                    let val = load_reg!(&mut builder, *reg);
                    let imm_val = builder.ins().iconst(types::I64, *imm as i64);
                    // Set ZF: 1 if val == imm.
                    let eq = builder.ins().icmp(IntCC::Equal, val, imm_val);
                    let one = builder.ins().iconst(types::I64, 1);
                    let zero = builder.ins().iconst(types::I64, 0);
                    let zf = builder.ins().select(eq, one, zero);
                    store_flags!(&mut builder, zf);
                }
                DecodedInsn::AddRegImm8 { reg, imm } => {
                    let val = load_reg!(&mut builder, *reg);
                    let imm_val = builder.ins().iconst(types::I64, *imm as i64);
                    let result = builder.ins().iadd(val, imm_val);
                    store_reg!(&mut builder, *reg, result);
                    let zero_val = builder.ins().iconst(types::I64, 0);
                    let eq = builder.ins().icmp(IntCC::Equal, result, zero_val);
                    let one = builder.ins().iconst(types::I64, 1);
                    let zero = builder.ins().iconst(types::I64, 0);
                    let zf = builder.ins().select(eq, one, zero);
                    store_flags!(&mut builder, zf);
                }
                DecodedInsn::SubRegImm8 { reg, imm } => {
                    let val = load_reg!(&mut builder, *reg);
                    let imm_val = builder.ins().iconst(types::I64, *imm as i64);
                    let result = builder.ins().isub(val, imm_val);
                    store_reg!(&mut builder, *reg, result);
                    let zero_val = builder.ins().iconst(types::I64, 0);
                    let eq = builder.ins().icmp(IntCC::Equal, result, zero_val);
                    let one = builder.ins().iconst(types::I64, 1);
                    let zero = builder.ins().iconst(types::I64, 0);
                    let zf = builder.ins().select(eq, one, zero);
                    store_flags!(&mut builder, zf);
                }
                DecodedInsn::AndRegImm8 { reg, imm } => {
                    let val = load_reg!(&mut builder, *reg);
                    let imm_val = builder.ins().iconst(types::I64, *imm as i64);
                    let result = builder.ins().band(val, imm_val);
                    store_reg!(&mut builder, *reg, result);
                    let zero_val = builder.ins().iconst(types::I64, 0);
                    let eq = builder.ins().icmp(IntCC::Equal, result, zero_val);
                    let one = builder.ins().iconst(types::I64, 1);
                    let zero = builder.ins().iconst(types::I64, 0);
                    let zf = builder.ins().select(eq, one, zero);
                    store_flags!(&mut builder, zf);
                }
                DecodedInsn::OrRegImm8 { reg, imm } => {
                    let val = load_reg!(&mut builder, *reg);
                    let imm_val = builder.ins().iconst(types::I64, *imm as i64);
                    let result = builder.ins().bor(val, imm_val);
                    store_reg!(&mut builder, *reg, result);
                    let zero_val = builder.ins().iconst(types::I64, 0);
                    let eq = builder.ins().icmp(IntCC::Equal, result, zero_val);
                    let one = builder.ins().iconst(types::I64, 1);
                    let zero = builder.ins().iconst(types::I64, 0);
                    let zf = builder.ins().select(eq, one, zero);
                    store_flags!(&mut builder, zf);
                }
                DecodedInsn::XorRegImm8 { reg, imm } => {
                    let val = load_reg!(&mut builder, *reg);
                    let imm_val = builder.ins().iconst(types::I64, *imm as i64);
                    let result = builder.ins().bxor(val, imm_val);
                    store_reg!(&mut builder, *reg, result);
                    let zero_val = builder.ins().iconst(types::I64, 0);
                    let eq = builder.ins().icmp(IntCC::Equal, result, zero_val);
                    let one = builder.ins().iconst(types::I64, 1);
                    let zero = builder.ins().iconst(types::I64, 0);
                    let zf = builder.ins().select(eq, one, zero);
                    store_flags!(&mut builder, zf);
                }
                DecodedInsn::CmpRegImm8 { reg, imm } => {
                    let val = load_reg!(&mut builder, *reg);
                    let imm_val = builder.ins().iconst(types::I64, *imm as i64);
                    let eq = builder.ins().icmp(IntCC::Equal, val, imm_val);
                    let one = builder.ins().iconst(types::I64, 1);
                    let zero = builder.ins().iconst(types::I64, 0);
                    let zf = builder.ins().select(eq, one, zero);
                    store_flags!(&mut builder, zf);
                }
                DecodedInsn::TestRegReg { dst, src } => {
                    let dst_val = load_reg!(&mut builder, *dst);
                    let src_val = load_reg!(&mut builder, *src);
                    let result = builder.ins().band(dst_val, src_val);
                    let zero_val = builder.ins().iconst(types::I64, 0);
                    let eq = builder.ins().icmp(IntCC::Equal, result, zero_val);
                    let one = builder.ins().iconst(types::I64, 1);
                    let zero = builder.ins().iconst(types::I64, 0);
                    let zf = builder.ins().select(eq, one, zero);
                    store_flags!(&mut builder, zf);
                }
                DecodedInsn::TestRegMem { dst, addr } => {
                    let zero = builder.ins().iconst(types::I64, 0);
                    builder.ins().return_(&[zero]);
                    break;
                }
                DecodedInsn::TestMemReg { addr, src } => {
                    let zero = builder.ins().iconst(types::I64, 0);
                    builder.ins().return_(&[zero]);
                    break;
                }
                DecodedInsn::LeaRegReg { dst, src } => {
                    // LEA dst, [src] → dst = src (no flags affected).
                    let src_val = load_reg!(&mut builder, *src);
                    store_reg!(&mut builder, *dst, src_val);
                }
                DecodedInsn::NegRegReg { reg } => {
                    let val = load_reg!(&mut builder, *reg);
                    let result = builder.ins().ineg(val);
                    store_reg!(&mut builder, *reg, result);
                    // NEG set ZF jika hasil 0, CF jika input != 0 (borrow).
                    let zero = builder.ins().iconst(types::I64, 0);
                    let eq = builder.ins().icmp(IntCC::Equal, result, zero);
                    let one = builder.ins().iconst(types::I64, 1);
                    let zf = builder.ins().select(eq, one, zero);
                    store_flags!(&mut builder, zf);
                }
                DecodedInsn::NotRegReg { reg } => {
                    let val = load_reg!(&mut builder, *reg);
                    let result = builder.ins().bnot(val);
                    store_reg!(&mut builder, *reg, result);
                    // NOT tidak mengubah flags.
                }
                DecodedInsn::ShlRegCL { reg } => {
                    let val = load_reg!(&mut builder, *reg);
                    let cl = load_reg!(&mut builder, REG_RCX); // CL adalah byte low dari RCX
                    let result = builder.ins().ishl(val, cl);
                    store_reg!(&mut builder, *reg, result);
                    // SHL set ZF jika hasil 0.
                    let zero = builder.ins().iconst(types::I64, 0);
                    let eq = builder.ins().icmp(IntCC::Equal, result, zero);
                    let one = builder.ins().iconst(types::I64, 1);
                    let zf = builder.ins().select(eq, one, zero);
                    store_flags!(&mut builder, zf);
                }
                DecodedInsn::ShrRegCL { reg } => {
                    let val = load_reg!(&mut builder, *reg);
                    let cl = load_reg!(&mut builder, REG_RCX);
                    let result = builder.ins().ushr(val, cl);
                    store_reg!(&mut builder, *reg, result);
                    let zero = builder.ins().iconst(types::I64, 0);
                    let eq = builder.ins().icmp(IntCC::Equal, result, zero);
                    let one = builder.ins().iconst(types::I64, 1);
                    let zf = builder.ins().select(eq, one, zero);
                    store_flags!(&mut builder, zf);
                }
                DecodedInsn::MulRegReg { reg } => {
                    let val = load_reg!(&mut builder, *reg);
                    let rax = load_reg!(&mut builder, REG_RAX);
                    // MUL: rax = rax * reg (64-bit unsigned, hasil 128-bit di RDX:RAX)
                    // Untuk sederhana: ambil low 64-bit.
                    let result = builder.ins().imul(rax, val);
                    store_reg!(&mut builder, REG_RAX, result);
                    // MUL set CF/OF jika upper 64-bit non-zero (diabaikan untuk saat ini).
                    // Set ZF jika hasil 0.
                    let zero = builder.ins().iconst(types::I64, 0);
                    let eq = builder.ins().icmp(IntCC::Equal, result, zero);
                    let one = builder.ins().iconst(types::I64, 1);
                    let zf = builder.ins().select(eq, one, zero);
                    store_flags!(&mut builder, zf);
                }
                DecodedInsn::IMulRegReg { reg } => {
                    let val = load_reg!(&mut builder, *reg);
                    let rax = load_reg!(&mut builder, REG_RAX);
                    // IMUL: rax = rax * reg (64-bit signed).
                    let result = builder.ins().imul(rax, val);
                    store_reg!(&mut builder, REG_RAX, result);
                    // IMUL set CF/OF jika upper 64-bit non-zero (diabaikan untuk saat ini).
                    // Set ZF jika hasil 0.
                    let zero = builder.ins().iconst(types::I64, 0);
                    let eq = builder.ins().icmp(IntCC::Equal, result, zero);
                    let one = builder.ins().iconst(types::I64, 1);
                    let zf = builder.ins().select(eq, one, zero);
                    store_flags!(&mut builder, zf);
                }
                DecodedInsn::Unsupported => {
                    // Tidak boleh terjadi (filter di atas), tapi jaga-jaga.
                    let zero = builder.ins().iconst(types::I64, 0);
                    builder.ins().return_(&[zero]);
                    break;
                }
            }

            if !is_branch && !is_last {
                // Lanjut ke instruksi berikut dalam block yang sama (current_block tetap).
            } else if is_branch
                && !matches!(
                    insn,
                    DecodedInsn::JccRel8 { .. } | DecodedInsn::JccRel32 { .. }
                )
            {
                // Branch selain JCC sudah return di atas, keluar.
                break;
            }
        }

        // Jika block terakhir tidak diakhiri return (fallthrough), tambahkan return.
        // Untuk kesederhanaan, kita asumsikan semua path sudah tertangani di atas.
        // Jika belum, builder akan menambahkan return otomatis.

        builder.finalize();

        let func_id = self
            .jit
            .declare_function(&func_name, Linkage::Export, &func.signature)
            .map_err(|e| CpuFault {
                pc: start_pc,
                reason: format!("JIT declare function: {e}"),
            })?;

        // Create context and set function body (following jit_cranelift.rs pattern).
        let mut ctx = cranelift::codegen::Context::new();
        ctx.func = func;
        self.jit
            .define_function(func_id, &mut ctx)
            .map_err(|e| CpuFault {
                pc: start_pc,
                reason: format!("JIT define function: {e}"),
            })?;
        self.jit.finalize_definitions();
        let code_ptr = self.jit.get_finalized_function(func_id);
        self.jit.clear_context(&mut ctx);

        Ok(code_ptr)
    }
}

/// Dekode satu instruksi x86-64 mulai dari `pc`.
/// Returns `Some((DecodedInsn, panjang_byte))` atau `None` jika tidak bisa didekode.
#[cfg(feature = "jit")]
fn decode_insn(
    mem: &mut dyn MemoryPort,
    pc: u64,
) -> Result<Option<(DecodedInsn, usize)>, CpuFault> {
    // Baca paling banyak 15 byte.
    let mut buf = [0u8; 15];
    let len = decode_insn_len(mem, pc)?;
    if len == 0 || len > 15 {
        return Ok(None);
    }
    mem.read_exact(pc, &mut buf[..len]).map_err(|e| CpuFault {
        pc,
        reason: format!("JIT fetch 0x{pc:x}: {e}"),
    })?;

    match decode_insn_bytes(&buf[..len], pc) {
        Ok((insn, decoded_len)) => Ok(Some((insn, decoded_len))),
        Err(e) => Err(CpuFault {
            pc,
            reason: format!("JIT decode 0x{pc:x}: {e}"),
        }),
    }
}

/// Dekode panjang instruksi (estimasi untuk basic block boundary).
#[cfg(feature = "jit")]
fn decode_insn_len(mem: &mut dyn MemoryPort, pc: u64) -> Result<usize, CpuFault> {
    let op = mem.read(pc, 1).map_err(|e| CpuFault {
        pc,
        reason: format!("JIT decode opcode 0x{pc:x}: {e}"),
    })? as u8;

    // Cek REX prefix (hanya di long mode, tapi kita asumsikan selalu aktif untuk JIT).
    let mut offset: u64 = 1;
    let actual_op = if (0x40..=0x4F).contains(&op) {
        // REX prefix ada, baca opcode setelahnya.
        offset = 2;
        mem.read(pc + 1, 1).map_err(|e| CpuFault {
            pc: pc + 1,
            reason: format!("JIT decode opcode2 0x{:x}: {e}", pc + 1),
        })? as u8
    } else {
        op
    };

    let len = match actual_op {
        0xC3 => 1,                            // RET
        0xEB => 2,                            // JMP rel8
        0xE9 => 5,                            // JMP rel32
        0xC2 => 3,                            // RET imm16
        0xCD => 2,                            // INT imm8
        0xCF => 1,                            // IRET
        b if (0x70..=0x7F).contains(&b) => 2, // JCC rel8
        b if (0x50..=0x5F).contains(&b) => 1, // PUSH/POP r64 (50+r / 58+r)
        0x0F => {
            // Perlu byte kedua.
            let op2 = mem.read(pc + offset, 1).map_err(|e| CpuFault {
                pc: pc + offset,
                reason: format!("JIT decode 0F 0x{:x}: {e}", pc + offset),
            })? as u8;
            match op2 {
                0x80..=0x8F => offset + 4, // JCC rel32
                0x05 => offset + 1,        // SYSCALL
                0x07 => offset + 1,        // SYSRET
                _ => offset + 1,
            }
        }
        0x89 | 0x8B | 0x01 | 0x03 | 0x29 | 0x2B | 0x39 | 0x3B | 0x21 | 0x23 | 0x09 | 0x0B
        | 0x31 | 0x33 | 0x85 | 0x8D | 0xFF | 0xD3 | 0xF7 => {
            // ModRM instruksi: opcode + ModRM + opsional displacement/immediate.
            let extra = modrm_extra_len(mem, pc + offset + 1)? as u64;
            offset + 1 + extra
        }
        0x83 => {
            // ADD/SUB/AND/OR/XOR/CMP r64, imm8: opcode + ModRM + extra + imm8.
            let extra = modrm_extra_len(mem, pc + offset + 1)? as u64;
            offset + 1 + extra + 1
        }
        0xC1 => {
            // SHL/SHR r64, imm8: opcode + ModRM + imm8.
            offset + 2
        }
        0x81 => {
            // CMP r64, imm32: opcode + ModRM + imm32.
            let extra = modrm_extra_len(mem, pc + offset + 1)? as u64;
            offset + 1 + extra + 4
        }
        0xB8..=0xBF => offset + 4, // MOV r64, imm32 (REX.W + B8+r)
        _ => offset,               // Default.
    };
    Ok(len as usize)
}

/// Panjang tambahan setelah ModRM byte.
#[cfg(feature = "jit")]
fn modrm_extra_len(mem: &mut dyn MemoryPort, modrm_pc: u64) -> Result<usize, CpuFault> {
    let modrm = mem.read(modrm_pc, 1).map_err(|e| CpuFault {
        pc: modrm_pc,
        reason: format!("JIT modrm 0x{modrm_pc:x}: {e}"),
    })? as u8;
    let mod_field = (modrm >> 6) & 0x3;
    let rm = modrm & 0x7;

    let mut extra = 0usize;

    // SIB byte (mod != 3 && rm == 4).
    if mod_field != MOD_REG_DIRECT && rm == 4 {
        extra += 1; // SIB byte
        let sib = mem.read(modrm_pc + 1, 1).map_err(|e| CpuFault {
            pc: modrm_pc + 1,
            reason: format!("JIT sib 0x{:x}: {e}", modrm_pc + 1),
        })? as u8;
        let base = sib & 0x7;
        if mod_field == 0 && base == 5 {
            extra += 4; // disp32
        }
    }

    // Displacement berdasarkan mod.
    if mod_field == 1 {
        extra += 1; // disp8
    } else if mod_field == 2 {
        extra += 4; // disp32
    }

    Ok(extra)
}

/// Dekode byte instruksi ke DecodedInsn.
#[cfg(feature = "jit")]
fn decode_insn_bytes(bytes: &[u8], pc: u64) -> Result<(DecodedInsn, usize), String> {
    if bytes.is_empty() {
        return Err("empty instruction".into());
    }

    let mut i = 0;
    let mut rex = 0u8;

    // Cek REX prefix.
    if bytes[0] >= 0x40 && bytes[0] <= 0x4F {
        rex = bytes[0];
        i = 1;
        if i >= bytes.len() {
            return Err("REX without opcode".into());
        }
    }

    let op = bytes[i];
    i += 1;

    match op {
        0xC3 => Ok((DecodedInsn::Ret, i)),
        0xEB => {
            if i >= bytes.len() {
                return Err("JMP rel8 truncated".into());
            }
            let rel = bytes[i] as i8 as i64;
            let target = pc.wrapping_add((i + 1) as u64).wrapping_add(rel as u64);
            Ok((DecodedInsn::JmpRel8 { target }, i + 1))
        }
        0xE9 => {
            if i + 4 > bytes.len() {
                return Err("JMP rel32 truncated".into());
            }
            let rel = i32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
            let target = pc.wrapping_add((i + 4) as u64).wrapping_add(rel as u64);
            Ok((DecodedInsn::JmpRel32 { target }, i + 4))
        }
        b if (0x70..=0x7F).contains(&b) => {
            if i >= bytes.len() {
                return Err("JCC rel8 truncated".into());
            }
            let rel = bytes[i] as i8 as i64;
            let target = pc.wrapping_add((i + 1) as u64).wrapping_add(rel as u64);
            let cond = match b {
                0x74 => JccCond::Equal,
                0x75 => JccCond::NotEqual,
                _ => return Err(format!("unsupported JCC rel8: 0x{:02x}", b).into()),
            };
            Ok((DecodedInsn::JccRel8 { cond, target }, i + 1))
        }
        0x0F => {
            if i >= bytes.len() {
                return Err("0F prefix truncated".into());
            }
            let op2 = bytes[i];
            i += 1;
            match op2 {
                0x84 | 0x85 => {
                    if i + 4 > bytes.len() {
                        return Err("JCC rel32 truncated".into());
                    }
                    let rel =
                        i32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
                    let target = pc.wrapping_add((i + 4) as u64).wrapping_add(rel as u64);
                    let cond = match op2 {
                        0x84 => JccCond::Equal,
                        0x85 => JccCond::NotEqual,
                        _ => unreachable!(),
                    };
                    Ok((DecodedInsn::JccRel32 { cond, target }, i + 4))
                }
                _ => Err(format!("unsupported 0F 0x{:02x}", op2).into()),
            }
        }
        0x89 | 0x8B | 0x01 | 0x03 | 0x29 | 0x2B | 0x39 | 0x3B => {
            // ModRM instruksi.
            if i >= bytes.len() {
                return Err("ModRM truncated".into());
            }
            let modrm = bytes[i];
            i += 1;
            let mod_field = (modrm >> 6) & 0x3;
            let reg = (modrm >> 3) & 0x7;
            let rm = modrm & 0x7;

            let src_reg = (reg | if rex & REX_R != 0 { 8 } else { 0 }) as u8;
            let dst_reg = (rm | if rex & REX_B != 0 { 8 } else { 0 }) as u8;

            // Parse alamat memori bila mod != 3.
            let addr = match mod_field {
                MOD_REG_DIRECT => {
                    // Register direct — hanya instruksi reg-reg.
                    let insn = match op {
                        0x89 => DecodedInsn::MovRegReg {
                            dst: dst_reg,
                            src: src_reg,
                        },
                        0x8B => DecodedInsn::MovRegReg {
                            dst: dst_reg,
                            src: src_reg,
                        },
                        0x01 => DecodedInsn::AddRegReg {
                            dst: dst_reg,
                            src: src_reg,
                        },
                        0x03 => DecodedInsn::AddRegReg {
                            dst: dst_reg,
                            src: src_reg,
                        },
                        0x29 => DecodedInsn::SubRegReg {
                            dst: dst_reg,
                            src: src_reg,
                        },
                        0x2B => DecodedInsn::SubRegReg {
                            dst: dst_reg,
                            src: src_reg,
                        },
                        0x39 => DecodedInsn::CmpRegReg {
                            dst: dst_reg,
                            src: src_reg,
                        },
                        0x3B => DecodedInsn::CmpRegReg {
                            dst: dst_reg,
                            src: src_reg,
                        },
                        _ => return Err(format!("unsupported opcode 0x{:02x}", op).into()),
                    };
                    return Ok((insn, i));
                }
                0 => {
                    if rm == 4 {
                        return Err("ModRM mod=00 rm=4 (SIB) tidak didukung".into());
                    }
                    if rm == 5 {
                        // [disp32] — addressing absolut.
                        if i + 4 > bytes.len() {
                            return Err("disp32 truncated".into());
                        }
                        let disp = i32::from_le_bytes([
                            bytes[i],
                            bytes[i + 1],
                            bytes[i + 2],
                            bytes[i + 3],
                        ]);
                        i += 4;
                        AddrMode::Disp32 { disp }
                    } else {
                        // [reg] — register indirekt.
                        AddrMode::RegIndirect { base: dst_reg }
                    }
                }
                1 => {
                    // [reg + disp8].
                    if i >= bytes.len() {
                        return Err("disp8 truncated".into());
                    }
                    let disp = bytes[i] as i8;
                    i += 1;
                    AddrMode::RegDisp8 {
                        base: dst_reg,
                        disp,
                    }
                }
                2 => {
                    // [reg + disp32].
                    if i + 4 > bytes.len() {
                        return Err("disp32 truncated".into());
                    }
                    let disp =
                        i32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
                    i += 4;
                    AddrMode::RegDisp32 {
                        base: dst_reg,
                        disp,
                    }
                }
                _ => unreachable!(),
            };

            // Bila memori: arah operasi bergantung opcode.
            let insn = match op {
                0x89 => DecodedInsn::MovMemReg { addr, src: src_reg },
                0x8B => DecodedInsn::MovRegMem { dst: dst_reg, addr },
                0x01 => DecodedInsn::AddMemReg { addr, src: src_reg },
                0x03 => DecodedInsn::AddRegMem { dst: dst_reg, addr },
                0x29 => DecodedInsn::SubMemReg { addr, src: src_reg },
                0x2B => DecodedInsn::SubRegMem { dst: dst_reg, addr },
                0x39 => DecodedInsn::CmpMemReg { addr, src: src_reg },
                0x3B => DecodedInsn::CmpRegMem { dst: dst_reg, addr },
                _ => return Err(format!("unsupported opcode 0x{:02x}", op).into()),
            };
            Ok((insn, i))
        }
        0x8D => {
            // LEA r64, m: opcode + ModRM. Support mod=00 (lea dst, [src]).
            if i >= bytes.len() {
                return Err("LEA ModRM truncated".into());
            }
            let modrm = bytes[i];
            i += 1;
            let mod_field = (modrm >> 6) & 0x3;
            let reg = (modrm >> 3) & 0x7; // reg = destination
            let rm = modrm & 0x7; // rm = source base

            // Hanya support mod=00 (lea dst, [src] without displacement).
            if mod_field != 0x00 {
                return Err(format!("unsupported LEA ModRM mod={mod_field}").into());
            }
            // rm=4 (SIB) dan rm=5 (disp32 absolute) tidak didukung.
            if rm == 4 || rm == 5 {
                return Err(format!("unsupported LEA ModRM rm={rm}").into());
            }

            let dst_reg = (reg | if rex & REX_R != 0 { 8 } else { 0 }) as u8;
            let src_reg = (rm | if rex & REX_B != 0 { 8 } else { 0 }) as u8;

            Ok((
                DecodedInsn::LeaRegReg {
                    dst: dst_reg,
                    src: src_reg,
                },
                i,
            ))
        }
        0xB8..=0xBF => {
            // MOV r64, imm32 (REX.W + B8+r).
            if rex & REX_W == 0 {
                return Err("MOV imm32 without REX.W".into());
            }
            if i + 4 > bytes.len() {
                return Err("MOV imm32 truncated".into());
            }
            let dst_reg = ((op - 0xB8) | if rex & REX_B != 0 { 8 } else { 0 }) as u8;
            let imm = u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
            Ok((DecodedInsn::MovRegImm { dst: dst_reg, imm }, i + 4))
        }
        b if (0x50..=0x57).contains(&b) => {
            // PUSH r64: 50+r.
            let reg = (b - 0x50 | if rex & REX_B != 0 { 8 } else { 0 }) as u8;
            Ok((DecodedInsn::PushReg { reg }, i))
        }
        b if (0x58..=0x5F).contains(&b) => {
            // POP r64: 58+r.
            let reg = (b - 0x58 | if rex & REX_B != 0 { 8 } else { 0 }) as u8;
            Ok((DecodedInsn::PopReg { reg }, i))
        }
        0xFF => {
            // INC/DEC r64 (group /0, /1).
            if i >= bytes.len() {
                return Err("0xFF group truncated".into());
            }
            let modrm = bytes[i];
            i += 1;
            let mod_field = (modrm >> 6) & 0x3;
            let reg = (modrm >> 3) & 0x7;
            let rm = modrm & 0x7;
            if mod_field != MOD_REG_DIRECT {
                return Err(format!("unsupported ModRM mod={mod_field}").into());
            }
            let reg_idx = (rm | if rex & REX_B != 0 { 8 } else { 0 }) as u8;
            let insn = match reg {
                MODRM_REG_INC => DecodedInsn::IncReg { reg: reg_idx },
                MODRM_REG_DEC => DecodedInsn::DecReg { reg: reg_idx },
                _ => return Err(format!("unsupported 0xFF group reg={reg}").into()),
            };
            Ok((insn, i))
        }
        0x21 | 0x23 | 0x09 | 0x0B | 0x31 | 0x33 | 0x85 => {
            // ModRM instruksi register-only: AND/OR/XOR/TEST.
            if i >= bytes.len() {
                return Err("ModRM truncated".into());
            }
            let modrm = bytes[i];
            i += 1;
            let mod_field = (modrm >> 6) & 0x3;
            let reg = (modrm >> 3) & 0x7;
            let rm = modrm & 0x7;
            if mod_field != MOD_REG_DIRECT {
                return Err(format!("unsupported ModRM mod={mod_field}").into());
            }
            let src_reg = (reg | if rex & REX_R != 0 { 8 } else { 0 }) as u8;
            let dst_reg = (rm | if rex & REX_B != 0 { 8 } else { 0 }) as u8;
            let insn = match op {
                0x21 => DecodedInsn::AndRegReg {
                    dst: dst_reg,
                    src: src_reg,
                },
                0x23 => DecodedInsn::AndRegReg {
                    dst: src_reg,
                    src: dst_reg,
                },
                0x09 => DecodedInsn::OrRegReg {
                    dst: dst_reg,
                    src: src_reg,
                },
                0x0B => DecodedInsn::OrRegReg {
                    dst: src_reg,
                    src: dst_reg,
                },
                0x31 => DecodedInsn::XorRegReg {
                    dst: dst_reg,
                    src: src_reg,
                },
                0x33 => DecodedInsn::XorRegReg {
                    dst: src_reg,
                    src: dst_reg,
                },
                0x85 => DecodedInsn::TestRegReg {
                    dst: dst_reg,
                    src: src_reg,
                },
                _ => return Err(format!("unsupported opcode 0x{:02x}", op).into()),
            };
            Ok((insn, i))
        }
        0xC1 => {
            // SHL/SHR r64, imm8: opcode + ModRM + imm8.
            if i >= bytes.len() {
                return Err("0xC1 group truncated".into());
            }
            let modrm = bytes[i];
            i += 1;
            let mod_field = (modrm >> 6) & 0x3;
            let reg = (modrm >> 3) & 0x7;
            let rm = modrm & 0x7;
            if mod_field != MOD_REG_DIRECT {
                return Err(format!("unsupported ModRM mod={mod_field}").into());
            }
            if i >= bytes.len() {
                return Err("SHL/SHR imm8 truncated".into());
            }
            let imm = bytes[i];
            i += 1;
            let reg_idx = (rm | if rex & REX_B != 0 { 8 } else { 0 }) as u8;
            let insn = match reg {
                MODRM_REG_SHL => DecodedInsn::ShlRegImm8 { reg: reg_idx, imm },
                MODRM_REG_SHR => DecodedInsn::ShrRegImm8 { reg: reg_idx, imm },
                _ => return Err(format!("unsupported 0xC1 group reg={reg}").into()),
            };
            Ok((insn, i))
        }
        0x81 => {
            // CMP r64, imm32: opcode + ModRM + imm32.
            if i >= bytes.len() {
                return Err("0x81 group truncated".into());
            }
            let modrm = bytes[i];
            i += 1;
            let mod_field = (modrm >> 6) & 0x3;
            let reg = (modrm >> 3) & 0x7;
            let rm = modrm & 0x7;
            if mod_field != MOD_REG_DIRECT {
                return Err(format!("unsupported ModRM mod={mod_field}").into());
            }
            if i + 4 > bytes.len() {
                return Err("CMP imm32 truncated".into());
            }
            let imm = u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
            i += 4;
            let reg_idx = (rm | if rex & REX_B != 0 { 8 } else { 0 }) as u8;
            let insn = match reg {
                MODRM_REG_CMP => DecodedInsn::CmpRegImm { reg: reg_idx, imm },
                _ => return Err(format!("unsupported 0x81 group reg={reg}").into()),
            };
            Ok((insn, i))
        }
        0x83 => {
            // ADD/SUB/AND/OR/XOR/CMP r64, imm8: opcode + ModRM + imm8.
            if i >= bytes.len() {
                return Err("0x83 group truncated".into());
            }
            let modrm = bytes[i];
            i += 1;
            let mod_field = (modrm >> 6) & 0x3;
            let reg = (modrm >> 3) & 0x7;
            let rm = modrm & 0x7;
            if mod_field != MOD_REG_DIRECT {
                return Err(format!("unsupported ModRM mod={mod_field}").into());
            }
            if i >= bytes.len() {
                return Err("0x83 imm8 truncated".into());
            }
            let imm = bytes[i] as i8;
            i += 1;
            let reg_idx = (rm | if rex & REX_B != 0 { 8 } else { 0 }) as u8;
            let insn = match reg {
                MODRM_REG_ADD => DecodedInsn::AddRegImm8 { reg: reg_idx, imm },
                MODRM_REG_SUB => DecodedInsn::SubRegImm8 { reg: reg_idx, imm },
                MODRM_REG_AND => DecodedInsn::AndRegImm8 { reg: reg_idx, imm },
                MODRM_REG_OR => DecodedInsn::OrRegImm8 { reg: reg_idx, imm },
                MODRM_REG_XOR => DecodedInsn::XorRegImm8 { reg: reg_idx, imm },
                MODRM_REG_CMP => DecodedInsn::CmpRegImm8 { reg: reg_idx, imm },
                _ => return Err(format!("unsupported 0x83 group reg={reg}").into()),
            };
            Ok((insn, i))
        }
        _ => Ok((DecodedInsn::Unsupported, i)),
    }
}

// ─── Stub untuk build tanpa fitur `jit` ───

#[cfg(not(feature = "jit"))]
pub struct X86JitCpu;

#[cfg(not(feature = "jit"))]
impl X86JitCpu {
    pub fn new(_cpu: crate::cpu::x86::X86Cpu) -> Result<Self, String> {
        Err("JIT tidak diaktifkan. Build dengan --features jit".into())
    }
    pub fn with_jit(_cpu: crate::cpu::x86::X86Cpu, _jit: std::sync::Arc<()>) -> Self {
        unimplemented!("JIT tidak diaktifkan")
    }
    pub fn cpu(&self) -> &crate::cpu::x86::X86Cpu {
        unimplemented!()
    }
    pub fn cpu_mut(&mut self) -> &mut crate::cpu::x86::X86Cpu {
        unimplemented!()
    }
    pub fn stats(&self) -> &crate::cpu::x86::jit::JitStats {
        unimplemented!()
    }
    pub fn set_max_insns_per_block(&mut self, _n: usize) {}
    pub fn step(
        &mut self,
        _mem: &mut dyn MemoryPort,
    ) -> Result<crate::cpu::x86::CpuStep, crate::cpu::x86::CpuFault> {
        unimplemented!()
    }
    pub fn set_mem_base(&mut self, _base: u64) {}
}

#[cfg(not(feature = "jit"))]
#[derive(Default, Clone, Debug)]
pub struct JitStats;

#[cfg(not(feature = "jit"))]
pub struct JitBasicBlock;

#[cfg(feature = "jit")]
mod tests {
    use super::*;

    #[test]
    fn test_jit_cpu_create() {
        let cpu = X86Cpu::new();
        let result = X86JitCpu::new(cpu);
        assert!(result.is_ok(), "JIT CPU harus bisa dibuat saat fitur aktif");
    }

    #[test]
    fn test_jit_stats_default() {
        let stats = JitStats::default();
        assert_eq!(stats.jit_compiled_blocks, 0);
        assert_eq!(stats.jit_executed_blocks, 0);
        assert_eq!(stats.jit_exits_to_interpreter, 0);
    }

    #[test]
    fn test_decode_mov_reg_reg() {
        // mov rbx, rax = 0x48 0x89 0xC3 (REX.W, mod=3, reg=rax=0, rm=rbx=3)
        let bytes = [0x48, 0x89, 0xC3];
        let (insn, len) = decode_insn_bytes(&bytes, 0).unwrap();
        assert_eq!(len, 3);
        assert!(matches!(insn, DecodedInsn::MovRegReg { dst: 3, src: 0 }));
    }

    #[test]
    fn test_decode_mov_reg_imm() {
        // mov rax, 0x1234 = 0x48 0xB8 0x34 0x12 0x00 0x00
        let bytes = [0x48, 0xB8, 0x34, 0x12, 0x00, 0x00];
        let (insn, len) = decode_insn_bytes(&bytes, 0).unwrap();
        assert_eq!(len, 6);
        assert!(matches!(
            insn,
            DecodedInsn::MovRegImm {
                dst: 0,
                imm: 0x1234
            }
        ));
    }

    #[test]
    fn test_decode_add_reg_reg() {
        // add rax, rcx = 0x48 0x01 0xC8 (REX.W, mod=3, reg=rcx=1, rm=rax=0)
        let bytes = [0x48, 0x01, 0xC8];
        let (insn, len) = decode_insn_bytes(&bytes, 0).unwrap();
        assert_eq!(len, 3);
        assert!(matches!(insn, DecodedInsn::AddRegReg { dst: 0, src: 1 }));
    }

    #[test]
    fn test_decode_jmp_rel32() {
        // jmp 0x1000 = 0xE9 0x00 0x10 0x00 0x00 (from pc=0, target = 5 + 0x1000 = 0x1005)
        let bytes = [0xE9, 0x00, 0x10, 0x00, 0x00];
        let (insn, len) = decode_insn_bytes(&bytes, 0).unwrap();
        assert_eq!(len, 5);
        assert!(matches!(insn, DecodedInsn::JmpRel32 { target: 0x1005 }));
    }

    #[test]
    fn test_decode_ret() {
        let bytes = [0xC3];
        let (insn, len) = decode_insn_bytes(&bytes, 0).unwrap();
        assert_eq!(len, 1);
        assert!(matches!(insn, DecodedInsn::Ret));
    }

    #[test]
    fn test_decode_jcc_rel8() {
        // je +0x10 = 0x74 0x10 (from pc=0, target = 2 + 0x10 = 0x12)
        let bytes = [0x74, 0x10];
        let (insn, len) = decode_insn_bytes(&bytes, 0).unwrap();
        assert_eq!(len, 2);
        assert!(matches!(
            insn,
            DecodedInsn::JccRel8 {
                cond: JccCond::Equal,
                target: 0x12
            }
        ));
    }

    #[test]
    fn test_decode_jcc_rel32() {
        // je rel32 = 0x0F 0x84 rel32
        // From pc=0, instruction length = 6, rel32 = 0x10, target = 0 + 6 + 16 = 22 = 0x16
        let bytes = [0x0F, 0x84, 0x10, 0x00, 0x00, 0x00];
        let (insn, len) = decode_insn_bytes(&bytes, 0).unwrap();
        assert_eq!(len, 6);
        assert!(matches!(
            insn,
            DecodedInsn::JccRel32 {
                cond: JccCond::Equal,
                target: 0x16
            }
        ));
    }

    #[test]
    fn test_cpu_layout() {
        let layout = CpuLayout::new();
        assert!(layout.gpr_offset > 0);
        assert!(layout.flags_offset > 0);
        assert!(layout.flags_offset > layout.gpr_offset);
    }

    #[test]
    fn test_max_insns_per_block() {
        let cpu = X86Cpu::new();
        let mut jit = X86JitCpu::new(cpu).unwrap();
        jit.set_max_insns_per_block(32);
        assert_eq!(jit.max_insns_per_block, 32);
    }

    #[test]
    fn test_decode_push_reg() {
        // push rax = 0x50
        let bytes = [0x50];
        let (insn, len) = decode_insn_bytes(&bytes, 0).unwrap();
        assert_eq!(len, 1);
        assert!(matches!(insn, DecodedInsn::PushReg { reg: 0 }));
        // push r15 = 0x4F 0x57 (REX.W+B, modrm not needed for push reg encoding)
        let bytes = [0x4F, 0x57];
        let (insn, len) = decode_insn_bytes(&bytes, 0).unwrap();
        assert_eq!(len, 2);
        assert!(matches!(insn, DecodedInsn::PushReg { reg: 15 }));
    }

    #[test]
    fn test_decode_pop_reg() {
        // pop rax = 0x58
        let bytes = [0x58];
        let (insn, len) = decode_insn_bytes(&bytes, 0).unwrap();
        assert_eq!(len, 1);
        assert!(matches!(insn, DecodedInsn::PopReg { reg: 0 }));
    }

    #[test]
    fn test_decode_inc_reg() {
        // inc rax = 0x48 0xFF 0xC0 (REX.W, 0xFF group /0, modrm reg=0 rax)
        let bytes = [0x48, 0xFF, 0xC0];
        let (insn, len) = decode_insn_bytes(&bytes, 0).unwrap();
        assert_eq!(len, 3);
        assert!(matches!(insn, DecodedInsn::IncReg { reg: 0 }));
    }

    #[test]
    fn test_decode_dec_reg() {
        // dec rcx = 0x48 0xFF 0xC9 (REX.W, 0xFF group /1, modrm reg=1 rcx)
        let bytes = [0x48, 0xFF, 0xC9];
        let (insn, len) = decode_insn_bytes(&bytes, 0).unwrap();
        assert_eq!(len, 3);
        assert!(matches!(insn, DecodedInsn::DecReg { reg: 1 }));
    }

    #[test]
    fn test_decode_and_reg_reg() {
        // and rax, rcx = 0x48 0x21 0xC8 (REX.W, modrm reg=rcx=1, rm=rax=0)
        let bytes = [0x48, 0x21, 0xC8];
        let (insn, len) = decode_insn_bytes(&bytes, 0).unwrap();
        assert_eq!(len, 3);
        assert!(matches!(insn, DecodedInsn::AndRegReg { dst: 0, src: 1 }));
    }

    #[test]
    fn test_decode_or_reg_reg() {
        // or rax, rcx = 0x48 0x09 0xC8 (REX.W, modrm reg=rcx=1, rm=rax=0)
        let bytes = [0x48, 0x09, 0xC8];
        let (insn, len) = decode_insn_bytes(&bytes, 0).unwrap();
        assert_eq!(len, 3);
        assert!(matches!(insn, DecodedInsn::OrRegReg { dst: 0, src: 1 }));
    }

    #[test]
    fn test_decode_xor_reg_reg() {
        // xor rax, rcx = 0x48 0x31 0xC8 (REX.W, modrm reg=rcx=1, rm=rax=0)
        let bytes = [0x48, 0x31, 0xC8];
        let (insn, len) = decode_insn_bytes(&bytes, 0).unwrap();
        assert_eq!(len, 3);
        assert!(matches!(insn, DecodedInsn::XorRegReg { dst: 0, src: 1 }));
    }

    #[test]
    fn test_decode_shl_reg_imm8() {
        // shl rax, 4 = 0x48 0xC1 0xE0 0x04 (REX.W, 0xC1 group /4=SHL, modrm reg=4 SHL, rm=rax=0, imm=4)
        let bytes = [0x48, 0xC1, 0xE0, 0x04];
        let (insn, len) = decode_insn_bytes(&bytes, 0).unwrap();
        assert_eq!(len, 4);
        assert!(matches!(insn, DecodedInsn::ShlRegImm8 { reg: 0, imm: 4 }));
    }

    #[test]
    fn test_decode_shr_reg_imm8() {
        // shr rax, 4 = 0x48 0xC1 0xE8 0x04 (REX.W, 0xC1 group /5=SHR, modrm reg=5 SHR, rm=rax=0, imm=4)
        let bytes = [0x48, 0xC1, 0xE8, 0x04];
        let (insn, len) = decode_insn_bytes(&bytes, 0).unwrap();
        assert_eq!(len, 4);
        assert!(matches!(insn, DecodedInsn::ShrRegImm8 { reg: 0, imm: 4 }));
    }

    #[test]
    fn test_decode_cmp_reg_imm() {
        // cmp rax, 0x1234 = 0x48 0x81 0xF8 0x34 0x12 0x00 0x00 (REX.W, 0x81 group /7, modrm reg=rax=0, imm32)
        let bytes = [0x48, 0x81, 0xF8, 0x34, 0x12, 0x00, 0x00];
        let (insn, len) = decode_insn_bytes(&bytes, 0).unwrap();
        assert_eq!(len, 7);
        assert!(matches!(
            insn,
            DecodedInsn::CmpRegImm {
                reg: 0,
                imm: 0x1234
            }
        ));
    }

    #[test]
    fn test_decode_test_reg_reg() {
        // test rax, rcx = 0x48 0x85 0xC8 (REX.W, modrm reg=rcx=1, rm=rax=0)
        let bytes = [0x48, 0x85, 0xC8];
        let (insn, len) = decode_insn_bytes(&bytes, 0).unwrap();
        assert_eq!(len, 3);
        assert!(matches!(insn, DecodedInsn::TestRegReg { dst: 0, src: 1 }));
    }

    #[test]
    fn test_decode_lea_reg_reg() {
        // lea rax, [rcx] = 0x48 0x8D 0x01 (REX.W, LEA, modrm mod=00, reg=rax=0, rm=rcx=1)
        let bytes = [0x48, 0x8D, 0x01];
        let (insn, len) = decode_insn_bytes(&bytes, 0).unwrap();
        assert_eq!(len, 3);
        assert!(matches!(insn, DecodedInsn::LeaRegReg { dst: 0, src: 1 }));

        // lea rdx, [rax] = 0x48 0x8D 0x10 (REX.W, LEA, modrm mod=00, reg=rdx=2, rm=rax=0)
        let bytes = [0x48, 0x8D, 0x10];
        let (insn, len) = decode_insn_bytes(&bytes, 0).unwrap();
        assert_eq!(len, 3);
        assert!(matches!(insn, DecodedInsn::LeaRegReg { dst: 2, src: 0 }));
    }

    #[test]
    fn test_decode_lea_rejects_sib() {
        // lea rax, [rsp + ...] has rm=4 (SIB) → rejected
        let bytes = [0x48, 0x8D, 0x04];
        let result = decode_insn_bytes(&bytes, 0);
        assert!(result.is_err());

        // lea rax, [0x1234] absolute has rm=5 → rejected
        let bytes = [0x48, 0x8D, 0x05];
        let result = decode_insn_bytes(&bytes, 0);
        assert!(result.is_err());
    }
}
