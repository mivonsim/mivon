use super::*;

#[derive(Debug, Clone, PartialEq)]
pub enum SecExpr {
    /// Input bernama (lebar diambil dari [`SecDesign::inputs`]).
    Input(String),
    /// Konstanta beserta lebar operandnya (lebar literal IR).
    Const(u64, u32),
    /// Sesuaikan lebar seperti assignment SV: ekstensi (sign bila operand
    /// signed, selain itu nol) atau potong bit tinggi.
    Resize(Box<SecExpr>, u32),
    /// Nilai bertanda: bit-pattern sama dengan operand, tetapi pelebaran lebar
    /// (Resize/widen/fit) memakai sign-extension seperti SV.
    Signed(Box<SecExpr>),
    Not(Box<SecExpr>),
    And(Box<SecExpr>, Box<SecExpr>),
    Or(Box<SecExpr>, Box<SecExpr>),
    Xor(Box<SecExpr>, Box<SecExpr>),
    Add(Box<SecExpr>, Box<SecExpr>),
    /// Negasi aritmetika dua-komplemen pada lebar operand (SV unary minus).
    Neg(Box<SecExpr>),
    Sub(Box<SecExpr>, Box<SecExpr>),
    Mul(Box<SecExpr>, Box<SecExpr>),
    /// Perbandingan kesamaan, hasil 1 bit.
    Eq(Box<SecExpr>, Box<SecExpr>),
    /// `Mux(sel, then, else)` — sel != 0 memilih `then`.
    Mux(Box<SecExpr>, Box<SecExpr>, Box<SecExpr>),
    /// `Concat([a, b, c])` — gabungkan operand 1-bit (atau lebih) menjadi satu
    /// vektor, MSB di indeks 0. Dipakai netlist untuk output multi-bit (Concat
    /// sel dari mapper ASIC), sehingga equivalence check bisa menangani output
    /// lebar > 1 bit.
    Concat(Vec<SecExpr>),
}

/// Satu desain kombinasional: daftar input (nama, lebar) dan output (nama,
/// ekspresi).
#[derive(Debug, Clone, Default)]
pub struct SecDesign {
    pub inputs: Vec<(String, u32)>,
    /// (nama, lebar, ekspresi). Lebar dideklarasikan supaya literal/konstanta
    /// tidak memaksa lebar 64 dan perbandingan tetap SV-faithful.
    pub outputs: Vec<(String, u32, SecExpr)>,
}

/// Hasil pemeriksaan ekuivalensi.
#[derive(Debug, Clone, PartialEq)]
pub enum SecOutcome {
    /// Tidak ada input yang membedakan output mana pun.
    Equivalent,
    /// Ada input yang membedakan `output`; nilai input ada di counterexample.
    NotEquivalent {
        output: String,
        counterexample: Vec<(String, u64)>,
    },
    /// Di luar cakupan tahap ini (input/output tidak cocok, simbol tak
    /// dikenal, lebar > 64, dsb).
    Unsupported(String),
}

/// Periksa ekuivalensi kombinasional dua desain.
pub fn check_equivalence(a: &SecDesign, b: &SecDesign) -> SecOutcome {
    // 1. Himpunan input harus identik (nama + lebar, tanpa duplikat).
    let widths = match input_widths(a) {
        Ok(w) => w,
        Err(e) => return SecOutcome::Unsupported(e),
    };
    let widths_b = match input_widths(b) {
        Ok(w) => w,
        Err(e) => return SecOutcome::Unsupported(e),
    };
    if widths != widths_b {
        return SecOutcome::Unsupported("himpunan/lebar input kedua desain berbeda".to_string());
    }

    // 2. Himpunan output harus identik (urutan bebas).
    let mut out_names_a: Vec<&str> = a.outputs.iter().map(|(n, _, _)| n.as_str()).collect();
    let mut out_names_b: Vec<&str> = b.outputs.iter().map(|(n, _, _)| n.as_str()).collect();
    out_names_a.sort_unstable();
    out_names_b.sort_unstable();
    if out_names_a != out_names_b {
        return SecOutcome::Unsupported("himpunan output kedua desain berbeda".to_string());
    }
    if out_names_a.windows(2).any(|w| w[0] == w[1]) {
        return SecOutcome::Unsupported("nama output duplikat".to_string());
    }

    // 3. Variabel Z3 dibagi antar desain (nama input sama = variabel sama).
    let mut env: HashMap<&str, z3::ast::BV> = HashMap::new();
    for (name, width) in &a.inputs {
        env.insert(
            name.as_str(),
            z3::ast::BV::new_const(format!("sec_{name}"), *width),
        );
    }

    // Desain tanpa output: ekuivalen secara vacuous (tidak ada yang dibandingkan).
    if a.outputs.is_empty() {
        return SecOutcome::Equivalent;
    }

    let solver = z3::Solver::new();
    // Batas waktu supaya instance sulit tidak menggantung pemanggil.
    let mut params = z3::Params::new();
    params.set_u32("timeout", 10_000);
    solver.set_params(&params);

    // Miter = DISJUNGSI dari semua ketidaksamaan output. Assert per-output
    // (konjungsi) salah: dua output yang masing-masing berbeda pada kondisi
    // BERBEDA akan tampak ekuivalen karena tidak ada model yang membuat
    // keduanya berbeda sekaligus.
    let mut diffs: Vec<z3::ast::Bool> = Vec::new();
    for (name, width, expr_a) in &a.outputs {
        // Himpunan output sudah divalidasi identik, jadi pasangan selalu ada.
        let Some((_, width_b, expr_b)) = b.outputs.iter().find(|(n, _, _)| n == name) else {
            return SecOutcome::Unsupported(format!("output {name} tidak ada di desain B"));
        };
        if width != width_b {
            return SecOutcome::Unsupported(format!(
                "output {name}: lebar deklarasi berbeda ({width} vs {width_b})"
            ));
        }
        let va =
            match eval(expr_a, &env, &widths).and_then(|(v, w)| fit_width(v, w, *width, expr_a)) {
                Ok(v) => v,
                Err(e) => return SecOutcome::Unsupported(format!("output {name}: {e}")),
            };
        let vb =
            match eval(expr_b, &env, &widths).and_then(|(v, w)| fit_width(v, w, *width, expr_b)) {
                Ok(v) => v,
                Err(e) => return SecOutcome::Unsupported(format!("output {name}: {e}")),
            };
        diffs.push(va.eq(&vb).not());
    }
    let diff_refs: Vec<&z3::ast::Bool> = diffs.iter().collect();
    solver.assert(z3::ast::Bool::or(&diff_refs));

    match solver.check() {
        z3::SatResult::Unsat => SecOutcome::Equivalent,
        z3::SatResult::Unknown => {
            SecOutcome::Unsupported("solver inconclusive/timeout".to_string())
        }
        z3::SatResult::Sat => {
            let Some(model) = solver.get_model() else {
                return SecOutcome::Unsupported("model tidak tersedia".to_string());
            };
            // Nilai input dari model; jangan fabrikasi 0 bila evaluasi gagal.
            let mut counterexample = Vec::new();
            for (name, _) in &a.inputs {
                let var = env.get(name.as_str()).expect("input terdaftar");
                let Some(value) = model.eval(var, true).and_then(|v| v.as_u64()) else {
                    return SecOutcome::Unsupported(format!("model tidak memberi nilai {name}"));
                };
                counterexample.push((name.clone(), value));
            }
            // Output mana yang berbeda di bawah model ini (disjungsi di atas
            // menjamin minimal satu ada).
            let mut failing = None;
            for (name, width, expr_a) in &a.outputs {
                let (_, _, expr_b) = b
                    .outputs
                    .iter()
                    .find(|(n, _, _)| n == name)
                    .expect("himpunan output identik");
                let va = eval(expr_a, &env, &widths)
                    .and_then(|(v, w)| fit_width(v, w, *width, expr_a))
                    .expect("sudah divalidasi");
                let vb = eval(expr_b, &env, &widths)
                    .and_then(|(v, w)| fit_width(v, w, *width, expr_b))
                    .expect("sudah divalidasi");
                let Some(av) = model.eval(&va, true).and_then(|v| v.as_u64()) else {
                    return SecOutcome::Unsupported(format!("model tidak mengevaluasi {name}"));
                };
                let Some(bv) = model.eval(&vb, true).and_then(|v| v.as_u64()) else {
                    return SecOutcome::Unsupported(format!("model tidak mengevaluasi {name}"));
                };
                if av != bv {
                    failing = Some(name.clone());
                    break;
                }
            }
            let Some(output) = failing else {
                return SecOutcome::Unsupported(
                    "solver sat tetapi tidak ada output yang berbeda".to_string(),
                );
            };
            SecOutcome::NotEquivalent {
                output,
                counterexample,
            }
        }
    }
}

/// Lowering tahap 1 dari `IrExpr` ke [`SecExpr`] (kombinasional).
///
/// `sig_names` adalah tabel nama sinyal (index = `SignalId`) dari hasil
/// elaborasi; sinyal yang namanya tidak ada ditolak. Hanya subset aman yang
/// dipetakan: Const (tanpa X/Z, <= 64 bit, LEBARNYA ikut dibawa), Signal,
/// BitNot, Minus (jadi Neg, lebar operand dipertahankan), Add/Sub/Mul,
/// BitAnd/BitOr/BitXor, Eq/Neq/CaseEq/CaseNeq, LogicalAnd/LogicalOr
/// (dibandingkan ke nol dulu, seperti && / ||), dan Cond. Sisanya
/// (Div/Mod/Shift/Concat/select/ArrayIndex/SysFunc, Signed, Cast/context
/// width, Not logika, FillLit, konstanta X/Z) -> Err, supaya SEC tidak
/// diam-diam salah. Lebar
/// konstanta harus ikut karena `SecExpr` memakai lebar natural (maksimum
/// operand): konstanta 64 bit akan melebarkan seluruh ekspresi dan membuat
/// `~(a + 8'd1) == 8'hF0` selalu 0. Prasyarat: literal sudah dilebarkan ke
/// lebar konteks oleh elaborator; lebar konteks SV belum dimodelkan di sini.
///
/// Prasyarat (tidak bisa dicek dari signature): tidak ada sinyal `signed`
/// (sign-extension belum dimodelkan) dan lebar di `SecDesign::inputs` harus
/// sama dengan lebar sinyal di IR.
pub fn expr_from_ir(expr: &mivon_ir::IrExpr, sig_names: &[String]) -> Result<SecExpr, String> {
    validate_sig_names(sig_names)?;
    lower(expr, sig_names)
}

/// Tabel nama sinyal harus unik dan tidak memuat nama kosong; kalau tidak,
/// dua SignalId berbeda bisa diam-diam menjadi satu variabel Z3.
fn validate_sig_names(sig_names: &[String]) -> Result<(), String> {
    let mut seen = std::collections::HashSet::with_capacity(sig_names.len());
    for name in sig_names {
        if name.is_empty() {
            return Err("tabel nama sinyal memuat nama kosong".to_string());
        }
        if !seen.insert(name.as_str()) {
            return Err(format!("nama sinyal ganda di tabel: {name}"));
        }
    }
    Ok(())
}

fn lower(expr: &mivon_ir::IrExpr, sig_names: &[String]) -> Result<SecExpr, String> {
    use mivon_ir::{BinaryIrOp, IrExpr, UnaryIrOp};
    match expr {
        IrExpr::Const(lv) => {
            if lv.has_unknown() {
                return Err(format!("konstanta dengan X/Z tidak didukung: {lv:?}"));
            }
            if lv.width > 64 {
                return Err(format!("konstanta {} bit > 64 tidak didukung", lv.width));
            }
            Ok(SecExpr::Const(lv.to_u64(), lv.width as u32))
        }
        // FillLit butuh lebar konteks (belum dimodelkan) -> tolak, jangan tebak.
        IrExpr::FillLit(_) => Err("IrExpr FillLit butuh lebar konteks SEC".to_string()),
        IrExpr::Signal(id, _) => {
            let name = sig_names
                .get(*id)
                .ok_or_else(|| format!("SignalId {id} di luar tabel nama"))?;
            Ok(SecExpr::Input(name.clone()))
        }
        IrExpr::UnaryOp(op @ (UnaryIrOp::BitNot | UnaryIrOp::Minus), inner) => {
            let inner = Box::new(lower(inner, sig_names)?);
            Ok(if matches!(op, UnaryIrOp::BitNot) {
                SecExpr::Not(inner)
            } else {
                SecExpr::Neg(inner)
            })
        }
        IrExpr::UnaryOp(op, _) => Err(format!("UnaryIrOp {op:?} tidak didukung SEC")),
        IrExpr::BinaryOp(op, l, r) => {
            let l = Box::new(lower(l, sig_names)?);
            let r = Box::new(lower(r, sig_names)?);
            Ok(match op {
                BinaryIrOp::Add => SecExpr::Add(l, r),
                BinaryIrOp::Sub => SecExpr::Sub(l, r),
                BinaryIrOp::Mul => SecExpr::Mul(l, r),
                BinaryIrOp::BitAnd => SecExpr::And(l, r),
                BinaryIrOp::BitOr => SecExpr::Or(l, r),
                // Logika (&&/||) = bandingkan ke nol dulu, bukan bitwise.
                BinaryIrOp::LogicalAnd => {
                    let lz = SecExpr::Not(Box::new(SecExpr::Eq(l, Box::new(SecExpr::Const(0, 1)))));
                    let rz = SecExpr::Not(Box::new(SecExpr::Eq(r, Box::new(SecExpr::Const(0, 1)))));
                    SecExpr::And(Box::new(lz), Box::new(rz))
                }
                BinaryIrOp::LogicalOr => {
                    let lz = SecExpr::Not(Box::new(SecExpr::Eq(l, Box::new(SecExpr::Const(0, 1)))));
                    let rz = SecExpr::Not(Box::new(SecExpr::Eq(r, Box::new(SecExpr::Const(0, 1)))));
                    SecExpr::Or(Box::new(lz), Box::new(rz))
                }
                BinaryIrOp::BitXor => SecExpr::Xor(l, r),
                // SEC 2-state: X/Z ditolak, jadi CaseEq == Eq di sini.
                BinaryIrOp::Eq | BinaryIrOp::CaseEq => SecExpr::Eq(l, r),
                BinaryIrOp::Neq | BinaryIrOp::CaseNeq => SecExpr::Not(Box::new(SecExpr::Eq(l, r))),
                other => return Err(format!("BinaryIrOp {other:?} tidak didukung SEC")),
            })
        }
        IrExpr::Cond(c, t, f) => Ok(SecExpr::Mux(
            Box::new(lower(c, sig_names)?),
            Box::new(lower(t, sig_names)?),
            Box::new(lower(f, sig_names)?),
        )),
        // `Cast` dari elaborator = penyesuaian lebar. Aman hanya bila operand
        // sinyal/konstanta (ekstensi/pemotongan murni). Cast pada ekspresi
        // aritmetika berarti context width SV (carry ke bit lebih tinggi),
        // yang belum dimodelkan -> tolak, jangan tebak.
        IrExpr::Cast { width, expr } => {
            if !matches!(**expr, IrExpr::Signal(..) | IrExpr::Const(_)) {
                return Err(
                    "IrExpr Cast pada ekspresi non-sinyal — context width SV belum dimodelkan SEC"
                        .to_string(),
                );
            }
            if *width == 0 || *width > 64 {
                return Err(format!("lebar Cast {width} tidak didukung (1..=64)"));
            }
            Ok(SecExpr::Resize(
                Box::new(lower(expr, sig_names)?),
                *width as u32,
            ))
        }
        // `Signed(expr)` = nilai bertanda. Bit-pattern tetap, tetapi pelebaran
        // lebar memakai sign-extension (lihat is_signed/widen/Resize/fit_width).
        // Sinyal yang dideklarasikan signed tetap ditolak di design_from_module,
        // karena pembacaan tanpa pembungkus `Signed` tidak membawa tanda.
        IrExpr::Signed(inner) => Ok(SecExpr::Signed(Box::new(lower(inner, sig_names)?))),
        _ => Err("IrExpr varian ini tidak didukung SEC".to_string()),
    }
}

/// Ekstraksi tahap 2 (COMP-16): bangun [`SecDesign`] dari
/// [`mivon_ir::IrModule`] kombinasional.
///
/// Didukung: proses `Combinational`/`CombReactive` yang isinya hanya
/// `BlockingAssign` ke sinyal utuh (`IrLValue::Signal`). Sinyal internal
/// disubstitusi transitif DAN di-resize ke lebar deklarasinya (assignment SV
/// memotong/menambah lebar; tanpa itu `logic [7:0] t = a & b` dengan operand
/// 16 bit akan dibandingkan 16 bit — silent false Equivalent).
///
/// Ditolak dengan pesan eksplisit (bukan ditebak): statement selain
/// `BlockingAssign` (If/Case/Loop/Delay/...), assignment ke seleksi bit/array,
/// driver ganda, driver pada input, output atau sinyal internal tanpa driver,
/// loop kombinasional, sinyal `signed` (sign-extension belum dimodelkan),
/// sinyal `inout` (tri-state), instance sub-modul (hierarkis), proses
/// sekuensial/initial/final yang menulis output, dan referensi maju pada proses
/// `always @(...)` dengan sensitivity eksplisit (berarti latch). Initializer
/// konstanta (`output logic y = 1'b0`, `reg x = 0`) dilewati karena hanya nilai
/// t=0 dan tidak memengaruhi perilaku kombinasional tunak.
pub fn design_from_module(module: &mivon_ir::IrModule) -> Result<SecDesign, String> {
    use mivon_ir::Process;

    // Instance sub-modul = konektivitas hierarkis; menelusurinya belum
    // didukung (FORMAL-13). Kalau diabaikan, output yang sebenarnya digerakkan
    // sub-modul akan tampak "tanpa driver" dan SEC bisa salah menilai.
    if !module.sub_instances.is_empty() {
        return Err(format!(
            "modul {} punya {} instance sub-modul — SEC hierarkis belum didukung",
            module.name.as_str(),
            module.sub_instances.len()
        ));
    }
    if !module.inouts.is_empty() {
        return Err(format!(
            "modul {} punya sinyal inout — SEC tri-state belum didukung",
            module.name.as_str()
        ));
    }

    let mut ex = Extract {
        eq: HashMap::new(),
        names: module
            .signals
            .iter()
            .map(|s| s.name.as_str().to_string())
            .collect(),
        widths: module.signals.iter().map(|s| s.width as u32).collect(),
        inputs: module.inputs.clone(),
    };

    for p in &module.processes {
        match p {
            Process::CombReactive { body, .. } => ex.collect(body)?,
            Process::Combinational {
                sensitivity, body, ..
            } => {
                if !sensitivity_covers_reads(body, sensitivity) {
                    return Err(format!(
                        "proses {} membaca sinyal di luar sensitivity list — kemungkinan latch, ekstraksi SEC menolaknya",
                        p.name()
                    ));
                }
                ex.collect(body)?;
            }
            Process::Initial { body, .. } if is_constant_init(body) => {}
            Process::Sequential { body, .. }
            | Process::Initial { body, .. }
            | Process::Final { body, .. }
            | Process::AlwaysWithDelay { body, .. } => {
                if writes_any(body, &module.outputs) {
                    return Err(format!(
                        "proses {} menulis output — SEC hanya untuk logika kombinasional",
                        p.name()
                    ));
                }
            }
        }
    }

    // Input tidak boleh punya persamaan: kalau dibiarkan, sinyal input akan
    // disubstitusi dan hilang dari miter, sehingga SEC bisa melaporkan
    // Equivalent untuk desain yang sebenarnya berbeda.
    for &id in &module.inputs {
        if ex.eq.contains_key(&id) {
            return Err(format!("sinyal input {} ditulis oleh proses", ex.name(id)?));
        }
    }

    // Signedness belum dimodelkan: `logic signed [7:0] s` yang di-assign ke
    // target lebih lebar harus sign-extend, sedangkan model SEC zero-extend.
    let mut referenced: Vec<usize> = module.inputs.clone();
    referenced.extend(module.outputs.iter().copied());
    referenced.extend(ex.eq.keys().copied());
    for rhs in ex.eq.values() {
        collect_refs(rhs, &mut referenced);
    }
    for id in referenced {
        if module.signals.get(id).is_some_and(|s| s.is_signed) {
            return Err(format!(
                "sinyal {} dideklarasikan signed — sign-extension belum didukung SEC",
                ex.name(id)?
            ));
        }
    }

    let mut inputs = Vec::with_capacity(module.inputs.len());
    for &id in &module.inputs {
        inputs.push((ex.name(id)?.to_string(), ex.width(id)));
    }

    let mut outputs = Vec::with_capacity(module.outputs.len());
    for &id in &module.outputs {
        let name = ex.name(id)?;
        if !ex.eq.contains_key(&id) {
            return Err(format!("output {name} tidak punya driver kombinasional"));
        }
        let mut stack = Vec::new();
        let expr = ex.resolve(id, &mut stack)?;
        outputs.push((name.to_string(), ex.width(id), expr));
    }

    Ok(SecDesign { inputs, outputs })
}

