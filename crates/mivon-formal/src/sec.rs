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


#[path = "sec_model_check.rs"]
mod sec_model_check;

#[path = "sec_extract_eval.rs"]
mod sec_extract_eval;
