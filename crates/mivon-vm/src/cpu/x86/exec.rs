//! Dispatch loop & prefix handling (`exec_one`) untuk X86Cpu.
//! Detail eksekusi opcode ada di `ops.rs`; satu langkah CPU di `step.rs`.

use crate::cpu::CpuFault;
use crate::mem::MemoryPort;
use super::X86Cpu;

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
}
