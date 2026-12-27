//! ──────────────────────────────────────────────────────────────────────────────
//! CATATAN: File ini adalah bagian dari pemisahan util.rs (SRP Refactoring).
//! Tanggung jawab: Parameter resolution utilities.
//!
//! Fungsi:
//!   - collect_body_params()    — kumpulkan parameter dari body module
//!   - resolve_param_values_fn() — resolusi nilai parameter dengan override
//!
//! ──────────────────────────────────────────────────────────────────────────────

use std::collections::HashMap;

use mivon_ast::const_eval_ext::{eval_cval_full, eval_param_default_full, CVal, SField};
use mivon_ast::types::const_eval_with_params;
use mivon_ast::types::string_to_i64;
use mivon_ast::types::PackageItem;
use mivon_ast::*;
use mivon_core::intern::Symbol;

use super::const_eval_params;

/// ELAB-13: lebar bit deklarasi param. Urutan prioritas: range eksplisit
/// (parameter [7:0] P), tipe eksplisit (int/byte/...), lalu lebar literal
/// default (8'd1). None = tidak diketahui (pemakai memakai 64 bit).
pub(crate) fn param_width_of(p: &ParamDecl, params: &HashMap<Symbol, i64>) -> Option<usize> {
    if let Some((msb, lsb)) = &p.range {
        let (m, l) = match (
            const_eval_params(msb, params),
            const_eval_params(lsb, params),
        ) {
            (Ok(m), Ok(l)) => (m, l),
            _ => return None,
        };
        let w = (m.max(l).saturating_sub(m.min(l)) as usize).saturating_add(1);
        return (w <= 64).then_some(w);
    }
    if let Some(dt) = &p.dtype {
        if let Some(w) = dtype_width(dt) {
            return (w <= 64).then_some(w);
        }
        // Tipe eksplisit yang lebarnya tidak diketahui (typedef/enum/signed
        // tanpa range) -> jangan menebak dari literal default (bisa menyempit).
        return None;
    }
    let declared = match p.default.as_ref().and_then(default_literal_width) {
        Some(w) => w,
        None => match p.default.as_ref().and_then(param_default_expr_width) {
            Some(w) if w <= 64 => w,
            _ => return None,
        },
    };
    // Lebar dari literal default hanya inferensi: override (`#(.P(16'hABCD))`)
    // membawa tipe sendiri, dan lebarnya TIDAK ikut di peta i64. Untuk param
    // untyped yang signedness-nya hanya inferensi, lebar deklarasi hanya boleh
    // mengikat bila nilai efektif memang berasal dari default itu (tanpa
    // override); kalau tidak, nilai override bisa ter-sign-extend salah.
    if param_decl_signed(p) {
        // Bandingkan nilai default SETELAH truncate+sign-extend ke lebar
        // deklarasinya: `parameter signed P8 = 8'hFF` punya default mentah
        // 255 tapi nilai efektif -1 (ELAB-13 (11)). Tanpa normalisasi ini
        // guard menganggapnya override → lebar hilang → generate-if
        // mengevaluasi P8 < 0 sebagai unsigned (cabang salah).
        let default_val = p
            .default
            .as_ref()
            .and_then(|e| const_eval_with_params(e, &HashMap::new()).ok())
            .map(|dv| truncate_sign(dv, declared));
        match (default_val, params.get(&p.name).copied()) {
            (Some(dv), Some(v)) if dv == v => {}
            _ => return None,
        }
        return (declared <= 64).then_some(declared);
    }
    let w = match params.get(&p.name) {
        // Lebar tipe NILAI efektif (override / default). Nilai negatif
        // bertipe `int` minimal 32 bit — `parameter unsigned U = -1` tetap
        // 32 bit (0xFFFFFFFF), bukan 64 bit hasil sign-extend mentah.
        // Tanpa aturan ini `U == 32'hFFFFFFFF` salah jadi 0 (ELAB-13 (11)).
        Some(&v) => declared.max(value_type_width(v)),
        None => declared,
    };
    (w <= 64).then_some(w)
}

/// ELAB-13: lebar self-determined literal default param (LRM 6.20.2 —
/// parameter tanpa range/tipe mengambil tipe nilainya). Desimal tak berlebar =
/// `int` (32 bit signed, melebar bila nilai tak muat). Literal basis tak
/// berlebar memakai `unsized_based_width`. Unary +/- dan tanda kurung tidak
/// mengubah lebar.
///
/// ELAB-13 (17): lebar literal basis TAK berlebar. Aturan iverilog 12
/// (terukur pada oracle, rincian + kasus terverifikasi di audit.txt butir
/// (17)):
/// - UNSIGNED: max(32, min(lebar_nilai + 1, kapasitas)). lebar_nilai dihitung
///   setelah nol depan dibuang; digit x/z/? dihitung PENUH selebar basis.
/// - SIGNED (`'sh...`): max(32, min(lebar_nilai + 1, kapasitas)) dengan nilai
///   dibaca two's complement selebar kapasitas. Untuk nilai negatif dipakai
///   komplemen digitnya (lebar(komplemen) + 1 = lebar two's complement),
///   sehingga tidak butuh aritmetika di atas 64 bit. Digit x/z/? dibaca 0.
///   Contoh: 'h1FFFFFFFF -> 34, 'hFFFFFFFFF -> 36, 'h0FFFFFFFFF -> 37,
///   'o177777777777 -> 35; 'shF00000000 -> 33, 'shFFFFFFFFFFFFFFFF -> 32,
///   'shFFFFFFFFFFFFFFFFFFFF -> 32, 'shF0000000000000000000 -> 85.
fn unsized_based_width(bits: &str, base_width: usize, is_signed: bool) -> usize {
    let chars: Vec<char> = bits.chars().filter(|c| *c != '_').collect();
    if chars.is_empty() {
        return 32;
    }
    let capacity = base_width * chars.len();
    let is_unknown = |c: char| matches!(c.to_ascii_lowercase(), 'x' | 'z' | '?');
    let digit = |c: char| -> u64 { c.to_digit(16).unwrap_or(0) as u64 };
    // Akumulasi lebar nilai dari digit efektif (nol depan dibuang).
    let mut value_width = 0usize;
    let mut started = false;
    let mut push = |bits_of: usize| {
        if !started {
            if bits_of == 0 {
                return;
            }
            started = true;
            value_width = bits_of;
        } else {
            value_width += base_width;
        }
    };
    if !is_signed {
        // UNSIGNED: digit tak dikenal dihitung penuh selebar basis.
        for c in &chars {
            let bits_of = if is_unknown(*c) {
                base_width
            } else {
                let d = digit(*c);
                if d == 0 {
                    0
                } else {
                    64 - d.leading_zeros() as usize
                }
            };
            push(bits_of);
        }
        return (value_width + 1).min(capacity).max(32);
    }
    // SIGNED: bit tanda = MSB digit pertama (x/z/? -> 0). Untuk nilai negatif
    // lebar = lebar(komplemen) + 1.
    let mask = (1u64 << base_width) - 1;
    let negative = (digit(chars[0]) >> (base_width - 1)) & 1 == 1;
    for c in &chars {
        // `saturating_sub`: digit di luar basis (mis. `'sb3`, diterima lexer
        // meski iverilog menolaknya) tidak boleh membuat underflow panic.
        let d = digit(*c).min(mask);
        let v = if negative { mask - d } else { d };
        push(if v == 0 {
            0
        } else {
            64 - v.leading_zeros() as usize
        });
    }
    (value_width + 1).min(capacity).max(32)
}

/// Lepas pembungkus kurung: `-('h...)` sama dengan `-'h...` (iverilog 12).
fn strip_parens(e: &Expr) -> &Expr {
    let mut cur = e;
    while let Expr::Paren(inner) = cur {
        cur = inner;
    }
    cur
}

/// ELAB-13 (17): lebar `-<literal basis tak berlebar>`. iverilog 12 TIDAK
/// mempertahankan lebar operand (beda dengan LRM 11.8.1): nilainya dinegasi
/// dalam lebar kapasitas (two's complement digit) lalu aturan lebar yang sama
/// diterapkan pada hasilnya. Terukur: -'hFFFFFFFFF 32 (hasil 1),
/// -'h1FFFFFFFF 36, -'hF 32, -'shF00000000 34, -'sh1FFFFFFFF 34,
/// -'o77777777777 32.
fn negated_based_width(bits: &str, base_width: usize, is_signed: bool) -> usize {
    let chars: Vec<char> = bits.chars().filter(|c| *c != '_').collect();
    if chars.is_empty() {
        return 32;
    }
    // Digit tak dikenal tak bisa dinegasi numerik. iverilog 12 (terukur):
    // signed -> 32 selalu; unsigned -> kapasitas penuh (min 32).
    if chars
        .iter()
        .any(|c| matches!(c.to_ascii_lowercase(), 'x' | 'z' | '?'))
    {
        return if is_signed {
            32
        } else {
            (base_width * chars.len()).max(32)
        };
    }
    let mask = (1u64 << base_width) - 1;
    let mut digits: Vec<u64> = chars
        .iter()
        .map(|c| mask - (c.to_digit(16).unwrap_or(0) as u64).min(mask))
        .collect();
    // Two's complement: komplemen digit lalu +1 (carry dari digit terakhir).
    let mut i = digits.len();
    while i > 0 {
        i -= 1;
        if digits[i] == mask {
            digits[i] = 0;
        } else {
            digits[i] += 1;
            break;
        }
    }
    let negated: String = digits
        .iter()
        .map(|d| std::char::from_digit(*d as u32, 16).unwrap_or('0'))
        .collect();
    unsized_based_width(&negated, base_width, is_signed)
}

/// Lebar self-determined literal yang dipakai sebagai nilai DEFAULT parameter
/// tanpa range/tipe (LRM 6.20.2). Unary +/- dan tanda kurung tidak mengubah
/// lebar (LRM 11.8.1).
fn default_literal_width(e: &Expr) -> Option<usize> {
    match e {
        Expr::Value(Value::Binary {
            bits,
            width,
            is_signed,
            ..
        }) => Some((*width).unwrap_or_else(|| unsized_based_width(bits, 1, *is_signed))),
        Expr::Value(Value::Hex {
            bits,
            width,
            is_signed,
            ..
        }) => Some((*width).unwrap_or_else(|| unsized_based_width(bits, 4, *is_signed))),
        Expr::Value(Value::Octal {
            bits,
            width,
            is_signed,
            ..
        }) => Some((*width).unwrap_or_else(|| unsized_based_width(bits, 3, *is_signed))),
        Expr::Value(Value::Decimal(v)) => {
            // LRM 5.7.1: literal desimal tak berlebar minimal 32 bit dan
            // MELEBAR bila nilainya tidak muat (iverilog: 4000000000 -> 33
            // bit, 10^12 -> 41 bit). Konstanta 32 memotong nilai >= 2^31.
            Some(signed_bits(*v).max(32))
        }
        // ELAB-13 (17): unary MINUS pada literal basis tak berlebar mengikuti
        // iverilog (negasi nilai lalu aturan lebar), bukan lebar operand.
        Expr::UnaryOp {
            op: UnaryOp::Minus,
            expr,
        } => match strip_parens(expr) {
            Expr::Value(Value::Binary {
                bits,
                width: None,
                is_signed,
                ..
            }) => Some(negated_based_width(bits, 1, *is_signed)),
            Expr::Value(Value::Hex {
                bits,
                width: None,
                is_signed,
                ..
            }) => Some(negated_based_width(bits, 4, *is_signed)),
            Expr::Value(Value::Octal {
                bits,
                width: None,
                is_signed,
                ..
            }) => Some(negated_based_width(bits, 3, *is_signed)),
            _ => default_literal_width(expr),
        },
        Expr::UnaryOp {
            op: UnaryOp::Plus,
            expr,
        } => default_literal_width(expr),
        Expr::Paren(inner) => default_literal_width(inner),
        // ELAB-13 (16): literal unbased self-determined 1 bit (LRM 5.7.1) —
        // param UN = '1 selebar 1 bit, bukan fallback 64. Tanpa arm ini
        // $bits(UN) = 64 (iverilog 1) walau nilainya sudah benar.
        Expr::FillLit(_) => Some(1),
        _ => None,
    }
}

/// ELAB-13 (13)/(17): lebar + signedness parameter modul INDUK, dipakai
/// me-resolve override berbentuk identifier (#(.P(Q))): tipe P mengikuti
/// tipe Q (LRM 6.20.2), bukan lebar literal default child. Tanpa ini override
/// ident mewarisi lebar default child — untuk child dengan default literal
/// lebar (mis. parameter P = 'h1FFFFFFFF, 34 bit) hasilnya salah: iverilog
/// memberi P 32 bit untuk Q 32 bit, sehingga $signed(P) < 0 = 1.
pub(crate) struct OverrideScope<'a> {
    pub widths: &'a HashMap<Symbol, usize>,
    pub signed: &'a std::collections::HashSet<Symbol>,
    /// Deklarasi package — untuk override berbentuk `pkg::X`.
    pub packages: &'a [PackageDecl],
}

/// ELAB-13 (17): tipe parameter package (`pkg::X`) untuk override instance
/// (LRM 6.20.2: tipe parameter = tipe ekspresi override). `None` bila lebar
/// hanya bisa diketahui dari NILAI (mis. `parameter signed X = <literal>`
/// tanpa range/tipe — lebarnya mengikuti nilai); pemanggil lalu memakai
/// fallback lebar deklarasi child.
fn pkg_param_type(pkg: &PackageDecl, item: Symbol) -> Option<(usize, bool)> {
    let p = pkg.items.iter().find_map(|it| match it {
        PackageItem::Param(p) if p.name == item => Some(p),
        _ => None,
    })?;
    if p.implicit_sign.is_some() && p.dtype.is_none() && p.range.is_none() {
        // `parameter signed X = <literal>` tanpa range/tipe: lebarnya
        // mengikuti NILAI (iverilog 12: 'hFFFFFFFFFF -> 32, 'h1FFFFFFFF ->
        // 34), yaitu aturan literal SIGNED pada lebar aslinya.
        let w = match p.default.as_ref()? {
            Expr::Value(Value::Hex { bits, width, .. }) => {
                width.unwrap_or_else(|| unsized_based_width(bits, 4, true))
            }
            Expr::Value(Value::Binary { bits, width, .. }) => {
                width.unwrap_or_else(|| unsized_based_width(bits, 1, true))
            }
            Expr::Value(Value::Octal { bits, width, .. }) => {
                width.unwrap_or_else(|| unsized_based_width(bits, 3, true))
            }
            Expr::Value(Value::Decimal(v)) => signed_bits(*v).max(32),
            _ => return None,
        };
        return (w > 0 && w <= 64).then_some((w, true));
    }
    let signed = match (&p.dtype, &p.range) {
        (Some(dt), _) => mivon_ast::types::is_signed_type(dt),
        (None, Some(_)) => false,
        (None, None) => p
            .default
            .as_ref()
            .is_none_or(crate::elaborator::sign::elab_expr_is_signed),
    };
    let w = if let Some((msb, lsb)) = &p.range {
        let empty: HashMap<Symbol, i64> = HashMap::new();
        let m = const_eval_params(msb, &empty).ok()?;
        let l = const_eval_params(lsb, &empty).ok()?;
        (m.max(l).saturating_sub(m.min(l)) as usize).saturating_add(1)
    } else if let Some(dt) = &p.dtype {
        dtype_width(dt)?
    } else {
        default_literal_width(p.default.as_ref()?)?
    };
    (w > 0 && w <= 64).then_some((w, signed))
}

/// ELAB-13 (13): lebar self-determined ekspresi OVERRIDE param instance.
/// LRM 6.20.2: tipe parameter hasil override ditentukan tipe ekspresi
/// override, sehingga #(.P(16'hABCD)) pada parameter P = 1 selebar 16
/// (bukan 32 dari literal default). Identifier di-resolve lewat `scope`
/// (parameter induk); bentuk lain yang lebarnya tak pasti (cast nama tipe,
/// ekspresi biner, dsb.) → `None` supaya pemanggil memakai lebar deklarasi.
pub(crate) fn override_expr_width(
    e: &Expr,
    params: &HashMap<Symbol, i64>,
    scope: Option<&OverrideScope<'_>>,
) -> Option<usize> {
    match e {
        Expr::Paren(inner) => override_expr_width(inner, params, scope),
        // ELAB-13 (17): unary minus pada literal basis tak berlebar.
        Expr::UnaryOp {
            op: UnaryOp::Minus,
            expr,
        } => match strip_parens(expr) {
            Expr::Value(Value::Binary {
                bits,
                width: None,
                is_signed,
                ..
            }) => Some(negated_based_width(bits, 1, *is_signed)).filter(|w| *w <= 64),
            Expr::Value(Value::Hex {
                bits,
                width: None,
                is_signed,
                ..
            }) => Some(negated_based_width(bits, 4, *is_signed)).filter(|w| *w <= 64),
            Expr::Value(Value::Octal {
                bits,
                width: None,
                is_signed,
                ..
            }) => Some(negated_based_width(bits, 3, *is_signed)).filter(|w| *w <= 64),
            _ => override_expr_width(expr, params, scope),
        },
        Expr::UnaryOp {
            op: UnaryOp::Plus,
            expr,
        } => override_expr_width(expr, params, scope),
        // #(.P(Q)): lebar P = lebar parameter Q di modul induk.
        Expr::Ident { name, .. } => scope
            .and_then(|s| s.widths.get(name).copied())
            .filter(|w| *w > 0 && *w <= 64),
        // #(.P(pkg::X)): lebar dari deklarasi parameter package.
        Expr::ScopedIdent { package, item, .. } => scope
            .and_then(|s| s.packages.iter().find(|p| p.name == *package))
            .and_then(|pkg| pkg_param_type(pkg, *item))
            .map(|(w, _)| w)
            .filter(|w| *w > 0 && *w <= 64),
        // `size'(expr)`: lebar ditentukan ekspresi size.
        Expr::CastWidth { width, .. } => const_eval_params(width, params)
            .ok()
            .and_then(|w| usize::try_from(w).ok())
            .filter(|w| *w > 0 && *w <= 64),
        Expr::Value(Value::Binary {
            bits,
            width,
            is_signed,
            ..
        }) => Some((*width).unwrap_or_else(|| unsized_based_width(bits, 1, *is_signed)))
            .filter(|w| *w <= 64),
        Expr::Value(Value::Hex {
            bits,
            width,
            is_signed,
            ..
        }) => Some((*width).unwrap_or_else(|| unsized_based_width(bits, 4, *is_signed)))
            .filter(|w| *w <= 64),
        Expr::Value(Value::Octal {
            bits,
            width,
            is_signed,
            ..
        }) => Some((*width).unwrap_or_else(|| unsized_based_width(bits, 3, *is_signed)))
            .filter(|w| *w <= 64),
        Expr::Value(Value::Decimal(v)) => Some(signed_bits(*v).max(32)).filter(|w| *w <= 64),
        Expr::FillLit(_) => Some(1),
        _ => None,
    }
}

/// ELAB-13 (13): signedness self-determined ekspresi OVERRIDE param instance
/// (LRM 6.20.2). Aturan: unary minus/plus MEMPERTAHANKAN tipe operand
/// (LRM 11.8.1); literal basis/biner/oktal memakai flag `is_signed` sendiri;
/// desimal unbased SELALU signed (LRM 5.7.1); fill `'1` unsigned; identifier
/// di-resolve lewat `scope` (parameter induk); bentuk lain (cast nama tipe)
/// → `None` (pemanggil memakai signedness deklarasi).
pub(crate) fn override_expr_signed(
    e: &Expr,
    _params: &HashMap<Symbol, i64>,
    scope: Option<&OverrideScope<'_>>,
) -> Option<bool> {
    match e {
        Expr::Paren(inner) => override_expr_signed(inner, _params, scope),
        // Unary minus/plus MEMPERTAHANKAN tipe operand (LRM 11.8.1):
        // `-8'h1` tetap unsigned 8-bit, `-1` (desimal signed) tetap signed.
        Expr::UnaryOp {
            op: UnaryOp::Minus | UnaryOp::Plus,
            expr,
        } => override_expr_signed(expr, _params, scope),
        // #(.P(pkg::X)): signedness dari deklarasi parameter package.
        Expr::ScopedIdent { package, item, .. } => scope
            .and_then(|s| s.packages.iter().find(|p| p.name == *package))
            .and_then(|pkg| pkg_param_type(pkg, *item))
            .map(|(_, signed)| signed),
        // #(.P(Q)): signedness P = signedness parameter Q di modul induk.
        Expr::Ident { name, .. } => scope.and_then(|s| {
            if s.signed.contains(name) {
                Some(true)
            } else if s.widths.contains_key(name) {
                Some(false)
            } else {
                None
            }
        }),
        // Literal basis/biner/oktal membawa flag is_signed sendiri (LRM 5.7.1).
        Expr::Value(Value::Binary { is_signed, .. })
        | Expr::Value(Value::Hex { is_signed, .. })
        | Expr::Value(Value::Octal { is_signed, .. }) => Some(*is_signed),
        // Desimal unbased SELALU signed (LRM 5.7.1).
        Expr::Value(Value::Decimal(_)) => Some(true),
        // Fill `'1`/`'0` unsigned (lebarnya dari konteks).
        Expr::FillLit(_) => Some(false),
        _ => None,
    }
}

/// ELAB-13/14: lebar deklarasi param TANPA melihat nilai efektif — dipakai
/// untuk menyemai scope lebar const-fold SEBELUM nilai param di-resolve
/// (localparam/generate-if di fase prepass). Override tetap mengikuti lebar
/// deklarasi di sini (caveat (13) ELAB-13).
/// ELAB-13 (17): lebar yang AKAN dipakai bila ekspresi override tak dapat
/// diinferensi (lebar literal default child). `None` bila deklarasi punya
/// range/tipe eksplisit (deklarasi selalu menang).
pub(crate) fn param_decl_default_width(p: &ParamDecl) -> Option<usize> {
    if p.range.is_some() || p.dtype.is_some() {
        return None;
    }
    p.default.as_ref().and_then(default_literal_width)
}

pub(crate) fn param_static_width(p: &ParamDecl, params: &HashMap<Symbol, i64>) -> Option<usize> {
    if let Some((msb, lsb)) = &p.range {
        let (m, l) = match (
            const_eval_params(msb, params),
            const_eval_params(lsb, params),
        ) {
            (Ok(m), Ok(l)) => (m, l),
            _ => return None,
        };
        let w = (m.max(l).saturating_sub(m.min(l)) as usize).saturating_add(1);
        return (w <= 64).then_some(w);
    }
    if let Some(dt) = &p.dtype {
        return dtype_width(dt).filter(|w| *w <= 64);
    }
    // ELAB-13 (13): lebar ekspresi OVERRIDE menimpa lebar literal default
    // (LRM 6.20.2) bila thread-local override terset (elaborasi child).
    if let Some(w) = mivon_ast::const_eval::instance_override_width(p.name) {
        return (w <= 64).then_some(w);
    }
    // Literal: lebar asli tanpa cap (boleh >64, misal 'h(20F)=80).
    // Non-literal: full-precision via param_default_expr_width (sudah cap 64).
    match p.default.as_ref().and_then(default_literal_width) {
        Some(w) => Some(w),
        None => p.default.as_ref().and_then(param_default_expr_width),
    }
}

/// ELAB-13/14: peta lebar STATIS seluruh param module (header `module.params`
/// + param di body/generate). Dipakai menyemai scope const-fold sebelum nilai
///   param di-resolve. Nilai peta = (lebar, signed) — signedness dibutuhkan
///   perbandingan const-fold (`parameter signed [7:0] S8 == -1`).
pub(crate) fn static_param_widths(
    module: &Module,
    params: &HashMap<Symbol, i64>,
) -> HashMap<Symbol, (usize, bool)> {
    let mut out = HashMap::new();
    for p in module
        .params
        .iter()
        .chain(collect_body_params(module).iter())
    {
        if let Some(w) = param_static_width(p, params) {
            out.insert(p.name, (w, param_decl_signed(p)));
        }
    }
    out
}

/// ELAB-13: jumlah bit minimum agar `v` muat sebagai bilangan bertanda.
fn signed_bits(v: i64) -> usize {
    let magnitude = if v >= 0 { v as u64 } else { !(v as u64) };
    (64 - magnitude.leading_zeros() as usize + 1).min(64)
}

/// ELAB-13: signedness deklarasi param. Range tanpa dtype = unsigned
/// (LRM 6.8/6.20.2); tipe eksplisit menang; sisanya ikut default expression.
pub(crate) fn param_decl_signed(p: &ParamDecl) -> bool {
    // ELAB-13 (11): `parameter signed/unsigned P` tanpa tipe eksplisit.
    if let Some(sig) = p.implicit_sign {
        return sig;
    }
    if let Some(dt) = &p.dtype {
        return mivon_ast::types::is_signed_type(dt);
    }
    if p.range.is_some() {
        return false;
    }
    // ELAB-13 (13): override membawa signedness ekspresi sendiri
    // (LRM 6.20.2), mengalahkan signedness literal default bila ada override.
    if let Some(ov) = mivon_ast::const_eval::instance_override_signed(p.name) {
        return ov;
    }
    match &p.default {
        Some(expr) => crate::elaborator::sign::elab_expr_is_signed(expr),
        None => true, // implicit integer
    }
}

/// ELAB-13 (3): lebar self-determined EKSPRESI DEFAULT param yang bukan
/// literal tunggal (mis. `parameter P = 8'd1 + 8'd1`). LRM: lebar param tanpa
/// range/dtype = lebar ekspresi default. iverilog 12 memakai lebar
/// FULL-PRECISION (bukan context-determined): `+`/`-` -> max(o)+1, `*` ->
/// w1+w2, `/`/`%` -> lebar dividen (operand kiri), operator logika ->
/// max, perbandingan -> 1, shift -> lebar operand kiri, concat -> jumlah,
/// replicate -> count*inner. Decimal tak berlebar = 32 bit (jadi `4 * 8` -> 64).
/// Bila ekspresi memuat `Ident`/`ScopedIdent` (param/sinyal) kita kembalikan
/// `None` (fallback 64, perilaku lama) — kasus param-merujuk-param tetap
/// residual (3) yang belum diinferensi.
fn param_default_expr_width(e: &Expr) -> Option<usize> {
    fn lit_width(v: &Value) -> Option<usize> {
        match v {
            Value::Binary { width, .. } => Some(width.unwrap_or(32)),
            Value::Hex { width, .. } => Some(width.unwrap_or(32)),
            Value::Octal { width, .. } => Some(width.unwrap_or(32)),
            Value::Decimal(_) => Some(32),
            Value::Real(_) => Some(64),
        }
    }
    fn rec(e: &Expr) -> Option<usize> {
        match e {
            // Param/sinyal reference: tidak bisa diselesaikan tanpa konteks ->
            // fallback 64 (residual param-merujuk-param).
            Expr::Ident { .. } | Expr::ScopedIdent { .. } => None,
            Expr::Value(v) => lit_width(v),
            Expr::FillLit(_) => Some(1),
            Expr::Paren(inner) => rec(inner),
            Expr::UnaryOp { op, expr } => match op {
                UnaryOp::ReductionAnd
                | UnaryOp::ReductionNand
                | UnaryOp::ReductionOr
                | UnaryOp::ReductionNor
                | UnaryOp::ReductionXor
                | UnaryOp::ReductionXnor
                | UnaryOp::Not => Some(1),
                _ => rec(expr), // Plus/Minus/BitNot -> lebar operand
            },
            Expr::BinaryOp { op, lhs, rhs } => {
                let lw = rec(lhs)?;
                let rw = rec(rhs)?;
                Some(match op {
                    BinaryOp::Add | BinaryOp::Sub => lw.max(rw) + 1,
                    BinaryOp::Mul => lw + rw,
                    BinaryOp::Div | BinaryOp::Mod => lw, // lebar dividen
                    BinaryOp::BitAnd | BinaryOp::BitOr | BinaryOp::BitXor | BinaryOp::BitXnor => {
                        lw.max(rw)
                    }
                    BinaryOp::Eq
                    | BinaryOp::Neq
                    | BinaryOp::CaseEq
                    | BinaryOp::CaseNeq
                    | BinaryOp::EqWild
                    | BinaryOp::NeqWild
                    | BinaryOp::Lt
                    | BinaryOp::Le
                    | BinaryOp::Gt
                    | BinaryOp::Ge
                    | BinaryOp::LogicalAnd
                    | BinaryOp::LogicalOr => 1,
                    BinaryOp::Shl | BinaryOp::Shr | BinaryOp::Sshl | BinaryOp::Sshr | BinaryOp::ShlStream | BinaryOp::SshrStream => lw, // shift: lebar operand kiri
                    BinaryOp::Power => lw.max(rw), // jarang; approx
                })
            }
            Expr::Concat(items) => {
                let mut total: usize = 0;
                for it in items {
                    total = total.checked_add(rec(it)?)?;
                }
                Some(total)
            }
            Expr::Replicate { count, expr } => {
                let c = const_eval_with_params(count, &HashMap::new()).ok()? as usize;
                Some(c.checked_mul(rec(expr)?)?)
            }
            Expr::TernaryOp {
                true_expr,
                false_expr,
                ..
            } => Some(rec(true_expr)?.max(rec(false_expr)?)),
            Expr::CastWidth { width, .. } => const_eval_with_params(width, &HashMap::new())
                .ok()
                .map(|v| v.unsigned_abs().max(1) as usize),
            // Cast nama tipe butuh resolusi typedef -> fallback 64.
            Expr::Cast { .. } => None,
            // RangeSelect/BitSelect/PartSelect/MemberAccess/FuncCall: butuh
            // konteks sinyal/param -> fallback None (64).
            _ => None,
        }
    }
    let w = rec(e)?;
    (w > 0 && w <= 64).then_some(w)
}

/// ELAB-13: lebar minimal untuk merepresentasikan nilai (negatif = 64 bit).
fn value_width(v: i64) -> usize {
    let u = v as u64;
    if u == 0 {
        1
    } else {
        64 - u.leading_zeros() as usize
    }
}

/// ELAB-13: lebar TIPE nilai i64 (untuk override yang lebarnya tidak ikut di
/// peta i64). Non-negatif = bit minimum (literal `16'hABCD` → 16); negatif =
/// literal desimal bertanda, minimal `int` 32 bit (`-1` → 32). Diverifikasi
/// iverilog 12: `parameter P = 8'd1` + `#(.P(16'hABCD))` → 16 bit, `#(.P(-1))`
/// → 32 bit.
fn value_type_width(v: i64) -> usize {
    if v >= 0 {
        value_width(v)
    } else {
        signed_bits(v).max(32)
    }
}

/// ELAB-13 (11): truncate ke `w` bit lalu sign-extend (`w >= 64` = no-op).
fn truncate_sign(v: i64, w: usize) -> i64 {
    if w == 0 || w >= 64 {
        return v;
    }
    let mask = (1u64 << w) - 1;
    let raw = v as u64 & mask;
    if raw & (1u64 << (w - 1)) != 0 {
        (raw | !mask) as i64
    } else {
        raw as i64
    }
}

/// ELAB-13: normalisasi nilai param UNSIGNED ke lebar deklarasinya. Dipakai
/// saat mengisi peta nilai agar SEMUA jalur (const-fold localparam, generate
/// if/for, IR) melihat nilai yang sama: parameter [7:0] D = -1 -> 255.
///
/// Varian ini untuk nilai DEFAULT: lebar deklarasi (termasuk inferensi dari
/// literal default) mengikat, sehingga `parameter signed P8 = 8'hFF` menjadi
/// -1 dan generate-if `P8 < 0` benar (ELAB-13 (11)).
pub(crate) fn normalize_param_value(p: &ParamDecl, v: i64, params: &HashMap<Symbol, i64>) -> i64 {
    // ELAB-13 (16): literal unbased `'1`/`'0` adalah literal "isi" yang
    // mengambil lebar dari KONTEKS (deklarasi param). const-eval tidak punya
    // konteks itu dan mengembalikan 0, sehingga `parameter [7:0] P = '1`
    // bernilai 0 (iverilog: ff). Nilai diisi di sini memakai lebar deklarasi.
    if let Some(f) = fill_literal_value(p, params) {
        return f;
    }
    match param_static_width(p, params) {
        Some(w) => normalize_with_width(p, v, w),
        None => v,
    }
}

/// ELAB-13 (16): nilai literal unbased sesuai lebar deklarasi param.
/// `'1` = semua bit 1 (signed → -1), `'0`/`'x`/`'z` = 0 (konvensi X/Z
/// yang sudah dipakai const-eval). Tanpa range/tipe eksplisit, param
/// mengambil lebar NILAI: literal unbased self-determined 1 bit (LRM 5.7.1;
/// iverilog: parameter UN = '1 -> 1, bukan 32'hFFFFFFFF).
fn fill_literal_value(p: &ParamDecl, params: &HashMap<Symbol, i64>) -> Option<i64> {
    // parameter UN = ('1) — paren tidak mengubah semantik literal isi.
    fn strip_paren(mut e: &Expr) -> &Expr {
        while let Expr::Paren(inner) = e {
            e = inner;
        }
        e
    }
    let lv = match strip_paren(p.default.as_ref()?) {
        Expr::FillLit(lv) => lv,
        _ => return None,
    };
    if !matches!(lv, mivon_core::LogicVal::One) {
        return Some(0);
    }
    // Tanpa range/tipe eksplisit, param mengambil lebar NILAI — literal
    // unbased `'1` self-determined 1 bit (iverilog: `parameter P = '1` → 1,
    // bukan 32'hFFFFFFFF).
    let w = if p.range.is_some() || p.dtype.is_some() {
        param_width_of(p, params)?
    } else {
        1
    };
    if param_decl_signed(p) || w >= 64 {
        Some(-1)
    } else {
        Some(((1u64 << w) - 1) as i64)
    }
}

/// ELAB-13: normalisasi nilai OVERRIDE instance. Untuk param TANPA
/// range/tipe, lebar/signedness default TIDAK mengikat: override membawa
/// tipenya sendiri (iverilog 12: `parameter P = 8'sd1` + `#(.P(16'hABCD))`
/// → P 16 bit UNSIGNED, `assign y = P` 32 bit = 0x0000ABCD, bukan
/// 0xFFFFABCD). Range/tipe eksplisit tetap mengikat.
pub(crate) fn normalize_override_value(
    p: &ParamDecl,
    v: i64,
    params: &HashMap<Symbol, i64>,
) -> i64 {
    // ELAB-13 (13): param tanpa range/dtype memakai lebar ekspresi override
    // (LRM 6.20.2). `normalize_with_width` sengaja TIDAK dipakai di sini: ia
    // melebarkan lebar ke `value_type_width(v)` (benar untuk default, salah
    // untuk override — `#(.P(16'hFFFF))` harus tetap 16 bit, bukan 32).
    if p.range.is_none() && p.dtype.is_none() {
        if let Some(w) = mivon_ast::const_eval::instance_override_width(p.name) {
            return truncate_sign_width(p, v, w);
        }
    }
    match param_width_of(p, params) {
        Some(w) => normalize_with_width(p, v, w),
        None => v,
    }
}

/// Truncate `v` ke `w` bit lalu sign-extend bila param signed (lebar/signed
/// override-aware via `param_decl_signed`, LRM 6.20.2 — dipakai override
/// yang tipenya sudah pasti, tanpa melebarkan lebar).
fn truncate_sign_width(p: &ParamDecl, v: i64, w: usize) -> i64 {
    if w == 0 || w >= 64 {
        return v;
    }
    let mask = (1u64 << w) - 1;
    let raw = v as u64 & mask;
    if param_decl_signed(p) {
        let sign_bit = 1u64 << (w - 1);
        if raw & sign_bit != 0 {
            return (raw | !mask) as i64;
        }
    }
    raw as i64
}

/// Truncate ke `w` (dilebarkan dulu ke lebar tipe nilai untuk param untyped)
/// lalu sign-extend bila deklarasinya signed.
fn normalize_with_width(p: &ParamDecl, v: i64, mut w: usize) -> i64 {
    // Lebar dari literal default hanya inferensi: nilai yang lebih lebar
    // (override) tidak boleh terpotong. Range/tipe eksplisit mengikat.
    if p.range.is_none() && p.dtype.is_none() {
        w = w.max(value_type_width(v)).min(64);
    }
    if w == 0 || w >= 64 {
        return v;
    }
    let mask = (1u64 << w) - 1;
    let raw = v as u64 & mask;
    if param_decl_signed(p) {
        // Param signed: truncate lalu sign-extend, supaya
        // `parameter signed [7:0] S = 8'hFF` bernilai -1 (bukan +255) di
        // const-fold dan generate-if.
        let sign_bit = 1u64 << (w - 1);
        if raw & sign_bit != 0 {
            return (raw | !mask) as i64;
        }
    }
    raw as i64
}

/// ELAB-13: lebar bit tipe data eksplisit (None = tipe tidak menentukan lebar).
/// `Signed(inner)` mewarisi lebar inner — `parameter signed int SI` = 32 bit,
/// sehingga normalisasi bisa truncate + sign-extend (butir (11)).
fn dtype_width(dt: &DataType) -> Option<usize> {
    match dt {
        DataType::Bit | DataType::Logic => Some(1),
        DataType::Byte => Some(8),
        DataType::Shortint => Some(16),
        DataType::Int | DataType::Integer => Some(32),
        DataType::Longint | DataType::Time => Some(64),
        DataType::Signed(inner) => dtype_width(inner),
        _ => None,
    }
}
/// Kumpulkan parameter dari body module (termasuk yang ada di dalam generate
/// block — `Items`, `if`, `for`, dan `case`, rekursif).
pub fn collect_body_params(module: &Module) -> Vec<ParamDecl> {
    let mut params = Vec::new();
    collect_params_in_items(&module.items, &mut params);
    params
}

fn collect_params_in_items(items: &[ModuleItem], params: &mut Vec<ParamDecl>) {
    for item in items {
        match item {
            ModuleItem::Param(p) => params.push(p.clone()),
            ModuleItem::Generate(gen) => {
                for gi in &gen.items {
                    match gi {
                        GenerateItem::Items(items) => collect_params_in_items(items, params),
                        GenerateItem::If {
                            true_items,
                            false_items,
                            ..
                        } => {
                            collect_params_in_items(true_items, params);
                            collect_params_in_items(false_items, params);
                        }
                        GenerateItem::For { body_items, .. } => {
                            collect_params_in_items(body_items, params);
                        }
                        GenerateItem::Case { items, default, .. } => {
                            for ci in items {
                                collect_params_in_items(&ci.body, params);
                            }
                            if let Some(d) = default {
                                collect_params_in_items(d, params);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// Apakah default param berupa koleksi (array literal Concat multi-elemen /
/// struct literal) yang TIDAK boleh didaftarkan sebagai skalar fallback.
/// `eval_param_default` mengembalikan None untuk keduanya; guard ini
/// mencegah fallback 1 meng-klaim nama yang sebenarnya array/struct (yang
/// didaftarkan lewat jalur flatten array / evaluator struct terpisah).
fn param_default_is_collection(e: &Expr) -> bool {
    matches!(e, Expr::Concat(parts) if parts.len() > 1) || matches!(e, Expr::StructLit { .. })
}

/// Konteks package untuk evaluasi PENUH default param: konstanta package
/// ter-evaluasi (qualified `pkg::name` — skalar & array, hasil
/// `eval_package_constants`) dan `package_symbols` (typedef/fungsi package).
/// Dipakai `resolve_param_values_with_ctx` sebagai fallback saat evaluator
/// skalar sederhana gagal — mis. `$bits(typedef)` atau inlining fungsi package
/// seperti `otbn_pkg::SecAddRandWidth`, yang tidak bisa dievaluasi oleh
/// `const_eval_with_params`.
pub struct PkgFullCtx<'a> {
    pub scalars: &'a HashMap<Symbol, i64>,
    pub arrays: &'a HashMap<Symbol, Vec<i64>>,
    pub package_symbols: &'a HashMap<Symbol, HashMap<Symbol, PackageItem>>,
    /// Nilai struct localparam/parameter (assignment pattern) agar
    /// `name.field` bisa di-const-eval (mis. `Info.size`).
    pub structs: &'a HashMap<Symbol, Vec<SField>>,
    /// Array-of-struct package parameter (key qualified `pkg::name` →
    /// vec of struct fields per element). Dipakai saat array indexing
    /// `pkg::ARRAY[idx]` untuk mengembalikan struct utuh.
    pub array_structs: &'a HashMap<Symbol, Vec<Vec<SField>>>,
}

/// Evaluasi default param menjadi `Some(i64)` hanya bila itu konstanta
/// SKALAR. Localparam ARRAY (`localparam logic [63:0] RC [24] = '{...}` —
/// default diparse sebagai `Expr::Concat` multi-elemen) mengembalikan None
/// agar TIDAK masuk param_vals sebagai skalar 0 — kalau masuk, `RC[rnd]`
/// salah di-resolve sebagai bit-select lebar 1 dan `RC[rnd][63:0]` gagal
/// dengan "range select out of bounds: 63:0 on width 1". Array param
/// didaftarkan sebagai signal const array oleh elaborator (lihat
/// elaborate_module_with_params_and_type).
///
/// Jalur cepat `const_eval_with_params` (skalar + $clog2 + vbits + operator),
/// lalu fallback ke evaluator penuh (`$bits(typedef)`, fungsi package, scoped
/// ident) bila konteks package tersedia.
///
/// `existing_vals` berisi konteks skalar penuh: pemanggil menjamin
/// `base_ctx ⊇ pkg_param_ctx ⊇ pkg_const_scalars` (collect_package_param_ctx
/// meng-clone pkg_param_ctx yang sudah meng-flatten konstanta package), jadi
/// `existing_vals` bisa dipakai langsung sebagai `merged` untuk evaluator
/// penuh — TIDAK perlu meng-clone ulang `pkg.scalars` + merge base_ctx per
/// module (bottleneck ~40k+63k insert per module di OpenTitan).
fn eval_param_default(
    e: &Expr,
    existing_vals: &HashMap<Symbol, i64>,
    pkg: Option<&PkgFullCtx>,
    module: &Module,
) -> Option<i64> {
    // `$bits(ParamIdent)` (dan `$size`) harus LEBAR tipe parameter, bukan
    // NILAI konstanta/override-nya. const_eval standard mengevaluasi argumen
    // sebagai nilai → `parameter bit [63:0] ScrNonce = '0` di-override
    // konstanta besar (desain) membuat `$bits(ScrNonce)` = nilai besar
    // (bukan 64) → TotalAnchorWidth raksasa → E3012. Fold dulu di level ini
    // (konteks module tersedia) agar SEMUA jalur eval berikutnya benar.
    let e_folded = fold_param_bits(e, module, existing_vals);
    match &e_folded {
        Expr::Concat(parts) if parts.len() > 1 => None,
        // JANGAN masukkan struct literal ke param_vals sebagai skalar 0.
        // `const_eval_with_params` mengembalikan Ok(0) untuk `Expr::StructLit`
        // (agar array-of-struct lama tetap terdaftar), tapi untuk struct
        // NON-array (mis. `localparam info_t Info = '{size: ..., off: ...};`)
        // nilai 0 itu membuat loop body-param di elaborator melewati `Info`
        // (sudah ada di effective_params) sehingga `struct_vals` tidak pernah
        // diisi dan `Info.size` gagal dengan "member access on non-struct".
        // Serahkan ke evaluator struct (eval_cval_full) di loop body-param.
        Expr::StructLit { .. } => None,
        Expr::String(s) => Some(string_to_i64(s)),
        _ => {
            if let Ok(v) = const_eval_with_params(&e_folded, existing_vals) {
                return Some(v);
            }
            if let Some(p) = pkg {
                return eval_param_default_full(
                    &e_folded,
                    existing_vals,
                    p.arrays,
                    p.package_symbols,
                    p.structs,
                    p.array_structs,
                );
            }
            None
        }
    }
}

/// Lebar satu deklarasi param (ELAB-13 butir (7)/(15)).
///
/// Prioritas: range eksplisit (`[127:0]` → 128, TANPA cap) → lebar dtype
/// (`DataType::width`: `signed int` → 32, typedef → 64) → bila
/// `infer_default` dan tidak ada range/dtype, lebar tipe nilai literal
/// default (`8'd1` → 8, `1` → 32).
fn param_decl_width_one(
    p: &ParamDecl,
    vals: &HashMap<Symbol, i64>,
    infer_default: bool,
) -> Option<usize> {
    // ParamDecl.range = (lo, hi) ekspresi — lebar = |hi - lo| + 1.
    if let Some((lo, hi)) = &p.range {
        if let (Ok(msb), Ok(lsb)) = (
            const_eval_with_params(hi, vals),
            const_eval_with_params(lo, vals),
        ) {
            let w = msb.abs_diff(lsb) as usize + 1;
            if w > 0 {
                return Some(w);
            }
        }
    }
    if let Some(dt) = &p.dtype {
        let w = mivon_ast::types::DataType::width(dt);
        if w > 0 {
            return Some(w);
        }
        // Tipe eksplisit tanpa lebar diketahui: jangan menebak dari literal.
        return None;
    }
    if !infer_default {
        return None;
    }
    // Tanpa range/dtype: lebar tipe nilai default. Literal integer → lebar
    // literal. Default non-literal (`parameter A = 4+4`) belum terinferensi
    // (ELAB-13 butir (3) FIXED ROUND 237) full-precision; > 64 -> fallback 64
    // (IR/localparam/generate-if), bukan min-bits nilai yang berbeda-beda.
    // Override TIDAK melebarkan lebar deklarasi di sini: tipe param hasil
    // override ditentukan tipe ekspresi override (LRM 6.20.2) yang lebarnya
    // belum dipropagasi ke peta i64 (butir (13), masih OPEN).
    // ELAB-13 (3): default non-literal -> lebar full-precision ekspresi
    // (lihat param_default_expr_width). Lebar > 64 (residual (9)) dan param
    // tanpa default (wajib override) -> fallback 64.
    let w = p
        .default
        .as_ref()
        .and_then(default_literal_width)
        .or_else(|| p.default.as_ref().and_then(param_default_expr_width));
    Some(w.unwrap_or(64))
}

/// Lebar `$bits` satu deklarasi param — dipakai elaborator untuk peta
/// `param_bits_widths` (jalur IR) dan const-fold (generate-if/localparam).
pub(crate) fn param_decl_bits_width(p: &ParamDecl, vals: &HashMap<Symbol, i64>) -> Option<usize> {
    param_decl_width_one(p, vals, true)
}

/// Lebar tipe parameter module (untuk `$bits(ParamIdent)`/`$size(ParamIdent)`).
/// `infer_default` (hanya untuk `$bits`): lihat `param_decl_width_one`.
/// `$size` sengaja TIDAK memakai inferensi default (perilaku lama).
fn param_decl_width(
    module: &Module,
    name: &Symbol,
    vals: &HashMap<Symbol, i64>,
    infer_default: bool,
) -> Option<usize> {
    let body = collect_body_params(module);
    let decl = module
        .params
        .iter()
        .find(|p| p.name == *name)
        .or_else(|| body.iter().find(|p| p.name == *name))?;
    // ELAB-13 (13): param tanpa range/dtype mengambil tipe ekspresi OVERRIDE
    // (LRM 6.20.2), jadi `#(.P(16'hABCD))` selebar 16 — bukan lebar literal
    // default deklarasi. Range/dtype eksplisit tetap mengikat.
    if infer_default && decl.range.is_none() && decl.dtype.is_none() {
        if let Some(w) = mivon_ast::const_eval::instance_override_width(*name) {
            return Some(w);
        }
    }
    param_decl_width_one(decl, vals, infer_default)
}

/// Ganti `$bits(Ident)`/`$size(Ident)` pada ekspresi dengan konstanta = lebar
/// tipe parameter module tsb. Recurse untuk $bits yang muncul di sub-ekspresi
/// (mis. `$bits(A) + $bits(B)`). Ekspresi lain direkursi polos/utuh.
fn fold_param_bits(e: &Expr, module: &Module, vals: &HashMap<Symbol, i64>) -> Expr {
    match e {
        Expr::FuncCall {
            name,
            args,
            line,
            col,
        } if (name.as_str() == "$bits" || name.as_str() == "$size") && args.len() == 1 => {
            if let Expr::Ident { name: ident, .. } = &args[0] {
                // Hanya `$bits` yang menginferensi lebar dari literal default
                // (ELAB-13 (7)/(15)); `$size` mempertahankan perilaku lama.
                let infer_default = name.as_str() == "$bits";
                if let Some(w) = param_decl_width(module, ident, vals, infer_default) {
                    return Expr::Value(mivon_ast::expr::Value::Decimal(w.max(1) as i64));
                }
            }
            Expr::FuncCall {
                name: *name,
                args: args
                    .iter()
                    .map(|a| fold_param_bits(a, module, vals))
                    .collect(),
                line: *line,
                col: *col,
            }
        }
        Expr::BinaryOp { op, lhs, rhs } => Expr::BinaryOp {
            op: op.clone(),
            lhs: Box::new(fold_param_bits(lhs, module, vals)),
            rhs: Box::new(fold_param_bits(rhs, module, vals)),
        },
        Expr::UnaryOp { op, expr } => Expr::UnaryOp {
            op: op.clone(),
            expr: Box::new(fold_param_bits(expr, module, vals)),
        },
        Expr::Paren(inner) => Expr::Paren(Box::new(fold_param_bits(inner, module, vals))),
        Expr::Concat(parts) => Expr::Concat(
            parts
                .iter()
                .map(|p| fold_param_bits(p, module, vals))
                .collect(),
        ),
        _ => e.clone(),
    }
}

/// Nama yang dideklarasikan sebagai SINYAL di scope MODULE (port + deklarasi
/// body, bukan param, dan BUKAN deklarasi di dalam blok generate).
/// Dipakai `Elaborator::set_runtime_param_vals`: deklarasi sinyal module
/// menutupi nama compilation-unit/package (LRM §3.13), sedangkan `signal_map`
/// runtime juga memuat nama sintetis (loop var, net implisit) dan nama blok
/// prosedural yang TIDAK boleh menutupi param — karena itu filter memakai
/// deklarasi AST, bukan `signal_map` (ELAB-13 (19) review round 3).
///
/// PENTING — deklarasi generate TIDAK boleh ikut: `expand_generate_block`
/// menyalin `ModuleItem::Decl` hasil ekspansi ke `module.decls` (supaya
/// signal collection melihatnya) DAN menyisipkannya ke `module.items`.
/// Tanpa koreksi, `logic [7:0] L;` di dalam `generate if (1) begin : g` akan
/// dianggap sinyal scope module dan menghapus `$unit localparam L` dari
/// pandangan runtime — referensi `L` di level module jadi 42, bukan 7
/// (iverilog 7; ELAB-13 (19) review round 5). Deklarasi body asli HANYA ada
/// di `module.decls`, jadi selisih jumlah kemunculan (decls − items)
/// memisahkan keduanya, termasuk saat ada duplikat nama legal antar-blok.
pub(crate) fn module_scope_signal_names(module: &Module) -> std::collections::HashSet<Symbol> {
    use std::collections::{HashMap, HashSet};
    let mut counts: HashMap<Symbol, (usize, usize)> = HashMap::new();
    for d in &module.decls {
        for v in &d.names {
            counts.entry(v.name).or_insert((0, 0)).0 += 1;
        }
    }
    for item in &module.items {
        if let ModuleItem::Decl(d) = item {
            for v in &d.names {
                counts.entry(v.name).or_insert((0, 0)).1 += 1;
            }
        }
    }
    let mut out = HashSet::new();
    for p in &module.ports {
        out.insert(p.name);
    }
    for (name, (decls, from_items)) in counts {
        if decls > from_items {
            out.insert(name);
        }
    }
    out
}

/// Resolusi nilai parameter module dengan dukungan override instance.
/// positional_overrides: parameter posisional berdasarkan index.
/// named_overrides: parameter berdasarkan nama.
pub fn resolve_param_values_fn(
    module: &Module,
    instance_overrides: &HashMap<Symbol, i64>,
) -> Result<HashMap<Symbol, i64>, String> {
    resolve_param_values_with_ctx(module, instance_overrides, &HashMap::new(), None, &[])
}

/// Resolusi nilai parameter module dengan context awal (package params dari import).
/// `base_ctx` berisi nilai yang sudah diketahui sebelumnya (misal parameter package
/// yang di-import ke module) dan dijadikan fallback saat mengevaluasi default param.
///
/// `unit_params` = `design.unit_params` (param/localparam compilation-unit).
/// Nilainya disuntikkan ke `vals` SEBELUM param module di-resolve, sehingga
/// default body/header param yang merujuk nama `$unit`
/// (`localparam int W = L + 1`, `#(parameter W = L)`) melihat nilai aslinya —
/// bukan fallback 1/0 (ELAB-13 (19)). Nama yang sudah ada di `base_ctx` TIDAK
/// ditimpa, jadi param module tetap menang.
///
/// `pkg` (opsional) membuka evaluasi PENUH: `$bits(typedef)`, inlining fungsi
/// package, dan scoped ident `pkg::item` pada default param. Konteks gabungan
/// (konstanta package + module ctx) dibangun SEKALI per module — bukan per
/// param — agar clone konstanta package besar tidak menjadi bottleneck.
pub fn resolve_param_values_with_ctx(
    module: &Module,
    instance_overrides: &HashMap<Symbol, i64>,
    base_ctx: &HashMap<Symbol, i64>,
    pkg: Option<&PkgFullCtx>,
    unit_params: &[ParamDecl],
) -> Result<HashMap<Symbol, i64>, String> {
    let _t0 = std::time::Instant::now();
    let mut vals = base_ctx.clone();
    let _t_clone_vals = _t0.elapsed();
    // ELAB-13 (19): param/localparam compilation-unit ($unit) masuk SEBELUM
    // param module — `localparam int W = L + 1` (body) dan
    // `#(parameter W = L)` (header) harus melihat `L` yang asli. Guard
    // `contains_key` menjaga nilai dari `base_ctx` (param module/package)
    // tidak tertimpa. Urutan deklarasi dipertahankan agar `LD = L + 1` benar.
    //
    // `unit_names` mencatat nama yang berasal dari $unit: deklarasi di module
    // (body/generate) HARUS boleh menimpanya (LRM §3.13 — scope lokal menang),
    // sedangkan guard `contains_key` di loop body param akan melewatinya.
    // Nama dibuang dari himpunan setelah override pertama (lihat loop body
    // param) karena param body di-flatten ke satu map tanpa scope per blok.
    //
    // CATATAN: nilai $unit SELALU disuntik, termasuk nama yang juga dipakai
    // sinyal module. `vals` di sini adalah konteks CONST-FOLD (default param,
    // kondisi generate) — sinyal module bukan konstanta, jadi `#(parameter
    // W = L)` / `if (L == 99)` harus melihat nilai $unit (iverilog: W=7,
    // cabang else). Pemisahan jalur RUNTIME ada di
    // `Elaborator::set_runtime_param_vals` (ELAB-13 (19) review round 4).
    let mut unit_names: std::collections::HashSet<Symbol> = std::collections::HashSet::new();
    // ELAB-13 (22): deklarasi EKSPLISIT di `$unit` menang atas konstanta
    // package hasil `import p::*` (iverilog: `localparam int L = 7` di $unit
    // + `package p localparam int L = 3` → y=7, bukan 3). Nilai di `base_ctx`
    // tidak membawa provenance, jadi penentunya adalah nama yang berada di
    // SCOPE MODULE: param header/localparam module, import EKSPLISIT
    // (`import p::L`), dan member enum typedef lokal — ketiganya di-insert ke
    // `base_ctx` oleh pemanggil (params.rs), sehingga tanpa daftar ini $unit
    // menimpanya (regresi review ronde 1: import eksplisit 3→7, member enum
    // 0→7). Override instance juga menang.
    //
    // Wildcard import di scope module (`import pkg::*`) TIDAK di-materialisasi:
    // package nyata bisa berisi ribuan konstanta (OpenTitan: 1841–100k), dan
    // menyusun set per pemanggilan membuat resolve 230x lebih lambat (review
    // ronde 3). Cukup cek LAZY per nama $unit: `pkg::<nama>` ada di
    // `pkg.scalars`? Biayanya O(#unit_params × #wildcard_import).
    let wildcard_imports: Vec<Symbol> = module
        .items
        .iter()
        .filter_map(|it| match it {
            ModuleItem::Import { package, item } if item.as_str() == "*" => Some(*package),
            _ => None,
        })
        .collect();
    let module_scope_names: std::collections::HashSet<Symbol> = module
        .params
        .iter()
        .map(|mp| mp.name)
        .chain(module.items.iter().flat_map(|it| match it {
            ModuleItem::Import { item, .. } if item.as_str() != "*" => vec![*item],
            ModuleItem::Typedef(td) => match &td.dtype {
                DataType::EnumType { members, .. } => members.iter().map(|(m, _)| *m).collect(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        }))
        .collect();
    for p in unit_params {
        let in_wildcard_import = || {
            pkg.is_some_and(|pkg_ctx| {
                wildcard_imports.iter().any(|package| {
                    pkg_ctx.scalars.contains_key(&Symbol::intern(&format!(
                        "{}::{}",
                        package.as_str(),
                        p.name.as_str()
                    )))
                })
            })
        };
        if vals.contains_key(&p.name)
            && (module_scope_names.contains(&p.name)
                || instance_overrides.contains_key(&p.name)
                || in_wildcard_import())
        {
            continue;
        }
        if let Some(e) = &p.default {
            if let Ok(v) = const_eval_with_params(e, &vals) {
                let v = normalize_param_value(p, v, &vals);
                vals.insert(p.name, v);
                unit_names.insert(p.name);
            }
        }
    }
    // Konteks skalar penuh = `vals` itu sendiri: pemanggil menjamin
    // base_ctx ⊇ pkg_param_ctx ⊇ pkg_const_scalars (collect_package_param_ctx
    // meng-clone pkg_param_ctx yang meng-flatten konstanta package), jadi
    // tidak perlu map `merged` terpisah (dulu clone pkg.scalars + merge
    // base_ctx per module → bottleneck di OpenTitan).
    // Insert ke `vals`.
    macro_rules! insert_val {
        ($k:expr, $v:expr) => {{
            vals.insert($k, $v);
        }};
    }
    let mut positional_overrides: Vec<i64> = Vec::new();
    for (name, val) in instance_overrides {
        if name.starts_with("__param") {
            let idx: usize = name
                .as_str()
                .trim_start_matches("__param")
                .parse()
                .unwrap_or(0);
            if idx >= positional_overrides.len() {
                positional_overrides.resize(idx + 1, 0);
            }
            positional_overrides[idx] = *val;
        }
    }

    // Passthrough member keys struct dari override instance (`Info.integrity`
    // dst. — hasil flatten override struct di elaborate_module_with_params_and_type).
    // Loop param di bawah hanya menyalin override untuk nama param module;
    // key `param.field` (mengandung `.`) harus ikut agar generate if / width
    // member access di child bisa const-eval (pola `Info.integrity` di
    // otp_ctrl_part_buf — tanpa ini gagal "member access not allowed").
    //
    // PENTING — urutan: passthrough HARUS sebelum `register_struct_member_keys`.
    // Override instance (`CVA6Cfg(CVA6Cfg)` dgn config nyata) menang atas
    // default struct module (`cva6_cfg_empty`, semua 0). Bila registrasi
    // default jalan dulu, key `CVA6Cfg.field` = 0 terisi dan passthrough
    // (guard `!contains_key`) ter-skip → child menerima config kosong →
    // pembagian 0/0 (`ICACHE_LINE_WIDTH/AxiDataWidth`) saat elaborasi ulang
    // instance ber-override (mis. `wt_axi_adapter`).
    for (k, v) in instance_overrides {
        if k.as_str().contains('.') && !vals.contains_key(k) {
            insert_val!(*k, *v);
        }
    }

    // CATATAN: loop ini berjalan SEBELUM param header/localparam module
    // di-resolve (Pass 1/2), jadi default yang merujuk param module gagal di
    // sini. Nilai yang benar dihitung ulang setelah Pass 2 — lihat blok
    // "evaluasi ULANG body/generate param" di bawah (ELAB-13 (21)).
    //
    // `body_first` = nama yang BENAR-BENAR di-insert loop ini + nilainya.
    // Loop evaluasi-ulang hanya boleh menyentuh nama tersebut: nama yang sudah
    // ada di `base_ctx` (konstanta package hasil `import`) atau di `vals`
    // karena deklarasi body sebelumnya TIDAK di-insert di sini, dan nilai itu
    // sah (package menang di level module; deklarasi pertama menang
    // antar-blok). Nilainya dipakai sebagai OVERLAY saat evaluasi ulang agar
    // rantai di dalam blok melihat nilai blok, bukan nilai module (ELAB-13
    // (21) review round 3).
    let mut body_first: HashMap<Symbol, i64> = HashMap::new();
    for param in collect_body_params(module) {
        // Deklarasi body/generate MENIMPA nilai $unit dengan nama sama
        // (`generate if (1) begin : g localparam int L = 5; end` harus 5,
        // bukan nilai $unit). Nilai lama tetap dipakai untuk mengevaluasi
        // default yang merujuk nama lain.
        //
        // Override bersifat SEKALI (`remove`, bukan `contains`): param body
        // di-flatten ke satu map tanpa scope per blok generate, jadi deklarasi
        // kedua dengan nama sama tetap kalah dari yang pertama — perilaku yang
        // sudah ada sebelum dukungan $unit, bukan regresi baru (ELAB-13 (19)
        // review round 3, temuan sibling generate block).
        if !vals.contains_key(&param.name) || unit_names.remove(&param.name) {
            match &param.default {
                Some(e) => {
                    if let Some(v) = eval_param_default(e, &vals, pkg, module) {
                        let v = normalize_param_value(&param, v, &vals);
                        insert_val!(param.name, v);
                        body_first.insert(param.name, v);
                    } else if !param_default_is_collection(e) {
                        // E3003: division/modulo by zero atau parameter tidak
                        // ditemukan dalam konstanta → error, bukan fallback.
                        if let Err(err) = const_eval_with_params(e, &vals) {
                            let is_undef = err.contains("not found in parameter context")
                                && is_truly_undefined_param(err.as_str(), module, pkg);
                            let is_lit_divmod_zero = (err.contains("division by zero")
                                || err.contains("modulo by zero"))
                                && has_literal_division_by_zero(e);
                            if is_lit_divmod_zero || is_undef {
                                return Err(format!(
                                    "localparam '{}': {}",
                                    param.name.as_str(),
                                    err
                                ));
                            }
                        }
                        // Fallback global: param gagal dievaluasi (default
                        // `'x`, `$bits(member)` tak ter-resolve, referensi
                        // package DPI tak ada — mis. `VccPokStrNum` di dalam
                        // generate, `TRANSFER_BYTES_WIDTH = $bits(...)`) tetap
                        // didaftarkan dengan nilai 1 agar generate for-limit /
                        // width resolution tidak gagal "not found in parameter
                        // context". Array/struct literal dikecualikan (jalur
                        // array di bawah / evaluator struct yang menangani).
                        let v = normalize_param_value(&param, 1, &vals);
                        insert_val!(param.name, v);
                        body_first.insert(param.name, v);
                    }
                }
                None => {
                    let v = normalize_param_value(&param, 0, &vals);
                    insert_val!(param.name, v);
                    body_first.insert(param.name, v);
                }
            }
        }
    }

    // Pass 1: parameter (NON-localparam) — override / nilai default.
    for (i, param) in module.params.iter().enumerate() {
        if param.is_localparam {
            continue;
        }
        // Override membawa tipe sendiri untuk param tanpa range/tipe —
        // normalisasinya berbeda dari nilai default (ELAB-13 (11)/(13)).
        let ovr = if i < positional_overrides.len() {
            Some(positional_overrides[i])
        } else {
            instance_overrides.get(&param.name).copied()
        };
        let val = match ovr {
            Some(v) => v,
            None => match &param.default {
                Some(e) => eval_param_default(e, &vals, pkg, module).unwrap_or(0),
                None => 0,
            },
        };
        let val = match ovr {
            Some(_) => normalize_override_value(param, val, &vals),
            None => normalize_param_value(param, val, &vals),
        };
        insert_val!(param.name, val);
    }

    // ── Member keys struct SEBELUM localparam ──
    // `localparam int W = Cfg.Field;` (pola CVA6 `W = CVA6Cfg.VpnLen /
    // CVA6Cfg.PtLevels`) harus bisa const-eval. Key `Cfg.Field` didaftarkan
    // DI SINI — setelah param non-localparam (yang membawa struct) tapi
    // SEBELUM localparam — agar localparam & array melihatnya. Sebelumnya
    // registrasi terjadi setelah loop param, sehingga localparam yang
    // mereferensikan member struct selalu jatuh ke fallback 1.
    if let Some(p) = pkg {
        register_struct_member_keys(module, &mut vals, p);
    }

    // Pass 2: localparam — SETELAH member key struct terdaftar.
    for param in module.params.iter() {
        if !param.is_localparam {
            continue;
        }
        if let Some(e) = &param.default {
            if let Some(v) = eval_param_default(e, &vals, pkg, module) {
                let v = normalize_param_value(param, v, &vals);
                insert_val!(param.name, v);
            } else if !param_default_is_collection(e) {
                // E3003: division/modulo by zero atau parameter tidak
                // ditemukan dalam konstanta → error, bukan fallback.
                if let Err(err) = const_eval_with_params(e, &vals) {
                    let is_undef = err.contains("not found in parameter context")
                        && is_truly_undefined_param(err.as_str(), module, pkg);
                    let is_lit_divmod_zero = (err.contains("division by zero")
                        || err.contains("modulo by zero"))
                        && has_literal_division_by_zero(e);
                    if is_lit_divmod_zero || is_undef {
                        return Err(format!("localparam '{}': {}", param.name.as_str(), err));
                    }
                }
                // Fallback global sama seperti body params di atas.
                let v = normalize_param_value(param, 1, &vals);
                insert_val!(param.name, v);
            }
        } else {
            let v = normalize_param_value(param, 0, &vals);
            insert_val!(param.name, v);
        }
    }

    // ELAB-13 (21): evaluasi ULANG body/generate param setelah param module
    // ter-resolve. Loop pertama di atas berjalan sebelum Pass 1/2, sehingga
    // default yang merujuk param module
    // (`generate if (1) begin localparam int L = BASE + 1; end`) memakai
    // fallback 1 — dan rantai antar-localparam (`L2 = L1 + 1`) ikut salah
    // TANPA gagal, jadi tidak cukup hanya mengulang entri yang gagal.
    // Urutan deklarasi dipertahankan (`collect_body_params` = source order)
    // agar rantai ter-resolve berurutan.
    //
    // Presedensi yang dijaga:
    // - nama yang dideklarasikan di `module.params` (param header /
    //   localparam module) atau di-override instance TIDAK boleh ditimpa
    //   deklarasi generate bernama sama (iverilog: param header menang);
    // - deklarasi body kedua dengan nama sama dilewati (flat map, lihat SISA
    //   sibling di audit.txt — belum scope-aware).
    let module_param_names: std::collections::HashSet<Symbol> =
        module.params.iter().map(|p| p.name).collect();
    // OVERLAY: nama body yang juga dipakai param module (header/localparam/
    // override) sudah ditimpa nilai module oleh Pass 1/2. Untuk mengevaluasi
    // rantai DI DALAM blok (`localparam int L = 5; localparam int B = L + 1`)
    // kita perlu nilai blok sementara — kalau tidak, B memakai L module
    // (iverilog: B=6, bukan 10). Nilai module disimpan lalu dipulihkan.
    let mut shadow_saved: Vec<(Symbol, Option<i64>)> = Vec::new();
    for (name, v) in &body_first {
        if module_param_names.contains(name) || instance_overrides.contains_key(name) {
            shadow_saved.push((*name, vals.insert(*name, *v)));
        }
    }
    let mut body_seen: std::collections::HashSet<Symbol> = std::collections::HashSet::new();
    for param in collect_body_params(module) {
        if module_param_names.contains(&param.name) || instance_overrides.contains_key(&param.name)
        {
            continue;
        }
        if !body_first.contains_key(&param.name) || !body_seen.insert(param.name) {
            continue;
        }
        if let Some(e) = &param.default {
            if let Some(v) = eval_param_default(e, &vals, pkg, module) {
                let v = normalize_param_value(&param, v, &vals);
                vals.insert(param.name, v);
                body_first.insert(param.name, v);
            }
        }
    }
    // Pulihkan nilai level module untuk nama yang di-shadow (module menang di
    // level module); nama body murni tetap memakai nilai hasil evaluasi ulang.
    for (name, old) in shadow_saved {
        match old {
            Some(v) => {
                vals.insert(name, v);
            }
            None => {
                vals.remove(&name);
            }
        }
    }

    // ── Localparam ARRAY: flatten keys `name[i]` / `name[r][c]` ──
    // Agar ekspresi konstanta `RhoOffset[x][y]`, `RC[rnd]`,
    // `SeedInfoPageSel[idx]` bisa di-fold selama generate expansion
    // (design-level pass), keys array di-flatten ke nilai skalar DI SINI —
    // sebelum expand_all_generates memakai param_vals ini. Dulu flatten
    // hanya dilakukan di elaborate_module (setelah generate expansion),
    // sehingga const_eval gagal dan generate-if/for meleset.
    let mut array_srcs: Vec<(Symbol, Vec<Expr>)> = Vec::new();
    for param in collect_body_params(module) {
        if let Some(Expr::Concat(elems)) = &param.default {
            if elems.len() > 1 {
                array_srcs.push((param.name, elems.clone()));
            }
        }
    }
    for param in &module.params {
        if let Some(Expr::Concat(elems)) = &param.default {
            if elems.len() > 1 && !array_srcs.iter().any(|(n, _)| *n == param.name) {
                array_srcs.push((param.name, elems.clone()));
            }
        }
    }
    for (name, elems) in array_srcs {
        let is_2d = elems.iter().all(|e| matches!(e, Expr::Concat(_)));
        let mut flat_elems: Vec<Expr> = Vec::new();
        if is_2d {
            for e in &elems {
                if let Expr::Concat(row) = e {
                    flat_elems.extend(row.iter().cloned());
                }
            }
        } else {
            flat_elems.extend(elems.iter().cloned());
        }
        for (fi, e) in flat_elems.iter().enumerate() {
            if let Ok(v) = const_eval_with_params(e, &vals) {
                let key = if is_2d {
                    let cols = flat_elems.len() / elems.len();
                    format!("{}[{}][{}]", name.as_str(), fi / cols, fi % cols)
                } else {
                    format!("{}[{}]", name.as_str(), fi)
                };
                insert_val!(Symbol::intern(&key), v);
            }
        }
    }

    // (Blok member key struct dipindah ke `register_struct_member_keys`,
    //  dipanggil SEBELUM evaluasi localparam — lihat di atas. Passthrough
    //  override `param.field` dipindah ke AWAL agar menang atas default.)

    if std::env::var("DBG_ELAB").is_ok() {
        eprintln!(
            "[DBG-RESOLVE] module '{}' total={}us clone_vals={}us",
            module.name.as_str(),
            _t0.elapsed().as_micros(),
            _t_clone_vals.as_micros()
        );
    }
    Ok(vals)
}

/// Daftarkan member key `param.field` untuk setiap param yang nilainya struct
/// ke `vals` — dipanggil `resolve_param_values_with_ctx` SEBELUM localparam
/// dievaluasi.
///
/// `eval_param_default` mengubah default struct menjadi skalar 0 sehingga
/// `Cfg.field` tidak pernah terdaftar; tanpa key itu, localparam/generate
/// yang memakai member struct gagal const-eval (pola CVA6
/// `W = CVA6Cfg.VpnLen / CVA6Cfg.PtLevels` → "dynamic range select not
/// supported", atau otp_ctrl_part_buf `Info.size`). Sumber fields:
/// - ident/scoped ident yang merujuk konstanta struct package,
/// - struct literal lokal module (`localparam user_cfg_t cfg = '{...}`),
/// - FUNCCALL yang mengembalikan struct (`build_config(...)`).
///
/// Konteks struct TUMBUH selama loop (struct lokal yang baru dievaluasi bisa
/// dipakai param berikutnya — `cva6_cfg` memakai `cva6_user_cfg`).
fn register_struct_member_keys(module: &Module, vals: &mut HashMap<Symbol, i64>, p: &PkgFullCtx) {
    let mut struct_defaults: Vec<(Symbol, Expr)> = Vec::new();
    for param in collect_body_params(module) {
        if let Some(e) = &param.default {
            struct_defaults.push((param.name, e.clone()));
        }
    }
    for param in &module.params {
        if let Some(e) = &param.default {
            struct_defaults.push((param.name, e.clone()));
        }
    }
    // `p.structs` kecil (puluhan entri) — clone per-module dapat diabaikan.
    let mut struct_ctx: HashMap<Symbol, Vec<SField>> = p.structs.clone();
    for (pname, e) in struct_defaults {
        let fields: Option<Vec<SField>> = match &e {
            Expr::Ident { name, .. } => struct_ctx.get(&Symbol::intern(name.as_str())).cloned(),
            Expr::ScopedIdent { item, .. } => {
                struct_ctx.get(&Symbol::intern(item.as_str())).cloned()
            }
            Expr::BitSelect { expr: inner, index } => {
                if let Expr::Ident { name, .. } = inner.as_ref() {
                    if let Ok(idx) = const_eval_with_params(index, vals) {
                        struct_ctx
                            .get(&Symbol::intern(&format!("{}[{}]", name.as_str(), idx)))
                            .cloned()
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
            Expr::StructLit { .. } => {
                match eval_cval_full(
                    &e,
                    vals,
                    p.arrays,
                    p.package_symbols,
                    &struct_ctx,
                    p.array_structs,
                ) {
                    Some(CVal::Struct(fs)) => Some(fs),
                    _ => None,
                }
            }
            Expr::FuncCall { .. } => {
                match eval_cval_full(
                    &e,
                    vals,
                    p.arrays,
                    p.package_symbols,
                    &struct_ctx,
                    p.array_structs,
                ) {
                    Some(CVal::Struct(fs)) => Some(fs),
                    _ => None,
                }
            }
            _ => None,
        };
        let Some(fields) = fields else {
            continue;
        };
        // Daftarkan struct hasil agar param berikutnya bisa me-resolve-nya.
        struct_ctx.insert(pname, fields.clone());
        let mut key_created = false;
        for f in &fields {
            if let Some(fname) = f.name {
                if let CVal::Scalar(v) = f.val {
                    let key = format!("{}.{}", pname.as_str(), fname.as_str());
                    let key_sym = Symbol::intern(&key);
                    if let std::collections::hash_map::Entry::Vacant(e) = vals.entry(key_sym) {
                        e.insert(v);
                        key_created = true;
                    }
                }
            }
        }
        if key_created && !vals.contains_key(&pname) {
            // Pastikan nama param terdaftar juga (skalar fallback 0) —
            // key `param.field` butuh `param` ada.
            vals.insert(pname, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mivon_ast::types::{Module, ModuleItem, ParamDecl};

    #[test]
    fn collect_body_params_from_items() {
        let module = Module {
            name: Symbol::intern("top"),
            line: 1,
            col: 1,
            ports: Vec::new(),
            params: Vec::new(),
            decls: Vec::new(),
            items: vec![
                ModuleItem::Param(ParamDecl {
                    name: Symbol::intern("WIDTH"),
                    dtype: None,
                    range: None,
                    default: None,
                    is_localparam: false,
                    is_type_param: false,
                    implicit_sign: None,
                    type_default: None,
                }),
                ModuleItem::Param(ParamDecl {
                    name: Symbol::intern("DEPTH"),
                    dtype: None,
                    range: None,
                    default: None,
                    is_localparam: false,
                    is_type_param: false,
                    implicit_sign: None,
                    type_default: None,
                }),
            ],
            timescale: None,
        };
        let params = collect_body_params(&module);
        assert_eq!(params.len(), 2);
        assert_eq!(params[0].name, Symbol::intern("WIDTH"));
        assert_eq!(params[1].name, Symbol::intern("DEPTH"));
    }

    #[test]
    fn collect_body_params_ignores_non_param_items() {
        let module = Module {
            name: Symbol::intern("top"),
            line: 1,
            col: 1,
            ports: Vec::new(),
            params: Vec::new(),
            decls: Vec::new(),
            items: vec![ModuleItem::Decl(mivon_ast::types::Decl {
                dtype: mivon_ast::types::DataType::Logic,
                kind: mivon_ast::types::DeclKind::Logic,
                names: vec![mivon_ast::types::DeclVar {
                    name: Symbol::intern("a"),
                    range: None,
                    expr_range: None,
                    array_range: None,
                    array_size_expr: None,
                    extra_unpacked_dims: Vec::new(),
                    extra_packed_dims: Vec::new(),
                    is_dynamic: false,
                    is_queue: false,
                    is_associative: false,
                    assoc_key_type: None,
                    is_rand: false,
                    is_const: false,
                    is_static: false,
                    expr: None,
                    col: 0,
                    line: 1,
                }],
            })],
            timescale: None,
        };
        let params = collect_body_params(&module);
        assert!(params.is_empty());
    }

    #[test]
    fn collect_body_params_empty_module() {
        let module = Module {
            name: Symbol::intern("top"),
            line: 1,
            col: 1,
            ports: Vec::new(),
            params: Vec::new(),
            decls: Vec::new(),
            items: Vec::new(),
            timescale: None,
        };
        assert!(collect_body_params(&module).is_empty());
    }
}

/// Helper: apakah error "not found in parameter context" merujuk ke parameter
/// yang benar-benar tidak didefinisikan (bukan sekadar belum ter-resolve pada
/// pass awal). Digunakan untuk membedakan E3003 (undefined param) dari fallback
/// generate localparam yang merujuk header param yang belum tersedia.
fn is_truly_undefined_param(err: &str, module: &Module, pkg: Option<&PkgFullCtx>) -> bool {
    let name = err.split('\'').nth(1).unwrap_or("");
    if name.is_empty() {
        return false;
    }
    // Jika ada di params module → bukan undefined (hanya belum ter-resolve).
    if module.params.iter().any(|p| p.name.as_str() == name) {
        return false;
    }
    // Jika name adalah localparam/param yang dideklarasikan di module (termasuk
    // di dalam generate) → bukan identifier benar-benar tidak terdefinisi;
    // kegagalan resolusinya ditangani fallback, bukan E3003.
    if module_declares_param(module, name) {
        return false;
    }
    // Jika name adalah genvar dalam module → bukan undefined (resolved saat
    // ekspansi generate), fallback tetap dipakai.
    if is_genvar_name(module, name) {
        return false;
    }
    // Jika ada di package scalars → bukan undefined.
    if let Some(p) = pkg {
        if p.scalars.contains_key(&Symbol::intern(name)) {
            return false;
        }
    }
    true
}

/// Apakah `name` adalah nama genvar dalam module (rekursif).
fn is_genvar_name(module: &Module, name: &str) -> bool {
    use mivon_ast::types::{GenerateItem, ModuleItem};
    let mut genvars = std::collections::HashSet::new();
    fn collect(items: &[ModuleItem], set: &mut std::collections::HashSet<String>) {
        for it in items {
            if let ModuleItem::Generate(gb) = it {
                for gi in &gb.items {
                    match gi {
                        GenerateItem::For {
                            var, body_items, ..
                        } => {
                            set.insert(var.as_str().to_string());
                            collect(body_items, set);
                        }
                        GenerateItem::If {
                            true_items,
                            false_items,
                            ..
                        } => {
                            collect(true_items, set);
                            collect(false_items, set);
                        }
                        GenerateItem::Case {
                            items: case_items,
                            default,
                            ..
                        } => {
                            for cgi in case_items {
                                collect(&cgi.body, set);
                            }
                            if let Some(d) = default {
                                collect(d, set);
                            }
                        }
                        GenerateItem::Items(inner) => collect(inner, set),
                    }
                }
            }
        }
    }
    collect(&module.items, &mut genvars);
    genvars.contains(name)
}

/// Apakah ekspresi mengandung pembagian/modulo dengan literal 0 (mis. `1 / 0`).
/// Dipakai untuk membedakan E3003 (literal div by zero) dari kasus di mana
/// divisor adalah parameter/field yang kebetulan bernilai 0 (mis. modul
/// generik dengan config kosong) — yang tidak boleh mematikan elaborasi.
fn has_literal_division_by_zero(e: &Expr) -> bool {
    match e {
        Expr::BinaryOp {
            op: BinaryOp::Div | BinaryOp::Mod,
            rhs,
            ..
        } => {
            if let Expr::Value(Value::Decimal(0)) = **rhs {
                return true;
            }
            if let Expr::Paren(inner) = &**rhs {
                if let Expr::Value(Value::Decimal(0)) = **inner {
                    return true;
                }
            }
            has_literal_division_by_zero(rhs) || has_literal_division_by_zero(e.lhs_if_binary())
        }
        Expr::BinaryOp { lhs, rhs, .. } => {
            has_literal_division_by_zero(lhs) || has_literal_division_by_zero(rhs)
        }
        Expr::UnaryOp { expr, .. } => has_literal_division_by_zero(expr),
        Expr::Paren(inner) => has_literal_division_by_zero(inner),
        Expr::TernaryOp {
            cond,
            true_expr,
            false_expr,
        } => {
            has_literal_division_by_zero(cond)
                || has_literal_division_by_zero(true_expr)
                || has_literal_division_by_zero(false_expr)
        }
        Expr::FuncCall { args, .. } => args.iter().any(has_literal_division_by_zero),
        Expr::MethodCall { args, .. } => args.iter().any(has_literal_division_by_zero),
        _ => false,
    }
}

// helper to get lhs from BinaryOp (avoid borrow issues)
trait LhsBinary {
    fn lhs_if_binary(&self) -> &Expr;
}
impl LhsBinary for Expr {
    fn lhs_if_binary(&self) -> &Expr {
        match self {
            Expr::BinaryOp { lhs, .. } => lhs,
            _ => self,
        }
    }
}

/// Apakah `name` adalah nama param/localparam yang dideklarasikan di module
/// (termasuk di dalam generate blocks), rekursif.
fn module_declares_param(module: &Module, name: &str) -> bool {
    use mivon_ast::types::{GenerateItem, ModuleItem};
    fn collect(items: &[ModuleItem], set: &mut std::collections::HashSet<String>) {
        for it in items {
            match it {
                ModuleItem::Param(p) => {
                    set.insert(p.name.as_str().to_string());
                }
                ModuleItem::Generate(gb) => {
                    for gi in &gb.items {
                        match gi {
                            GenerateItem::For { body_items, .. } => collect(body_items, set),
                            GenerateItem::If {
                                true_items,
                                false_items,
                                ..
                            } => {
                                collect(true_items, set);
                                collect(false_items, set);
                            }
                            GenerateItem::Case {
                                items: case_items,
                                default,
                                ..
                            } => {
                                for cgi in case_items {
                                    collect(&cgi.body, set);
                                }
                                if let Some(d) = default {
                                    collect(d, set);
                                }
                            }
                            GenerateItem::Items(inner) => collect(inner, set),
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let mut set = std::collections::HashSet::new();
    collect(&module.items, &mut set);
    set.contains(name)
}

/// Public wrapper: apakah `name` adalah param/localparam yang dideklarasikan di module.
pub fn is_declared_param_pub(module: &Module, name: &str) -> bool {
    module_declares_param(module, name)
}

/// Public wrapper: apakah ekspresi mengandung pembagian/modulo dengan literal 0.
pub fn has_literal_div_zero_pub(e: &Expr) -> bool {
    has_literal_division_by_zero(e)
}
