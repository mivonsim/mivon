use mivon_ir::*;

/// Potong elemen `q[a..b]` dari sebuah queue/dynamic array, dengan clamping ke
/// panjang AKTUAL `val` (LRM 1800 §7.12.1): bila indeks awal di luar batas →
/// queue KOSONG; batas atas di-clamp ke `size-1`. `start..=end` adalah bit-range
/// ber-align elemen (`ew` bit/elem, `start` = `a*ew`, `end` = `(b+1)*ew-1`).
/// Mengembalikan `count*ew` bit (0 bit = queue kosong).
pub(crate) fn clamp_queue_element_slice(
    val: &LogicVec,
    ew: usize,
    start: usize,
    end: usize,
) -> LogicVec {
    let ew = ew.max(1);
    let n = val.bits.len() / ew; // jumlah elemen aktual
    let a = start / ew; // elemen awal (inklusif)
    let b_excl = end.saturating_add(1) / ew; // elemen akhir (eksklusif)
    if a >= n || a >= b_excl {
        return LogicVec::new(0);
    }
    let hi = b_excl.min(n);
    let w = (hi - a) * ew;
    let from = a * ew;
    LogicVec {
        width: w,
        bits: val.bits[from..from + w].to_vec(),
    }
}

pub(crate) fn signed_raw_operand(e: &IrExpr, v: &LogicVec, signals: &[SignalInfo]) -> LogicVec {
    // Cast/Signed wrapper — buka; lebar asli ada di inner signal.
    if let IrExpr::Signed(inner) = e {
        return signed_raw_operand(inner, v, signals);
    }
    if let IrExpr::Cast { expr: inner, .. } = e {
        return signed_raw_operand(inner, v, signals);
    }
    let w = match e {
        IrExpr::Signal(id, _) | IrExpr::BitSelect(id, _) | IrExpr::RangeSelect(id, ..) => signals
            .get(*id)
            .map(|s| s.width.min(v.width))
            .unwrap_or(v.width),
        _ => v.width,
    };
    let bits = v.bits.iter().take(w).cloned().collect();
    LogicVec {
        bits,
        width: w.max(1),
    }
}
