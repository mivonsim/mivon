//! sext, Decoded/Instr enums, decode() untuk Rv64Cpu (XLEN=64).

pub(crate) fn sext(v: u64, bits: u32) -> i64 {
    let shift = 64 - bits;
    ((v << shift) as i64) >> shift
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Decoded {
    Instr(Instr),
    Ecall,
    Ebreak,
    Mret,
    Sret,
    Illegal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Instr {
    Lui {
        rd: u8,
        imm: u64,
    },
    Auipc {
        rd: u8,
        imm: u64,
    },
    Jal {
        rd: u8,
        imm: i64,
    },
    Jalr {
        rd: u8,
        rs1: u8,
        imm: i64,
    },
    Branch {
        op: u8,
        rs1: u8,
        rs2: u8,
        imm: i64,
    },
    Load {
        op: u8,
        rd: u8,
        rs1: u8,
        imm: i64,
    },
    Store {
        op: u8,
        rs1: u8,
        rs2: u8,
        imm: i64,
    },
    OpImm {
        op: u8,
        rd: u8,
        rs1: u8,
        imm: i64,
    },
    Op {
        op: u16,
        rd: u8,
        rs1: u8,
        rs2: u8,
    },
    Fence,
    FenceI, // FENCE.I (funct3=001, opcode 0x0F)
    Amo {
        op: u8,
        rd: u8,
        rs1: u8,
        rs2: u8,
    },
    Csr {
        op: u8,
        rd: u8,
        rs1: u8,
        csr: u64,
        zimm: u64,
    },
    C(u16), // compressed instruction (C extension), decoded inline at execute
}

/// Dekode instruksi 32-bit menjadi `Decoded` (XLEN=64).
pub(crate) fn decode(raw: u32) -> Decoded {
    // C extension: compressed 16-bit instruction bila bits[1:0] != 11.
    if (raw & 3) != 3 {
        return Decoded::Instr(Instr::C((raw & 0xffff) as u16));
    }
    let opcode = raw & 0x7f;
    let rd = ((raw >> 7) & 0x1f) as u8;
    let funct3 = ((raw >> 12) & 0x7) as u8;
    let rs1 = ((raw >> 15) & 0x1f) as u8;
    let rs2 = ((raw >> 20) & 0x1f) as u8;
    let funct7 = (raw >> 25) as u8;
    match opcode {
        0x37 => Decoded::Instr(Instr::Lui {
            rd,
            imm: ((raw >> 12) as u64) << 12,
        }),
        0x17 => Decoded::Instr(Instr::Auipc {
            rd,
            imm: ((raw >> 12) as u64) << 12,
        }),
        0x6f => {
            let imm = ((raw >> 31) & 1) << 20
                | ((raw >> 12) & 0xff) << 12
                | ((raw >> 20) & 1) << 11
                | ((raw >> 21) & 0x3ff) << 1;
            Decoded::Instr(Instr::Jal {
                rd,
                imm: sext(imm as u64, 21),
            })
        }
        0x67 => {
            let imm = raw >> 20;
            Decoded::Instr(Instr::Jalr {
                rd,
                rs1,
                imm: sext(imm as u64, 12),
            })
        }
        0x63 => {
            let imm = ((raw >> 31) & 1) << 12
                | ((raw >> 7) & 1) << 11
                | ((raw >> 25) & 0x3f) << 5
                | ((raw >> 8) & 0xf) << 1;
            Decoded::Instr(Instr::Branch {
                op: funct3,
                rs1,
                rs2,
                imm: sext(imm as u64, 13),
            })
        }
        0x03 => {
            let imm = raw >> 20;
            Decoded::Instr(Instr::Load {
                op: funct3,
                rd,
                rs1,
                imm: sext(imm as u64, 12),
            })
        }
        0x23 => {
            let imm = ((raw >> 25) & 0x7f) << 5 | ((raw >> 7) & 0x1f);
            Decoded::Instr(Instr::Store {
                op: funct3,
                rs1,
                rs2,
                imm: sext(imm as u64, 12),
            })
        }
        0x13 => {
            let imm = raw >> 20;
            Decoded::Instr(Instr::OpImm {
                op: funct3,
                rd,
                rs1,
                imm: sext(imm as u64, 12),
            })
        }
        0x33 => Decoded::Instr(Instr::Op {
            op: (funct3 as u16) | ((funct7 as u16) << 3),
            rd,
            rs1,
            rs2,
        }),
        0x0f => {
            // FENCE (funct3=000) / FENCE.I (funct3=001)
            if funct3 == 1 {
                Decoded::Instr(Instr::FenceI)
            } else {
                Decoded::Instr(Instr::Fence)
            }
        }
        0x2f => {
            // AMO atomic: funct3 | rs2 | rs1 | rd | opcode 0x2F
            Decoded::Instr(Instr::Amo {
                op: funct3,
                rd,
                rs1,
                rs2,
            })
        }
        0x73 => {
            if raw == 0x0000_0073 {
                Decoded::Ecall
            } else if raw == 0x0010_0073 {
                Decoded::Ebreak
            } else if raw == 0x3020_0073 {
                Decoded::Mret
            } else if raw == 0x1020_0073 {
                Decoded::Sret
            } else {
                let csr = (raw >> 20) as u64;
                let zimm = rs1 as u64;
                Decoded::Instr(Instr::Csr {
                    op: funct3,
                    rd,
                    rs1,
                    csr,
                    zimm,
                })
            }
        }
        _ => Decoded::Illegal,
    }
}
