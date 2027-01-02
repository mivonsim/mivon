use super::*;

pub(crate) fn collect_local_typedefs<'a>(
    items: &'a [crate::ast::MItem],
    out: &mut std::collections::HashSet<&'a str>,
) {
    use crate::ast::MItem;
    for it in items {
        match it {
            MItem::Typedef(td) => {
                out.insert(td_name(td));
            }
            MItem::GenFor { body, .. } => collect_local_typedefs(body, out),
            MItem::GenIf { then, els, .. } => {
                collect_local_typedefs(then, out);
                collect_local_typedefs(els, out);
            }
            MItem::GenCase { items, default, .. } => {
                for (_, body) in items {
                    collect_local_typedefs(body, out);
                }
                collect_local_typedefs(default, out);
            }
            _ => {}
        }
    }
}

/// F77: kumpulkan package yang di-`use` (`use pkg::*`), termasuk di dalam
/// blok generate.
pub(crate) fn collect_used_pkgs_in_items<'a>(
    items: &'a [crate::ast::MItem],
    out: &mut std::collections::HashSet<&'a str>,
) {
    use crate::ast::MItem;
    for it in items {
        match it {
            MItem::Use { pkg, .. } => {
                out.insert(pkg.as_str());
            }
            MItem::GenFor { body, .. } => collect_used_pkgs_in_items(body, out),
            MItem::GenIf { then, els, .. } => {
                collect_used_pkgs_in_items(then, out);
                collect_used_pkgs_in_items(els, out);
            }
            MItem::GenCase { items, default, .. } => {
                for (_, body) in items {
                    collect_used_pkgs_in_items(body, out);
                }
                collect_used_pkgs_in_items(default, out);
            }
            _ => {}
        }
    }
}

/// F77: kumpulkan semua referensi nama tipe/package dalam satu file:
/// `use pkg::*` + setiap `MvType::Named` di port/sig/reg/wire/const/typedef/
/// func/task/class/interface.
pub(crate) fn collect_file_refs(file: &ast::MvFile, out: &mut Vec<String>) {
    use crate::ast::{MItem, MvType};
    for td in &file.typedefs {
        collect_typedef_refs(td, out);
    }
    for p in &file.packages {
        for td in &p.typedefs {
            collect_typedef_refs(td, out);
        }
        for (_, ty, value) in &p.consts {
            if let Some(t) = ty {
                collect_type_refs(t, out);
            }
            collect_expr_refs(value, out);
        }
    }
    for ifc in &file.interfaces {
        for port in &ifc.ports {
            collect_type_refs(&port.ty, out);
        }
        for (_, ty, _, _) in &ifc.sigs {
            collect_type_refs(ty, out);
        }
    }
    for m in file.modules.iter().chain(file.programs.iter()) {
        for param in &m.params {
            if let Some(t) = &param.ty {
                // Marker `Named("type")` bukan referensi.
                if !matches!(t, MvType::Named(s, ..) if s == "type") {
                    collect_type_refs(t, out);
                }
            }
            if let Some(t) = &param.type_default {
                collect_type_refs(t, out);
            }
            if let Some(d) = &param.default {
                collect_expr_refs(d, out);
            }
        }
        for item in &m.items {
            match item {
                MItem::Port(p) => collect_type_refs(&p.ty, out),
                MItem::Typedef(td) => collect_typedef_refs(td, out),
                MItem::Sig { ty, init, .. }
                | MItem::Reg { ty, init, .. }
                | MItem::Wire { ty, init, .. } => {
                    collect_type_refs(ty, out);
                    if let Some(e) = init {
                        collect_expr_refs(e, out);
                    }
                }
                MItem::Const { ty, value, .. } => {
                    if let Some(t) = ty {
                        collect_type_refs(t, out);
                    }
                    collect_expr_refs(value, out);
                }
                MItem::Defparam { value, .. } => {
                    collect_expr_refs(value, out);
                }
                MItem::VirtualInterface { .. } => {}
                MItem::Use { pkg, .. } => out.push(pkg.clone()),
                MItem::Seq(_, body)
                | MItem::Comb(body)
                | MItem::Latch(body)
                | MItem::Initial(body)
                | MItem::Final(body) => collect_stmt_type_refs(body, out),
                MItem::Always { body, .. } => collect_stmt_type_refs(body, out),
                MItem::GenFor {
                    from,
                    to,
                    step,
                    body,
                    ..
                } => {
                    collect_expr_refs(from, out);
                    collect_expr_refs(to, out);
                    if let Some(st) = step {
                        collect_expr_refs(st, out);
                    }
                    for it in body {
                        collect_mitem_refs(it, out);
                    }
                }
                MItem::GenIf {
                    cond, then, els, ..
                } => {
                    collect_expr_refs(cond, out);
                    for it in then.iter().chain(els.iter()) {
                        collect_mitem_refs(it, out);
                    }
                }
                MItem::GenCase {
                    expr,
                    items,
                    default,
                    ..
                } => {
                    collect_expr_refs(expr, out);
                    for (labels, body) in items {
                        for l in labels {
                            collect_expr_refs(l, out);
                        }
                        for it in body {
                            collect_mitem_refs(it, out);
                        }
                    }
                    for it in default {
                        collect_mitem_refs(it, out);
                    }
                }
                MItem::Func(f) => {
                    for (_, ty, _, def) in &f.args {
                        collect_type_refs(ty, out);
                        if let Some(e) = def {
                            collect_expr_refs(e, out);
                        }
                    }
                    if let Some(t) = &f.ret {
                        collect_type_refs(t, out);
                    }
                    for s in &f.body {
                        collect_stmt_type_refs(s, out);
                    }
                }
                MItem::Task(t) => {
                    for (_, ty, _, def) in &t.args {
                        collect_type_refs(ty, out);
                        if let Some(e) = def {
                            collect_expr_refs(e, out);
                        }
                    }
                    for s in &t.body {
                        collect_stmt_type_refs(s, out);
                    }
                }
                MItem::Inst {
                    dims,
                    params,
                    conns,
                    ..
                } => {
                    if let Some(d) = dims {
                        collect_expr_refs(d, out);
                    }
                    for (_, e) in params {
                        collect_expr_refs(e, out);
                    }
                    for c in conns {
                        match c {
                            crate::ast::Conn::Named { expr: Some(e), .. } => {
                                collect_expr_refs(e, out)
                            }
                            crate::ast::Conn::Positional(e) => collect_expr_refs(e, out),
                            _ => {}
                        }
                    }
                }
                MItem::Bind {
                    dims,
                    params,
                    conns,
                    ..
                } => {
                    // Target hierarkis (`dut`, `top.u_mem`) bukan referensi
                    // definisi bersama — hanya koneksi/param yang di-walk.
                    if let Some(d) = dims {
                        collect_expr_refs(d, out);
                    }
                    for (_, e) in params {
                        collect_expr_refs(e, out);
                    }
                    for c in conns {
                        match c {
                            crate::ast::Conn::Named { expr: Some(e), .. } => {
                                collect_expr_refs(e, out)
                            }
                            crate::ast::Conn::Positional(e) => collect_expr_refs(e, out),
                            _ => {}
                        }
                    }
                }
                MItem::Covergroup(cg) => {
                    // F81: coverpoint + bins bisa merujuk `pkg::ITEM`.
                    for cp in &cg.points {
                        collect_expr_refs(&cp.expr, out);
                        for b in &cp.bins {
                            for it in &b.items {
                                collect_inside_item_refs(it, out);
                            }
                        }
                    }
                }
                MItem::Specify(spec) => {
                    collect_specify_refs(spec, out);
                }
                MItem::Assign { lhs, rhs, .. } => {
                    collect_expr_refs(lhs, out);
                    collect_expr_refs(rhs, out);
                }
                MItem::AssertProperty(_)
                | MItem::AssumeProperty(_)
                | MItem::CoverProperty(_)
                | MItem::AssertPropertyStruct { .. }
                | MItem::AssumePropertyStruct { .. }
                | MItem::CoverPropertyStruct { .. }
                | MItem::SequenceDecl { .. }
                | MItem::PropertyDecl { .. }
                | MItem::ClockingBlock { .. }
                | MItem::Timescale { .. }
                | MItem::Preprocessor(_) => {}
            }
        }
    }
    for c in &file.classes {
        for (_, ty, _) in &c.fields {
            collect_type_refs(ty, out);
        }
        // Review F77 putaran 2: constraint `seed < p::MAX` membawa referensi.
        for (_, items) in &c.constraints {
            for it in items {
                collect_constraint_item_refs(it, out);
            }
        }
        for f in &c.funcs {
            for (_, ty, _, def) in &f.args {
                collect_type_refs(ty, out);
                if let Some(e) = def {
                    collect_expr_refs(e, out);
                }
            }
            if let Some(t) = &f.ret {
                collect_type_refs(t, out);
            }
            for s in &f.body {
                collect_stmt_type_refs(s, out);
            }
        }
        for t in &c.tasks {
            for (_, ty, _, def) in &t.args {
                collect_type_refs(ty, out);
                if let Some(e) = def {
                    collect_expr_refs(e, out);
                }
            }
            for s in &t.body {
                collect_stmt_type_refs(s, out);
            }
        }
    }
    for f in &file.funcs {
        for (_, ty, _, def) in &f.args {
            collect_type_refs(ty, out);
            if let Some(e) = def {
                collect_expr_refs(e, out);
            }
        }
        if let Some(t) = &f.ret {
            collect_type_refs(t, out);
        }
        for s in &f.body {
            collect_stmt_type_refs(s, out);
        }
    }
    for t in &file.tasks {
        for (_, ty, _, def) in &t.args {
            collect_type_refs(ty, out);
            if let Some(e) = def {
                collect_expr_refs(e, out);
            }
        }
        for s in &t.body {
            collect_stmt_type_refs(s, out);
        }
    }
}

pub(crate) fn collect_mitem_refs(item: &crate::ast::MItem, out: &mut Vec<String>) {
    use crate::ast::MItem;
    match item {
        MItem::Port(p) => collect_type_refs(&p.ty, out),
        MItem::Typedef(td) => collect_typedef_refs(td, out),
        MItem::Sig { ty, init, .. }
        | MItem::Reg { ty, init, .. }
        | MItem::Wire { ty, init, .. } => {
            collect_type_refs(ty, out);
            if let Some(e) = init {
                collect_expr_refs(e, out);
            }
        }
        MItem::Const { ty, value, .. } => {
            if let Some(t) = ty {
                collect_type_refs(t, out);
            }
            collect_expr_refs(value, out);
        }
        MItem::Defparam { value, .. } => {
            collect_expr_refs(value, out);
        }
        MItem::VirtualInterface { .. } => {}
        MItem::ClockingBlock { .. } => {}
        MItem::Use { pkg, .. } => out.push(pkg.clone()),
        MItem::Timescale { .. } => {}
        MItem::Preprocessor(_) => {}
        MItem::Seq(_, body)
        | MItem::Comb(body)
        | MItem::Latch(body)
        | MItem::Initial(body)
        | MItem::Final(body) => collect_stmt_type_refs(body, out),
        MItem::Always { body, .. } => collect_stmt_type_refs(body, out),
        MItem::GenFor {
            from,
            to,
            step,
            body,
            ..
        } => {
            collect_expr_refs(from, out);
            collect_expr_refs(to, out);
            if let Some(st) = step {
                collect_expr_refs(st, out);
            }
            for it in body {
                collect_mitem_refs(it, out);
            }
        }
        MItem::GenIf {
            cond, then, els, ..
        } => {
            collect_expr_refs(cond, out);
            for it in then.iter().chain(els.iter()) {
                collect_mitem_refs(it, out);
            }
        }
        MItem::GenCase {
            expr,
            items,
            default,
            ..
        } => {
            collect_expr_refs(expr, out);
            for (labels, body) in items {
                for l in labels {
                    collect_expr_refs(l, out);
                }
                for it in body {
                    collect_mitem_refs(it, out);
                }
            }
            for it in default {
                collect_mitem_refs(it, out);
            }
        }
        MItem::Func(f) => {
            for (_, ty, _, def) in &f.args {
                collect_type_refs(ty, out);
                if let Some(e) = def {
                    collect_expr_refs(e, out);
                }
            }
            if let Some(t) = &f.ret {
                collect_type_refs(t, out);
            }
            for s in &f.body {
                collect_stmt_type_refs(s, out);
            }
        }
        MItem::Task(t) => {
            for (_, ty, _, def) in &t.args {
                collect_type_refs(ty, out);
                if let Some(e) = def {
                    collect_expr_refs(e, out);
                }
            }
            for s in &t.body {
                collect_stmt_type_refs(s, out);
            }
        }
        MItem::Inst {
            dims,
            params,
            conns,
            ..
        } => {
            if let Some(d) = dims {
                collect_expr_refs(d, out);
            }
            for (_, e) in params {
                collect_expr_refs(e, out);
            }
            for c in conns {
                match c {
                    crate::ast::Conn::Named { expr: Some(e), .. } => collect_expr_refs(e, out),
                    crate::ast::Conn::Positional(e) => collect_expr_refs(e, out),
                    _ => {}
                }
            }
        }
        MItem::Bind {
            dims,
            params,
            conns,
            ..
        } => {
            if let Some(d) = dims {
                collect_expr_refs(d, out);
            }
            for (_, e) in params {
                collect_expr_refs(e, out);
            }
            for c in conns {
                match c {
                    crate::ast::Conn::Named { expr: Some(e), .. } => collect_expr_refs(e, out),
                    crate::ast::Conn::Positional(e) => collect_expr_refs(e, out),
                    _ => {}
                }
            }
        }
        MItem::Covergroup(cg) => {
            for cp in &cg.points {
                collect_expr_refs(&cp.expr, out);
                for b in &cp.bins {
                    for it in &b.items {
                        collect_inside_item_refs(it, out);
                    }
                }
            }
        }
        MItem::Specify(spec) => {
            collect_specify_refs(spec, out);
        }
        MItem::Assign { lhs, rhs, .. } => {
            collect_expr_refs(lhs, out);
            collect_expr_refs(rhs, out);
        }
        MItem::AssertProperty(_)
        | MItem::AssumeProperty(_)
        | MItem::CoverProperty(_)
        | MItem::AssertPropertyStruct { .. }
        | MItem::AssumePropertyStruct { .. }
        | MItem::CoverPropertyStruct { .. }
        | MItem::SequenceDecl { .. }
        | MItem::PropertyDecl { .. } => {}
    }
}

pub(crate) fn collect_typedef_refs(td: &crate::ast::Typedef, out: &mut Vec<String>) {
    use crate::ast::Typedef;
    match td {
        Typedef::Alias { ty, .. } => collect_type_refs(ty, out),
        Typedef::Struct { fields, .. } | Typedef::Union { fields, .. } => {
            for f in fields {
                collect_type_refs(&f.ty, out);
            }
        }
        Typedef::Enum { width, members, .. } => {
            if let Some(w) = width {
                collect_expr_refs(w, out);
            }
            for m in members {
                if let Some(v) = &m.value {
                    collect_expr_refs(v, out);
                }
            }
        }
    }
}

pub(crate) fn collect_type_refs(ty: &crate::ast::MvType, out: &mut Vec<String>) {
    use crate::ast::MvType;
    match ty {
        MvType::Named(n, ..) => {
            out.push(n.clone());
        }
        MvType::Signed(inner) => collect_type_refs(inner, out),
        // Review F77: bound dimensi/range adalah Expr — bisa memuat `pkg::N`.
        MvType::Array(inner, dims) => {
            collect_type_refs(inner, out);
            for d in dims {
                collect_expr_refs(d, out);
            }
        }
        MvType::Logic(Some((hi, lo))) => {
            collect_expr_refs(hi, out);
            collect_expr_refs(lo, out);
        }
        MvType::Queue(inner) => collect_type_refs(inner, out),
        MvType::AssocArray(inner, idx) => {
            collect_type_refs(inner, out);
            collect_type_refs(idx, out);
        }
        _ => {}
    }
}

/// F77 follow-up: kumpulkan referensi package dari EKSPRESI — `pkg::item`
/// sebagai nilai (`y = other_pkg::RED`, `w = p::MAX + 1`) valid tanpa `use`
/// (check E2001 hanya menuntut package-nya dikenal) sehingga walk tipe saja
/// miss. Bentuk `Named` ident tanpa scope SENGAJA diabaikan: bisa sinyal
/// lokal (false include). Cast `T'(x)` membawa referensi tipe di `ty`.
pub(crate) fn collect_expr_refs(e: &crate::ast::Expr, out: &mut Vec<String>) {
    use crate::ast::{Expr, InsideItem};
    match e {
        Expr::Scoped(p, i, ..) => out.push(format!("{p}::{i}")),
        Expr::Cast { ty, expr, .. } => {
            collect_type_refs(ty, out);
            collect_expr_refs(expr, out);
        }
        Expr::Unary(_, inner) | Expr::Paren(inner) => collect_expr_refs(inner, out),
        Expr::IncDec { expr, .. } => collect_expr_refs(expr, out),
        Expr::Binary(_, l, r) => {
            collect_expr_refs(l, out);
            collect_expr_refs(r, out);
        }
        Expr::Ternary(c, t, f) => {
            collect_expr_refs(c, out);
            collect_expr_refs(t, out);
            collect_expr_refs(f, out);
        }
        Expr::Call(name, args, ..) => {
            // Review F77: `pkg::func(args)` di-parse sebagai Call bernama
            // scoped — callee-nya referensi package.
            if name.contains("::") {
                out.push(name.clone());
            }
            for a in args {
                collect_expr_refs(a, out);
            }
        }
        Expr::NamedArg { expr, .. } => collect_expr_refs(expr, out),
        Expr::MethodCall {
            obj,
            args,
            with_clause,
            ..
        } => {
            collect_expr_refs(obj, out);
            for a in args {
                collect_expr_refs(a, out);
            }
            if let Some(wc) = with_clause {
                collect_expr_refs(wc, out);
            }
        }
        Expr::Member(o, ..) | Expr::Index(o, _) => {
            // Member/Index base bisa Scoped (`pkg::arr[i]`); index di-walk.
            collect_expr_refs(o, out);
            if let Expr::Index(_, i) = e {
                collect_expr_refs(i, out);
            }
        }
        Expr::Range(o, hi, lo) => {
            collect_expr_refs(o, out);
            collect_expr_refs(hi, out);
            collect_expr_refs(lo, out);
        }
        Expr::PartSelect {
            base, from, width, ..
        } => {
            collect_expr_refs(base, out);
            collect_expr_refs(from, out);
            collect_expr_refs(width, out);
        }
        Expr::Concat(parts) | Expr::ArrayLit(parts) => {
            for p in parts {
                collect_expr_refs(p, out);
            }
        }
        Expr::StructLit { fields, .. } => {
            for (_, val, _, _) in fields {
                collect_expr_refs(val, out);
            }
        }
        Expr::Replicate(n, inner) => {
            collect_expr_refs(n, out);
            collect_expr_refs(inner, out);
        }
        Expr::Inside { expr, items } => {
            collect_expr_refs(expr, out);
            for it in items {
                match it {
                    InsideItem::Value(v) => collect_expr_refs(v, out),
                    InsideItem::Range(lo, hi) => {
                        collect_expr_refs(lo, out);
                        collect_expr_refs(hi, out);
                    }
                }
            }
        }
        Expr::Dist { expr, items } => {
            collect_expr_refs(expr, out);
            for it in items {
                collect_dist_item_refs(it, out);
            }
        }
        _ => {}
    }
}

pub(crate) fn collect_dist_item_refs(it: &crate::ast::DistItem, out: &mut Vec<String>) {
    collect_expr_refs(&it.value, out);
    if let Some((lo, hi)) = &it.range {
        collect_expr_refs(lo, out);
        collect_expr_refs(hi, out);
    }
    collect_expr_refs(&it.weight, out);
}

/// F82: limit + data specify bisa merujuk `pkg::ITEM`.
/// Clock `pkg::CLK` juga referensi package bila mengandung `::`.
pub(crate) fn collect_specify_refs(spec: &crate::ast::Specify, out: &mut Vec<String>) {
    for it in &spec.items {
        match it {
            crate::ast::SpecifyItem::Specparam { value, .. } => collect_expr_refs(value, out),
            crate::ast::SpecifyItem::Setup {
                data, clock, limit, ..
            } => {
                collect_expr_refs(data, out);
                collect_expr_refs(limit, out);
                if clock.contains("::") {
                    out.push(clock.clone());
                }
            }
            crate::ast::SpecifyItem::Hold {
                clock, data, limit, ..
            } => {
                collect_expr_refs(data, out);
                collect_expr_refs(limit, out);
                if clock.contains("::") {
                    out.push(clock.clone());
                }
            }
        }
    }
}

pub(crate) fn collect_inside_item_refs(it: &crate::ast::InsideItem, out: &mut Vec<String>) {
    match it {
        crate::ast::InsideItem::Value(v) => collect_expr_refs(v, out),
        crate::ast::InsideItem::Range(lo, hi) => {
            collect_expr_refs(lo, out);
            collect_expr_refs(hi, out);
        }
    }
}

pub(crate) fn collect_constraint_item_refs(it: &crate::ast::ConstraintItem, out: &mut Vec<String>) {
    match it {
        crate::ast::ConstraintItem::Expr(e) => collect_expr_refs(e, out),
        crate::ast::ConstraintItem::If { cond, then, els } => {
            collect_expr_refs(cond, out);
            for x in then.iter().chain(els.iter()) {
                collect_constraint_item_refs(x, out);
            }
        }
        crate::ast::ConstraintItem::Solve { .. } => {}
    }
}

pub(crate) fn collect_stmt_type_refs(s: &crate::ast::Stmt, out: &mut Vec<String>) {
    use crate::ast::Stmt;
    match s {
        Stmt::Block(stmts)
        | Stmt::Fork {
            branches: stmts, ..
        } => {
            for x in stmts {
                collect_stmt_type_refs(x, out);
            }
        }
        Stmt::NamedBlock { stmts, .. } => {
            for x in stmts {
                collect_stmt_type_refs(x, out);
            }
        }
        Stmt::Assign { lhs, rhs, .. } | Stmt::CompoundAssign { lhs, rhs, .. } => {
            collect_expr_refs(lhs, out);
            collect_expr_refs(rhs, out);
        }
        Stmt::IncDec { lhs, .. } => collect_expr_refs(lhs, out),
        Stmt::VarDecl { ty, init, .. } => {
            collect_type_refs(ty, out);
            if let Some(e) = init {
                collect_expr_refs(e, out);
            }
        }
        Stmt::If {
            cond, then, els, ..
        } => {
            collect_expr_refs(cond, out);
            collect_stmt_type_refs(then, out);
            if let Some(e) = els {
                collect_stmt_type_refs(e, out);
            }
        }
        Stmt::Case {
            expr,
            items,
            default,
            ..
        } => {
            collect_expr_refs(expr, out);
            for (vals, b) in items {
                for v in vals {
                    collect_expr_refs(v, out);
                }
                collect_stmt_type_refs(b, out);
            }
            if let Some(d) = default {
                collect_stmt_type_refs(d, out);
            }
        }
        Stmt::CaseInside {
            expr,
            items,
            default,
            ..
        } => {
            collect_expr_refs(expr, out);
            for (vals, b) in items {
                for v in vals {
                    collect_inside_item_refs(v, out);
                }
                collect_stmt_type_refs(b, out);
            }
            if let Some(d) = default {
                collect_stmt_type_refs(d, out);
            }
        }
        Stmt::For {
            from,
            to,
            step,
            body,
            ..
        } => {
            collect_expr_refs(from, out);
            collect_expr_refs(to, out);
            if let Some(st) = step {
                collect_expr_refs(st, out);
            }
            collect_stmt_type_refs(body, out);
        }
        Stmt::While { cond, body, .. } | Stmt::DoWhile { cond, body, .. } => {
            collect_expr_refs(cond, out);
            collect_stmt_type_refs(body, out);
        }
        Stmt::Repeat { count, body, .. } => {
            collect_expr_refs(count, out);
            collect_stmt_type_refs(body, out);
        }
        Stmt::Forever(body) => collect_stmt_type_refs(body, out),
        Stmt::Wait { cond, body, .. } => {
            collect_expr_refs(cond, out);
            collect_stmt_type_refs(body, out);
        }
        Stmt::Event { expr, body, .. } => {
            collect_expr_refs(expr, out);
            if let Some(b) = body {
                collect_stmt_type_refs(b, out);
            }
        }
        Stmt::EventTrigger(e) | Stmt::ExprStmt(e) => collect_expr_refs(e, out),
        Stmt::Delay { amt, body, .. } => {
            collect_expr_refs(amt, out);
            collect_stmt_type_refs(body, out);
        }
        Stmt::Foreach { body, .. } => collect_stmt_type_refs(body, out),
        Stmt::Return(Some(e), ..) => collect_expr_refs(e, out),
        Stmt::Return(None, ..) => {}
        Stmt::Assert { cond, pass, fail } | Stmt::Assume { cond, pass, fail } => {
            collect_expr_refs(cond, out);
            if let Some(p) = pass {
                collect_stmt_type_refs(p, out);
            }
            if let Some(f) = fail {
                collect_stmt_type_refs(f, out);
            }
        }
        Stmt::Cover { cond, pass } => {
            collect_expr_refs(cond, out);
            if let Some(p) = pass {
                collect_stmt_type_refs(p, out);
            }
        }
        Stmt::Force { lhs, rhs, .. } => {
            collect_expr_refs(lhs, out);
            collect_expr_refs(rhs, out);
        }
        Stmt::Release { target } => collect_expr_refs(target, out),
        _ => {}
    }
}
