use super::super::util::*;
use super::Elaborator;
use mivon_ast::types::const_eval_with_params;
use mivon_ast::*;
use mivon_core::diagnostics::diagnostic::DiagCode;
use mivon_core::error::SimError;
use mivon_core::intern::Symbol;
use mivon_ir::*;
use std::collections::HashMap;

/// Extract SignalId from IrLValue, if it's a simple signal reference.
/// Apakah ekspresi memuat literal biner/oktal/heksadesimal dengan digit
/// `x`/`z`/`?` (unknown)? Dipakai untuk MENGAWANGI const-fold `case`: nilai
/// 4-state tak bisa di-folder ke i64 tanpa kehilangan informasi unknown
/// (LRM 1800 §12.5).
pub(crate) fn literal_has_unknown_bits(expr: &Expr) -> bool {
    match expr {
        Expr::Value(Value::Binary { bits, .. })
        | Expr::Value(Value::Hex { bits, .. })
        | Expr::Value(Value::Octal { bits, .. }) => bits
            .chars()
            .any(|c| matches!(c, 'x' | 'X' | 'z' | 'Z' | '?')),
        Expr::Paren(inner) => literal_has_unknown_bits(inner),
        _ => false,
    }
}

/// Apakah nama tipe (untuk cast `T'(x)`) menyatakan real/realtime?
pub(crate) fn is_real_type_name(name: &str) -> bool {
    matches!(name, "real" | "realtime" | "shortreal")
}

/// Buang lapisan `Paren` — untuk mengenali literal real di balik `(1.5)`.
pub(crate) fn strip_parens(mut e: &Expr) -> &Expr {
    while let Expr::Paren(inner) = e {
        e = inner;
    }
    e
}

/// Apakah ekspresi AST bertipe real? (sinyal real / literal real / `$itor` /
/// cast real) — dipakai untuk memilih jalur konversi cast real↔integer.
pub(crate) fn expr_is_real_ty(
    expr: &Expr,
    signal_map: &HashMap<Symbol, SignalId>,
    signals: &[SignalInfo],
) -> bool {
    match expr {
        Expr::Value(Value::Real(_)) => true,
        Expr::Paren(inner) => expr_is_real_ty(inner, signal_map, signals),
        Expr::Cast { dtype, .. } => is_real_type_name(dtype.as_str()),
        Expr::Ident { name, .. } if name.as_str() == "$itor" => true,
        Expr::FuncCall { name, .. } if name.as_str() == "$itor" => true,
        Expr::Ident { name, .. } => signal_map
            .get(name)
            .and_then(|sid| signals.get(*sid))
            .map(|s| s.is_real)
            .unwrap_or(false),
        _ => false,
    }
}

/// Apakah ekspresi IR bertipe real? (sinyal real, `RealConst`, `$itor`,
/// atau hasil operasi yang salah satu operand real) — dipakai untuk konversi
/// implisit real→integer saat assignment (LRM 1800 §6.24.3).
pub(crate) fn ir_expr_is_real_ty(e: &IrExpr, signals: &[SignalInfo]) -> bool {
    match e {
        IrExpr::RealConst(_) => true,
        IrExpr::Signal(id, _) => signals.get(*id).map(|s| s.is_real).unwrap_or(false),
        IrExpr::SysFunc { name, .. } => matches!(name.as_str(), "$itor" | "$bitstoreal"),
        IrExpr::Cast { expr, .. } | IrExpr::Signed(expr) => ir_expr_is_real_ty(expr, signals),
        IrExpr::UnaryOp(_, inner)
        | IrExpr::ExprBitSelect(inner, _)
        | IrExpr::ExprRangeSelect(inner, ..) => ir_expr_is_real_ty(inner, signals),
        IrExpr::BinaryOp(op, a, b) => {
            // Hanya operator ARITMETIKA yang mempertahankan tipe real.
            // Perbandingan/logical menghasilkan 1-bit (0/1) — membungkusnya
            // dengan konversi real→integer membuat `gt = (a > b)` jadi 0.
            if !matches!(
                op,
                BinaryIrOp::Add
                    | BinaryIrOp::Sub
                    | BinaryIrOp::Mul
                    | BinaryIrOp::Div
                    | BinaryIrOp::Mod
                    | BinaryIrOp::Power
            ) {
                return false;
            }
            ir_expr_is_real_ty(a, signals) || ir_expr_is_real_ty(b, signals)
        }
        IrExpr::Cond(_, a, b) => ir_expr_is_real_ty(a, signals) || ir_expr_is_real_ty(b, signals),
        _ => false,
    }
}

pub(crate) fn lvalue_signal_id(lv: &IrLValue) -> Option<SignalId> {
    match lv {
        IrLValue::Signal(id, _) => Some(*id),
        IrLValue::RangeSelect(id, _, _) => Some(*id),
        IrLValue::BitSelect(id, _) => Some(*id),
        IrLValue::ArrayIndex { sig_id, .. } => Some(*sig_id),
        IrLValue::ArrayRangeSelect { sig_id, .. } => Some(*sig_id),
        IrLValue::ArrayBitSelect { sig_id, .. } => Some(*sig_id),
        IrLValue::ExprPartSelect { sig_id, .. } => Some(*sig_id),
        IrLValue::ObjectField { sig_id, .. } => Some(*sig_id),
        IrLValue::HierRef(_) | IrLValue::HierRefIndex { .. } => None,
        IrLValue::VifField { .. } => None,
        IrLValue::Concat(items) => items.first().and_then(lvalue_signal_id),
    }
}

/// Lebar total sebuah lvalue (untuk context-width RHS).
/// Concat = jumlah lebar semua part (LRM §11.8.1 concat lvalue context size).
pub(crate) fn lvalue_width(lv: &IrLValue, signals: &[SignalInfo]) -> usize {
    match lv {
        IrLValue::RangeSelect(_, hi, lo) => hi.saturating_sub(*lo).saturating_add(1),
        IrLValue::Concat(items) => items
            .iter()
            .map(|p| {
                lvalue_signal_id(p)
                    .and_then(|sid| signals.get(sid))
                    .map(|s| s.width)
                    .unwrap_or(0)
            })
            .sum(),
        _ => lvalue_signal_id(lv)
            .and_then(|sid| signals.get(sid))
            .map(|s| s.width)
            .unwrap_or(0),
    }
}

/// Pilih bit `off` (dari LSB) dari sebuah lvalue, dipakai untuk men-decompose
/// nested bit-select pada concat lvalue (`{a,b}[k]`). Mengembalikan lvalue
/// yang sudah menunjuk bit fisik tunggal, atau None bila tak bisa statis.
pub(super) fn select_lv_bit(lv: &IrLValue, off: usize, signals: &[SignalInfo]) -> Option<IrLValue> {
    match lv {
        IrLValue::Signal(sid, _) => Some(IrLValue::BitSelect(*sid, off)),
        IrLValue::BitSelect(sid, b) => Some(IrLValue::BitSelect(*sid, b + off)),
        IrLValue::RangeSelect(sid, msb, lsb) => {
            Some(IrLValue::BitSelect(*sid, (*msb).min(*lsb) + off))
        }
        IrLValue::ArrayBitSelect {
            sig_id,
            index,
            elem_width,
            bit,
        } => {
            if off < *elem_width {
                Some(IrLValue::ArrayBitSelect {
                    sig_id: *sig_id,
                    index: index.clone(),
                    elem_width: *elem_width,
                    bit: Box::new(IrExpr::BinaryOp(
                        BinaryIrOp::Add,
                        bit.clone(),
                        Box::new(IrExpr::Const(LogicVec::from_u64(off as u64, 64))),
                    )),
                })
            } else {
                None
            }
        }
        IrLValue::ArrayRangeSelect {
            sig_id,
            index,
            elem_width,
            msb,
            lsb,
        } => {
            let base = (*msb).min(*lsb);
            Some(IrLValue::ArrayBitSelect {
                sig_id: *sig_id,
                index: index.clone(),
                elem_width: *elem_width,
                bit: Box::new(IrExpr::Const(LogicVec::from_u64((base + off) as u64, 64))),
            })
        }
        IrLValue::ExprPartSelect {
            sig_id,
            base,
            width,
        } => {
            if off < *width {
                Some(IrLValue::ExprPartSelect {
                    sig_id: *sig_id,
                    base: Box::new(IrExpr::BinaryOp(
                        BinaryIrOp::Add,
                        base.clone(),
                        Box::new(IrExpr::Const(LogicVec::from_u64(off as u64, 64))),
                    )),
                    width: 1,
                })
            } else {
                None
            }
        }
        IrLValue::Concat(items) => {
            let mut rem = off;
            for part in items.iter().rev() {
                let w = lvalue_width(part, signals);
                if rem < w {
                    return select_lv_bit(part, rem, signals);
                }
                rem -= w;
            }
            None
        }
        _ => None,
    }
}

/// Pilih rentang `[base, base+width)` (dari LSB) dari sebuah lvalue, dipakai
/// untuk men-decompose part-select pada concat lvalue (`{a,b}[base+:w]`).
pub(super) fn select_lv_range(
    lv: &IrLValue,
    base: usize,
    width: usize,
    signals: &[SignalInfo],
) -> Option<IrLValue> {
    if width == 0 {
        return None;
    }
    let hi = base + width - 1;
    match lv {
        IrLValue::Signal(sid, _) => Some(IrLValue::RangeSelect(*sid, hi, base)),
        IrLValue::RangeSelect(sid, msb, lsb) => {
            let m = (*msb).min(*lsb);
            Some(IrLValue::RangeSelect(*sid, m + hi, m + base))
        }
        IrLValue::BitSelect(sid, b) => {
            if width == 1 {
                Some(IrLValue::BitSelect(*sid, b + base))
            } else {
                None
            }
        }
        IrLValue::ArrayBitSelect { .. } => {
            if width == 1 {
                select_lv_bit(lv, base, signals)
            } else {
                None
            }
        }
        IrLValue::ArrayRangeSelect {
            sig_id,
            index,
            elem_width,
            msb,
            lsb,
        } => {
            let m = (*msb).min(*lsb);
            Some(IrLValue::ArrayRangeSelect {
                sig_id: *sig_id,
                index: index.clone(),
                elem_width: *elem_width,
                msb: m + hi,
                lsb: m + base,
            })
        }
        IrLValue::ExprPartSelect {
            sig_id,
            base: b,
            width: _,
        } => Some(IrLValue::ExprPartSelect {
            sig_id: *sig_id,
            base: Box::new(IrExpr::BinaryOp(
                BinaryIrOp::Add,
                b.clone(),
                Box::new(IrExpr::Const(LogicVec::from_u64(base as u64, 64))),
            )),
            width,
        }),
        IrLValue::Concat(items) => {
            let total = lvalue_width(lv, signals);
            if base + width > total {
                return None;
            }
            let mut out: Vec<IrLValue> = Vec::new();
            let mut offset = total;
            for part in items.iter() {
                let w = lvalue_width(part, signals);
                let p_start = offset.saturating_sub(w);
                let p_end = offset;
                let lo = base.max(p_start);
                let hi_i = (base + width).min(p_end);
                if lo < hi_i {
                    let sel = select_lv_range(part, lo - p_start, hi_i - lo, signals)?;
                    out.push(sel);
                }
                offset = p_start;
            }
            match out.len() {
                0 => None,
                1 => out.pop(),
                _ => Some(IrLValue::Concat(out)),
            }
        }
        _ => None,
    }
}

/// Ambil nilai konstanta dari IrExpr bila berupa literal — dipakai untuk
/// part-select width yang tidak ter-fold saat elaborasi (base dinamis seperti
/// `sig[i*32 +: 32]` → width tetap `Const(32)`).
fn ir_const_u64(e: &IrExpr) -> Option<u64> {
    match e {
        IrExpr::Const(lv) => Some(lv.to_u64()),
        _ => None,
    }
}

/// Deskripsi singkat ekspresi untuk pesan "invalid lvalue" — tanpa Debug repr
/// (`String("x")` bocor ke user). Menampilkan bentuk yang bisa dibaca manusia.
pub(super) fn describe_lvalue_expr(expr: &Expr) -> String {
    match expr {
        Expr::String(s) => format!("string literal \"{s}\""),
        Expr::Value(v) => format!("literal {v:?}"),
        Expr::FillLit(_) => "fill literal ('0/'1/'x/'z)".to_string(),
        Expr::Ident { name, .. } => name.as_str().to_string(),
        Expr::UnaryOp { op, .. } => format!("{op:?} expression"),
        Expr::Concat(_) => "concatenation {…}".to_string(),
        Expr::Replicate { .. } => "replication {n{…}}".to_string(),
        Expr::TernaryOp { .. } => "ternary ?: expression".to_string(),
        Expr::BinaryOp { op, .. } => format!("{op:?} expression"),
        Expr::FuncCall { .. } => "function call".to_string(),
        Expr::MethodCall { .. } => "method call".to_string(),
        Expr::Null => "null".to_string(),
        _ => "expression".to_string(),
    }
}

/// Apakah konstanta (u64) muat dalam `w` bit — unsigned ATAU sebagai nilai
/// negatif two's complement (sign bit di lebar asli konstanta). Dipakai untuk
/// context sizing literal unsized: `cnt + 1` (1 default 32-bit) seharusnya
/// selebar operan lain (4-bit), bukan membuat ekspresi jadi 32-bit.
fn const_fits_in(lv: &LogicVec, w: usize) -> bool {
    if w == 0 {
        return true;
    }
    if w >= 64 {
        return true;
    }
    let raw = lv.to_u64();
    if raw < (1u64 << w) {
        return true;
    }
    // Nilai negatif: sign bit terpasang di lebar asli konstanta → interpretasi
    // signed (mis. -1 = 0xFFFFFFFF) muat dalam rentang signed `w` bit.
    if lv.width >= 2 && lv.width <= 64 {
        let sign_bit = 1u64 << (lv.width - 1);
        if raw & sign_bit != 0 {
            let mask = if lv.width >= 64 {
                u64::MAX
            } else {
                (1u64 << lv.width) - 1
            };
            let signed = (raw | !mask) as i64;
            let min = -(1i64 << (w - 1));
            let max = (1i64 << (w - 1)) - 1;
            if signed >= min && signed <= max {
                return true;
            }
        }
    }
    false
}

/// Lebar operan dalam konteks operasi biner: konstanta unsized (width >= 32,
/// literal default SV) yang nilainya muat di lebar operan lain → mengambil
/// lebar operan lain (context-determined sizing). Mencegah false-positive
/// `cnt <= cnt + 1` (rhs dihitung 32 padahal idiom umum 4-bit counter).
///
/// `own_w` = lebar `e` yang SUDAH dihitung pemanggil. Untuk operand
/// non-konstanta hasilnya persis `own_w` — sehingga subtree tidak pernah
/// di-traverse ulang. Sebelumnya di sini memanggil `expr_approx_width(e)`
/// lagi, yang membuat tiap `BinaryOp`/`Cond` menelusuri kedua operand dua
/// kali → eksponensial O(2^n) pada rantai ekspresi dalam.
fn context_width(e: &IrExpr, own_w: usize, other_w: usize) -> usize {
    if let IrExpr::Const(lv) = e {
        if lv.width >= 32 && const_fits_in(lv, other_w) {
            return other_w;
        }
        return lv.width;
    }
    own_w
}

/// Compute approximate width of an IrExpr at elaboration time (best-effort).
pub(crate) fn expr_approx_width(expr: &IrExpr, signals: &[SignalInfo]) -> usize {
    match expr {
        IrExpr::Const(lv) => lv.width,
        IrExpr::FillLit(_) => 1,
        IrExpr::Signal(id, _) => signals.get(*id).map(|s| s.width).unwrap_or(1),
        IrExpr::RangeSelect(_, hi, lo) => hi.saturating_sub(*lo).saturating_add(1),
        IrExpr::BitSelect(_, _) => 1,
        IrExpr::ExprRangeSelect(_, hi, lo) => hi.saturating_sub(*lo).saturating_add(1),
        IrExpr::ExprBitSelect(_, _) => 1,
        // Part-select dinamis (`sig[base +: width]`): lebar = argumen `width`
        // (biasanya konstanta/param yang sudah di-fold).
        IrExpr::ExprPartSelect(_, _, width) => ir_const_u64(width).map(|w| w as usize).unwrap_or(1),
        IrExpr::ArrayIndex { elem_width, .. } => *elem_width,
        IrExpr::Concat(items) => {
            // Saturasi: item dengan lebar tak-sah (mis. part-select hi meluap
            // dari underflow width konstanta, `IDW-STIDW` di top_pkg unresolved)
            // berujung usize::MAX → `.sum()` panic "attempt to add with overflow"
            // (ditemukan mivon-fuzz: panic pada concat tlul_socket `shifted_id`).
            // lebar di sini HANYA perkiraan utk konteks sizing — jangan panic.
            items.iter().fold(0usize, |acc, e| {
                acc.saturating_add(expr_approx_width(e, signals))
            })
        }
        IrExpr::Replicate(n, inner) => n.saturating_mul(expr_approx_width(inner, signals)),
        // Unary logika & reduksi menghasilkan 1 bit (`!x`, `&x`, `|x`, `^x`);
        // sisanya (aritmetika, bitwise) selebar operand.
        IrExpr::UnaryOp(op, inner) => match op {
            UnaryIrOp::Not
            | UnaryIrOp::RedAnd
            | UnaryIrOp::RedNand
            | UnaryIrOp::RedOr
            | UnaryIrOp::RedNor
            | UnaryIrOp::RedXor
            | UnaryIrOp::RedXnor => 1,
            _ => expr_approx_width(inner, signals),
        },
        IrExpr::BinaryOp(op, a, b) => {
            let wa = expr_approx_width(a, signals);
            let wb = expr_approx_width(b, signals);
            // Perbandingan (`==`, `<`, ...) & logika (`&&`, `||`) → 1 bit;
            // shift → selebar lhs; aritmetika/bitwise → max operand.
            match op {
                BinaryIrOp::Eq
                | BinaryIrOp::Neq
                | BinaryIrOp::CaseEq
                | BinaryIrOp::CaseNeq
                | BinaryIrOp::EqWild
                | BinaryIrOp::NeqWild
                | BinaryIrOp::Lt
                | BinaryIrOp::Le
                | BinaryIrOp::Gt
                | BinaryIrOp::Ge
                | BinaryIrOp::LogicalAnd
                | BinaryIrOp::LogicalOr => 1,
                // Shift: SV result width = left operand width (LRM §11.4.10)
                BinaryIrOp::Shl
                | BinaryIrOp::Shr
                | BinaryIrOp::Sshl
                | BinaryIrOp::Sshr
                | BinaryIrOp::ShlStream
                | BinaryIrOp::SshrStream => wa,
                _ => context_width(a, wa, wb).max(context_width(b, wb, wa)),
            }
        }
        IrExpr::Cond(_, a, b) => {
            let wa = expr_approx_width(a, signals);
            let wb = expr_approx_width(b, signals);
            context_width(a, wa, wb).max(context_width(b, wb, wa))
        }
        IrExpr::Signed(inner) => expr_approx_width(inner, signals),
        IrExpr::Cast { width, .. } => *width,
        IrExpr::String(s) => s.len() * 8,
        IrExpr::DpiCall { return_width, .. } => *return_width,
        IrExpr::StreamingConcat { slices, .. } => {
            slices.iter().map(|e| expr_approx_width(e, signals)).sum()
        }
        IrExpr::Inside { .. } => 1,
        // Fungsi matematika real → 64-bit (bit-pattern f64, sama `$itor`).
        // `$rtoi` → 32-bit integer.
        IrExpr::SysFunc { name, .. }
            if matches!(
                name.as_str(),
                "$itor"
                    | "$bitstoreal"
                    | "$ln"
                    | "$log10"
                    | "$exp"
                    | "$sqrt"
                    | "$pow"
                    | "$floor"
                    | "$ceil"
                    | "$round"
                    | "$sin"
                    | "$cos"
                    | "$tan"
                    | "$asin"
                    | "$acos"
                    | "$atan"
                    | "$atan2"
                    | "$hypot"
                    | "$sinh"
                    | "$cosh"
                    | "$tanh"
                    | "$asinh"
                    | "$acosh"
                    | "$atanh"
            ) =>
        {
            64
        }
        IrExpr::SysFunc { name, .. } if name.as_str() == "$rtoi" => 32,
        _ => 1,
    }
}

/// Signedness ekspresi IR (LRM §11.8.2 Tabel 11-21) — cermin
/// `mivon_simulator::simulator::util::is_signed_expr` untuk dipakai saat
/// propagasi konteks lebar di elaborator:
/// - perbandingan & logical → SELALU unsigned;
/// - shift → mengikuti operan kiri saja;
/// - operator lain → signed bila KEDUA operan signed.
pub(crate) fn expr_ir_is_signed(e: &IrExpr, signals: &[SignalInfo]) -> bool {
    match e {
        IrExpr::Signed(_) => true,
        IrExpr::Signal(id, _) | IrExpr::BitSelect(id, _) | IrExpr::RangeSelect(id, ..) => {
            signals.get(*id).map(|s| s.is_signed).unwrap_or(false)
        }
        IrExpr::ArrayIndex { sig_id, .. } => {
            signals.get(*sig_id).map(|s| s.is_signed).unwrap_or(false)
        }
        IrExpr::BinaryOp(op, l, r) => {
            if matches!(
                op,
                BinaryIrOp::Eq
                    | BinaryIrOp::Neq
                    | BinaryIrOp::CaseEq
                    | BinaryIrOp::CaseNeq
                    | BinaryIrOp::EqWild
                    | BinaryIrOp::NeqWild
                    | BinaryIrOp::Lt
                    | BinaryIrOp::Le
                    | BinaryIrOp::Gt
                    | BinaryIrOp::Ge
                    | BinaryIrOp::LogicalAnd
                    | BinaryIrOp::LogicalOr
            ) {
                return false;
            }
            if matches!(
                op,
                BinaryIrOp::Shl
                    | BinaryIrOp::Shr
                    | BinaryIrOp::Sshl
                    | BinaryIrOp::Sshr
                    | BinaryIrOp::ShlStream
                    | BinaryIrOp::SshrStream
            ) {
                return expr_ir_is_signed(l, signals);
            }
            expr_ir_is_signed(l, signals) && expr_ir_is_signed(r, signals)
        }
        IrExpr::UnaryOp(_, inner) => expr_ir_is_signed(inner, signals),
        IrExpr::Cond(_, t, f) => expr_ir_is_signed(t, signals) || expr_ir_is_signed(f, signals),
        _ => false,
    }
}

/// Propagasi lebar konteks (LRM §11.8.1 "context-determined") ke dalam tree
/// IR RHS assignment. Engine evaluasi bottom-up tanpa info target; operand
/// dari operator context-determined (unary ±/~, aritmetika, bitwise, dan
/// operand kiri shift) harus di-zero-extend SEBELUM dievaluasi — kalau tidak
/// `y = -((cmp <<< 0))` dihitung di lebar 1 bit dan hasilnya salah.
///
/// Mekanisme: node yang self-determined-nya lebih sempit dari konteks tapi
/// berada di posisi context-determined dibungkus `Cast{width}` (engine
/// `resize` = zero-extend unsigned). Node `Signed` tidak pernah dibungkus.
///
/// Ditemukan fuzzer terarah (seed 57554764 / 59498908), divalidasi
/// differential vs Icarus.
pub(crate) fn propagate_context_width(e: &mut IrExpr, ctx: usize, signals: &[SignalInfo]) -> usize {
    // Bantu: bungkus node dengan Cast{width: target} bila self-width < target.
    fn wrap_cast(e: &mut IrExpr, target: usize, signals: &[SignalInfo]) -> usize {
        let w = expr_approx_width(e, signals);
        if target > w && !matches!(e, IrExpr::Signed(_) | IrExpr::FillLit(_)) {
            let inner = std::mem::replace(e, IrExpr::FillLit(mivon_core::logic::LogicVal::X));
            *e = IrExpr::Cast {
                width: target,
                expr: Box::new(inner),
            };
            return target;
        }
        w
    }

    match e {
        IrExpr::Const(lv) => {
            if ctx > lv.width && lv.width <= 64 && ctx <= 64 {
                // JANGAN lewat `to_u64()`: bit X/Z literal ikut hilang
                // (X/Z → 0) saat Const dilebarkan konteks assign
                // (`assign y = 1'bx` dgn y [1:0] menjadi 2'b00 padahal
                // harus 2'b0x — ditemukan mivon-fuzz). Zero-extend per-bit,
                // pertahankan bit X/Z yang sudah ada.
                let mut bits = lv.bits.clone();
                bits.resize(ctx, LogicVal::Zero);
                *lv = LogicVec { bits, width: ctx };
            }
            lv.width
        }
        IrExpr::FillLit(_) | IrExpr::String(_) | IrExpr::Signed(_) => expr_approx_width(e, signals),
        IrExpr::Signal(..) | IrExpr::RangeSelect(..) | IrExpr::BitSelect(..) => {
            // Sinyal sudah terbaca selebar deklarasinya; cukup kembalikan.
            expr_approx_width(e, signals)
        }
        IrExpr::UnaryOp(op, inner) => match op {
            UnaryIrOp::Not
            | UnaryIrOp::RedAnd
            | UnaryIrOp::RedNand
            | UnaryIrOp::RedOr
            | UnaryIrOp::RedNor
            | UnaryIrOp::RedXor
            | UnaryIrOp::RedXnor => {
                let w = expr_approx_width(inner, signals);
                propagate_context_width(inner, w, signals);
                // Self-determined 1-bit; pembungkusan jadi tugas parent.
                wrap_cast(e, ctx, signals)
            }
            // Minus/BitNot/Plus context-determined → turunkan konteks,
            // lalu pastikan OPERAN selebar konteks di runtime (Cast),
            // karena hasil unary = lebar operan pasca-extension.
            _ => {
                let wi = propagate_context_width(inner, ctx.max(1), signals);
                if wi < ctx {
                    match inner.as_mut() {
                        IrExpr::FillLit(_) | IrExpr::Signed(_) => {}
                        _ => {
                            let old = std::mem::replace(
                                inner.as_mut(),
                                IrExpr::FillLit(mivon_core::logic::LogicVal::X),
                            );
                            **inner = IrExpr::Cast {
                                width: ctx,
                                expr: Box::new(old),
                            };
                        }
                    }
                    return ctx;
                }
                wi
            }
        },
        IrExpr::BinaryOp(op, a, b) => {
            let wa0 = expr_approx_width(a, signals);
            let wb0 = expr_approx_width(b, signals);
            match op {
                BinaryIrOp::Eq
                | BinaryIrOp::Neq
                | BinaryIrOp::CaseEq
                | BinaryIrOp::CaseNeq
                | BinaryIrOp::EqWild
                | BinaryIrOp::NeqWild
                | BinaryIrOp::Lt
                | BinaryIrOp::Le
                | BinaryIrOp::Gt
                | BinaryIrOp::Ge
                | BinaryIrOp::LogicalAnd
                | BinaryIrOp::LogicalOr => {
                    // LRM Table 11-21: comparison operands are
                    // context-determined to max of BOTH operand widths.
                    // Assignment context does NOT flow into operands —
                    // only the operands size each other. E.g.
                    // `~(1'b1) < 65'hX`: ~(1'b1) sized to max(1,65)=65
                    // but `2-bit_expr < 2-bit_expr` stays 2-bit.
                    // Bug: using ctx.max(wb0) leaked assignment width
                    // into shift, widening ~(2'b10) from 2 to 8/32.
                    let cmp_ctx = wb0.max(wa0);
                    let _wa1 = propagate_context_width(a, cmp_ctx, signals);
                    let _wb1 = propagate_context_width(b, cmp_ctx, signals);
                    wrap_cast(e, ctx, signals)
                }
                BinaryIrOp::Shl
                | BinaryIrOp::Shr
                | BinaryIrOp::Sshl
                | BinaryIrOp::ShlStream
                | BinaryIrOp::SshrStream => {
                    // RHS shift self-determined — TIDAK menyumbang konteks
                    // untuk lhs (literal unsized 8 = "32-bit" jangan
                    // menggelembungkan lebar inner-shift; LRM §11.8.1 hasil
                    // shift = lebar operan kiri). xprop_fuzz seed=39.
                    let _wb = propagate_context_width(b, wb0, signals);
                    let wa1 = propagate_context_width(a, ctx.max(wa0), signals);
                    if wa1 >= ctx {
                        wa1
                    } else {
                        wrap_cast(a, ctx, signals);
                        ctx
                    }
                }
                BinaryIrOp::Sshr => {
                    // >>> ARITHMETIC bila lhs signed (IEEE 1800 §11.4.10).
                    // lhs SIGNED TIDAK boleh di-cast: wrap_cast zero-extend
                    // merusak sign bit (`logic signed [7:0] s = -128;
                    // rs = s >>> 2` salah jadi 0x20 padahal 0xE0) dan
                    // is_signed_expr(Cast) = false memaksa jalur logical.
                    // Runtime menangani sign-fill ke lebar konteks
                    // (evaluate_expr_ctx + eval_sshr_signed pada lebar asli
                    // lhs). lhs UNSIGNED → >>> identik logis dan lhs tetap
                    // context-determined (§11.8.1): propagasi konteks +
                    // wrap_cast seperti Shl/Shr, kalau tidak sub-ekspresi
                    // `-(cmp)` / `~x` dihitung pada lebar self-determined
                    // sempit lalu hasilnya salah (ditemukan fuzzer
                    // signed_fuzz seed=125; emas + Icarus: -(1) selebar
                    // konteks = all-ones).
                    let _wb = propagate_context_width(b, wb0, signals);
                    if expr_ir_is_signed(a, signals) {
                        wa0
                    } else {
                        let wa1 = propagate_context_width(a, ctx.max(wa0), signals);
                        if wa1 >= ctx {
                            wa1
                        } else {
                            wrap_cast(a, ctx, signals);
                            ctx
                        }
                    }
                }
                BinaryIrOp::Power => {
                    let _wb = propagate_context_width(b, wb0, signals);
                    let wa1 = propagate_context_width(a, ctx.max(wa0), signals);
                    if wa1 >= ctx {
                        wa1
                    } else {
                        wrap_cast(a, ctx, signals);
                        ctx
                    }
                }
                _ => {
                    // Aritmetika/bitwise: kedua operand context-determined,
                    // hasil = max(kedua operand, KONTEKS) — LRM §11.8.1.
                    let wa1 = propagate_context_width(a, ctx.max(wb0), signals);
                    let wb1 = propagate_context_width(b, ctx.max(wa1), signals);
                    let w = wa1.max(wb1).max(ctx);
                    // Operand yang tetap lebih sempit dari lebar operasi
                    // WAJIB dibungkus Cast SEBELUM operasi — propagate saja
                    // tidak cukup untuk operand Signal/BitSelect (arm-nya
                    // tidak pernah membungkus cast), sehingga op bitwise
                    // jalan pada lebar sempit lalu hasilnya di-extend
                    // terlambat (`b ^~ b[8]` dgn b 16-bit, konteks 32 →
                    // salah; divalidasi Icarus, guided_fuzz seed=850564).
                    if wa1 < w {
                        wrap_cast(a, w, signals);
                    }
                    if wb1 < w {
                        wrap_cast(b, w, signals);
                    }
                    w
                }
            }
        }
        IrExpr::Cond(_, ta, fa) => {
            let wt = propagate_context_width(ta, ctx, signals);
            let wf = propagate_context_width(fa, ctx, signals);
            wt.max(wf)
        }
        IrExpr::Inside { expr, list } => {
            // LRM §11.4.13 + §11.8.1: lhs dan tiap item `inside`
            // context-determined — operan saling di-extend ke max(konteks,
            // lebar lhs, lebar item terbesar). Tanpa ini `~(b[15]) inside
            // {a[2]}` dievaluasi 1-bit self-determined (salah; divalidasi
            // differential vs Icarus, metamorphic fuzz seed=300922).
            let mut wm = propagate_context_width(expr, ctx.max(1), signals);
            for item in list.iter_mut() {
                let wi = propagate_context_width(item, ctx.max(wm), signals);
                wm = wm.max(wi);
            }
            let _ = propagate_context_width(expr, ctx.max(wm), signals);
            // Hasil inside 1-bit; pembungkusan ke konteks tugas parent.
            wrap_cast(e, ctx, signals)
        }
        IrExpr::Replicate(_count, inner) => {
            // Replikasi SELF-DETERMINED (LRM §11.8.1) — lebar konteks luar
            // TIDAK masuk. Tapi tetap harus DESCEND ke body dengan konteks
            // lebar body sendiri: op context-determined bersarang (perbandingan,
            // unary ±/~) saling di-size antar operan di dalam body. Tanpa
            // descend, `~x > y` di dalam `{N{...}}` dievaluasi pada lebar
            // sempit `x` (ditemukan guided_fuzz seed=17861824; emas +
            // Icarus: operan comparison di-extend ke lebar operan terlebar).
            let wi0 = expr_approx_width(inner, signals).max(1);
            let _wi = propagate_context_width(inner, wi0, signals);
            expr_approx_width(e, signals)
        }
        IrExpr::Concat(items) => {
            // Elemen concat SELF-DETERMINED (LRM §11.8.1) — konteks luar
            // TIDAK boleh masuk (wrap_cast ke konteks melipatgandakan lebar
            // elemen → concat ter-truncate; regression `{(b<a), !(...)}`
            // golden 0x3 mivon 0x1). Descend hanya dengan lebar elemen
            // sendiri agar op context-determined INTERNAL saling di-size.
            for it in items.iter_mut() {
                let wi = expr_approx_width(it, signals).max(1);
                let _ = propagate_context_width(it, wi, signals);
            }
            expr_approx_width(e, signals)
        }
        _ => expr_approx_width(e, signals),
    }
}

/// LRM §12.5: ekspresi `case` dan SELURUH label di-size mutual ke lebar
/// terlebar SEBELUM evaluasi — op context-determined bersarang pada
/// selector (mis. `~(^(...))`) mengubah NILAI berdasarkan lebar akhir.
/// Runtime memang melakukan zero-extension saat perbandingan, tapi itu
/// terlambat: extension pasca-evaluasi tidak mengubah nilai op yang sudah
/// dihitung pada lebar sempit (`~0` 1-bit = 1, padahal `~0` selebar item =
/// all-ones). Ditemukan fuzz case (seed=139372796, divalidasi Icarus).
pub(crate) fn apply_case_context_width(
    ir_expr: &mut IrExpr,
    items: &mut [IrCaseItem],
    signals: &[SignalInfo],
) {
    let mut wm = expr_approx_width(ir_expr, signals);
    for item in items.iter() {
        for l in &item.labels {
            wm = wm.max(expr_approx_width(l, signals));
        }
    }
    propagate_context_width(ir_expr, wm, signals);
    for item in items.iter_mut() {
        for l in item.labels.iter_mut() {
            let _ = propagate_context_width(l, wm, signals);
        }
    }
}

/// Check signedness mismatch between LHS and RHS at elaboration.

/// LANG-06: posisi source (line, col) ekspresi pertama dalam sequence
/// temporal — untuk record_assertion (key line:col di assertion_stats).
pub(crate) fn sequence_first_loc(seq: &mivon_ast::types::Sequence) -> (usize, usize) {
    use mivon_ast::types::Sequence;
    match seq {
        Sequence::Expr(e) => crate::util::generate::expr_location(e),
        Sequence::Delay(_) | Sequence::DelayRange(_, _) => (0, 0),
        Sequence::Concat(l, _) | Sequence::Or(l, _) | Sequence::And(l, _) => sequence_first_loc(l),
        Sequence::Repeat(s, _) => sequence_first_loc(s),
        Sequence::GotoRepeat(s) => sequence_first_loc(s),
        Sequence::GotoRepeatPlus(s) => sequence_first_loc(s),
        Sequence::Implication(ante, _) => sequence_first_loc(ante),
    }
}

/// Langkah dalam chain member access — field struct atau index array konstanta.
#[derive(Debug, Clone)]
pub(crate) enum ChainStep {
    Field(Symbol),
    Index(i64),
}

/// Deteksi label rentang `[lo:hi]` pada case-inside. Parser merepresentasikan
/// rentang ini sebagai `RangeSelect` dengan base `Value::Decimal(0)` (pola
/// sentinel). Mengembalikan `(lo, hi)` jika cocok.
pub(crate) fn inside_range_bounds(label: &Expr) -> Option<(&Expr, &Expr)> {
    if let Expr::RangeSelect { expr, msb, lsb } = label {
        if matches!(&**expr, Expr::Value(Value::Decimal(0))) {
            return Some((msb, lsb));
        }
    }
    None
}

/// Konversi literal `Expr::Value` menjadi i64 (pola yang sama seperti const-fold
/// case biasa). Non-numerik mengembalikan 0.
pub(crate) fn value_to_i64(v: &Value) -> i64 {
    match v {
        Value::Decimal(d) => *d,
        Value::Hex { bits, .. } => mivon_ast::const_eval::parse_literal(
            bits.trim_start_matches("0x").trim_start_matches("0X"),
            16,
        )
        .unwrap_or(0),
        Value::Binary { bits, .. } => mivon_ast::const_eval::parse_literal(
            bits.trim_start_matches("0b").trim_start_matches("0B"),
            2,
        )
        .unwrap_or(0),
        Value::Octal { bits, .. } => mivon_ast::const_eval::parse_literal(
            bits.trim_start_matches("0o").trim_start_matches("0O"),
            8,
        )
        .unwrap_or(0),
        Value::Real(_) => 0,
    }
}

/// SIM-29: ekstrak baris sumber statement (1-based, koordinat output
/// preprocessed) dari AST. Memakai `expr_location` pada ekspresi utama
/// statement (lhs/cond/expr/delay — yang membawa line/col dari parser).
/// Statement tanpa ekspresi pembawa line mengembalikan 0 → tidak dicatat di
/// `stmt_lines` → tidak ikut ter-exclude (statement kosong/null tidak punya
/// makna line coverage).
pub(crate) fn stmt_source_line(s: &Stmt) -> usize {
    use crate::util::generate::expr_location;
    match s {
        Stmt::SysCall { line, .. } => *line,
        Stmt::Assert { cond, .. }
        | Stmt::Assume { cond, .. }
        | Stmt::Cover { cond, .. }
        | Stmt::Expect { cond, .. } => expr_location(cond).0,
        Stmt::BlockingAssign { lhs, .. }
        | Stmt::NonBlockingAssign { lhs, .. }
        | Stmt::StmtAssign { lhs, .. }
        | Stmt::Force { lhs, .. } => expr_location(lhs).0,
        Stmt::IfElse { cond, .. }
        | Stmt::UniqueIf { cond, .. }
        | Stmt::PriorityIf { cond, .. }
        | Stmt::Wait { cond, .. } => expr_location(cond).0,
        Stmt::Case { expr, .. }
        | Stmt::CaseX { expr, .. }
        | Stmt::CaseZ { expr, .. }
        | Stmt::UniqueCase { expr, .. }
        | Stmt::PriorityCase { expr, .. }
        | Stmt::Unique0Case { expr, .. }
        | Stmt::CaseInside { expr, .. }
        | Stmt::StmtCase { expr, .. } => expr_location(expr).0,
        Stmt::LoopWhile { cond, .. } | Stmt::DoWhile { cond, .. } => expr_location(cond).0,
        Stmt::LoopFor { cond, .. } => cond.as_ref().map(|c| expr_location(c).0).unwrap_or(0),
        Stmt::Repeat { count, .. } => expr_location(count).0,
        Stmt::Delay { delay, .. } => expr_location(delay).0,
        Stmt::EventControl { events, .. } => events
            .first()
            .map(|e| match e {
                mivon_ast::SensitivityEvent::PosEdge(ex)
                | mivon_ast::SensitivityEvent::NegEdge(ex)
                | mivon_ast::SensitivityEvent::Level(ex) => expr_location(ex).0,
                mivon_ast::SensitivityEvent::Wildcard | mivon_ast::SensitivityEvent::Iff { .. } => {
                    0
                }
            })
            .unwrap_or(0),
        Stmt::Return(Some(e)) => expr_location(e).0,
        _ => 0,
    }
}

/// Nama statis konstruk Stmt untuk instrumentasi DBG_STMT.
pub(crate) fn stmt_kind_name(s: &Stmt) -> &'static str {
    match s {
        Stmt::Block { .. } => "block",
        Stmt::NamedBlock { .. } => "named_block",
        Stmt::BlockingAssign { .. } => "blocking_assign",
        Stmt::NonBlockingAssign { .. } => "nonblocking_assign",
        Stmt::StmtAssign { .. } => "stmt_assign",
        Stmt::IfElse { .. } => "if",
        Stmt::Case { .. } => "case",
        Stmt::CaseX { .. } => "casex",
        Stmt::CaseZ { .. } => "casez",
        Stmt::UniqueCase { .. } => "unique_case",
        Stmt::PriorityCase { .. } => "priority_case",
        Stmt::Unique0Case { .. } => "unique0_case",
        Stmt::CaseInside { .. } => "case_inside",
        Stmt::PropertySeq { .. } => "property_seq",
        Stmt::Assert { .. } => "assert",
        Stmt::Assume { .. } => "assume",
        Stmt::Cover { .. } => "cover",
        Stmt::Expect { .. } => "expect",
        Stmt::WaitOrder { .. } => "wait_order",
        Stmt::UniqueIf { .. } => "unique_if",
        Stmt::PriorityIf { .. } => "priority_if",
        Stmt::Delay { .. } => "delay",
        Stmt::EventControl { .. } => "event_control",
        Stmt::EventTrigger { .. } => "event_trigger",
        Stmt::Wait { .. } => "wait",
        Stmt::WaitFork => "wait_fork",
        Stmt::LoopForever { .. } => "forever",
        Stmt::LoopFor { .. } => "for",
        Stmt::LoopWhile { .. } => "while",
        Stmt::DoWhile { .. } => "do_while",
        Stmt::Repeat { .. } => "repeat",
        Stmt::ForeachLoop { .. } => "foreach",
        Stmt::Fork { .. } => "fork",
        Stmt::SysCall { .. } => "syscall",
        Stmt::SysFinish => "sys_finish",
        Stmt::Disable { .. } => "disable",
        Stmt::Force { .. } => "force",
        Stmt::Release { .. } => "release",
        Stmt::Deassign { .. } => "deassign",
        Stmt::Return { .. } => "return",
        Stmt::Null => "null",
        Stmt::Expr { .. } => "expr",
        Stmt::StmtCase { .. } => "stmt_case",
        Stmt::RandCase { .. } => "randcase",
        Stmt::RandSequence { .. } => "randsequence",
        Stmt::Break => "break",
        Stmt::Continue => "continue",
    }
}

/// Dump + reset agregat waktu per konstruk Stmt (DBG_STMT). Dipanggil per
/// module oleh elaborator setelah items loop.
pub(crate) fn stmt_dbg_dump(module: &str) {
    thread_local! {
        static DBG_STMT_TIME: std::cell::RefCell<std::collections::HashMap<&'static str, (u64, u64)>> =
            std::cell::RefCell::new(std::collections::HashMap::new());
    }
    let total = DBG_STMT_TIME.with(|cell| {
        let mut m = cell.borrow_mut();
        let items: Vec<_> = m.drain().collect();
        items
    });
    if total.is_empty() {
        return;
    }
    let sum_ns: u64 = total.iter().map(|(_, (_, t))| *t).sum();
    let sum_n: u64 = total.iter().map(|(_, (n, _))| *n).sum();
    eprintln!(
        "[DBG-STMT] {}: {} stmts in {:.2}s",
        module,
        sum_n,
        sum_ns as f64 / 1e9
    );
    let mut sorted: Vec<_> = total.into_iter().collect();
    sorted.sort_by_key(|(_, (_, t))| std::cmp::Reverse(*t));
    for (k, (n, t)) in sorted.iter().take(10) {
        eprintln!(
            "  {:<18} {:>8} stmts  {:>8.2}s  ({:>5.1}%)",
            k,
            n,
            *t as f64 / 1e9,
            (*t as f64 / sum_ns as f64) * 100.0
        );
    }
}
