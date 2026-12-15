//! Akses register umum & FLAGS untuk X86Cpu.

use super::X86Cpu;

/// Flag FLAGS (bit positions real mode).
pub const FLAG_CF: u16 = 1 << 0;
pub const FLAG_PF: u16 = 1 << 2;
pub const FLAG_AF: u16 = 1 << 4;
pub const FLAG_ZF: u16 = 1 << 6;
pub const FLAG_SF: u16 = 1 << 7;
pub const FLAG_TF: u16 = 1 << 8;
pub const FLAG_IF: u16 = 1 << 9;
pub const FLAG_DF: u16 = 1 << 10;
pub const FLAG_OF: u16 = 1 << 11;

// ── Akses register 8-bit. ──
// Indeks 0-3: AL,CL,DL,BL = low byte gpr[0..3].
// Indeks 4-7: AH,CH,DH,BH = high byte gpr[0..3].
// Indeks 8-15: R8B..R15B = low byte gpr[8..15] (REX.B).
impl X86Cpu {
    #[inline]
    pub fn r8(&self, i: usize) -> u8 {
        if i < 4 {
            (self.gpr[i] & 0xff) as u8
        } else if i < 8 {
            ((self.gpr[i - 4] >> 8) & 0xff) as u8
        } else {
            (self.gpr[i] & 0xff) as u8
        }
    }
    #[inline]
    pub fn r8h(&self, i: usize) -> u8 {
        self.r8(i + 4)
    }
    #[inline]
    pub fn r8_set(&mut self, i: usize, v: u8) {
        if i < 4 {
            self.gpr[i] = (self.gpr[i] & !0xff) | v as u64;
        } else if i < 8 {
            self.gpr[i - 4] = (self.gpr[i - 4] & !0xff00) | ((v as u64) << 8);
        } else {
            self.gpr[i] = (self.gpr[i] & !0xff) | v as u64;
        }
    }
    #[inline]
    pub fn r8h_set(&mut self, i: usize, v: u8) {
        self.r8_set(i + 4, v);
    }
    #[inline]
    pub fn r16(&self, i: usize) -> u16 {
        (self.gpr[i] & 0xffff) as u16
    }
    #[inline]
    pub fn r16_set(&mut self, i: usize, v: u16) {
        self.gpr[i] = (self.gpr[i] & !0xffff) | v as u64;
    }
    #[inline]
    pub fn r32(&self, i: usize) -> u32 {
        self.gpr[i] as u32
    }
    #[inline]
    pub fn r32_set(&mut self, i: usize, v: u32) {
        self.gpr[i] = (self.gpr[i] & !0xffff_ffff) | v as u64;
    }
    /// Akses register 64-bit penuh (REX.W + indeks 0-15).
    #[inline]
    pub fn r64(&self, i: usize) -> u64 {
        self.gpr[i]
    }
    #[inline]
    pub fn r64_set(&mut self, i: usize, v: u64) {
        self.gpr[i] = v;
    }

    /// Register indeks dengan koreksi REX.R (reg field, bit 2 → +8).
    #[inline]
    pub(crate) fn rex_reg(&self, r: usize) -> usize {
        r + if self.rex & 0x4 != 0 { 8 } else { 0 }
    }
    /// Register indeks dengan koreksi REX.B (rm field / base, bit 0 → +8).
    #[inline]
    pub(crate) fn rex_rm(&self, rm: usize) -> usize {
        rm + if self.rex & 0x1 != 0 { 8 } else { 0 }
    }

    // ── Akses register khusus (SP=4, CX=1, SI=6, DI=7) ──
    #[inline]
    pub fn sp(&self) -> u16 {
        self.r16(4)
    }
    #[inline]
    pub fn sp_set(&mut self, v: u16) {
        self.r16_set(4, v);
    }
    #[inline]
    pub fn cx(&self) -> u16 {
        self.r16(1)
    }
    #[inline]
    pub fn cx_set(&mut self, v: u16) {
        self.r16_set(1, v);
    }
    #[inline]
    pub fn si(&self) -> u16 {
        self.r16(6)
    }
    #[inline]
    pub fn si_set(&mut self, v: u16) {
        self.r16_set(6, v);
    }
    #[inline]
    pub fn di(&self) -> u16 {
        self.r16(7)
    }
    #[inline]
    pub fn di_set(&mut self, v: u16) {
        self.r16_set(7, v);
    }
    /// DL (low byte DX) — nomor drive BIOS.
    #[inline]
    pub fn dl(&self) -> u8 {
        self.r8(2)
    }
    #[inline]
    pub fn dl_set(&mut self, v: u8) {
        self.r8_set(2, v);
    }

    // ── FLAGS ──
    #[inline]
    pub(crate) fn set_flag(&mut self, bit: u16, v: bool) {
        if v {
            self.flags |= bit;
        } else {
            self.flags &= !bit;
        }
    }
    #[inline]
    pub(crate) fn flag(&self, bit: u16) -> bool {
        self.flags & bit != 0
    }
    #[inline]
    pub fn cf(&self) -> bool {
        self.flag(FLAG_CF)
    }

    /// Set flag aritmatika/logika untuk hasil 16-bit.
    #[allow(dead_code)]
    pub(crate) fn set_arith16(
        &mut self,
        result: u16,
        carry: bool,
        overflow: bool,
        input: u16,
        operand: u16,
    ) {
        self.r16_set(0, result); // GPR[0]=AX dipakai sementara oleh pemanggil
        let _ = (input, operand);
        self.set_flag(FLAG_CF, carry);
        self.set_flag(FLAG_OF, overflow);
        self.set_flag(FLAG_ZF, result == 0);
        self.set_flag(FLAG_SF, result & 0x8000 != 0);
        self.set_flag(FLAG_PF, (result as u8).count_ones().is_multiple_of(2));
    }

    /// Set flag hasil logika (CF/OF di-clear) 16-bit.
    #[allow(dead_code)]
    pub(crate) fn set_logic16(&mut self, result: u16) {
        self.set_flag(FLAG_CF, false);
        self.set_flag(FLAG_OF, false);
        self.set_flag(FLAG_ZF, result == 0);
        self.set_flag(FLAG_SF, result & 0x8000 != 0);
        self.set_flag(FLAG_PF, (result as u8).count_ones().is_multiple_of(2));
    }

    /// Set flag aritmatika 32-bit (prefix 66).
    #[allow(dead_code)]
    pub(crate) fn set_arith32(&mut self, result: u32, carry: bool, overflow: bool) {
        self.set_flag(FLAG_CF, carry);
        self.set_flag(FLAG_OF, overflow);
        self.set_flag(FLAG_ZF, result == 0);
        self.set_flag(FLAG_SF, result & 0x8000_0000 != 0);
        self.set_flag(FLAG_PF, (result as u8).count_ones().is_multiple_of(2));
    }
}
