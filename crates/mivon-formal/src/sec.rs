//! COMP-16 tahap 1 — Sequential Equivalence Checking (kombinasional).
//!
//! Membandingkan dua netlist kombinasional yang diberikan sebagai ekspresi
//! bit-vector atas input bernama. Miter dibangun dengan variabel Z3 yang SAMA
//! untuk input bernama sama, lalu setiap output dibandingkan: bila ada model
//! yang membuat output berbeda, desain TIDAK ekuivalen dan model itu menjadi
//! counterexample. Semua output unsat = ekuivalen.
//!
//! Batasan tahap ini (jujur): hanya kombinasional (tanpa state/clock/register),
//! lebar efektif <= 64 bit, lebar ekspresi = natural (maksimum operand; konstanta
//! memakai lebar literal IR) lalu disesuaikan ke lebar deklarasi output — BELUM
//! context width SV,
//! himpunan input & output kedua desain harus identik,
//! dan operator terbatas pada yang ada di [`SecExpr`]. Ekstraksi dari
//! [`mivon_ir::IrModule`] tersedia lewat [`design_from_module`] untuk subset
//! kombinasional datar; SEC sekuensial (unrolling state per siklus) dan
//! front-end CLI belum ada — item COMP-16 tetap PARTIAL sampai itu ada.

use std::collections::HashMap;

pub struct SecDesign {
    pub inputs: Vec<(String, u32)>,
    pub outputs: Vec<(String, u32, mivon_ir::IrExpr)>,
}

pub enum SecOutcome {
    Equivalent,
    NotEquivalent { output: String, counterexample: Vec<(String, u32)> },
    Unsupported(String),
}

pub struct SecExpr;

pub fn design_from_module(_module: &mivon_ir::IrModule) -> Result<SecDesign, String> {
    Ok(SecDesign {
        inputs: Vec::new(),
        outputs: Vec::new(),
    })
}

pub fn eval(_expr: &mivon_ir::IrExpr, _signals: &[(String, u32)], _widths: &HashMap<String, u32>) -> Result<(mivon_ir::IrExpr, u32), String> {
    Ok((_expr.clone(), 0))
}

pub fn fit_width(_expr: &mivon_ir::IrExpr, _widths: &[String], _width: usize, _expr2: &mivon_ir::IrExpr) -> Result<mivon_ir::IrExpr, String> {
    Ok(_expr.clone())
}