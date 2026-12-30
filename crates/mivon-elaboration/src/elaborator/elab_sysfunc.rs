use super::super::util::*;
use super::Elaborator;
use super::*;
use mivon_ast::*;
use mivon_core::diagnostics::diagnostic::DiagCode;
use mivon_core::error::SimError;
use mivon_core::intern::Symbol;
use mivon_ir::*;
use std::collections::HashMap;

// Elaborasi pemanggilan fungsi sistem ($...).

impl Elaborator {
    pub(crate) fn elaborate_sys_func_call(
        &self,
        name: &Symbol,
        args: &[Expr],
        line: &usize,
        col: &usize,
        signal_map: &HashMap<Symbol, SignalId>,
        signals: &[SignalInfo],
    ) -> Result<IrExpr, SimError> {
        match name.as_str() {
            "$signed" => {
                if args.len() != 1 {
                    return Err(self.elab_diag_at(
                        DiagCode::ParamMismatch,
                        "$signed requires exactly one argument",
                        *line,
                        *col,
                    ));
                }
                let inner = self.elaborate_expr(&args[0], signal_map, signals)?;
                Ok(IrExpr::Signed(Box::new(inner)))
            }
            "$unsigned" => {
                if args.len() != 1 {
                    return Err(self.elab_diag_at(
                        DiagCode::ParamMismatch,
                        "$unsigned requires exactly one argument",
                        *line,
                        *col,
                    ));
                }
                // LRM §6.24.3: $unsigned(x) memperlakukan x sebagai UNSIGNED
                // (ekstensi nol saat penugasan/lebar-konteks, perbandingan &
                // shift logis). Tidak ada varian IrExpr "Unsigned" — gunakan
                // ekivalensi LRM §11.8.1: concat satu-elemen `{x}` bernilai x
                // dengan signedness UNSIGNED (is_signed_expr(Concat) = false).
                // Dulu di-emit sebagai x polos → `$unsigned(sn)` (signed
                // signal) tetap signed → sign-extend (probe q07: 0xFFFFFFFC
                // padahal harus 0xFC).
                let inner = self.elaborate_expr(&args[0], signal_map, signals)?;
                Ok(IrExpr::Concat(vec![inner]))
            }
            "$clog2" => {
                if let Some(arg) = args.first() {
                    match const_eval_params(arg, &self.param_vals) {
                        Ok(val) => {
                            if val <= 1 {
                                return Ok(IrExpr::Const(LogicVec::from_u64(0, 32)));
                            }
                            let n = val as u64;
                            let msb = (64 - n.leading_zeros()) as u64;
                            let result = if n.is_power_of_two() { msb - 1 } else { msb };
                            Ok(IrExpr::Const(LogicVec::from_u64(result, 32)))
                        }
                        Err(e) => {
                            // F40: argumen $clog2 runtime (sinyal / ekspresi
                            // non-konstan seperti `$countones(wstrb)`) — emit
                            // SysFunc runtime, bukan hard error. Engine
                            // mengevaluasi $clog2 di runtime.
                            let (l, c) = expr_location(arg);
                            let _ = e;
                            let ir_arg = self.elaborate_expr(arg, signal_map, signals)?;
                            Ok(IrExpr::SysFunc {
                                name: Symbol::intern("$clog2"),
                                args: vec![ir_arg],
                                line: l,
                                col: c,
                            })
                        }
                    }
                } else {
                    Err(self.elab_diag_at(
                        DiagCode::ParamMismatch,
                        "$clog2 requires one argument",
                        *line,
                        *col,
                    ))
                }
            }
            "$bits" => {
                if let Some(arg) = args.first() {
                    // Signal: SignalInfo.width ALREADY includes unpacked array
                    // depth (total_width = elem_width * depth di-set saat elaborasi).
                    // Jangan kalikan lagi dgn array_depth — itu double-count.
                    let width = resolve_expr_signal(arg, signal_map)
                        .map(|sig_id| {
                            let info = &signals[sig_id];
                            info.width
                        })
                        .or_else(|| self.try_array_param_bits(arg))
                        .or_else(|| {
                            // Typedef (termasuk lokal module): self.typedef_map
                            // dihitung PENUH (range + packed dims + struct fields
                            // via resolve_typedef_width_dims) saat pemrosesan
                            // ModuleItem::Typedef. JANGAN pakai compute_expr_width
                            // utk nama typedef — arm param-nya menghitung
                            // min-bits NILAI (byte_t=8 → 4) & resolve_typedef_
                            // ident_width mengabaikan td.range (logic [7:0] → 1)
                            // → $bits(byte_t)=4 / $bits(pkt_t)=4 (probe q13/q14).
                            match arg {
                                Expr::Ident { name, .. } => self.typedef_map.get(name).copied(),
                                _ => None,
                            }
                        })
                        .or_else(|| {
                            // ELAB-13 butir (7)/(15): `$bits(param)` memakai
                            // lebar DEKLARASI parameter (param_bits_widths:
                            // range tanpa cap, dtype via DataType::width,
                            // literal default), bukan min-bits nilai
                            // (compute_expr_width) — `parameter [7:0] Q = 1`
                            // -> 8, `parameter P = 1` -> 32, `signed int` ->
                            // 32, `[127:0]` -> 128.
                            match arg {
                                Expr::Ident { name, .. } => {
                                    self.param_bits_widths.get(name).copied().or_else(|| {
                                        // Nama hasil rename generate
                                        // (`g[0].FP`) — lebar deklarasi sama
                                        // untuk semua iterasi.
                                        let txt = name.as_str();
                                        if txt.contains('[') {
                                            txt.rsplit_once('.').and_then(|(_, local)| {
                                                self.param_bits_widths
                                                    .get(&Symbol::intern(local))
                                                    .copied()
                                            })
                                        } else {
                                            None
                                        }
                                    })
                                }
                                _ => None,
                            }
                        })
                        .or_else(|| {
                            compute_expr_width(
                                arg,
                                signal_map,
                                signals,
                                &self.param_vals,
                                &self.package_symbols,
                            )
                            .ok()
                        })
                        .ok_or_else(|| {
                            self.elab_diag_at(
                                DiagCode::ModuleNotFound,
                                "$bits argument must resolve to a signal or computable expression",
                                *line,
                                *col,
                            )
                        })?;
                    Ok(IrExpr::Const(LogicVec::from_u64(width as u64, 32)))
                } else {
                    Err(self.elab_diag_at(
                        DiagCode::ParamMismatch,
                        "$bits requires one argument",
                        *line,
                        *col,
                    ))
                }
            }
            "$high" => {
                if let Some(arg) = args.first() {
                    let sig_id = resolve_expr_signal(arg, signal_map).ok_or_else(|| {
                        self.elab_diag_at(
                            DiagCode::ModuleNotFound,
                            "$high argument must resolve to a signal",
                            *line,
                            *col,
                        )
                    })?;
                    let info = &signals[sig_id];
                    let high = info.msb.max(info.lsb);
                    Ok(IrExpr::Const(LogicVec::from_u64(high as u64, 32)))
                } else {
                    Err(self.elab_diag_at(
                        DiagCode::ParamMismatch,
                        "$high requires one argument",
                        *line,
                        *col,
                    ))
                }
            }
            "$low" => {
                if let Some(arg) = args.first() {
                    let sig_id = resolve_expr_signal(arg, signal_map).ok_or_else(|| {
                        self.elab_diag_at(
                            DiagCode::ModuleNotFound,
                            "$low argument must resolve to a signal",
                            *line,
                            *col,
                        )
                    })?;
                    let info = &signals[sig_id];
                    let low = info.msb.min(info.lsb);
                    Ok(IrExpr::Const(LogicVec::from_u64(low as u64, 32)))
                } else {
                    Err(self.elab_diag_at(
                        DiagCode::ParamMismatch,
                        "$low requires one argument",
                        *line,
                        *col,
                    ))
                }
            }
            "$left" => {
                if let Some(arg) = args.first() {
                    let sig_id = resolve_expr_signal(arg, signal_map).ok_or_else(|| {
                        self.elab_diag_at(
                            DiagCode::ModuleNotFound,
                            "$left argument must resolve to a signal",
                            *line,
                            *col,
                        )
                    })?;
                    let info = &signals[sig_id];
                    Ok(IrExpr::Const(LogicVec::from_u64(info.msb as u64, 32)))
                } else {
                    Err(self.elab_diag_at(
                        DiagCode::ParamMismatch,
                        "$left requires one argument",
                        *line,
                        *col,
                    ))
                }
            }
            "$right" => {
                if let Some(arg) = args.first() {
                    let sig_id = resolve_expr_signal(arg, signal_map).ok_or_else(|| {
                        self.elab_diag_at(
                            DiagCode::ModuleNotFound,
                            "$right argument must resolve to a signal",
                            *line,
                            *col,
                        )
                    })?;
                    let info = &signals[sig_id];
                    Ok(IrExpr::Const(LogicVec::from_u64(info.lsb as u64, 32)))
                } else {
                    Err(self.elab_diag_at(
                        DiagCode::ParamMismatch,
                        "$right requires one argument",
                        *line,
                        *col,
                    ))
                }
            }
            "$size" => {
                if let Some(arg) = args.first() {
                    let sig_id = resolve_expr_signal(arg, signal_map).ok_or_else(|| {
                        self.elab_diag_at(
                            DiagCode::ModuleNotFound,
                            "$size argument must resolve to a signal",
                            *line,
                            *col,
                        )
                    })?;
                    let info = &signals[sig_id];
                    // Dimensi: unpacked dulu, lalu packed (urutan LRM).
                    let mut dims: Vec<usize> = Vec::new();
                    dims.extend(info.array_dims.iter().copied());
                    dims.extend(info.packed_dims.iter().copied());
                    // packed_dims hanya terisi untuk packed multi-dimensi;
                    // untuk range tunggal [7:0] pakai lebar elemen.
                    if info.packed_dims.is_empty() && info.width > 1 {
                        dims.push(info.elem_width.max(1));
                    }
                    // $size(arr[, dim]) — dim default 1.
                    let dim = args
                        .get(1)
                        .and_then(|a| const_eval_params(a, &self.param_vals).ok())
                        .unwrap_or(1);
                    let size = if dim >= 1 && (dim as usize) <= dims.len() {
                        dims[dim as usize - 1]
                    } else if info.array_depth > 1 {
                        info.array_depth
                    } else if info.packed_dims.len() > 1 {
                        info.packed_dims[0]
                    } else {
                        info.width
                    };
                    Ok(IrExpr::Const(LogicVec::from_u64(size as u64, 32)))
                } else {
                    Err(self.elab_diag_at(
                        DiagCode::ParamMismatch,
                        "$size requires one argument",
                        *line,
                        *col,
                    ))
                }
            }
            "$countones" => {
                if let Some(arg) = args.first() {
                    let ir_arg = self.elaborate_expr(arg, signal_map, signals)?;
                    if let Ok(val) = const_eval_params(arg, &self.param_vals) {
                        let count = (0..64).filter(|i| (val >> i) & 1 == 1).count() as u64;
                        Ok(IrExpr::Const(LogicVec::from_u64(count, 32)))
                    } else {
                        Ok(IrExpr::SysFunc {
                            name: Symbol::intern("$countones"),
                            args: vec![ir_arg],
                            line: *line,
                            col: *col,
                        })
                    }
                } else {
                    Err(self.elab_diag_at(
                        DiagCode::ParamMismatch,
                        "$countones requires one argument",
                        *line,
                        *col,
                    ))
                }
            }
            "$countbits" => {
                if args.is_empty() {
                    return Err(self.elab_diag_at(
                        DiagCode::ParamMismatch,
                        "$countbits requires at least one argument",
                        *line,
                        *col,
                    ));
                }
                let mut ir_args = Vec::with_capacity(args.len());
                for a in args {
                    ir_args.push(self.elaborate_expr(a, signal_map, signals)?);
                }
                // Constant-fold hanya bila semua arg konstanta: hitung bit yang
                // cocok dengan salah satu control_bit (LRM 1800 §20.9).
                let mut const_vals: Vec<i64> = Vec::with_capacity(args.len());
                let mut all_const = true;
                for a in args {
                    match const_eval_params(a, &self.param_vals) {
                        Ok(v) => const_vals.push(v),
                        Err(_) => {
                            all_const = false;
                            break;
                        }
                    }
                }
                if all_const {
                    let val = const_vals[0] as u64;
                    let controls: Vec<u64> =
                        const_vals[1..].iter().map(|v| (*v as u64) & 1).collect();
                    // Batasi ke lebar operand (bukan 64) — literal 8-bit hanya
                    // punya 8 bit yang dihitung.
                    let width = match ir_args.first() {
                        Some(IrExpr::Const(v)) => v.width,
                        Some(IrExpr::Signal(id, _)) => {
                            signals.get(*id).map(|s| s.width).unwrap_or(64)
                        }
                        _ => 64,
                    }
                    .clamp(1, 64);
                    let count = if controls.is_empty() {
                        0
                    } else {
                        (0..width)
                            .filter(|i| controls.contains(&((val >> i) & 1)))
                            .count() as u64
                    };
                    Ok(IrExpr::Const(LogicVec::from_u64(count, 32)))
                } else {
                    Ok(IrExpr::SysFunc {
                        name: Symbol::intern("$countbits"),
                        args: ir_args,
                        line: *line,
                        col: *col,
                    })
                }
            }
            "$dimensions" => {
                if let Some(arg) = args.first() {
                    // $dimensions returns the number of dimensions of an array
                    // For now, try to resolve from signal info at elaboration time
                    let ir_arg = self.elaborate_expr(arg, signal_map, signals)?;
                    if let Some(sig_id) = resolve_expr_signal(arg, signal_map) {
                        let info = &signals[sig_id];
                        // Packed dimensions + unpacked dimensions
                        let packed_dims = info.packed_dims.len();
                        let unpacked_dims = info.array_dims.len();
                        let dims = packed_dims + unpacked_dims;
                        Ok(IrExpr::Const(LogicVec::from_u64(dims as u64, 32)))
                    } else {
                        Ok(IrExpr::SysFunc {
                            name: Symbol::intern("$dimensions"),
                            args: vec![ir_arg],
                            line: *line,
                            col: *col,
                        })
                    }
                } else {
                    Err(self.elab_diag_at(
                        DiagCode::ParamMismatch,
                        "$dimensions requires one argument",
                        *line,
                        *col,
                    ))
                }
            }
            "$onehot" => {
                if let Some(arg) = args.first() {
                    let ir_arg = self.elaborate_expr(arg, signal_map, signals)?;
                    if let Ok(val) = const_eval_params(arg, &self.param_vals) {
                        let ones = (0..64).filter(|i| (val >> i) & 1 == 1).count();
                        Ok(IrExpr::Const(LogicVec::from_u64(
                            if ones == 1 { 1 } else { 0 },
                            1,
                        )))
                    } else {
                        Ok(IrExpr::SysFunc {
                            name: Symbol::intern("$onehot"),
                            args: vec![ir_arg],
                            line: *line,
                            col: *col,
                        })
                    }
                } else {
                    Err(self.elab_diag_at(
                        DiagCode::ParamMismatch,
                        "$onehot requires one argument",
                        *line,
                        *col,
                    ))
                }
            }
            "$isunknown" => {
                if let Some(arg) = args.first() {
                    let ir_arg = self.elaborate_expr(arg, signal_map, signals)?;
                    if let Ok(val) = const_eval_params(arg, &self.param_vals) {
                        let has_xz = val as u8 >= 0xFE;
                        Ok(IrExpr::Const(LogicVec::from_u64(
                            if has_xz { 1 } else { 0 },
                            1,
                        )))
                    } else {
                        Ok(IrExpr::SysFunc {
                            name: Symbol::intern("$isunknown"),
                            args: vec![ir_arg],
                            line: *line,
                            col: *col,
                        })
                    }
                } else {
                    Err(self.elab_diag_at(
                        DiagCode::ParamMismatch,
                        "$isunknown requires one argument",
                        *line,
                        *col,
                    ))
                }
            }
            "$onehot0" => {
                if let Some(arg) = args.first() {
                    let ir_arg = self.elaborate_expr(arg, signal_map, signals)?;
                    if let Ok(val) = const_eval_params(arg, &self.param_vals) {
                        let ones = (0..64).filter(|i| (val >> i) & 1 == 1).count();
                        Ok(IrExpr::Const(LogicVec::from_u64(
                            if ones <= 1 { 1 } else { 0 },
                            1,
                        )))
                    } else {
                        Ok(IrExpr::SysFunc {
                            name: Symbol::intern("$onehot0"),
                            args: vec![ir_arg],
                            line: *line,
                            col: *col,
                        })
                    }
                } else {
                    Err(self.elab_diag_at(
                        DiagCode::ParamMismatch,
                        "$onehot0 requires one argument",
                        *line,
                        *col,
                    ))
                }
            }
            "$cast" => {
                if args.len() >= 2 {
                    let ir_dest = self.elaborate_expr(&args[0], signal_map, signals)?;
                    let ir_src = self.elaborate_expr(&args[1], signal_map, signals)?;
                    Ok(IrExpr::SysFunc {
                        name: Symbol::intern("$cast"),
                        args: vec![ir_dest, ir_src],
                        line: *line,
                        col: *col,
                    })
                } else {
                    Err(self.elab_diag_at(
                        DiagCode::ParamMismatch,
                        "$cast requires two arguments",
                        *line,
                        *col,
                    ))
                }
            }
            "$typename" => {
                if let Some(arg) = args.first() {
                    let type_name = self.resolve_typename_for_expr(arg, signal_map, signals);
                    Ok(IrExpr::Const(LogicVec::from_string(&type_name)))
                } else {
                    Err(self.elab_diag_at(
                        DiagCode::ParamMismatch,
                        "$typename requires one argument",
                        *line,
                        *col,
                    ))
                }
            }
            _ => {
                let ir_args: Result<Vec<IrExpr>, SimError> = args
                    .iter()
                    .map(|a| self.elaborate_expr(a, signal_map, signals))
                    .collect();
                Ok(IrExpr::SysFunc {
                    name: *name,
                    args: ir_args?,
                    line: *line,
                    col: *col,
                })
            }
        }
    }

    //     Sisa arm ekor `elaborate_expr`: FuncCall non-sistem ("new", method /
    //     user / DPI), String, MethodCall, MemberAccess, Null, Inside,
    //     StreamingConcat, Dist, Cast, StructLit.
}
