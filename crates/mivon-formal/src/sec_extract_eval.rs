use super::*;
use super::sec_model_check::SecExpr;
use super::sec_model_check::*;

pub trait ProcessName {
    fn name(&self) -> String;
}

impl ProcessName for mivon_ir::Process {
    fn name(&self) -> String {
        match self {
            mivon_ir::Process::Combinational { name, .. }
            | mivon_ir::Process::CombReactive { name, .. }
            | mivon_ir::Process::Sequential { name, .. }
            | mivon_ir::Process::Initial { name, .. }
            | mivon_ir::Process::Final { name, .. }
            | mivon_ir::Process::AlwaysWithDelay { name, .. } => name.as_str().to_string(),
        }
    }
}

/// Konteks ekstraksi: persamaan sinyal (miliknya) + tabel nama/lebar + daftar input.
pub struct Extract {
    pub eq: HashMap<usize, mivon_ir::IrExpr>,
    pub names: Vec<String>,
    pub widths: Vec<u32>,
    pub inputs: Vec<usize>,
}

impl Extract {
    pub fn name(&self, id: usize) -> Result<&str, String> {
        self.names
            .get(id)
            .map(String::as_str)
            .ok_or_else(|| format!("SignalId {id} di luar tabel sinyal"))
    }

    pub fn width(&self, id: usize) -> u32 {
        self.widths.get(id).copied().unwrap_or(0)
    }

    /// Kumpulkan persamaan `signal = rhs` dari body proses kombinasional.
    ///
    /// Urutan assignment TIDAK dipakai sebagai urutan eksekusi: nilai tunak
    /// proses kombinasional adalah fixed point persamaan. Prasyaratnya
    /// sensitivity list lengkap (dicek `sensitivity_covers_reads`); kalau tidak,
    /// proses itu latch dan model persamaan simultan akan salah.
    pub fn collect(&mut self, body: &[mivon_ir::IrStmt]) -> Result<(), String> {
        use mivon_ir::{IrLValue, IrStmt};

        for stmt in body {
            match stmt {
                IrStmt::BlockingAssign {
                    lhs: IrLValue::Signal(id, _),
                    rhs,
                    delay: None,
                } => {
                    let name = self.name(*id)?.to_string();
                    if self.eq.insert(*id, rhs.clone()).is_some() {
                        return Err(format!("sinyal {name} ditulis lebih dari sekali"));
                    }
                }
                IrStmt::BlockingAssign { delay: Some(_), .. } => {
                    return Err("BlockingAssign berdelay tidak didukung SEC".to_string())
                }
                IrStmt::BlockingAssign { .. } => {
                    return Err("assignment ke seleksi bit/array tidak didukung SEC".to_string())
                }
                IrStmt::Case {
                    expr: case_expr,
                    items,
                    default,
                    ..
                } => self.collect_case(case_expr, items, default)?,
                IrStmt::If {
                    cond,
                    true_branch,
                    false_branch,
                } => self.collect_if(cond, true_branch, false_branch)?,
                other => {
                    return Err(format!(
                        "statement {other:?} belum didukung ekstraksi SEC (hanya BlockingAssign, case, if)"
                    ))
                }
            }
        }
        Ok(())
    }

    /// Konversi case ke nested cond ? val : ... : default dan catat ke eq.
    ///
    /// Hanya didukung bila semua cabang serta default meng-assign ke satu
    /// sinyal yang sama (mis. always_comb case yang meng-assign y).
    pub fn collect_case(
        &mut self,
        case_expr: &mivon_ir::IrExpr,
        items: &[mivon_ir::IrCaseItem],
        default: &[mivon_ir::IrStmt],
    ) -> Result<(), String> {
        let mut assigned: Option<usize> = None;
        let mut branches: Vec<(mivon_ir::IrExpr, mivon_ir::IrExpr)> = Vec::new();
        for item in items {
            let cond = self.case_condition(case_expr, &item.labels)?;
            let val = self.case_branch_value(&item.body, &mut assigned)?;
            branches.push((cond, val));
        }
        let default_val = self.default_value(default, &mut assigned)?;
        let nested = Self::build_nested_cond(branches, default_val);
        if let Some(id) = assigned {
            self.eq.insert(id, nested);
        }
        Ok(())
    }

    /// Konversi `if cond { ... } else { ... }` ke `cond ? true_val : false_val`.
    pub fn collect_if(
        &mut self,
        cond: &mivon_ir::IrExpr,
        true_branch: &[mivon_ir::IrStmt],
        false_branch: &[mivon_ir::IrStmt],
    ) -> Result<(), String> {
        let mut assigned: Option<usize> = None;
        let true_val = self.case_branch_value(true_branch, &mut assigned)?;
        let false_val = self.case_branch_value(false_branch, &mut assigned)?;
        let nested = mivon_ir::IrExpr::Cond(
            Box::new(cond.clone()),
            Box::new(true_val),
            Box::new(false_val),
        );
        if let Some(id) = assigned {
            self.eq.insert(id, nested);
        }
        Ok(())
    }

    /// Kondisi case = OR over label dari `(case_expr == label)`.
    pub fn case_condition(
        &self,
        case_expr: &mivon_ir::IrExpr,
        labels: &[mivon_ir::IrExpr],
    ) -> Result<mivon_ir::IrExpr, String> {
        let mut cond: Option<mivon_ir::IrExpr> = None;
        for label in labels {
            let eq = mivon_ir::IrExpr::BinaryOp(
                mivon_ir::BinaryIrOp::Eq,
                Box::new(case_expr.clone()),
                Box::new(label.clone()),
            );
            cond = Some(match cond {
                Some(c) => mivon_ir::IrExpr::BinaryOp(
                    mivon_ir::BinaryIrOp::BitOr,
                    Box::new(c),
                    Box::new(eq),
                ),
                None => eq,
            });
        }
        Ok(
            cond.unwrap_or(mivon_ir::IrExpr::Const(mivon_core::LogicVec::from_u64(
                0, 1,
            ))),
        )
    }

    /// Nilai RHS dari satu BlockingAssign ke sinyal; catat sinyal yang di-assign.
    pub fn case_branch_value(
        &mut self,
        body: &[mivon_ir::IrStmt],
        assigned: &mut Option<usize>,
    ) -> Result<mivon_ir::IrExpr, String> {
        use mivon_ir::{IrLValue, IrStmt};
        // Elaborasi sering membungkus cabang case/if dalam Block { ... }.
        let body = match body {
            [IrStmt::Block { stmts }] => &stmts[..],
            b => b,
        };
        match body {
            [IrStmt::BlockingAssign {
                lhs: IrLValue::Signal(id, _),
                rhs,
                delay: None,
            }] => {
                if let Some(prev) = assigned {
                    if *prev != *id {
                        return Err(format!(
                            "case/if meng-assign ke beberapa sinyal ({} dan {}) — SEC belum mendukung",
                            self.name(*prev)?,
                            self.name(*id)?
                        ));
                    }
                }
                *assigned = Some(*id);
                Ok(rhs.clone())
            }
            _ => Err(format!(
                "case/if body harus satu BlockingAssign ke sinyal, dapat {n} pernyataan: {body:?}",
                n = body.len(),
                body = body
            )),
        }
    }

    /// Nilai default (bisa kosong → 0).
    pub fn default_value(
        &mut self,
        body: &[mivon_ir::IrStmt],
        assigned: &mut Option<usize>,
    ) -> Result<mivon_ir::IrExpr, String> {
        if body.is_empty() {
            return Ok(mivon_ir::IrExpr::Const(mivon_core::LogicVec::from_u64(
                0, 1,
            )));
        }
        self.case_branch_value(body, assigned)
    }

    /// Susun nested `cond ? val : ... : default` (fold kanan-ke-kiri).
    pub fn build_nested_cond(
        branches: Vec<(mivon_ir::IrExpr, mivon_ir::IrExpr)>,
        default: mivon_ir::IrExpr,
    ) -> mivon_ir::IrExpr {
        let mut acc = default;
        for (cond, val) in branches.into_iter().rev() {
            acc = mivon_ir::IrExpr::Cond(Box::new(cond), Box::new(val), Box::new(acc));
        }
        acc
    }

    /// Ekspresi SEC untuk sinyal: persamaan (jika ada) lalu substitusi
    /// rekursif, diakhiri resize ke lebar deklarasi sinyal itu.
    pub fn resolve(&self, id: usize, stack: &mut Vec<usize>) -> Result<SecExpr, String> {
        let name = self.name(id)?;
        let Some(rhs) = self.eq.get(&id) else {
            if self.inputs.contains(&id) {
                return Ok(SecExpr::Input(name.to_string()));
            }
            return Err(format!("sinyal {name} tidak punya driver kombinasional"));
        };
        if stack.contains(&id) {
            return Err(format!("loop kombinasional terdeteksi pada sinyal {name}"));
        }
        stack.push(id);
        // pop() harus tetap jalan walau lowering/substitusi error (stack dipakai
        // ulang bila resolve dimemoized nanti).
        let result =
            expr_from_ir(rhs, &self.names).and_then(|lowered| self.substitute(&lowered, stack));
        stack.pop();
        let out = result?;
        let w = self.width(id);
        let natural = natural_width(&out, &self.names, &self.widths);
        if natural < w && !widen_safe(&out, is_signed(&out)) {
            return Err(format!(
                "assignment ke {name} butuh context width SV (hasil signed aritmetika di-sign-extend) — belum dimodelkan SEC"
            ));
        }
        // Assignment ke sinyal unsigned menghapus tanda RHS, jadi bungkus
        // Resize juga saat lebar sama (kalau tidak, penanda Signed bocor ke
        // pembacaan berikutnya dan melebar salah).
        if natural == w && !is_signed(&out) {
            Ok(out)
        } else {
            Ok(SecExpr::Resize(Box::new(out), w))
        }
    }

    /// Ganti setiap `Input(nama)` yang punya persamaan dengan ekspresinya.
    pub fn substitute(&self, expr: &SecExpr, stack: &mut Vec<usize>) -> Result<SecExpr, String> {
        let mut recur = |e: &SecExpr| self.substitute(e, stack);
        Ok(match expr {
            SecExpr::Input(name) => match self.names.iter().position(|n| n == name) {
                // Nama yang bukan input wajib punya persamaan; resolve() yang
                // memutuskan (dan melaporkan sinyal internal tanpa driver).
                Some(id) if !self.inputs.contains(&id) => self.resolve(id, stack)?,
                _ => expr.clone(),
            },
            SecExpr::Const(..) => expr.clone(),
            SecExpr::Resize(a, w) => SecExpr::Resize(Box::new(recur(a)?), *w),
            SecExpr::Signed(a) => SecExpr::Signed(Box::new(recur(a)?)),
            SecExpr::Not(a) => SecExpr::Not(Box::new(recur(a)?)),
            SecExpr::Neg(a) => SecExpr::Neg(Box::new(recur(a)?)),
            SecExpr::And(a, b) => SecExpr::And(Box::new(recur(a)?), Box::new(recur(b)?)),
            SecExpr::Or(a, b) => SecExpr::Or(Box::new(recur(a)?), Box::new(recur(b)?)),
            SecExpr::Xor(a, b) => SecExpr::Xor(Box::new(recur(a)?), Box::new(recur(b)?)),
            SecExpr::Add(a, b) => SecExpr::Add(Box::new(recur(a)?), Box::new(recur(b)?)),
            SecExpr::Sub(a, b) => SecExpr::Sub(Box::new(recur(a)?), Box::new(recur(b)?)),
            SecExpr::Mul(a, b) => SecExpr::Mul(Box::new(recur(a)?), Box::new(recur(b)?)),
            SecExpr::Eq(a, b) => SecExpr::Eq(Box::new(recur(a)?), Box::new(recur(b)?)),
            SecExpr::Mux(s, t, f) => SecExpr::Mux(
                Box::new(recur(s)?),
                Box::new(recur(t)?),
                Box::new(recur(f)?),
            ),
            SecExpr::Concat(parts) => {
                SecExpr::Concat(parts.iter().map(recur).collect::<Result<Vec<_>, _>>()?)
            }
        })
    }
}

/// Initializer konstanta (port/deklarasi): hanya nilai t=0, bukan state.
fn is_constant_init(body: &[mivon_ir::IrStmt]) -> bool {
    use mivon_ir::IrStmt;
    !body.is_empty()
        && body.iter().all(|s| {
            matches!(
                s,
                IrStmt::BlockingAssign {
                    rhs,
                    delay: None,
                    ..
                } if is_const_rhs(rhs)
            )
        })
}

/// Apakah ekspresi ini konstanta murni (boleh dibungkus `Signed`/`Cast`).
///
/// Bentuk nyata dari elaborator: literal desimal `= 0` menjadi
/// `Signed(Const(0,32))`, bukan `Const` telanjang.
fn is_const_rhs(expr: &mivon_ir::IrExpr) -> bool {
    use mivon_ir::IrExpr;
    match expr {
        IrExpr::Const(_) | IrExpr::FillLit(_) => true,
        IrExpr::Signed(inner) | IrExpr::Cast { expr: inner, .. } => is_const_rhs(inner),
        _ => false,
    }
}

/// Apakah sensitivity list proses `always @(...)` menutup semua sinyal yang
/// dibaca body.
///
/// Sensitivity kosong dianggap lengkap (wildcard/`always @(*)` — elaborator
/// mengisinya dari read-set). Sensitivity parsial (`@(a[0])`) tidak bisa
/// diverifikasi terhadap read-set per-bit, jadi dianggap TIDAK menutup.
/// Kalau ada read di luar daftar, proses menyimpan nilai lama = latch, dan
/// model persamaan simultan SEC akan memberi hasil yang salah.
fn sensitivity_covers_reads(
    body: &[mivon_ir::IrStmt],
    sens: &[mivon_ir::SignalSensitivity],
) -> bool {
    use mivon_ir::IrStmt;
    if sens.is_empty() {
        return true;
    }
    let mut reads = Vec::new();
    for s in body {
        if let IrStmt::BlockingAssign { rhs, .. } = s {
            collect_refs(rhs, &mut reads);
        }
    }
    reads.iter().all(|id| {
        sens.iter()
            .any(|e| e.sig_id == *id && e.msb.is_none() && e.lsb.is_none())
    })
}

/// Kumpulkan semua SignalId yang dibaca sebuah ekspresi.
fn collect_refs(expr: &mivon_ir::IrExpr, out: &mut Vec<usize>) {
    use mivon_ir::IrExpr as E;
    match expr {
        E::Signal(id, _) | E::RangeSelect(id, _, _) | E::BitSelect(id, _) => out.push(*id),
        E::ArrayIndex { sig_id, index, .. } => {
            out.push(*sig_id);
            collect_refs(index, out);
        }
        E::ExprRangeSelect(a, _, _)
        | E::ExprBitSelect(a, _)
        | E::Signed(a)
        | E::Cast { expr: a, .. }
        | E::Replicate(_, a)
        | E::UnaryOp(_, a)
        | E::MemberAccess { obj: a, .. }
        | E::Dist { expr: a, .. }
        | E::IncDec { read: a, .. } => collect_refs(a, out),
        E::ExprPartSelect(a, b, c) => {
            collect_refs(a, out);
            collect_refs(b, out);
            collect_refs(c, out);
        }
        E::BinaryOp(_, a, b) => {
            collect_refs(a, out);
            collect_refs(b, out);
        }
        E::Cond(a, b, c) => {
            collect_refs(a, out);
            collect_refs(b, out);
            collect_refs(c, out);
        }
        E::Concat(items) | E::StreamingConcat { slices: items, .. } => {
            for e in items {
                collect_refs(e, out);
            }
        }
        E::SysFunc { args, .. }
        | E::NewCall { args, .. }
        | E::DpiCall { args, .. }
        | E::FuncCall { args, .. }
        | E::UdpLookup { args, .. } => {
            for e in args {
                collect_refs(e, out);
            }
        }
        E::MethodCall {
            obj,
            args,
            with_clause,
            ..
        } => {
            collect_refs(obj, out);
            for e in args {
                collect_refs(e, out);
            }
            if let Some(w) = with_clause {
                collect_refs(w, out);
            }
        }
        E::Inside { expr, list } => {
            collect_refs(expr, out);
            for e in list {
                collect_refs(e, out);
            }
        }
        E::InsideRange { expr, lo, hi } => {
            collect_refs(expr, out);
            collect_refs(lo, out);
            collect_refs(hi, out);
        }
        E::Const(_)
        | E::FillLit(_)
        | E::String(_)
        | E::This
        | E::HierRef(_)
        | E::VifBinding { .. }
        | E::VirtualIfaceAccess { .. }
        | E::RealConst(_) => {}
    }
}

/// Lebar natural ekspresi SEC (aturan yang sama dengan `eval`: maksimum
/// operand, `Eq` 1 bit, `Resize` lebar target).
fn natural_width(expr: &SecExpr, names: &[String], widths: &[u32]) -> u32 {
    match expr {
        SecExpr::Input(n) => names
            .iter()
            .position(|x| x == n)
            .and_then(|i| widths.get(i).copied())
            .unwrap_or(1),
        SecExpr::Const(_, w) => *w,
        SecExpr::Resize(_, w) => *w,
        SecExpr::Signed(a) | SecExpr::Not(a) | SecExpr::Neg(a) => natural_width(a, names, widths),
        SecExpr::And(a, b)
        | SecExpr::Or(a, b)
        | SecExpr::Xor(a, b)
        | SecExpr::Add(a, b)
        | SecExpr::Sub(a, b)
        | SecExpr::Mul(a, b) => {
            natural_width(a, names, widths).max(natural_width(b, names, widths))
        }
        SecExpr::Eq(..) => 1,
        SecExpr::Mux(_, t, f) => {
            natural_width(t, names, widths).max(natural_width(f, names, widths))
        }
        SecExpr::Concat(parts) => parts.iter().map(|p| natural_width(p, names, widths)).sum(),
    }
}

/// Apakah lvalue ini bisa menulis salah satu sinyal target.
///
/// `HierRef`/`HierRefIndex`/`VifField` tidak bisa dipetakan ke SignalId saat
/// elaborasi, jadi dianggap BISA menulis target (konservatif: lebih baik
/// menolak desain ber-state daripada meloloskan model yang salah).
fn lvalue_may_write(lv: &mivon_ir::IrLValue, targets: &[usize]) -> bool {
    use mivon_ir::IrLValue as L;
    match lv {
        L::Signal(id, _) | L::RangeSelect(id, _, _) | L::BitSelect(id, _) => targets.contains(id),
        L::ArrayIndex { sig_id, .. }
        | L::ArrayRangeSelect { sig_id, .. }
        | L::ArrayBitSelect { sig_id, .. }
        | L::ExprPartSelect { sig_id, .. }
        | L::ObjectField { sig_id, .. } => targets.contains(sig_id),
        L::Concat(parts) => parts.iter().any(|p| lvalue_may_write(p, targets)),
        L::HierRef(_) | L::HierRefIndex { .. } | L::VifField { .. } => true,
    }
}

/// Apakah body menulis salah satu sinyal target (untuk menolak desain ber-state).
fn writes_any(body: &[mivon_ir::IrStmt], targets: &[usize]) -> bool {
    use mivon_ir::IrStmt;
    body.iter().any(|s| match s {
        IrStmt::BlockingAssign { lhs, .. } | IrStmt::NonBlockingAssign { lhs, .. } => {
            lvalue_may_write(lhs, targets)
        }
        IrStmt::Force { lvalue, .. } | IrStmt::Release { lvalue } | IrStmt::Deassign { lvalue } => {
            lvalue_may_write(lvalue, targets)
        }
        IrStmt::Block { stmts } | IrStmt::NamedBlock { stmts, .. } => writes_any(stmts, targets),
        IrStmt::If {
            true_branch,
            false_branch,
            ..
        } => writes_any(true_branch, targets) || writes_any(false_branch, targets),
        IrStmt::Case { items, default, .. } => {
            items.iter().any(|it| writes_any(&it.body, targets)) || writes_any(default, targets)
        }
        IrStmt::LoopFor {
            init, step, body, ..
        } => {
            init.as_deref()
                .is_some_and(|s| writes_any(std::slice::from_ref(s), targets))
                || step
                    .as_deref()
                    .is_some_and(|s| writes_any(std::slice::from_ref(s), targets))
                || writes_any(body, targets)
        }
        IrStmt::LoopWhile { body, .. }
        | IrStmt::LoopDoWhile { body, .. }
        | IrStmt::Repeat { body, .. }
        | IrStmt::Foreach { body, .. }
        | IrStmt::Delay { body, .. }
        | IrStmt::Wait { body, .. }
        | IrStmt::EventControl { body, .. } => writes_any(body, targets),
        IrStmt::Fork { processes, .. } => processes.iter().any(|p| writes_any(p, targets)),
        IrStmt::Assert {
            pass_stmt,
            fail_stmt,
            ..
        }
        | IrStmt::Assume {
            pass_stmt,
            fail_stmt,
            ..
        }
        | IrStmt::Expect {
            pass_stmt,
            fail_stmt,
            ..
        } => writes_any(pass_stmt, targets) || writes_any(fail_stmt, targets),
        IrStmt::Cover { pass_stmt, .. } => writes_any(pass_stmt, targets),
        IrStmt::RandCase { items } => items.iter().any(|(_, b)| writes_any(b, targets)),
        IrStmt::RandSequence { productions } => productions
            .iter()
            .any(|(_, arms)| arms.iter().any(|(_, b)| writes_any(b, targets))),
        IrStmt::WaitOrder { failure_stmts, .. } => writes_any(failure_stmts, targets),
        // $readmem* menulis isi memori (array signal) — konservatif.
        IrStmt::SysCall { name, .. } => matches!(name.as_str(), "$readmemh" | "$readmemb"),
        _ => false,
    })
}

fn input_widths(d: &SecDesign) -> Result<HashMap<String, u32>, String> {
    let mut widths = HashMap::new();
    for (name, width) in &d.inputs {
        if *width == 0 || *width > 64 {
            return Err(format!(
                "input {name}: lebar {width} tidak didukung (1..=64)"
            ));
        }
        if widths.insert(name.clone(), *width).is_some() {
            return Err(format!("input duplikat: {name}"));
        }
    }
    Ok(widths)
}

/// Evaluasi ekspresi menjadi BV Z3 + lebarnya.
pub fn eval(
    expr: &SecExpr,
    env: &HashMap<&str, z3::ast::BV>,
    widths: &HashMap<String, u32>,
) -> Result<(z3::ast::BV, u32), String> {
    match expr {
        SecExpr::Input(name) => {
            let var = env
                .get(name.as_str())
                .ok_or_else(|| format!("input tidak dikenal: {name}"))?;
            let width = *widths
                .get(name)
                .ok_or_else(|| format!("lebar input hilang: {name}"))?;
            Ok((var.clone(), width))
        }
        SecExpr::Const(v, w) => {
            if *w == 0 || *w > 64 {
                return Err(format!("lebar konstanta {w} tidak didukung (1..=64)"));
            }
            Ok((z3::ast::BV::from_u64(*v, *w), *w))
        }
        SecExpr::Resize(inner, w) => {
            if *w == 0 || *w > 64 {
                return Err(format!("lebar resize {w} tidak didukung (1..=64)"));
            }
            let (v, vw) = eval(inner, env, widths)?;
            if vw == *w {
                Ok((v, *w))
            } else if vw < *w {
                if !widen_safe(inner, is_signed(inner)) {
                    return Err(
                        "pelebaran nilai signed hasil aritmetika butuh context width SV — belum dimodelkan SEC"
                            .to_string(),
                    );
                }
                let ext = if is_signed(inner) {
                    v.sign_ext(*w - vw)
                } else {
                    v.zero_ext(*w - vw)
                };
                Ok((ext, *w))
            } else {
                Ok((v.extract(*w - 1, 0), *w))
            }
        }
        // Nilai bertanda: bit-pattern sama; pelebaran ditangani Resize/widen/fit.
        SecExpr::Signed(inner) => eval(inner, env, widths),
        SecExpr::Not(inner) => {
            let (v, w) = eval(inner, env, widths)?;
            Ok((v.bvnot(), w))
        }
        SecExpr::And(l, r) | SecExpr::Or(l, r) | SecExpr::Xor(l, r) => {
            let (lv, lw) = eval(l, env, widths)?;
            let (rv, rw) = eval(r, env, widths)?;
            let (lv, rv, w) = widen(lv, lw, rv, rw, l, r)?;
            let out = match expr {
                SecExpr::And(..) => lv.bvand(&rv),
                SecExpr::Or(..) => lv.bvor(&rv),
                _ => lv.bvxor(&rv),
            };
            Ok((out, w))
        }
        SecExpr::Neg(inner) => {
            let (v, w) = eval(inner, env, widths)?;
            let zero = z3::ast::BV::from_u64(0, w);
            Ok((zero.bvsub(&v), w))
        }
        SecExpr::Add(l, r) | SecExpr::Sub(l, r) | SecExpr::Mul(l, r) => {
            let (lv, lw) = eval(l, env, widths)?;
            let (rv, rw) = eval(r, env, widths)?;
            let (lv, rv, w) = widen(lv, lw, rv, rw, l, r)?;
            let out = match expr {
                SecExpr::Add(..) => lv.bvadd(&rv),
                SecExpr::Sub(..) => lv.bvsub(&rv),
                _ => lv.bvmul(&rv),
            };
            Ok((out, w))
        }
        SecExpr::Eq(l, r) => {
            let (lv, lw) = eval(l, env, widths)?;
            let (rv, rw) = eval(r, env, widths)?;
            let (lv, rv, _) = widen(lv, lw, rv, rw, l, r)?;
            let one = z3::ast::BV::from_u64(1, 1);
            let zero = z3::ast::BV::from_u64(0, 1);
            Ok((lv.eq(&rv).ite(&one, &zero), 1))
        }
        SecExpr::Mux(sel, t, f) => {
            let (sv, sw) = eval(sel, env, widths)?;
            let (tv, tw) = eval(t, env, widths)?;
            let (fv, fw) = eval(f, env, widths)?;
            let zero = z3::ast::BV::from_u64(0, sw);
            let cond = sv.eq(&zero).not();
            let (tv, fv, w) = widen(tv, tw, fv, fw, t, f)?;
            Ok((cond.ite(&tv, &fv), w))
        }
        SecExpr::Concat(parts) => {
            if parts.is_empty() {
                return Err("Concat tanpa operand".to_string());
            }
            let mut total_w = 0u32;
            let mut acc: Option<z3::ast::BV> = None;
            for p in parts {
                let (v, w) = eval(p, env, widths)?;
                total_w += w;
                let prev = acc.take();
                acc = Some(match prev {
                    Some(a) => a.concat(&v),
                    None => v,
                });
            }
            if total_w == 0 || total_w > 64 {
                return Err(format!("lebar Concat {total_w} tidak didukung (1..=64)"));
            }
            Ok((acc.unwrap(), total_w))
        }
    }
}

/// Samakan lebar dua BV (lebar hasil = maksimum).
///
/// SV §11.6.1: bila KEDUA operand signed, keduanya sign-extend; bila salah
/// satu unsigned, keduanya diperlakukan unsigned (zero-extend).
fn widen(
    lv: z3::ast::BV,
    lw: u32,
    rv: z3::ast::BV,
    rw: u32,
    l: &SecExpr,
    r: &SecExpr,
) -> Result<(z3::ast::BV, z3::ast::BV, u32), String> {
    let w = lw.max(rw);
    // Melebarkan operand berarti menghitungnya pada lebar lebih besar; hanya
    // sah bila operasi komutatif dengan ekstensi (lihat widen_safe).
    let both_signed = is_signed(l) && is_signed(r);
    if lw != rw && (!widen_safe(l, both_signed) || !widen_safe(r, both_signed)) {
        return Err(
            "operand dilebarkan ke lebar operand lain (context width SV) — belum dimodelkan SEC"
                .to_string(),
        );
    }
    let ext = |v: z3::ast::BV, from: u32| {
        if from == w {
            v
        } else if both_signed {
            v.sign_ext(w - from)
        } else {
            v.zero_ext(w - from)
        }
    };
    Ok((ext(lv, lw), ext(rv, rw), w))
}

/// Apakah ekspresi ini bertanda (SV: operand signed dan operator yang
/// mempertahankan signedness).
///
/// `Eq` selalu 1 bit unsigned; `Const`/`Input`/`Resize` unsigned kecuali
/// dibungkus [`SecExpr::Signed`].
fn is_signed(expr: &SecExpr) -> bool {
    match expr {
        SecExpr::Signed(_) => true,
        SecExpr::Not(a) | SecExpr::Neg(a) => is_signed(a),
        SecExpr::And(a, b)
        | SecExpr::Or(a, b)
        | SecExpr::Xor(a, b)
        | SecExpr::Add(a, b)
        | SecExpr::Sub(a, b)
        | SecExpr::Mul(a, b) => is_signed(a) && is_signed(b),
        SecExpr::Mux(_, t, f) => is_signed(t) && is_signed(f),
        SecExpr::Concat(_) => false,
        SecExpr::Input(_) | SecExpr::Const(..) | SecExpr::Resize(..) | SecExpr::Eq(..) => false,
    }
}

/// Sesuaikan ekspresi ke lebar deklarasi output: lebih sempit -> ekstensi
/// (sign bila ekspresi bertanda, selain itu nol), lebih lebar -> truncate.
/// Lebar ekspresi di sini adalah lebar NATURAL (maksimum operand, konstanta
/// memakai lebar literal IR), BUKAN context width SV — jadi `Add(x8, y8)`
/// yang dideklarasikan 16 bit tidak mendapat carry ke bit 8 seperti di SV.
/// Lihat batasan di doc modul.
pub fn fit_width(
    v: z3::ast::BV,
    w: u32,
    declared: u32,
    expr: &SecExpr,
) -> Result<z3::ast::BV, String> {
    if declared == 0 || declared > 64 {
        return Err(format!("lebar output {declared} tidak didukung (1..=64)"));
    }
    let signed = is_signed(expr);
    if w == declared {
        Ok(v)
    } else if w < declared {
        if !widen_safe(expr, signed) {
            return Err(
                "output signed hasil aritmetika yang dilebarkan butuh context width SV — belum dimodelkan SEC"
                    .to_string(),
            );
        }
        Ok(if signed {
            v.sign_ext(declared - w)
        } else {
            v.zero_ext(declared - w)
        })
    } else {
        Ok(v.extract(declared - 1, 0))
    }
}
