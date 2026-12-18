//! Arsitektur ASIC (SYNTHESIS.md §12, phase 7).
//!
//! Back-end ASIC: boolean → pohon sel 2-input (NAND2/NOR2/INV/AOI/OAI/MUX/DFF)
//! turunan dari Liberty `.lib`. MVP phase 7: arsitektur 2-input gate tanpa
//! carry chain (adder direduce jadi ripple via gate 2-input), LUT cut dengan
//! K=2 (LUT1/LUT2 = gate 1/2 input). `arch_for("asic")` mengembalikan `Some`
//! sehingga `--preset asic --lib <lib>` tidak lagi error "belum punya back-end".

use crate::arch::TechArch;

/// Arsitektur ASIC (cell library berbasis Liberty).
#[derive(Debug, Clone, Copy)]
pub struct AsicArch;

impl TechArch for AsicArch {
    fn name(&self) -> &'static str {
        "asic"
    }

    /// ASIC gate = 2 input (NAND2/NOR2/AOI/OAI/MUX adalah fungsi 2-3 input;
    /// LUT cut K=2 mendekati pohon sel 2-input).
    fn lut_inputs(&self) -> usize {
        2
    }

    /// ASIC tidak punya CARRY4 bawaan — adadirilis sebagai ripple gate.
    fn has_carry_chain(&self) -> bool {
        false
    }

    fn lut_cell_name(&self, inputs: usize) -> String {
        match inputs.clamp(1, 2) {
            1 => "INV".into(),
            _ => "NAND2".into(),
        }
    }

    fn carry_cell_name(&self) -> Option<String> {
        None
    }

    fn ff_cell_name(&self) -> String {
        "DFF".into()
    }

    fn lut_area(&self) -> f64 {
        1.0
    }

    fn carry_area(&self) -> f64 {
        1.0
    }

    fn ff_area(&self) -> f64 {
        1.5
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asic_arch_no_carry_k2() {
        let a = AsicArch;
        assert_eq!(a.name(), "asic");
        assert_eq!(a.lut_inputs(), 2);
        assert!(!a.has_carry_chain());
        assert_eq!(a.lut_cell_name(2), "NAND2");
        assert_eq!(a.carry_cell_name(), None);
    }
}
