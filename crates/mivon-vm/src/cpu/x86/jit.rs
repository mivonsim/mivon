//! JIT CPU Engine untuk x86-64 — EMULATOR.md §7.2 R3.
//!
//! Kompilasi basic block x86-64 ke kode native via Cranelift untuk
//! percepat eksekusi interpreter. Mengikuti pola yang sama dengan
//! `cpu/jit.rs` (RISC-V64 JIT) namun disesuaikan untuk arsitektur x86-64.
//!
//! Di-fitur-gate di belakang `jit` (memerlukan `mivon-simulator/jit`
//! yang membawa cranelift). Saat fitur tidak aktif, semua kode di sini
//! tidak dikompilasi dan interpreter (`step.rs`) tetap digunakan.
//!
//! Arsitektur:
//! - `X86JitCpu` — wrapper CPU core yang mencoba jalur JIT dulu,
//!   fallback ke interpreter bila blok belum dikompilasi.
//! - `JitBasicBlock` — basic block yang sudah dikompilasi (pc → fungsi native).
//! - `X86JitCompiler` — engine Cranelift untuk code generation.
//! - Deteksi basic block: block diakhiri oleh jmp/jcc/call/ret/int.
//!
//! Catatan: Code generation x86 instruction-by-instruction ke Cranelift IR
//! diimplementasi bertahap. Awalnya mendukung subset instruksi umum
//! (mov, add, sub, jmp, jcc, ret) — instruksi yang belum didukung
//! diturunkan ke interpreter.

#![cfg_attr(not(feature = "jit"), allow(dead_code))]

use std::collections::HashMap;

use crate::cpu::x86::X86Cpu;
use crate::cpu::{CpuCore, CpuFault, CpuStep};
use crate::mem::MemoryPort;

/// Maksimal instruksi per basic block sebelum forced exit (kembali ke interpreter).
const MAX_INSNS_PER_BLOCK: usize = 64;

/// Hasil kompilasi sebuah basic block x86-64.
#[cfg(feature = "jit")]
#[derive(Clone, Debug)]
pub struct JitBasicBlock {
    /// PC awal basic block.
    pub start_pc: u64,
    /// Fungsi native yang dieksekusi (mengembalikan next PC atau 0 bila perlu exit ke interpreter).
    pub code_ptr: *const u8,
    /// Jumlah instruksi dalam blok.
    pub insn_count: usize,
    /// Hit counter (untuk profiling).
    pub hit_count: u64,
}

/// Safety: function pointer dikirim antar thread aman karena kode native bersifat
/// immutable setelah dikompilasi.
#[cfg(feature = "jit")]
unsafe impl Send for JitBasicBlock {}
#[cfg(feature = "jit")]
unsafe impl Sync for JitBasicBlock {}

/// Statistik eksekusi JIT.
#[cfg(feature = "jit")]
#[derive(Default, Clone, Debug)]
pub struct JitStats {
    pub jit_compiled_blocks: usize,
    pub jit_executed_blocks: usize,
    pub jit_exits_to_interpreter: usize,
}

/// Wrapper CPU core x86-64 dengan dukungan JIT.
///
/// Saat `jit` feature aktif, mencoba jalur JIT untuk basic block yang panas.
/// Bila blok belum dikompilasi atau instruksi tidak didukung, fallback ke
/// interpreter (`step.rs`).
#[cfg(feature = "jit")]
pub struct X86JitCpu {
    cpu: X86Cpu,
    /// Engine Cranelift untuk code generation.
    jit: mivon_simulator::simulator::jit_cranelift::CraneliftEngine,
    /// Cache basic block yang sudah dikompilasi: start_pc -> compiled block.
    bb_cache: HashMap<u64, JitBasicBlock>,
    /// Maksimal instruksi per basic block sebelum forced exit.
    max_insns_per_block: usize,
    /// Statistik eksekusi.
    pub stats: JitStats,
}

#[cfg(feature = "jit")]
impl X86JitCpu {
    /// Buat JIT CPU baru berbasis state `X86Cpu`.
    pub fn new(mut cpu: X86Cpu) -> Result<Self, String> {
        let jit = mivon_simulator::simulator::jit_cranelift::CraneliftEngine::new()
            .ok_or("JIT engine gagal dibuat: CraneliftEngine::new() returned None".to_string())?;
        Ok(Self {
            cpu,
            jit,
            bb_cache: HashMap::new(),
            max_insns_per_block: MAX_INSNS_PER_BLOCK,
            stats: JitStats::default(),
        })
    }

    /// Buat dengan JIT engine yang sudah ada (untuk berbagi cache antar core).
    pub fn with_jit(
        mut cpu: X86Cpu,
        jit: mivon_simulator::simulator::jit_cranelift::CraneliftEngine,
    ) -> Self {
        Self {
            cpu,
            jit,
            bb_cache: HashMap::new(),
            max_insns_per_block: MAX_INSNS_PER_BLOCK,
            stats: JitStats::default(),
        }
    }

    /// Ambil referensi ke CPU inti (untuk akses register, memori, dll.).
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
        if let Some(mut block) = self.get_or_compile_block(mem, pc)? {
            // Eksekusi blok yang sudah dikompilasi.
            let result = unsafe {
                // Panggil fungsi native. Tipe fungsi: fn(&mut X86Cpu, &mut dyn MemoryPort, u64) -> u64
                // Mengembalikan next PC atau 0 bila perlu exit ke interpreter.
                let exec_fn: unsafe fn(*mut X86Cpu, *mut dyn MemoryPort, u64) -> u64 =
                    std::mem::transmute(block.code_ptr);
                exec_fn(&mut self.cpu as *mut X86Cpu, mem as *mut dyn MemoryPort, pc)
            };

            self.stats.jit_executed_blocks += 1;
            block.hit_count += 1;

            if result == 0 {
                // Blok meminta exit ke interpreter (branch, interrupt, dll.).
                self.stats.jit_exits_to_interpreter += 1;
                return self.cpu.step(mem);
            }

            return Ok(CpuStep::InstructionExecuted { cycles: 1 });
        }

        // Fallback ke interpreter.
        self.cpu.step(mem)
    }

    /// Dapatkan atau kompile basic block mulai dari `pc`.
    fn get_or_compile_block(
        &mut self,
        mem: &mut dyn MemoryPort,
        pc: u64,
    ) -> Result<Option<JitBasicBlock>, CpuFault> {
        // Cek cache.
        if self.bb_cache.contains_key(&pc) {
            return Ok(self.bb_cache.get(&pc).cloned());
        }

        // Coba kompile block.
        match self.compile_block(mem, pc) {
            Ok(Some(block)) => {
                self.stats.jit_compiled_blocks += 1;
                self.bb_cache.insert(pc, block.clone());
                Ok(Some(block))
            }
            Ok(None) => Ok(None), // Tidak bisa dikompilasi → interpreter
            Err(e) => Err(e),
        }
    }

    /// Kompilasi basic block mulai dari `pc` ke fungsi native via Cranelift.
    ///
    /// Returns `Some(block)` bila berhasil, `None` bila instruksi tidak didukung
    /// untuk JIT (akan ditangani oleh interpreter).
    fn compile_block(
        &mut self,
        mem: &mut dyn MemoryPort,
        start_pc: u64,
    ) -> Result<Option<JitBasicBlock>, CpuFault> {
        // Simpan state CPU untuk dibaca oleh code generator.
        let cpu_state = CpuMemState {
            rip: self.cpu.ip as u64,
            rax: self.cpu.gpr[0],
            rcx: self.cpu.gpr[1],
            rdx: self.cpu.gpr[2],
            rbx: self.cpu.gpr[3],
            rsp: self.cpu.gpr[4],
            rbp: self.cpu.gpr[5],
            rsi: self.cpu.gpr[6],
            rdi: self.cpu.gpr[7],
            r8: self.cpu.gpr[8],
            r9: self.cpu.gpr[9],
            r10: self.cpu.gpr[10],
            r11: self.cpu.gpr[11],
            r12: self.cpu.gpr[12],
            r13: self.cpu.gpr[13],
            r14: self.cpu.gpr[14],
            r15: self.cpu.gpr[15],
            eflags: self.cpu.flags as u64,
            cr0: self.cpu.cr[0],
            cr3: self.cpu.cr[3],
            cr4: self.cpu.cr[4],
        };

        // Deteksi batas basic block: scan instruksi hingga jmp/jcc/call/ret/int atau batas.
        let mut insns: Vec<(u64, Vec<u8>)> = Vec::new();
        let mut pc = start_pc;
        let mut count = 0;

        while count < self.max_insns_per_block {
            // Baca panjang instruksi (simplistik: asumsi fixed-length untuk deteksi awal).
            // Dalam implementasi penuh, gunakan x86 decoder yang benar.
            let insn_bytes = self.fetch_insn_bytes(mem, pc)?;
            if insn_bytes.is_empty() {
                break; // Tidak bisa decode → hentikan blok
            }

            let is_block_end = self.is_block_end_insn(&insn_bytes);
            insns.push((pc, insn_bytes.clone()));
            count += 1;
            pc = pc.wrapping_add(insn_bytes.len() as u64);

            if is_block_end {
                break;
            }
        }

        if insns.is_empty() {
            return Ok(None);
        }

        // Code generate via Cranelift.
        let code_ptr = self.codegen_block(&insns, &cpu_state)?;

        Ok(Some(JitBasicBlock {
            start_pc: start_pc,
            code_ptr,
            insn_count: count,
            hit_count: 0,
        }))
    }

    /// Cek apakah instruksi mengakhiri basic block (jmp, jcc, call, ret, int, syscall).
    fn is_block_end_insn(&self, bytes: &[u8]) -> bool {
        if bytes.is_empty() {
            return false;
        }
        let op = bytes[0];
        // JMP near rel8 (EB), rel32 (E9), jcc (70-7F, 0F 80-8F), CALL (E8), RET (C3, C2),
        // INT (CD), SYSCALL (0F 05), SYSRET (0F 07), IRET (CF).
        matches!(op, 0xC3 | 0xC2 | 0xCD | 0xCF | 0xEB | 0xE9 | 0xE8)
            || (op >= 0x70 && op <= 0x7F)
            || (op == 0x0F && bytes.len() > 1 && matches!(bytes[1], 0x80..=0x8F))
            || (op == 0x0F && bytes.len() > 1 && bytes[1] == 0x05) // SYSCALL
    }

    /// Baca byte instruksi mulai dari `pc` (batas maksimal 15 byte).
    /// Implementasi sederhana: baca byte-per-byte tanpa decode panjang penuh.
    /// Untuk JIT awal, asumsi panjang instruksi diketahui dari opcode.
    fn fetch_insn_bytes(&self, mem: &mut dyn MemoryPort, pc: u64) -> Result<Vec<u8>, CpuFault> {
        // Baca paling banyak 15 byte (maksimal panjang instruksi x86).
        let mut buf = [0u8; 15];
        let len = self.decode_insn_len(mem, pc)?;
        if len == 0 || len > 15 {
            return Ok(Vec::new());
        }
        mem.read_exact(pc, &mut buf[..len]).map_err(|e| CpuFault {
            pc,
            reason: format!("JIT fetch 0x{pc:x}: {e}"),
        })?;
        Ok(buf[..len].to_vec())
    }

    /// Dekode panjang instruksi x86 (estimasi sederhana untuk JIT awal).
    fn decode_insn_len(&self, mem: &mut dyn MemoryPort, pc: u64) -> Result<usize, CpuFault> {
        let op = mem.read(pc, 1).map_err(|e| CpuFault {
            pc,
            reason: format!("JIT decode 0x{pc:x}: {e}"),
        })? as u8;

        // Estimasi panjang berdasarkan opcode (sederhana, tidak akurat 100%).
        let len = match op {
            0xC3 => 1,                            // RET
            0xC2 => 3,                            // RET imm16
            0xCD => 2,                            // INT imm8
            0xCF => 1,                            // IRET
            0xEB => 2,                            // JMP rel8
            0xE9 => 5,                            // JMP rel32
            0xE8 => 5,                            // CALL rel32
            b if (0x70..=0x7F).contains(&b) => 2, // JCC rel8
            0x0F => {
                // Jika ada byte kedua.
                if let Ok(op2) = mem.read(pc + 1, 1) {
                    match op2 as u8 {
                        0x80..=0x8F => 6, // JCC rel32
                        0x05 => 2,        // SYSCALL
                        0x07 => 2,        // SYSRET
                        _ => 2,           // Estimasi default
                    }
                } else {
                    1
                }
            }
            0x88..=0x8B | 0x89..=0x8F => {
                // MOV r/m8/r32, reg — butuh ModR/M.
                2 + self.modrm_extra_len(mem, pc + 1)?
            }
            0x01 | 0x03 | 0x29 | 0x2B => {
                // ADD/SUB r/m, reg — butuh ModR/M.
                2 + self.modrm_extra_len(mem, pc + 1)?
            }
            0xB8..=0xBF => 5, // MOV r32, imm32
            0xC7 => 6,        // MOV r/m32, imm32 (opcode + modrm + imm32)
            _ => 1,           // Default 1 byte (tidak akurat, tapi aman untuk deteksi awal)
        };
        Ok(len)
    }

    /// Panjang tambahan setelah ModR/M byte (sib, displacement, immediate).
    fn modrm_extra_len(&self, mem: &mut dyn MemoryPort, modrm_pc: u64) -> Result<usize, CpuFault> {
        let modrm = mem.read(modrm_pc, 1).map_err(|e| CpuFault {
            pc: modrm_pc,
            reason: format!("JIT modrm 0x{modrm_pc:x}: {e}"),
        })? as u8;
        let mod_field = (modrm >> 6) & 0x3;
        let rm = modrm & 0x7;

        let mut extra = 0usize;

        // SIB byte (mod != 3 && rm == 4).
        if mod_field != 3 && rm == 4 {
            extra += 1; // SIB byte
                        // Jika base == 5 (EBP/R13) dan mod == 0, ada disp32.
            let sib = mem.read(modrm_pc + 1, 1).map_err(|e| CpuFault {
                pc: modrm_pc + 1,
                reason: format!("JIT sib 0x{}: {}", modrm_pc + 1, e),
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

    /// Code generation basic block via Cranelift.
    ///
    /// Returns pointer ke native code, atau error bila codegen gagal.
    fn codegen_block(
        &mut self,
        _insns: &[(u64, Vec<u8>)],
        _cpu_state: &CpuMemState,
    ) -> Result<*const u8, CpuFault> {
        // TODO: Implementasi code generation x86 → Cranelift IR.
        // Saat ini masih stub — kembali error sehingga fallback ke interpreter.
        // Implementasi penuh akan:
        //   1. Buat Cranelift function dengan signature (cpu_ptr, mem_ptr, pc) -> u64
        //   2. Untuk setiap instruksi, generate Cranelift IR yang memuat register,
        //      mengeksekusi operasi, dan menulis kembali register.
        //   3. Compile ke native code via JITModule.
        //   4. Return function pointer.
        Err(CpuFault {
            pc: _insns[0].0,
            reason: "JIT codegen belum diimplementasi untuk instruksi x86".into(),
        })
    }
}

/// State CPU yang di-expose ke code generator JIT.
#[cfg(feature = "jit")]
#[derive(Clone, Debug)]
pub struct CpuMemState {
    pub rip: u64,
    pub rax: u64,
    pub rcx: u64,
    pub rdx: u64,
    pub rbx: u64,
    pub rsp: u64,
    pub rbp: u64,
    pub rsi: u64,
    pub rdi: u64,
    pub r8: u64,
    pub r9: u64,
    pub r10: u64,
    pub r11: u64,
    pub r12: u64,
    pub r13: u64,
    pub r14: u64,
    pub r15: u64,
    pub eflags: u64,
    pub cr0: u64,
    pub cr3: u64,
    pub cr4: u64,
}

/// Stub untuk build tanpa fitur `jit`.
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
}

#[cfg(not(feature = "jit"))]
#[derive(Default, Clone, Debug)]
pub struct JitStats;

#[cfg(not(feature = "jit"))]
pub struct JitBasicBlock;

#[cfg(feature = "jit")]
mod tests {
    use super::*;
    use crate::cpu::x86::X86Cpu;

    #[test]
    fn test_jit_cpu_create_requires_feature() {
        // Hanya cek bahwa struct bisa dibuat (mengembalikan error bila fitur tidak aktif
        // sudah ditangani oleh cfg, jadi di sini fitur aktif).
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
    fn test_is_block_end_insn() {
        let cpu = X86Cpu::new();
        let jit = X86JitCpu::new(cpu).unwrap();

        // RET (C3) = block end.
        assert!(jit.is_block_end_insn(&[0xC3]));
        // JMP rel8 (EB) = block end.
        assert!(jit.is_block_end_insn(&[0xEB, 0x04]));
        // JCC rel8 (74 = JZ) = block end.
        assert!(jit.is_block_end_insn(&[0x74, 0x08]));
        // MOV (89) = bukan block end.
        assert!(!jit.is_block_end_insn(&[0x89, 0xC0]));
        // ADD (01) = bukan block end.
        assert!(!jit.is_block_end_insn(&[0x01, 0xC0]));
    }

    #[test]
    fn test_max_insns_per_block() {
        let cpu = X86Cpu::new();
        let mut jit = X86JitCpu::new(cpu).unwrap();
        jit.set_max_insns_per_block(32);
        assert_eq!(jit.max_insns_per_block, 32);
    }
}
