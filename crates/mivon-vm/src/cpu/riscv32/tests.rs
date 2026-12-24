#[cfg(test)]
mod tests {
    use super::super::{
        Rv32Cpu, CAUSE_BREAKPOINT, CAUSE_ECALL_M, CAUSE_ILLEGAL_INSTRUCTION,
        CAUSE_INST_ACCESS_FAULT, CAUSE_LOAD_ACCESS_FAULT, CSR_MCAUSE, CSR_MEPC, CSR_MSTATUS,
        CSR_MTVAL, CSR_MTVEC, MSTATUS_MIE,
    };
    use crate::cpu::CpuCore;
    use crate::mem::{MemoryMap, MemoryPort, RamRegion, RegionKind};
    use mivon_core::intern::Symbol;

    fn map() -> MemoryMap {
        let mut m = MemoryMap::new();
        // Kode di 0x0..0x100000 (program ELF/test di 0x100-0x700), data di
        // 0x8000_0000 (store/load — alamat memori konvensional bare-metal).
        m.add(
            RamRegion::new(
                Symbol::intern("code"),
                0x0,
                0x10_0000,
                RegionKind::Ram,
                false,
            )
            .unwrap(),
        )
        .unwrap();
        m.add(
            RamRegion::new(
                Symbol::intern("data"),
                0x8000_0000,
                0x10_0000,
                RegionKind::Ram,
                false,
            )
            .unwrap(),
        )
        .unwrap();
        m
    }

    /// Helper encoding RV32I.
    fn r(f7: u8, rs2: u8, rs1: u8, f3: u8, rd: u8, op: u32) -> u32 {
        ((f7 as u32) << 25)
            | ((rs2 as u32) << 20)
            | ((rs1 as u32) << 15)
            | ((f3 as u32) << 12)
            | ((rd as u32) << 7)
            | op
    }

    fn i(imm: i32, rs1: u8, f3: u8, rd: u8, op: u32) -> u32 {
        ((imm as u32 & 0xfff) << 20)
            | ((rs1 as u32) << 15)
            | ((f3 as u32) << 12)
            | ((rd as u32) << 7)
            | op
    }

    fn s(imm: i32, rs2: u8, rs1: u8, f3: u8, op: u32) -> u32 {
        let imm = imm as u32 & 0xfff;
        ((imm >> 5) << 25)
            | ((rs2 as u32) << 20)
            | ((rs1 as u32) << 15)
            | ((f3 as u32) << 12)
            | ((imm & 0x1f) << 7)
            | op
    }

    fn b(imm: i32, rs2: u8, rs1: u8, f3: u8, op: u32) -> u32 {
        let imm = imm as u32 & 0x1fff;
        ((imm >> 12) << 31)
            | (((imm >> 5) & 0x3f) << 25)
            | ((rs2 as u32) << 20)
            | ((rs1 as u32) << 15)
            | ((f3 as u32) << 12)
            | (((imm >> 1) & 0xf) << 8)
            | (((imm >> 11) & 1) << 7)
            | op
    }

    const ADDI: u32 = 0x13;
    const LUI: u32 = 0x37;
    const SW: u32 = 0x23;
    const LW: u32 = 0x03;
    const OP: u32 = 0x33;
    const JALR: u32 = 0x67;
    const BR: u32 = 0x63;
    const SYSTEM: u32 = 0x73;
    const CSRRW: u32 = 0x73;

    /// Encoding JAL: imm[20|10:1|11|19:12], rd.
    fn jal(imm: i32, rd: u8) -> u32 {
        let imm = imm as u32 & 0x1f_ffff;
        ((imm >> 20) & 1) << 31
            | (((imm >> 1) & 0x3ff) << 21)
            | (((imm >> 11) & 1) << 20)
            | (((imm >> 12) & 0xff) << 12)
            | ((rd as u32) << 7)
            | 0x6f
    }

    fn load_code(cpu: &mut Rv32Cpu, mem: &mut MemoryMap, base: u64, words: &[u32]) {
        cpu.set_pc(base);
        for (i, w) in words.iter().enumerate() {
            mem.write(base + (i as u64) * 4, 4, *w as u64).unwrap();
        }
    }

    fn run(cpu: &mut Rv32Cpu, mem: &mut MemoryMap, n: u64) {
        cpu.run_steps(n, mem).unwrap();
    }

    #[test]
    fn test_addi_lui_sw_lw() {
        let mut m = map();
        let mut cpu = Rv32Cpu::new();
        let code = [
            i(42, 0, 0, 5, ADDI),                    // t0 = 42
            (0x80000u32 << 12) | (10u32 << 7) | LUI, // a0 = 0x80000000
            s(0, 5, 10, 2, SW),                      // mem[a0] = t0
            i(0, 10, 2, 11, LW),                     // a1 = mem[a0]
            r(0, 5, 11, 0, 12, OP),                  // a2 = a1 + t0
        ];
        load_code(&mut cpu, &mut m, 0x100, &code);
        run(&mut cpu, &mut m, 5);
        assert_eq!(cpu.read_reg(5), 42);
        assert_eq!(cpu.read_reg(10), 0x8000_0000);
        assert_eq!(cpu.read_reg(11), 42);
        assert_eq!(cpu.read_reg(12), 84);
        assert_eq!(m.read(0x8000_0000, 4).unwrap(), 42);
    }

    #[test]
    fn test_branches() {
        let mut m = map();
        let mut cpu = Rv32Cpu::new();
        // t0=1, t1=2; beq t0,t1,+12 (skip); addi t2,zero,1; jal +8; addi t2,zero,2
        let code = [
            i(1, 0, 0, 5, ADDI), // t0 = 1
            i(2, 0, 0, 6, ADDI), // t1 = 2
            b(12, 6, 5, 0, BR),  // beq t0,t1,+12 → not taken
            i(1, 0, 0, 7, ADDI), // t2 = 1
            jal(8, 0),           // jal x0, +8 → skip t2=2
            i(2, 0, 0, 7, ADDI), // t2 = 2
            b(-8, 6, 5, 0, BR),  // beq t0,t1,-8 → not taken
        ];
        load_code(&mut cpu, &mut m, 0x100, &code);
        run(&mut cpu, &mut m, 6);
        assert_eq!(cpu.read_reg(7), 1, "beq tak diambil; jal lompat; t2=1");
        // BLT: t0=1 < t1=2 → diambil
        let mut cpu2 = Rv32Cpu::new();
        let code2 = [
            i(1, 0, 0, 5, ADDI), // t0=1
            i(2, 0, 0, 6, ADDI), // t1=2
            b(8, 6, 5, 4, BR),   // blt t0,t1,+8 → diambil
            i(9, 0, 0, 7, ADDI), // t2=9 (skip)
            i(5, 0, 0, 7, ADDI), // t2=5
        ];
        load_code(&mut cpu2, &mut m, 0x200, &code2);
        run(&mut cpu2, &mut m, 4);
        assert_eq!(cpu2.read_reg(7), 5);
    }

    #[test]
    fn test_jal_jalr_auipc() {
        let mut m = map();
        let mut cpu = Rv32Cpu::new();
        // auipc t0, 0 → t0 = pc; jalr ra, t0, 8 (call ke +8); addi t1,zero,1; addi t1,zero,2
        let base = 0x300u64;
        let code = [
            r(0, 0, 0, 0, 5, 0x17), // auipc t0, 0
            i(8, 5, 0, 1, JALR),    // jalr ra, t0, 8 → target = pc+8
            i(1, 0, 0, 6, ADDI),    // t1=1
            i(2, 0, 0, 6, ADDI),    // t1=2
        ];
        load_code(&mut cpu, &mut m, base, &code);
        run(&mut cpu, &mut m, 4);
        assert_eq!(cpu.read_reg(5), base, "auipc → pc");
        // jalr di base+4 → ra = pc+4 = base+8.
        assert_eq!(cpu.read_reg(1), base + 8, "ra = pc+4 dari jalr");
        assert_eq!(cpu.pc(), base + 16);
        assert_eq!(cpu.read_reg(6), 2, "jalr melompat ke +8 (instruksi ke-3)");
    }

    #[test]
    fn test_mul_div_rem() {
        let mut m = map();
        let mut cpu = Rv32Cpu::new();
        // t0 = -3 (0xFFFFFFFD), t1 = 7
        let code = [
            i(-3, 0, 0, 5, ADDI),
            i(7, 0, 0, 6, ADDI),
            r(1, 6, 5, 0, 7, OP), // t2 = t0 * t1 (low) = -21 = 0xFFFFFFEB
            r(1, 6, 5, 4, 8, OP), // t3 = t0 / t1 (div) = 0
            r(1, 6, 5, 6, 9, OP), // t4 = t0 % t1 (rem) = -3
        ];
        load_code(&mut cpu, &mut m, 0x400, &code);
        run(&mut cpu, &mut m, 5);
        assert_eq!(cpu.read_reg(7) as u32, 0xffff_ffeb);
        assert_eq!(cpu.read_reg(8), 0);
        assert_eq!(cpu.read_reg(9) as u32, 0xffff_fffd);
    }

    #[test]
    fn test_mulh_sign_extension() {
        // Gate klasik: kedua operand 0xFFFFFFFF (signed -1). Sebelumnya
        // `u32 as i64` zero-extends → (-1)² tidak valid & overflow i64 PANIC.
        // MULH(-1,-1) harus high = 0 (produk 64-bit = 1).
        let mut m = map();
        let mut cpu = Rv32Cpu::new();
        // t0=-1, t1=-1, t2=2
        let code = [
            i(-1, 0, 0, 5, ADDI),
            i(-1, 0, 0, 6, ADDI),
            r(1, 6, 5, 1, 7, OP),  // MULH t2 = t0*t1 (signed -1 * -1)
            r(1, 6, 5, 3, 8, OP),  // MULHU t3 = t0*t1 (unsigned 0xFFFFFFFF²)
            i(2, 0, 0, 9, ADDI),   // t4 = 2
            r(1, 9, 5, 2, 10, OP), // MULHSU t5 = t0(-1) * t4(2) = -2
        ];
        load_code(&mut cpu, &mut m, 0x420, &code);
        run(&mut cpu, &mut m, 6);
        // MULH(-1,-1): -1 * -1 = 1 → high 32-bit = 0
        assert_eq!(cpu.read_reg(7), 0, "MULH(-1,-1) high harus 0");
        // MULHU(0xFFFFFFFF, 0xFFFFFFFF): 0xFFFFFFFF² = 0xFFFFFFFE00000001 → high = 0xFFFFFFFE
        assert_eq!(cpu.read_reg(8) as u32, 0xffff_fffe, "MULHU high");
        // MULHSU(-1, 2) = -2 = 0xFFFFFFFFFFFFFFFE → high = 0xFFFFFFFF
        assert_eq!(cpu.read_reg(10) as u32, 0xffff_ffff, "MULHSU high");
    }

    #[test]
    fn test_div_by_zero() {
        let mut m = map();
        let mut cpu = Rv32Cpu::new();
        // t0=5, t1=0; div → -1; divu → 0xFFFFFFFF; rem → 5; remu → 5
        let code = [
            i(5, 0, 0, 5, ADDI),
            i(0, 0, 0, 6, ADDI),
            r(1, 6, 5, 4, 7, OP),  // DIV t2 = t0/t1
            r(1, 6, 5, 5, 8, OP),  // DIVU t3
            r(1, 6, 5, 6, 9, OP),  // REM t4
            r(1, 6, 5, 7, 10, OP), // REMU t5
        ];
        load_code(&mut cpu, &mut m, 0x500, &code);
        run(&mut cpu, &mut m, 6);
        assert_eq!(cpu.read_reg(7) as u32, 0xffff_ffff);
        assert_eq!(cpu.read_reg(8) as u32, 0xffff_ffff);
        assert_eq!(cpu.read_reg(9), 5);
        assert_eq!(cpu.read_reg(10), 5);
    }

    #[test]
    fn test_shifts() {
        let mut m = map();
        let mut cpu = Rv32Cpu::new();
        // t0 = 0x80000001 (lui 0x80000 + addi 1); slli → 2; srli → 0x40000000;
        // srai t0,31 → -1.
        let code = [
            (0x80000u32 << 12) | (5u32 << 7) | LUI, // t0 = 0x80000000
            i(1, 5, 0, 5, ADDI),                    // t0 = 0x80000001
            i(1, 5, 1, 6, ADDI),                    // slli t1,t0,1
            i(1, 5, 5, 7, ADDI),                    // srli t2,t0,1
            i(0x41f, 5, 5, 8, ADDI),                // srai t3,t0,31 (imm=0x400|31)
        ];
        let _ = OP;
        load_code(&mut cpu, &mut m, 0x600, &code);
        run(&mut cpu, &mut m, 5);
        assert_eq!(cpu.read_reg(6), 2);
        assert_eq!(cpu.read_reg(7), 0x4000_0000);
        assert_eq!(cpu.read_reg(8) as u32, 0xffff_ffff);
    }

    #[test]
    fn test_csr_roundtrip_and_mret() {
        let mut m = map();
        let mut cpu = Rv32Cpu::new();
        // a0 = 0x100; csrrw t0, mtvec, a0; csrr t1, mtvec (csrrs x0); csrrw t2, mtvec, x0
        let code = [
            i(0x100, 0, 0, 10, ADDI),  // a0 = 0x100
            i(0x305, 10, 1, 5, CSRRW), // csrrw t0, mtvec, a0
            i(0x305, 0, 2, 6, CSRRW),  // csrrs t1, mtvec, x0 → t1 = mtvec
            i(0x305, 0, 1, 7, CSRRW),  // csrrw t2, mtvec, x0
        ];
        load_code(&mut cpu, &mut m, 0x700, &code);
        run(&mut cpu, &mut m, 4);
        assert_eq!(cpu.read_reg(5), 0, "csrrw t0 membaca mtvec lama (0)");
        assert_eq!(cpu.read_reg(6), 0x100, "csrrs t1 membaca mtvec baru");
        assert_eq!(
            cpu.read_reg(7),
            0x100,
            "csrrw t2 membaca mtvec, lalu tulis 0"
        );
        assert_eq!(cpu.csr(CSR_MTVEC), Some(0));
    }

    #[test]
    fn test_ecall_trap_and_mret() {
        let mut m = map();
        let mut cpu = Rv32Cpu::new();
        // Handler di 0x700 (isi mret). ecall → trap → handler → mret.
        // (0x800 tak bisa di-encode imm ADDI 12-bit — 0x800 = -2048 sign-
        // extended — jadi pakai 0x700 yang masih dalam range positif.)
        let base = 0x1000u64;
        let handler = 0x700u64;
        let code = [
            i(0x700, 0, 0, 10, ADDI),  // a0 = 0x700
            i(0x305, 10, 1, 0, CSRRW), // csrrw x0, mtvec, a0
            i(0x300, 8, 5, 0, SYSTEM), // csrrwi x0, mstatus, 8 → MIE=1
            0x0000_0073,               // ecall
        ];
        load_code(&mut cpu, &mut m, base, &code);
        // Tulis handler (mret) di 0x700.
        m.write(handler, 4, 0x3020_0073u32 as u64).unwrap();
        run(&mut cpu, &mut m, 5);
        assert_eq!(cpu.csr(CSR_MCAUSE), Some(CAUSE_ECALL_M));
        assert_eq!(
            cpu.csr(CSR_MEPC),
            Some(base + 12),
            "mepc = pc instruksi ecall"
        );
        assert_eq!(
            cpu.pc(),
            base + 12,
            "mret kembali ke mepc (instruksi ecall)"
        );
        assert_eq!(
            cpu.csr(CSR_MSTATUS).unwrap() & MSTATUS_MIE as u64,
            MSTATUS_MIE as u64,
            "MIE dipulihkan oleh mret"
        );
    }

    #[test]
    fn test_load_fault_trap() {
        let mut m = map();
        let mut cpu = Rv32Cpu::new();
        // mtvec = 0x200 (mret di sana), lalu lw a0, 0(a1) dengan a1 = 0xDEAD0000 (unmapped)
        // a1 = 0xDEAD0000 via lui+addi:
        let code = [
            i(0x200, 0, 0, 10, ADDI),
            i(0x305, 10, 1, 0, CSRRW),
            (0xdead0u32 << 12) | (11u32 << 7) | LUI, // a1 = 0xDEAD0000
            i(0, 11, 2, 12, LW),                     // a2 = lw 0(a1) → fault
        ];
        load_code(&mut cpu, &mut m, 0x1000, &code);
        m.write(0x200, 4, 0x3020_0073u32 as u64).unwrap(); // mret di handler
        run(&mut cpu, &mut m, 5);
        assert_eq!(cpu.csr(CSR_MCAUSE), Some(CAUSE_LOAD_ACCESS_FAULT));
        assert_eq!(cpu.csr(CSR_MTVAL), Some(0xdead_0000));
    }

    #[test]
    fn test_illegal_instruction_trap() {
        let mut m = map();
        let mut cpu = Rv32Cpu::new();
        // 0xFFFFFFFF = instruksi ilegal; mtvec = 0x300 (mret).
        let code = [
            i(0x300, 0, 0, 10, ADDI),
            i(0x305, 10, 1, 0, CSRRW),
            0xffff_ffff,
        ];
        load_code(&mut cpu, &mut m, 0x1000, &code);
        m.write(0x300, 4, 0x3020_0073u32 as u64).unwrap();
        run(&mut cpu, &mut m, 4);
        assert_eq!(cpu.csr(CSR_MCAUSE), Some(CAUSE_ILLEGAL_INSTRUCTION));
        assert_eq!(cpu.csr(CSR_MTVAL), Some(0xffff_ffff));
    }

    #[test]
    fn test_external_interrupt() {
        let mut m = map();
        let mut cpu = Rv32Cpu::new();
        // mstatus.MIE=1 + mie.MSIE=1 via csrrwi (zimm 5-bit = 8), mtvec=0x500,
        // lalu raise irq 3 → trap mcause=0x80000003.
        let code = [
            i(0x500, 0, 0, 10, ADDI),  // a0 = 0x500 (mtvec)
            i(0x305, 10, 1, 0, CSRRW), // mtvec = a0
            i(0x300, 8, 5, 0, SYSTEM), // csrrwi x0, mstatus, 8 (MIE)
            i(0x304, 8, 5, 0, SYSTEM), // csrrwi x0, mie, 8 (MSIE)
        ];
        load_code(&mut cpu, &mut m, 0x1000, &code);
        m.write(0x500, 4, 0x3020_0073u32 as u64).unwrap(); // mret handler
        run(&mut cpu, &mut m, 4);
        assert_eq!(cpu.pc(), 0x1010);
        cpu.raise_interrupt(3, true);
        cpu.step(&mut m).unwrap();
        assert_eq!(cpu.csr(CSR_MCAUSE), Some(0x8000_0000 | 3));
        assert_eq!(cpu.csr(CSR_MEPC), Some(0x1010), "mepc = pc saat interrupt");
        assert_eq!(cpu.pc(), 0x500, "pc = mtvec (handler)");
        cpu.raise_interrupt(3, false);
    }

    #[test]
    fn test_x0_always_zero() {
        let mut m = map();
        let mut cpu = Rv32Cpu::new();
        // coba tulis x0: lui x0, 0x12345 → x0 tetap 0
        let code = [(0x12345u32 << 12) | LUI];
        load_code(&mut cpu, &mut m, 0x1000, &code);
        run(&mut cpu, &mut m, 1);
        assert_eq!(cpu.read_reg(0), 0);
        assert_eq!(cpu.read_reg(32 - 32), 0); // idx 0
    }

    #[test]
    fn test_fetch_fault_traps() {
        let mut m = map();
        let mut cpu = Rv32Cpu::new();
        cpu.set_pc(0x0f00_0000); // unmapped
        cpu.step(&mut m).unwrap();
        assert_eq!(cpu.csr(CSR_MCAUSE), Some(CAUSE_INST_ACCESS_FAULT));
        assert_eq!(cpu.csr(CSR_MTVAL), Some(0x0f00_0000));
    }

    // ── Integrasi: ELF program penuh (loader + mem + cpu) ──

    fn make_elf(entry: u64, vaddr: u64, payload: &[u8]) -> Vec<u8> {
        let mut d = vec![0u8; 64 + 56];
        d[0..4].copy_from_slice(&[0x7f, b'E', b'L', b'F']);
        d[4] = 2; // ELF64
        d[5] = 1; // LE
        d[6] = 1;
        d[18..20].copy_from_slice(&243u16.to_le_bytes()); // RISC-V
        d[24..32].copy_from_slice(&entry.to_le_bytes());
        d[32..40].copy_from_slice(&64u64.to_le_bytes());
        d[54..56].copy_from_slice(&56u16.to_le_bytes());
        d[56..58].copy_from_slice(&1u16.to_le_bytes());
        let po = 64usize;
        d[po..po + 4].copy_from_slice(&1u32.to_le_bytes()); // PT_LOAD
        d[po + 8..po + 16].copy_from_slice(&(64u64 + 56).to_le_bytes());
        d[po + 16..po + 24].copy_from_slice(&vaddr.to_le_bytes());
        d[po + 32..po + 40].copy_from_slice(&(payload.len() as u64).to_le_bytes());
        d[po + 40..po + 48].copy_from_slice(&(payload.len() as u64).to_le_bytes());
        d.extend_from_slice(payload);
        d
    }

    fn code_bytes(words: &[u32]) -> Vec<u8> {
        let mut v = Vec::with_capacity(words.len() * 4);
        for w in words {
            v.extend_from_slice(&w.to_le_bytes());
        }
        v
    }

    #[test]
    fn test_run_elf_program_end_to_end() {
        // Program: t0=42; a0=0x80000000; sw t0,0(a0); lw a1,0(a0); a2=a1+t0; ebreak
        let code = [
            i(42, 0, 0, 5, ADDI),
            (0x80000u32 << 12) | (10u32 << 7) | LUI,
            s(0, 5, 10, 2, SW),
            i(0, 10, 2, 11, LW),
            r(0, 5, 11, 0, 12, OP),
            0x0010_0073, // ebreak
        ];
        let mut m = map();
        let elf = make_elf(0x8000_0000, 0x8000_0000, &code_bytes(&code));
        let entry = crate::elf::load_elf(&elf, &mut m).expect("load elf");
        assert_eq!(entry, 0x8000_0000);

        let mut cpu = Rv32Cpu::new();
        cpu.set_pc(entry);
        let done = cpu.run_steps(6, &mut m).unwrap();
        assert_eq!(done, 6);
        assert_eq!(cpu.read_reg(12), 84, "a2 = a1 + t0");
        assert_eq!(cpu.read_reg(11), 42, "a1 = lw");
        assert_eq!(m.read(0x8000_0000, 4).unwrap(), 42);
        assert_eq!(cpu.csr(CSR_MCAUSE), Some(CAUSE_BREAKPOINT), "ebreak");
        assert_eq!(cpu.csr(CSR_MEPC), Some(0x8000_0014), "mepc = pc ebreak");
        assert_eq!(cpu.cycles(), 6);
    }

    #[test]
    fn test_snapshot_roundtrip_and_version() {
        let mut cpu = Rv32Cpu::new();
        cpu.set_pc(0x8000_0000);
        cpu.regs[5] = 0xdead_beef;
        cpu.mtvec = 0x100;
        cpu.mie = 0x888;
        cpu.cycles = 77;
        let blob = cpu.snapshot().unwrap();

        let mut b = Rv32Cpu::new();
        b.restore(&blob).unwrap();
        assert_eq!(b.regs[5], 0xdead_beef);
        assert_eq!(b.pc(), 0x8000_0000);
        assert_eq!(b.mtvec, 0x100);
        assert_eq!(b.mie, 0x888);
        assert_eq!(b.cycles(), 77);

        // Versi salah → error DAN state tidak berubah (baca penuh dulu).
        b.regs[5] = 1;
        let mut bad = blob.clone();
        bad[0] = 99;
        assert!(b.restore(&bad).is_err());
        assert_eq!(b.regs[5], 1, "gagal restore = state utuh");

        // Blob terpotong → error (bukan panic).
        assert!(b.restore(&blob[..blob.len() - 4]).is_err());
    }
}
