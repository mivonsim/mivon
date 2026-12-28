//! Parser — level module: module/program, param, port, item, seq spec, inst,
//! interface/modport, generate (for/if). 1 file = 1 tanggung jawab.

use super::Parser;
use crate::ast::*;
use crate::lexer::Tok;
use crate::MvError;
use std::collections::HashSet;

impl Parser {
    // ── Interface (MIVON-HDL.md §6.10) ──
    /// `interface name { in/out ports, sig, modport }` — definisi bersama
    /// yang di-emit ke `.svh`. Body: port (`in clk : bit`) & `sig x : T`
    /// sama-sama jadi deklarasi signal interface; `modport` menamai subset
    /// signal dengan arah untuk view koneksi.
    pub(crate) fn parse_interface(&mut self) -> Result<Interface, MvError> {
        self.expect(&Tok::Interface)?;
        let (l, c) = self.pos_line();
        let name = self.expect_ident()?;
        let params = if self.eat(&Tok::Hash) {
            self.expect(&Tok::LParen)?;
            let mut ps = Vec::new();
            while !self.eat(&Tok::RParen) {
                ps.push(self.parse_param()?);
                self.eat(&Tok::Comma);
            }
            ps
        } else {
            Vec::new()
        };
        self.expect(&Tok::LBrace)?;
        let mut ports = Vec::new();
        let mut sigs = Vec::new();
        let mut modports = Vec::new();
        loop {
            match self.peek().clone() {
                Tok::RBrace => {
                    self.advance();
                    break;
                }
                Tok::Eof => {
                    let (l, c) = self.pos_line();
                    return Err(MvError::new(
                        l,
                        c,
                        "interface tidak ditutup dengan '}'".to_string(),
                    ));
                }
                Tok::In | Tok::Out | Tok::Inout => {
                    let (pl, pc) = self.pos_line();
                    let dir = match self.peek().clone() {
                        Tok::In => Dir::In,
                        Tok::Out => Dir::Out,
                        Tok::Inout => Dir::Inout,
                        _ => unreachable!(),
                    };
                    self.advance();
                    let mut names = vec![self.expect_ident()?];
                    while self.eat(&Tok::Comma) {
                        names.push(self.expect_ident()?);
                    }
                    self.expect(&Tok::Colon)?;
                    let ty = self.parse_type()?;
                    ports.push(Port {
                        dir,
                        names,
                        ty,
                        line: pl,
                        col: pc,
                    });
                }
                Tok::Sig => {
                    let (sl, sc) = self.pos_line();
                    self.advance();
                    let mut names = vec![self.expect_ident()?];
                    while self.eat(&Tok::Comma) {
                        names.push(self.expect_ident()?);
                    }
                    self.expect(&Tok::Colon)?;
                    let ty = self.parse_type()?;
                    sigs.push((names, ty, sl, sc));
                }
                Tok::Modport => modports.push(self.parse_modport()?),
                _ => {
                    let (l, c) = self.pos_line();
                    return Err(MvError::new(
                        l,
                        c,
                        format!("item interface tidak dikenal: {:?}", self.peek()),
                    ));
                }
            }
        }
        Ok(Interface {
            name,
            params,
            ports,
            sigs,
            modports,
            line: l,
            col: c,
        })
    }

    /// `modport slave { in a, b; out c }` — deklarasi arah baru dimulai oleh
    /// keyword `in`/`out`/`inout` (nama signal tidak mungkin keyword),
    /// sehingga baris baru tanpa `;` juga ter-parse dengan benar.
    pub(crate) fn parse_modport(&mut self) -> Result<Modport, MvError> {
        self.expect(&Tok::Modport)?;
        let (l, c) = self.pos_line();
        let name = self.expect_ident()?;
        self.expect(&Tok::LBrace)?;
        let mut dirs = Vec::new();
        loop {
            let dir = match self.peek().clone() {
                Tok::In => {
                    self.advance();
                    Dir::In
                }
                Tok::Out => {
                    self.advance();
                    Dir::Out
                }
                Tok::Inout => {
                    self.advance();
                    Dir::Inout
                }
                _ => break,
            };
            let mut names = vec![self.expect_ident()?];
            while self.eat(&Tok::Comma) {
                names.push(self.expect_ident()?);
            }
            dirs.push((dir, names));
        }
        self.expect(&Tok::RBrace)?;
        Ok(Modport {
            name,
            dirs,
            line: l,
            col: c,
        })
    }

    // ── Module ──
    /// `program name { ... }` (MIVON-HDL.md §7.3) — testbench program.
    /// Body memakai item module (port, initial, ...) — struktur reuse `Module`.
    pub(crate) fn parse_program(&mut self) -> Result<Module, MvError> {
        self.advance(); // `program` (Ident)
        let (l, c) = self.pos_line();
        let name = self.expect_ident()?;
        self.expect(&Tok::LBrace)?;
        let mut items = Vec::new();
        loop {
            match self.peek().clone() {
                Tok::RBrace => {
                    self.advance();
                    break;
                }
                Tok::Eof => {
                    let (l, c) = self.pos_line();
                    return Err(MvError::new(
                        l,
                        c,
                        "program tidak ditutup dengan '}'".to_string(),
                    ));
                }
                _ => items.push(self.parse_module_item()?),
            }
        }
        Ok(Module {
            name,
            params: Vec::new(),
            items,
            line: l,
            col: c,
        })
    }

    pub(crate) fn parse_module(&mut self) -> Result<Module, MvError> {
        self.expect(&Tok::Module)?;
        let (l, c) = self.pos_line();
        let name = self.expect_ident()?;
        let params = if self.eat(&Tok::Hash) {
            self.expect(&Tok::LParen)?;
            let mut ps = Vec::new();
            while !self.eat(&Tok::RParen) {
                ps.push(self.parse_param()?);
                self.eat(&Tok::Comma);
            }
            ps
        } else {
            Vec::new()
        };
        self.expect(&Tok::LBrace)?;
        let mut items = Vec::new();
        loop {
            match self.peek().clone() {
                Tok::RBrace => {
                    self.advance();
                    break;
                }
                Tok::Eof => {
                    let (l, c) = self.pos_line();
                    return Err(MvError::new(
                        l,
                        c,
                        "module tidak ditutup dengan '}'".to_string(),
                    ));
                }
                _ => items.push(self.parse_module_item()?),
            }
        }
        Ok(Module {
            name,
            params,
            items,
            line: l,
            col: c,
        })
    }

    pub(crate) fn parse_param(&mut self) -> Result<Param, MvError> {
        let (l, c) = self.pos_line();
        // F32: bentuk (B) `type T = logic[7:0]` — kata kunci `type` di awal
        // (paralel dgn bentuk (A) `T : type = logic[7:0]`).
        let is_type_kw = self.peek() == &Tok::Type;
        if is_type_kw {
            self.advance();
        }
        let name = self.expect_ident()?;
        let ty = if self.eat(&Tok::Colon) {
            Some(self.parse_type()?)
        } else if is_type_kw {
            // F32 fix review: bentuk (B) `type T = ...` — set marker agar
            // check/codegen/collect_ctx konsisten (tanpa ini ty=None →
            // is_tp false bila tak ada default → `sig x : T` E2005).
            Some(MvType::Named("type".into(), l, c))
        } else {
            None
        };
        let is_type_marker = matches!(&ty, Some(MvType::Named(s, ..)) if s == "type");
        let (default, type_default) = if self.eat(&Tok::BlockingAssign) {
            if is_type_kw || is_type_marker {
                // type param: default adalah TIPE, bukan ekspresi nilai
                (None, Some(self.parse_type()?))
            } else {
                (Some(self.parse_expr()?), None)
            }
        } else {
            (None, None)
        };
        Ok(Param {
            name,
            ty,
            default,
            type_default,
            line: l,
            col: c,
        })
    }

    /// Parse hierarchical reference: `ident.ident.ident` (mis. `top.u_dut.WIDTH`).
    fn parse_hierarchical_ref(&mut self) -> Result<String, MvError> {
        let mut parts: Vec<String> = Vec::new();
        loop {
            parts.push(self.expect_ident()?);
            if !self.eat(&Tok::Dot) {
                break;
            }
        }
        Ok(parts.join("."))
    }

    pub(crate) fn parse_module_item(&mut self) -> Result<MItem, MvError> {
        match self.peek().clone() {
            Tok::Virtual => {
                self.advance();
                self.expect(&Tok::Interface)?;
                let (l, c) = self.pos_line();
                let iface_name = self.expect_ident()?;
                self.expect(&Tok::Colon)?;
                let iface_type = self.expect_ident()?;
                let modport = if self.eat(&Tok::LBrack) {
                    let m = self.expect_ident()?;
                    self.expect(&Tok::RBrack)?;
                    Some(m)
                } else {
                    None
                };
                self.expect(&Tok::Semi)?;
                Ok(MItem::VirtualInterface {
                    iface_type,
                    modport,
                    vif_name: iface_name,
                    line: l,
                    col: c,
                })
            }
            Tok::In | Tok::Out | Tok::Inout => {
                let (l, c) = self.pos_line();
                let dir = match self.peek().clone() {
                    Tok::In => Dir::In,
                    Tok::Out => Dir::Out,
                    Tok::Inout => Dir::Inout,
                    _ => unreachable!(),
                };
                self.advance();
                let mut names = vec![self.expect_ident()?];
                while self.eat(&Tok::Comma) {
                    names.push(self.expect_ident()?);
                }
                self.expect(&Tok::Colon)?;
                let ty = self.parse_type()?;
                Ok(MItem::Port(Port {
                    dir,
                    names,
                    ty,
                    line: l,
                    col: c,
                }))
            }
            Tok::Sig
            | Tok::Reg
            | Tok::Wire
            | Tok::Wand
            | Tok::Wor
            | Tok::Tri
            | Tok::Tri0
            | Tok::Tri1
            | Tok::TriAnd
            | Tok::TriOr
            | Tok::Supply0
            | Tok::Supply1 => {
                let (l, c) = self.pos_line();
                let kind = self.peek().clone();
                self.advance();
                let mut names = vec![self.expect_ident()?];
                while self.eat(&Tok::Comma) {
                    names.push(self.expect_ident()?);
                }
                self.expect(&Tok::Colon)?;
                let ty = self.parse_type()?;
                let init = if self.eat(&Tok::BlockingAssign) {
                    Some(self.parse_expr()?)
                } else {
                    None
                };
                if matches!(kind, Tok::Reg) {
                    Ok(MItem::Reg {
                        names,
                        ty,
                        init,
                        line: l,
                        col: c,
                    })
                } else if matches!(
                    kind,
                    Tok::Wire
                        | Tok::Wand
                        | Tok::Wor
                        | Tok::Tri
                        | Tok::Tri0
                        | Tok::Tri1
                        | Tok::TriAnd
                        | Tok::TriOr
                        | Tok::Supply0
                        | Tok::Supply1
                ) {
                    // F76: triand/trior = alias wand/wor (LRM 1800 §6.5).
                    let net = match kind {
                        Tok::Wire => NetKind::Wire,
                        Tok::Wand | Tok::TriAnd => NetKind::Wand,
                        Tok::Wor | Tok::TriOr => NetKind::Wor,
                        Tok::Tri => NetKind::Tri,
                        Tok::Tri0 => NetKind::Tri0,
                        Tok::Tri1 => NetKind::Tri1,
                        Tok::Supply0 => NetKind::Supply0,
                        Tok::Supply1 => NetKind::Supply1,
                        _ => NetKind::Wire,
                    };
                    Ok(MItem::Wire {
                        net,
                        names,
                        ty,
                        init,
                        line: l,
                        col: c,
                    })
                } else {
                    Ok(MItem::Sig {
                        names,
                        ty,
                        init,
                        line: l,
                        col: c,
                    })
                }
            }
            Tok::Assign => {
                let (l, c) = self.pos_line();
                self.advance();
                let lhs = self.parse_postfix_expr_stmt()?;
                self.expect(&Tok::BlockingAssign)?;
                let rhs = self.parse_expr()?;
                Ok(MItem::Assign {
                    lhs,
                    rhs,
                    line: l,
                    col: c,
                })
            }
            Tok::Defparam => {
                // `defparam path = value;` — parameter override (IEEE 1800 §13.4).
                let (l, c) = self.pos_line();
                self.advance();
                let path = self.parse_hierarchical_ref()?;
                self.expect(&Tok::BlockingAssign)?;
                let value = self.parse_expr()?;
                Ok(MItem::Defparam {
                    path,
                    value,
                    line: l,
                    col: c,
                })
            }
            Tok::Const => {
                let (l, c) = self.pos_line();
                self.advance();
                let name = self.expect_ident()?;
                let ty = if self.eat(&Tok::Colon) {
                    Some(self.parse_type()?)
                } else {
                    None
                };
                self.expect(&Tok::BlockingAssign)?;
                let value = self.parse_expr()?;
                Ok(MItem::Const {
                    name,
                    ty,
                    value,
                    line: l,
                    col: c,
                })
            }
            // typedef lokal module: `type X = ...` / `packed struct S` /
            // `enum E` / `union U` di dalam badan module.
            Tok::Type => Ok(MItem::Typedef(self.parse_typedef_alias()?)),
            Tok::Packed | Tok::Struct | Tok::Enum | Tok::Union => {
                Ok(MItem::Typedef(self.parse_typedef()?))
            }
            Tok::Use => {
                self.advance();
                let pkg = self.expect_ident()?;
                self.expect(&Tok::Scope)?;
                let item = if self.eat(&Tok::Star) {
                    "*".to_string()
                } else {
                    self.expect_ident()?
                };
                Ok(MItem::Use { pkg, item })
            }
            // `` `timescale <unit> <precision> `` — preprocessor directive
            // (SV LRM §3.10). Contoh: `timescale 1ns/1ps` atau
            // `timescale 1ns 1ps`.
            Tok::Timescale(unit, precision) => {
                self.advance();
                Ok(MItem::Timescale {
                    unit,
                    precision,
                    line: self.pos_line().0,
                    col: self.pos_line().1,
                })
            }
            // Preprocessor direktif lain (`define, `ifdef, `include, `undef, dll.)
            // dipertahankan sebagai teks mentah dan di-emit verbatim ke SV.
            Tok::Preprocessor(text) => {
                self.advance();
                Ok(MItem::Preprocessor(text))
            }
            // `clocking name @(event) ... endclocking` — clocking block
            Tok::Clocking => {
                self.advance();
                let name = self.expect_ident()?;
                let (l, c) = self.pos_line();
                self.expect(&Tok::At)?;
                self.expect(&Tok::LParen)?;
                // Event: posedge/negedge signal
                let event = match self.peek().clone() {
                    Tok::PosEdge | Tok::NegEdge => {
                        let edge = if matches!(self.peek(), Tok::PosEdge) {
                            "posedge"
                        } else {
                            "negedge"
                        };
                        self.advance();
                        let sig = self.expect_ident()?;
                        self.expect(&Tok::RParen)?;
                        format!("{} {}", edge, sig)
                    }
                    _ => {
                        let (ll, cc) = self.pos_line();
                        return Err(MvError::new(
                            ll,
                            cc,
                            "clocking event harus berupa @(posedge clk) atau @(negedge clk)"
                                .to_string(),
                        ));
                    }
                };
                self.expect(&Tok::LBrace)?;
                let mut items = Vec::new();
                while !self.eat(&Tok::RBrace) {
                    let (il, ic) = self.pos_line();
                    let kind = match self.peek().clone() {
                        Tok::In => ClockingItemKind::Input,
                        Tok::Out => ClockingItemKind::Output,
                        Tok::Inout => ClockingItemKind::Inout,
                        Tok::Ident(s) => match s.as_str() {
                            "input" => ClockingItemKind::Input,
                            "output" => ClockingItemKind::Output,
                            "inout" => ClockingItemKind::Inout,
                            _ => {
                                return Err(MvError::new(
                                        il,
                                        ic,
                                        format!("clocking item harus dimulai dengan input/output/inout, ditemukan '{}'", s),
                                    ));
                            }
                        },
                        other => {
                            return Err(MvError::new(
                                il,
                                ic,
                                format!("clocking item harus dimulai dengan input/output/inout, ditemukan {:?}", other),
                            ));
                        }
                    };
                    self.advance();
                    let sig_name = match self.peek().clone() {
                        Tok::Ident(s) => {
                            self.advance();
                            s
                        }
                        other => {
                            let (l, c) = self.pos_line();
                            return Err(MvError::new(
                                l,
                                c,
                                format!("expected identifier, found {:?}", other),
                            ));
                        }
                    };
                    let delay = if self.eat(&Tok::Hash) {
                        match self.peek().clone() {
                            Tok::Int(v) => {
                                self.advance();
                                Some(format!("#{}", v))
                            }
                            _ => None,
                        }
                    } else {
                        None
                    };
                    self.expect(&Tok::Semi)?;
                    items.push(ClockingItem {
                        kind,
                        name: sig_name,
                        delay,
                        line: il,
                        col: ic,
                    });
                }
                Ok(MItem::ClockingBlock {
                    name,
                    event,
                    items,
                    line: l,
                    col: c,
                })
            }
            // `assert property ( … )` di level module — concurrent assertion
            // (LRM 1800 §14: module item, BUKAN statement prosedural).
            Tok::Assert => {
                self.advance();
                if self.is_ident("property") {
                    self.advance();
                    // Check if it's a structured SVA property expression (F85)
                    // Try structured parsing first, but fall back to raw on failure.
                    // Also use raw if it starts with `@` (event control like `@(posedge clk)`).
                    if self.peek() == &Tok::LParen {
                        let save = self.pos;
                        self.advance(); // consume `(`
                        let use_raw = matches!(self.peek(), Tok::At);
                        self.pos = save; // restore position

                        if use_raw {
                            // Event control form: `@(posedge clk) ...` — use raw parsing
                            let raw = self.parse_assert_property_raw()?;
                            return Ok(MItem::AssertProperty(raw));
                        }

                        // Try structured parsing
                        self.advance();
                        let prop = self.parse_sva_prop_expr()?;
                        self.expect(&Tok::RParen)?;
                        let pass = if matches!(self.peek(), Tok::Else)
                            || matches!(self.peek(), Tok::RBrace)
                        {
                            None
                        } else {
                            Some(Box::new(self.parse_stmt()?))
                        };
                        let fail = if self.eat(&Tok::Else) {
                            Some(Box::new(self.parse_stmt()?))
                        } else {
                            None
                        };
                        let (l, c) = self.pos_line();
                        return Ok(MItem::AssertPropertyStruct {
                            prop: Box::new(prop),
                            pass,
                            fail,
                            line: l,
                            col: c,
                        });
                    }
                    // Fallback to raw
                    let raw = self.parse_assert_property_raw()?;
                    return Ok(MItem::AssertProperty(raw));
                }
                let (l, c) = self.pos_line();
                Err(MvError::new(
                    l,
                    c,
                    "di level module hanya 'assert property (…)' yang sah \
                     (concurrent assertion, LRM 1800 §14) — immediate \
                     'assert (…)' harus di dalam initial/always/seq/comb"
                        .to_string(),
                ))
            }
            // `assume property ( … )` di level module — mirror `assert property`.
            Tok::Assume => {
                self.advance();
                if self.is_ident("property") {
                    self.advance();
                    // Check if it's a structured SVA property expression (F85)
                    if self.peek() == &Tok::LParen {
                        let save = self.pos;
                        self.advance(); // consume `(`
                        let use_raw = matches!(self.peek(), Tok::At);
                        self.pos = save; // restore position

                        if use_raw {
                            let raw = self.parse_assert_property_raw()?;
                            return Ok(MItem::AssumeProperty(raw));
                        }

                        self.advance();
                        let prop = self.parse_sva_prop_expr()?;
                        self.expect(&Tok::RParen)?;
                        let pass = if matches!(self.peek(), Tok::Else)
                            || matches!(self.peek(), Tok::RBrace)
                        {
                            None
                        } else {
                            Some(Box::new(self.parse_stmt()?))
                        };
                        let fail = if self.eat(&Tok::Else) {
                            Some(Box::new(self.parse_stmt()?))
                        } else {
                            None
                        };
                        let (l, c) = self.pos_line();
                        return Ok(MItem::AssumePropertyStruct {
                            prop: Box::new(prop),
                            pass,
                            fail,
                            line: l,
                            col: c,
                        });
                    }
                    let raw = self.parse_assert_property_raw()?;
                    return Ok(MItem::AssumeProperty(raw));
                }
                let (l, c) = self.pos_line();
                Err(MvError::new(
                    l,
                    c,
                    "di level module hanya 'assume property (…)' yang sah \
                     (concurrent assertion, LRM 1800 §14) — immediate \
                     'assume (…)' harus di dalam initial/always/seq/comb"
                        .to_string(),
                ))
            }
            // `cover property ( … )` di level module — mirror `assert property`.
            Tok::Cover => {
                self.advance();
                if self.is_ident("property") {
                    self.advance();
                    // Check if it's a structured SVA property expression (F85)
                    if self.peek() == &Tok::LParen {
                        let save = self.pos;
                        self.advance(); // consume `(`
                        let use_raw = matches!(self.peek(), Tok::At);
                        self.pos = save; // restore position

                        if use_raw {
                            let raw = self.parse_assert_property_raw()?;
                            return Ok(MItem::CoverProperty(raw));
                        }

                        self.advance();
                        let prop = self.parse_sva_prop_expr()?;
                        self.expect(&Tok::RParen)?;
                        // `cover` tanpa `else` (tak ada cabang gagal, LRM 1800 §20.11):
                        if matches!(self.peek(), Tok::Else) {
                            let (l, c) = self.pos_line();
                            return Err(MvError::new(
                                l,
                                c,
                                "'cover' tidak memakai 'else' (tak ada cabang gagal) — hapus 'else'".to_string(),
                            ));
                        }
                        let pass = if matches!(self.peek(), Tok::RBrace) {
                            None
                        } else {
                            Some(Box::new(self.parse_stmt()?))
                        };
                        let (l, c) = self.pos_line();
                        return Ok(MItem::CoverPropertyStruct {
                            prop: Box::new(prop),
                            pass,
                            line: l,
                            col: c,
                        });
                    }
                    let raw = self.parse_assert_property_raw()?;
                    return Ok(MItem::CoverProperty(raw));
                }
                let (l, c) = self.pos_line();
                Err(MvError::new(
                    l,
                    c,
                    "di level module hanya 'cover property (…)' yang sah \
                     (concurrent assertion, LRM 1800 §14) — immediate \
                     'cover (…)' harus di dalam initial/always/seq/comb"
                        .to_string(),
                ))
            }
            Tok::Seq => Ok(MItem::Seq(self.parse_seq_spec()?, self.parse_stmt()?)),
            Tok::Comb => {
                self.advance();
                Ok(MItem::Comb(self.parse_stmt()?))
            }
            Tok::Always => {
                self.advance();
                // IEEE 1800 §9.2: `always @(event) {...}` — event opsional di header.
                // Bentuk: `@(posedge clk)`, `@(negedge clk)`, `@(clk)`, `@(*)`, `@(edge clk)`.
                let event = if self.eat(&Tok::At) {
                    self.expect(&Tok::LParen)?;
                    let mut parts: Vec<String> = Vec::new();
                    loop {
                        match self.peek() {
                            Tok::RParen => break,
                            Tok::Eof => {
                                let (l, c) = self.pos_line();
                                return Err(MvError::new(l, c, "event `always @(...)` tidak ditutup dengan `)`".to_string()));
                            }
                            Tok::PosEdge => { parts.push("posedge".to_string()); self.advance(); }
                            Tok::NegEdge => { parts.push("negedge".to_string()); self.advance(); }
                            Tok::Or => { parts.push("or".to_string()); self.advance(); } // separator in `@(posedge clk or negedge rst_n)`
                            Tok::Ident(s) => { parts.push(s.clone()); self.advance(); }
                            Tok::Star => { parts.push("*".to_string()); self.advance(); }
                            _ => {
                                let (l, c) = self.pos_line();
                                return Err(MvError::new(l, c, format!("token tidak diharapkan di event `always @(...)`: {:?}", self.peek())));
                            }
                        }
                    }
                    self.expect(&Tok::RParen)?;
                    Some(parts.join(" "))
                } else {
                    None
                };
                Ok(MItem::Always { event, body: self.parse_stmt()? })
            }
            Tok::Latch => {
                self.advance();
                Ok(MItem::Latch(self.parse_stmt()?))
            }
            Tok::Initial => {
                self.advance();
                Ok(MItem::Initial(self.parse_stmt()?))
            }
            Tok::Final => {
                self.advance();
                Ok(MItem::Final(self.parse_stmt()?))
            }
            Tok::Inst => Ok(self.parse_inst()?),
            Tok::Bind => Ok(self.parse_bind()?),
            Tok::Covergroup => Ok(self.parse_covergroup()?),
            // F82: `specify { ... }` — keyword kontekstual (Ident biasa di
            // luar blok ini, jadi bukan reserved word; tanpa ini jatuh ke
            // error "item module tidak dikenal").
            Tok::Ident(s) if s == "specify" => Ok(self.parse_specify()?),
            Tok::Case | Tok::Casez | Tok::Casex => {
                // F79: generate case — `case (e) { v: {...} default: {...} }`.
                let kind = match self.peek() {
                    Tok::Casez => "casez",
                    Tok::Casex => "casex",
                    _ => "case",
                }
                .to_string();
                let (line, col) = self.pos_line();
                self.advance();
                self.expect(&Tok::LParen)?;
                let expr = self.parse_expr()?;
                self.expect(&Tok::RParen)?;
                self.expect(&Tok::LBrace)?;
                let mut items = Vec::new();
                let mut default = Vec::new();
                let mut seen_default = false;
                while !self.eat(&Tok::RBrace) {
                    if self.eat(&Tok::Default) {
                        if seen_default {
                            let (l, c) = self.pos_line();
                            return Err(MvError::new(
                                l,
                                c,
                                "cabang 'default' ditulis dua kali dalam generate case".to_string(),
                            ));
                        }
                        seen_default = true;
                        self.expect(&Tok::Colon)?;
                        default = self.parse_module_item_block()?;
                    } else {
                        let mut labels = vec![self.parse_expr()?];
                        while self.eat(&Tok::Comma) {
                            labels.push(self.parse_expr()?);
                        }
                        self.expect(&Tok::Colon)?;
                        let body = self.parse_module_item_block()?;
                        items.push((labels, body));
                    }
                }
                Ok(MItem::GenCase {
                    expr,
                    items,
                    default,
                    kind,
                    line,
                    col,
                })
            }
            Tok::For => {
                // generate for — optional `step` (`for i in 0..8 step 2`)
                self.advance();
                let var = self.expect_ident()?;
                self.expect(&Tok::In)?;
                let from = self.parse_expr()?;
                self.expect(&Tok::DotDot)?;
                let to = self.parse_expr()?;
                let step = self.parse_optional_step()?;
                let body = self.parse_module_item_block()?;
                Ok(MItem::GenFor {
                    var,
                    from,
                    to,
                    step,
                    body,
                })
            }
            Tok::If => {
                // generate if
                let (line, col) = self.pos_line();
                self.advance();
                self.expect(&Tok::LParen)?;
                let cond = self.parse_expr()?;
                self.expect(&Tok::RParen)?;
                let then = self.parse_module_item_block()?;
                let els = if self.eat(&Tok::Else) {
                    self.parse_module_item_block()?
                } else {
                    Vec::new()
                };
                Ok(MItem::GenIf {
                    cond,
                    then,
                    els,
                    line,
                    col,
                })
            }
            Tok::Func => Ok(MItem::Func(self.parse_func()?)),
            Tok::Task => Ok(MItem::Task(self.parse_task()?)),
            // SVA Sequence/Property declarations (F85)
            Tok::Ident(s) if s == "sequence" => Ok(self.parse_sequence_decl()?),
            Tok::Ident(s) if s == "property" => Ok(self.parse_property_decl()?),
            _ => {
                let (l, c) = self.pos_line();
                Err(MvError::new(
                    l,
                    c,
                    format!("item module tidak dikenal: {:?}", self.peek()),
                ))
            }
        }
    }

    pub(crate) fn parse_module_item_block(&mut self) -> Result<Vec<MItem>, MvError> {
        self.expect(&Tok::LBrace)?;
        let mut items = Vec::new();
        while !self.eat(&Tok::RBrace) {
            items.push(self.parse_module_item()?);
        }
        Ok(items)
    }

    /// `seq(clk)` / `seq(clk, rst)` / `seq(clk, rst, sync)` / `seq(negedge clk, ...)`
    pub(crate) fn parse_seq_spec(&mut self) -> Result<SeqSpec, MvError> {
        self.expect(&Tok::Seq)?;
        let (l, c) = self.pos_line();
        self.expect(&Tok::LParen)?;
        let mut neg_edge = false;
        if matches!(self.peek(), Tok::NegEdge) {
            neg_edge = true;
            self.advance();
        } else if matches!(self.peek(), Tok::PosEdge) {
            self.advance();
        }
        // F26: clock bisa `clk` (signal) atau `iface.clk` (field port
        // interface) — parse postfix, ambil teks persis via raw_slice.
        let (sl, sc) = self.pos_line();
        let cexpr = self.parse_postfix_expr()?;
        let (el, ec) = self.pos_line();
        let clk = self.raw_slice(sl, sc, el, ec).trim().to_string();
        match cexpr {
            Expr::Ident(..) | Expr::Member(..) | Expr::Index(..) | Expr::Range(..) => {}
            _ => {
                return Err(MvError::new(
                    l,
                    c,
                    format!("clock seq harus berupa signal (mis. `clk` atau `iface.clk`), ditemukan: {clk}"),
                ));
            }
        }
        let mut reset = None;
        if self.eat(&Tok::Comma) {
            let rname = self.expect_ident()?;
            let active_low = rname.ends_with("_n") || rname.ends_with("_N");
            let mut sync = false;
            // BUG FIX: `sync` di-lex sebagai Tok::Sync (keyword), bukan Ident —
            // sebelumnya `matches!(_, Tok::Ident(s) if s == "sync")` selalu
            // false → `seq(clk, rst, sync)` tak pernah ter-parse (regresi F??).
            if self.eat(&Tok::Comma) && matches!(self.peek(), Tok::Sync) {
                sync = true;
                self.advance();
            }
            reset = Some((rname, active_low, sync));
        }
        self.expect(&Tok::RParen)?;
        Ok(SeqSpec {
            clk,
            neg_edge,
            reset,
            line: l,
            col: c,
        })
    }

    /// Parse SVA Sequence declaration: `sequence name (args) = expr;`
    fn parse_sequence_decl(&mut self) -> Result<MItem, MvError> {
        let (l, c) = self.pos_line();
        self.expect_ident()?; // "sequence"
        let name = self.expect_ident()?;
        let args = if self.eat(&Tok::LParen) {
            let mut args = Vec::new();
            while !self.eat(&Tok::RParen) {
                let arg_name = self.expect_ident()?;
                self.expect(&Tok::Colon)?;
                let ty = self.parse_type()?;
                args.push(Param {
                    name: arg_name,
                    ty: Some(ty),
                    default: None,
                    type_default: None,
                    line: 0,
                    col: 0,
                });
                self.eat(&Tok::Comma);
            }
            args
        } else {
            Vec::new()
        };
        self.expect(&Tok::BlockingAssign)?;
        let expr = self.parse_sva_seq_expr()?;
        self.expect(&Tok::Semi)?;
        Ok(MItem::SequenceDecl {
            name,
            args,
            expr: Box::new(expr),
            line: l,
            col: c,
        })
    }

    /// Parse SVA Property declaration: `property name (args) = expr;`
    fn parse_property_decl(&mut self) -> Result<MItem, MvError> {
        let (l, c) = self.pos_line();
        self.expect_ident()?; // "property"
        let name = self.expect_ident()?;
        let args = if self.eat(&Tok::LParen) {
            let mut args = Vec::new();
            while !self.eat(&Tok::RParen) {
                let arg_name = self.expect_ident()?;
                self.expect(&Tok::Colon)?;
                let ty = self.parse_type()?;
                args.push(Param {
                    name: arg_name,
                    ty: Some(ty),
                    default: None,
                    type_default: None,
                    line: 0,
                    col: 0,
                });
                self.eat(&Tok::Comma);
            }
            args
        } else {
            Vec::new()
        };
        self.expect(&Tok::BlockingAssign)?;
        let expr = self.parse_sva_prop_expr()?;
        self.expect(&Tok::Semi)?;
        Ok(MItem::PropertyDecl {
            name,
            args,
            expr: Box::new(expr),
            line: l,
            col: c,
        })
    }
    /// kosong) / `#(.DEPTH(4))` (named) / campuran. Konsumsi `Hash` + kurung.
    fn parse_inst_params(&mut self) -> Result<Vec<(String, Expr)>, MvError> {
        self.expect(&Tok::Hash)?;
        self.expect(&Tok::LParen)?;
        let mut params = Vec::new();
        while !self.eat(&Tok::RParen) {
            if self.peek() == &Tok::Dot {
                // named `.DEPTH(4)`
                self.advance();
                let pname = self.expect_ident()?;
                self.expect(&Tok::LParen)?;
                let pval = self.parse_expr()?;
                self.expect(&Tok::RParen)?;
                params.push((pname, pval));
            } else {
                // positional `#(8, 4)` — nama kosong (marker)
                let pval = self.parse_expr()?;
                params.push((String::new(), pval));
            }
            self.eat(&Tok::Comma);
        }
        Ok(params)
    }

    pub(crate) fn parse_inst(&mut self) -> Result<MItem, MvError> {
        self.expect(&Tok::Inst)?;
        // Catat posisi nama module utk error validasi koneksi port (F29).
        let (line, col) = self.pos_line();
        let module = self.expect_ident()?;
        let (name, dims, params, conns) = self.parse_inst_tail()?;
        Ok(MItem::Inst {
            module,
            name,
            dims,
            params,
            conns,
            line,
            col,
        })
    }

    /// F78: `bind <target> <module> <name> [#(params)] [(conns)]` — target
    /// path dotted hierarkis (`dut`, `top.u_mem`), tail instansiasi sama
    /// dengan `inst` (LRM 1800 §23.11).
    pub(crate) fn parse_bind(&mut self) -> Result<MItem, MvError> {
        self.expect(&Tok::Bind)?;
        let (line, col) = self.pos_line();
        let mut target = self.expect_ident()?;
        while self.eat(&Tok::Dot) {
            target.push('.');
            target.push_str(&self.expect_ident()?);
        }
        let module = self.expect_ident()?;
        let (name, dims, params, conns) = self.parse_inst_tail()?;
        Ok(MItem::Bind {
            target,
            module,
            name,
            dims,
            params,
            conns,
            line,
            col,
        })
    }

    /// Ekor instansiasi bersama `inst`/`bind`: `[#(params)] name [dims]
    /// [#(params)] [(conns)]`. Override parameter boleh SEBELUM nama instance
    /// (gaya SV) maupun SETELAH nama — keduanya diterima, dan keduanya
    /// di-emit sebagai `#(...) name` di SV.
    fn parse_inst_tail(
        &mut self,
    ) -> Result<(String, Option<Expr>, Vec<(String, Expr)>, Vec<Conn>), MvError> {
        // Override parameter boleh SEBELUM nama instance (gaya SV, yang juga
        // bentuk yang dipakai MIVON-HDL.md §6.7 `inst fifo #(.DEPTH(32)) u_fifo`)
        // maupun SETELAH nama (`inst fifo u_fifo #(.DEPTH(32))`) — keduanya
        // diterima, dan keduanya di-emit sebagai `#(...) name` di SV.
        let params_head = if matches!(self.peek(), Tok::Hash) {
            self.parse_inst_params()?
        } else {
            Vec::new()
        };
        let name = self.expect_ident()?;
        let dims = if self.eat(&Tok::LBrack) {
            let e = self.parse_expr()?;
            self.expect(&Tok::RBrack)?;
            Some(e)
        } else {
            None
        };
        let mut params = params_head;
        if matches!(self.peek(), Tok::Hash) {
            if !params.is_empty() {
                let (l, c) = self.pos_line();
                return Err(MvError::new(
                    l,
                    c,
                    "override parameter ditulis dua kali pada satu instansiasi".to_string(),
                ));
            }
            params = self.parse_inst_params()?;
        }
        let mut conns = Vec::new();
        if self.eat(&Tok::LParen) {
            while !self.eat(&Tok::RParen) {
                if self.eat(&Tok::Dot) {
                    let port = self.expect_ident()?;
                    let expr = if self.eat(&Tok::LParen) {
                        let e = self.parse_expr()?;
                        self.expect(&Tok::RParen)?;
                        Some(e)
                    } else {
                        None
                    };
                    conns.push(Conn::Named { port, expr });
                } else {
                    let e = self.parse_expr()?;
                    conns.push(Conn::Positional(e));
                }
                self.eat(&Tok::Comma);
            }
        }
        Ok((name, dims, params, conns))
    }

    /// F81: `covergroup cg [@(posedge clk)] { coverpoint ... }` (LRM §19).
    /// Event opsional; tiap coverpoint `coverpoint [label :] expr { bins }`.
    pub(crate) fn parse_covergroup(&mut self) -> Result<MItem, MvError> {
        self.expect(&Tok::Covergroup)?;
        let (line, col) = self.pos_line();
        let name = self.expect_ident()?;
        // Event sampling opsional `@(posedge clk)` / `@(negedge rst)`.
        let event = if self.eat(&Tok::At) {
            self.expect(&Tok::LParen)?;
            let posedge = match self.peek() {
                Tok::PosEdge => {
                    self.advance();
                    true
                }
                Tok::NegEdge => {
                    self.advance();
                    false
                }
                _ => {
                    let (l, c) = self.pos_line();
                    return Err(MvError::new(
                        l,
                        c,
                        "event covergroup harus `posedge`/`negedge` (mis. `@(posedge clk)`)"
                            .to_string(),
                    ));
                }
            };
            let sig = self.expect_ident()?;
            self.expect(&Tok::RParen)?;
            Some((posedge, sig))
        } else {
            None
        };
        self.expect(&Tok::LBrace)?;
        let mut points = Vec::new();
        while !self.eat(&Tok::RBrace) {
            points.push(self.parse_coverpoint()?);
        }
        Ok(MItem::Covergroup(Covergroup {
            name,
            event,
            points,
            line,
            col,
        }))
    }

    /// F81: `coverpoint [label :] expr { bins a = {0, [1:3]} ... }`.
    /// Tanpa label eksplisit, codegen memakai nama ident expr (`x` → `x`).
    fn parse_coverpoint(&mut self) -> Result<Coverpoint, MvError> {
        let (kw_line, kw_col) = self.pos_line();
        self.expect(&Tok::Coverpoint)?;
        // Label eksplisit `cp : <expr>` — dideteksi sebagai Ident diikuti `:`.
        // (Bentuk `x : ...` di sini BUKAN range select: tak ada base.)
        let mut label: Option<String> = None;
        // Simpan posisi untuk backtrack bila bukan pola label.
        let save = self.pos;
        if let Tok::Ident(s) = self.peek().clone() {
            self.advance();
            if self.eat(&Tok::Colon) {
                label = Some(s);
            } else {
                self.pos = save;
            }
        }
        let expr = self.parse_expr()?;
        self.expect(&Tok::LBrace)?;
        // Review F81: label auto hanya untuk ident polos — expr kompleks
        // tanpa label akan di-emit `{cg}_cp` yang tabrakan bila >1. Tolak
        // dini dengan pesan jelas (konsisten: SV butuh label valid).
        if label.is_none() && !matches!(expr, Expr::Ident(..)) {
            return Err(MvError::new(
                kw_line,
                kw_col,
                "coverpoint dengan ekspresi kompleks butuh label eksplisit (mis. `coverpoint cp : x + 1 { ... }`)".to_string(),
            ));
        }
        let mut bins = Vec::new();
        while !self.eat(&Tok::RBrace) {
            self.expect(&Tok::Bins)?;
            let (bl, bc) = self.pos_line();
            let bname = self.expect_ident()?;
            self.expect(&Tok::BlockingAssign)?;
            self.expect(&Tok::LBrace)?;
            let mut items = Vec::new();
            if !self.eat(&Tok::RBrace) {
                loop {
                    items.push(self.parse_inside_label()?);
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                }
                self.expect(&Tok::RBrace)?;
            }
            bins.push(CoverBin {
                name: bname,
                items,
                line: bl,
                col: bc,
            });
        }
        Ok(Coverpoint { label, expr, bins })
    }

    /// F82: `specify { specparam X = v setup(d, posedge clk, lim)
    /// hold(posedge clk, d, lim) }` (LRM §30). `specify`/`specparam`/
    /// `setup`/`hold` kontekstual (Ident) — bukan reserved word.
    pub(crate) fn parse_specify(&mut self) -> Result<MItem, MvError> {
        let (line, col) = self.pos_line();
        self.advance(); // 'specify'
        self.expect(&Tok::LBrace)?;
        let mut items = Vec::new();
        let mut seen_spec: HashSet<String> = HashSet::new();
        while !self.eat(&Tok::RBrace) {
            match self.peek().clone() {
                Tok::Eof => {
                    let (l, c) = self.pos_line();
                    return Err(MvError::new(
                        l,
                        c,
                        "specify tidak ditutup dengan '}'".to_string(),
                    ));
                }
                Tok::Ident(s) if s == "specparam" => {
                    self.advance();
                    let (l, c) = self.pos_line();
                    let name = self.expect_ident()?;
                    if !seen_spec.insert(name.clone()) {
                        return Err(MvError::new(
                            l,
                            c,
                            format!("specparam '{name}' ditulis dua kali dalam specify"),
                        ));
                    }
                    self.expect(&Tok::BlockingAssign)?;
                    let value = self.parse_expr()?;
                    items.push(SpecifyItem::Specparam {
                        name,
                        value,
                        line: l,
                        col: c,
                    });
                }
                Tok::Ident(s) if s == "setup" => {
                    let (l, c) = self.pos_line();
                    self.advance();
                    self.expect(&Tok::LParen)?;
                    let data = self.parse_expr()?;
                    self.expect(&Tok::Comma)?;
                    let (posedge, clock) = self.parse_spec_edge()?;
                    self.expect(&Tok::Comma)?;
                    let limit = self.parse_expr()?;
                    self.expect(&Tok::RParen)?;
                    items.push(SpecifyItem::Setup {
                        data,
                        posedge,
                        clock,
                        limit,
                        line: l,
                        col: c,
                    });
                }
                Tok::Ident(s) if s == "hold" => {
                    let (l, c) = self.pos_line();
                    self.advance();
                    self.expect(&Tok::LParen)?;
                    let (posedge, clock) = self.parse_spec_edge()?;
                    self.expect(&Tok::Comma)?;
                    let data = self.parse_expr()?;
                    self.expect(&Tok::Comma)?;
                    let limit = self.parse_expr()?;
                    self.expect(&Tok::RParen)?;
                    items.push(SpecifyItem::Hold {
                        posedge,
                        clock,
                        data,
                        limit,
                        line: l,
                        col: c,
                    });
                }
                _ => {
                    let (l, c) = self.pos_line();
                    return Err(MvError::new(
                        l,
                        c,
                        "isi specify hanya `specparam`/`setup`/`hold`".to_string(),
                    ));
                }
            }
        }
        Ok(MItem::Specify(Specify { items, line, col }))
    }

    /// Edge `posedge clk` / `negedge rst` di dalam `setup`/`hold`.
    /// Clock boleh path hierarkis `iface.clk` atau scope `pkg::CLK`.
    fn parse_spec_edge(&mut self) -> Result<(bool, String), MvError> {
        let posedge = match self.peek() {
            Tok::PosEdge => {
                self.advance();
                true
            }
            Tok::NegEdge => {
                self.advance();
                false
            }
            _ => {
                let (l, c) = self.pos_line();
                return Err(MvError::new(
                    l,
                    c,
                    "event timing-check harus `posedge`/`negedge` (mis. `posedge clk`)".to_string(),
                ));
            }
        };
        let mut clock = self.expect_ident()?;
        loop {
            match self.peek() {
                Tok::Scope => {
                    self.advance();
                    clock.push_str("::");
                    clock.push_str(&self.expect_ident()?);
                }
                Tok::Dot => {
                    self.advance();
                    clock.push('.');
                    clock.push_str(&self.expect_ident()?);
                }
                _ => break,
            }
        }
        Ok((posedge, clock))
    }
}
