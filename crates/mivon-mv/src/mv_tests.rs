use super::*;

#[test]
fn transpile_counter_roundtrip() {
    let src = r#"
module counter #(WIDTH = 8) {
    in  clk, rst_n : bit
    in  enable     : bit
    out count      : logic[WIDTH-1:0]

    seq(clk, rst_n) {
        if (!rst_n) {
            count <= '0
        } else if (enable) {
            count <= count + 1
        }
    }
}
"#;
    let r = transpile(src, "counter").expect("transpile");
    assert!(r.sv.contains("module counter"));
    // Tanpa package/typedef → `.svh` kosong & `.sv` berdiri sendiri
    // (tidak ada baris `include) — fix: svh hanya digenerate jika perlu.
    assert!(r.svh.is_empty(), "svh harus kosong: {}", r.svh);
    assert!(!r.sv.contains("`include"), "sv tidak boleh include svh");
}

#[test]
fn bare_sysname_operand_rejected() {
    // REGRESI fuzz bug_0473: `$finis2 ** 31` — nama system tanpa `()`
    // dipakai sebagai OPERAN ekspresi menghasilkan SV invalid
    // (`$finis2 ** 31` → "expected Semi, found StarStar") saat
    // di-transpile → roundtrip mismatch. MV harus menolaknya bersih.
    let src = r#"
module m {
    out y : logic[7:0]
    comb {
        y = $finis2 ** 31
    }
}
"#;
    assert!(
        transpile(src, "m").is_err(),
        "bare system-name sebagai operan harus error bersih (bukan SV rusak)"
    );

    // System task ber-`()` tetap valid; bare `$finish` sebagai statement
    // (bukan operan) tetap diizinkan. CATATAN: statement .mv tanpa `;`.
    let ok = r#"
module m {
    out y : logic[7:0]
    initial {
        y = 8'hFF
        $finish
    }
}
"#;
    match transpile(ok, "m") {
        Ok(r) => assert!(
            r.sv.contains("$finish"),
            "sv harus berisi $finish: {}",
            r.sv
        ),
        Err(e) => panic!("bare $finish error: {e}"),
    }
}

#[test]
fn bare_comparison_stmt_rejected() {
    // REGRESI fuzz (mv roundtrip_mismatch bug_0000): `r != r + 1` sbg
    // statement lolos parser → transpiler emit `r != r + 1;` → SV invalid
    // ("expected expression, found Neq"). Perbandingan telanjang tak
    // bermakna sbg statement: MV harus menolaknya bersih ber-lokasi.
    let src = r#"
module m {
    out y : logic[7:0]
    comb {
        y = 1
        y != 2
    }
}
"#;
    let err = transpile(src, "m").expect_err("perbandingan telanjang harus error bersih");
    assert!(err.line > 0, "error wajib ber-lokasi: {err}");
}

#[test]
fn transpile_error_position() {
    let err = transpile("module {", "m").unwrap_err();
    assert_eq!(err.line, 1);
    assert!(err.msg.contains("identifier"));
}

#[test]
fn f11_format_error_shows_snippet_and_caret() {
    // F11: error type-check kini berposisi; format_error menampilkan
    // baris sumber + caret menunjuk kolom persis (gaya rustc).
    let src = "module m {\n    in clk : bit\n    out y : bit\n    comb { y = foo }\n}\n";
    let err = transpile(src, "m").unwrap_err();
    assert_eq!(err.line, 4);
    let rendered = format_error("counter.mv", src, &err);
    assert!(
        rendered.contains("counter.mv: 4:16: [E2001]"),
        "got: {rendered}"
    );
    assert!(rendered.contains("comb { y = foo }"), "got: {rendered}");
    assert!(rendered.contains("^"), "caret harus ada: {rendered}");
    // Caret menunjuk kolom `foo` (16): baris caret = `     | ` (7 char)
    // + (col-1)=15 spasi + '^' → index 7+15=22.
    let caret_line = rendered.lines().find(|l| l.contains('^')).unwrap();
    assert_eq!(caret_line.find('^').unwrap(), 22, "caret col: {rendered}");
}

#[test]
fn transpile_error_unclosed() {
    let err = transpile("module m {\n    in clk : bit\n", "m").unwrap_err();
    assert!(err.msg.contains("tidak ditutup"));
}

#[test]
fn atsv_escape_hatch_verbatim() {
    // `@sv { ... }` — teks SV mentah di-emit verbatim; body isolasi dari
    // lexer .mv (karakter `|->`, `"`, `$`, `;` bebas DI DALAM body).
    // CATATAN: statement .mv di luar `@sv` TIDAK memakai `;` (mirip Python);
    // hanya isi `@sv` yang bebas menulis `;` SV.
    let src = r#"
module m {
    in clk : bit
    out y  : logic[3:0]
    initial {
        @sv {
            // SV mentah — bisa apa pun
            $monitor("t=%0t y=%0d", $time, y);
            assert property (@(posedge clk) y == $past(y) + 1);
        }
        y = 4'h0
    }
}
"#;
    let r = transpile(src, "m").expect("transpile @sv");
    assert!(
        r.sv.contains("$monitor(\"t=%0t y=%0d\", $time, y);"),
        "SV mentah harus di-emit verbatim: {}",
        r.sv
    );
    assert!(
        r.sv.contains("assert property (@(posedge clk) y == $past(y) + 1);"),
        "operator SVA dalam @sv harus lolos: {}",
        r.sv
    );
    // statement setelah @sv tetap di-emit
    assert!(r.sv.contains("y = 4'h0;"), "stmts setelah @sv: {}", r.sv);
}

#[test]
fn atsv_brace_balance_and_string() {
    // Brace di dalam string `@sv` tidak menghitung kedalaman; brace
    // bersarang di luar string dihitung.
    let src = r#"
module m {
    out y : logic[7:0]
    comb {
        @sv {
            // string berisi { tak memengaruhi
            `SV_MACRO("{a}") 
            y = 8'hFF;
        }
    }
}
"#;
    let r = transpile(src, "m").expect("transpile @sv brace balance");
    assert!(
        r.sv.contains("`SV_MACRO(\"{a}\")"),
        "string berisi brace harus lolos verbatim: {}",
        r.sv
    );
    assert!(r.sv.contains("y = 8'hFF;"), "body @sv: {}", r.sv);
}

#[test]
fn array_lit_unpacked_init() {
    // F42: `'{e0, e1, ...}` — array literal (assignment pattern unpacked)
    // di-emit `'{...}` (bukan concat `{...}`), untuk deklarasi ROM/LUT.
    let src = r#"
module m {
    in clk : bit
    out rom0 : logic[7:0]
    out rom3 : logic[7:0]
    sig rom : logic[8][4] = '{1, 2, 3, 4}
    comb {
        rom0 = rom[0]
        rom3 = rom[3]
    }
}
"#;
    let r = transpile(src, "m").expect("transpile array literal");
    assert!(
        r.sv.contains("[0:3] = '{1, 2, 3, 4};"),
        "emisi array init: {}",
        r.sv
    );
    // concat biasa tetap `{...}` tanpa quote
    let r2 = transpile(
        "module m2 {\n out y : logic[15:0]\n comb { y = {8'h01, 8'h02} } }",
        "m2",
    )
    .expect("concat tetap");
    assert!(r2.sv.contains("y = {8'h01, 8'h02};"), "concat: {}", r2.sv);
}

#[test]
fn for_step_generate_and_behavioral() {
    // `for i in 0..N step 2` — increment `i = i + 2` di generate &
    // behavioral; tanpa step tetap `i = i + 1`.
    let src = r#"
module m {
    in clk : bit
    out acc : logic[7:0]
    sig a : logic[7:0]
    sig b : logic[7:0]
    sig c : logic[7:0]
    // generate dengan step
    for i in 0..8 step 2 {
        sig a_int : logic[7:0]
        comb { a = 1 }
    }
    // behavioral dengan step (hanya genap)
    comb {
        for j in 0..8 step 2 {
            b[j] = 1
        }
    }
    // behavioral tanpa step
    comb {
        for k in 0..4 {
            c[k] = 0
        }
    }
    comb {
        acc = a + b + c
    }
}
"#;
    let r = transpile(src, "m").expect("transpile for step");
    assert!(
        r.sv.contains("for (genvar i = 0; i < 8; i = i + 2) begin : gen_i"),
        "generate step: {}",
        r.sv
    );
    assert!(
        r.sv.contains("for (int j = 0; j < 8; j = j + 2) begin"),
        "behavioral step: {}",
        r.sv
    );
    assert!(
        r.sv.contains("for (int k = 0; k < 4; k = k + 1) begin"),
        "tanpa step default +1: {}",
        r.sv
    );
}

#[test]
fn transpile_many_cross_file() {
    // F9: `types.mv` + `counter.mv` di-transpile bersama — package dari
    // file pertama terlihat oleh file kedua (konteks gabungan).
    let items = vec![
            (
                "package types_pkg {\n type Addr = logic[15:0]\n enum State { IDLE, RUN }\n}\nmodule types_dummy {\n in clk : bit\n}\n".to_string(),
                "types".to_string(),
            ),
            (
                "module counter {\n use types_pkg::*\n in clk, rst_n : bit\n out addr : Addr\n out st : State\n seq(clk, rst_n) {\n if (!rst_n) {\n addr <= '0\n st <= IDLE\n } else {\n addr <= addr + 1\n st <= RUN\n }\n }\n}\n".to_string(),
                "counter".to_string(),
            ),
        ];
    let results = transpile_many(&items).expect("transpile batch lintas-file");
    // counter.sv memakai tipe dari package (bukan typedef lokal)
    assert!(results[1].sv.contains("module counter"));
    assert!(results[1].sv.contains("import types_pkg::*;"));
    // types.svh berisi package types_pkg
    assert!(results[0].svh.contains("package types_pkg;"));
    assert!(results[0].svh.contains("typedef logic [15:0] Addr;"));
}

#[test]
fn transpile_many_solo_still_errors() {
    // Satu file yang memakai tipe dari file lain (tanpa file definisinya)
    // tetap error E2005 — konsisten dengan perilaku per-file.
    let items = vec![(
            "module counter {\n use types_pkg::*\n in clk : bit\n out addr : Addr\n comb { addr = 1 }\n}\n".to_string(),
            "counter".to_string(),
        )];
    let (idx, e) = transpile_many(&items).unwrap_err();
    assert_eq!(idx, 0);
    assert!(e.msg.contains("E2005"), "msg: {}", e.msg);
}

#[test]
fn transpile_package_svh() {
    let src = r#"
package pkt {
    type Addr = logic[15:0]
    enum State { IDLE, RUN }
}
module top {
    use pkt::*
    in clk : bit
    out a  : Addr
    out s  : State
}
"#;
    let r = transpile(src, "top").unwrap();
    assert!(r.svh.contains("package pkt;"));
    assert!(r.svh.contains("typedef logic [15:0] Addr;"));
    assert!(r.sv.contains("`include \"top.svh\""));
    assert!(r.sv.contains("import pkt::*;"));
}

// ── F43: `.mvh` (header Mivon HDL → `.svh` saja) ──

#[test]
fn mvh_header_transpiles_to_svh_only() {
    // `.mvh` valid (typedef + package + interface) → `.svh` lengkap
    // dgn include guard, `.sv` kosong, header komentar menyebut `.mvh`.
    let src = r#"
type Addr = logic[15:0]
package hdr_pkg {
    enum State { IDLE, RUN }
}
interface bus_if {
    in clk : bit
}
"#;
    let r = transpile_header(src, "defs").expect("transpile .mvh");
    assert!(r.svh.contains("`ifndef DEFS_SVH"), "guard: {}", r.svh);
    assert!(r.svh.contains("typedef logic [15:0] Addr;"));
    assert!(r.svh.contains("package hdr_pkg;"));
    assert!(r.svh.contains("interface bus_if;"));
    assert!(r.svh.contains("Sumber    : defs.mvh"), "header: {}", r.svh);
    assert!(r.svh.contains("mivon mgen defs.mvh"));
    assert!(r.sv.is_empty(), ".sv harus kosong: {}", r.sv);
}

#[test]
fn mvh_rejects_module_with_position() {
    // E2008: konten fungsional di `.mvh` ditolak, berposisi line:col.
    let src = "type Addr = logic[7:0]\nmodule bad {\n in clk : bit\n}\n";
    let e = transpile_header(src, "defs").unwrap_err();
    assert!(e.msg.contains("E2008"), "msg: {}", e.msg);
    assert!(e.msg.contains("module 'bad'"), "msg: {}", e.msg);
    assert_eq!(e.line, 2, "posisi line nama module");
    assert!(e.col > 0);
}

#[test]
fn mvh_rejects_func_class_task() {
    for (src, want) in [
        ("func f() -> int {\n    return 1\n}\n", "function 'f'"),
        ("task t() {\n    #1\n}\n", "task 't'"),
        ("class c {\n    field x : int\n}\n", "class 'c'"),
        ("program p {\n    in clk : bit\n}\n", "program 'p'"),
    ] {
        let e = transpile_header(src, "h").unwrap_err();
        assert!(e.msg.contains("E2008"), "src {src:?}: {}", e.msg);
        assert!(e.msg.contains(want), "src {src:?}: {}", e.msg);
    }
}

#[test]
fn mvh_no_check_still_validates_header() {
    // `--no-check` melewatkan type-check TAPI kontrak header tetap (E2008).
    let src = "module m {\n in clk : bit\n}\n";
    let e = transpile_header_no_check(src, "h").unwrap_err();
    assert!(e.msg.contains("E2008"), "msg: {}", e.msg);
    // Type-check memang dilewati: sumber dgn tipe tak dikenal lolos.
    let r = transpile_header_no_check("type A = Nope[3]\n", "h");
    assert!(r.is_ok(), "no-check harus lewati E2005: {:?}", r.err());
}

#[test]
fn mvh_batch_mixed_with_mv() {
    // Batch gabungan: `defs.mvh` (header) + `counter.mv` (desain) —
    // package dari file header terlihat oleh desain (konteks F9),
    // flag `header` menghasilkan output sejajar per item.
    let items = vec![
        MvItem::header("package hdr_pkg {\n type Addr = logic[15:0]\n}\n", "defs"),
        MvItem::new(
            "module counter {\n use hdr_pkg::*\n in clk : bit\n out a : Addr\n comb { a = 0 }\n}\n",
            "counter",
        ),
    ];
    let results = transpile_many_items(&items).expect("batch .mvh+.mv");
    assert!(results[0].svh.contains("package hdr_pkg;"));
    assert!(results[0].sv.is_empty(), ".mvh tanpa .sv");
    assert!(results[0].svh.contains("defs.mvh"));
    assert!(results[1].sv.contains("module counter"));
    assert!(results[1].sv.contains("import hdr_pkg::*;"));
    assert!(results[1].sv.contains("Sumber    : counter.mv"));
}

#[test]
fn mvh_batch_error_carries_index() {
    // E2008 di batch → indeks item asal + posisi.
    let items = vec![
        MvItem::new("module ok {\n in clk : bit\n}\n", "ok"),
        MvItem::header("module bad {\n in clk : bit\n}\n", "bad"),
    ];
    let (idx, e) = transpile_many_items(&items).unwrap_err();
    assert_eq!(idx, 1);
    assert!(e.msg.contains("E2008"), "msg: {}", e.msg);
}

#[test]
fn mv_legacy_batch_api_still_works() {
    // API lama `transpile_many((src, base))` tetap berfungsi (semua .mv).
    let items = vec![(
        "module m {\n in clk : bit\n out y : bit\n comb { y = 1 }\n}\n".to_string(),
        "m".to_string(),
    )];
    let results = transpile_many(&items).expect("legacy batch");
    assert!(results[0].sv.contains("module m"));
    assert!(results[0].sv.contains("Sumber    : m.mv"));
}

#[test]
fn f77_cross_file_include_in_sv() {
    // F77: file yang memakai package file LAIN mendapat
    // `` `include "<base>.svh" `` supaya output mandiri di tool EDA.
    let items = vec![
            MvItem::new(
                "package types_pkg {\n type Addr = logic[15:0]\n}\nmodule types_dummy {\n in clk : bit\n}\n",
                "types",
            ),
            MvItem::new(
                "module counter {\n use types_pkg::*\n in clk : bit\n out addr : Addr\n comb { addr = 0 }\n}\n",
                "counter",
            ),
        ];
    let results = transpile_many_items(&items).expect("batch F77");
    assert!(
        results[1].sv.contains("`include \"types.svh\""),
        "counter.sv harus include types.svh: {}",
        results[1].sv
    );
    // Pemilik definisi hanya include .svh-nya sendiri (perilaku lama),
    // bukan file lain.
    assert!(
        !results[0].sv.contains("`include \"counter.svh\""),
        "types.sv tak boleh include counter.svh: {}",
        results[0].sv
    );
}

#[test]
fn f77_no_include_without_cross_ref() {
    // Tanpa referensi lintas-file → tidak ada include tambahan
    // (output lama tak berubah).
    let items = vec![
        MvItem::new(
            "module a {\n in clk : bit\n out y : bit\n comb { y = 1 }\n}\n",
            "a",
        ),
        MvItem::new(
            "module b {\n in clk : bit\n out y : bit\n comb { y = 0 }\n}\n",
            "b",
        ),
    ];
    let results = transpile_many_items(&items).expect("batch tanpa cross-ref");
    assert!(
        !results[0].sv.contains("`include"),
        "a.sv: {}",
        results[0].sv
    );
    assert!(
        !results[1].sv.contains("`include"),
        "b.sv: {}",
        results[1].sv
    );
}

#[test]
fn f77_interface_typedef_cross_ref() {
    // Referensi via tipe port interface & typedef scoped `pkg::T`
    // juga memicu include.
    let items = vec![
            MvItem::new(
                "package p {\n type W = logic[7:0]\n}\ninterface bus_if {\n in clk : bit\n}\nmodule d1 {\n in clk : bit\n}\n",
                "defs",
            ),
            MvItem::new(
                "module dut {\n use p::*\n in b : bus_if\n out y : p::W\n comb { y = 0 }\n}\n",
                "dut",
            ),
        ];
    let results = transpile_many_items(&items).expect("batch iface/typedef");
    assert!(
        results[1].sv.contains("`include \"defs.svh\""),
        "dut.sv: {}",
        results[1].sv
    );
}

#[test]
fn f77r1_scoped_expr_value_triggers_include() {
    // Follow-up review: `other_pkg::RED` sebagai NILAI (bukan tipe) valid
    // tanpa `use` (check E2001 hanya menuntut package dikenal) — walk
    // ekspresi wajib memicunya, bukan hanya walk tipe.
    let items = vec![
            MvItem::new(
                "package epkg {\n enum E { RED, GREEN }\n}\nmodule d1 {\n in clk : bit\n}\n",
                "edefs",
            ),
            MvItem::new(
                "module user {\n in clk : bit\n out y : bit\n sig s : bit\n comb { s = epkg::RED == 1 }\n assign y = s\n}\n",
                "user",
            ),
        ];
    let results = transpile_many_items(&items).expect("batch scoped-expr");
    assert!(
        results[1].sv.contains("`include \"edefs.svh\""),
        "user.sv: {}",
        results[1].sv
    );
}

#[test]
fn f77r2_local_typedef_shadows_external() {
    // Follow-up review: typedef LOKAL module menang atas nama file-level
    // file lain — tidak ada include palsu.
    let items = vec![
            MvItem::new("type State = logic[1:0]\nmodule d1 {\n in clk : bit\n}\n", "ext"),
            MvItem::new(
                "module m {\n type State = logic[3:0]\n in clk : bit\n out s : State\n comb { s = 0 }\n}\n",
                "m",
            ),
        ];
    let results = transpile_many_items(&items).expect("batch local-shadow");
    assert!(
        !results[1].sv.contains("`include \"ext.svh\""),
        "typedef lokal menang, tanpa include: {}",
        results[1].sv
    );
}

#[test]
fn f77r3_func_body_in_generate_walked() {
    // Follow-up review: body func/task DI DALAM generate ikut di-walk —
    // referensi scoped di sana memicu include.
    let items = vec![
            MvItem::new(
                "package gp {\n const K = 3\n}\nmodule d1 {\n in clk : bit\n}\n",
                "gdefs",
            ),
            MvItem::new(
                "module m {\n in clk : bit\n for i in 0..2 {\n func h() -> int {\n var v : int = gp::K\n return v\n }\n }\n}\n",
                "m",
            ),
        ];
    let results = transpile_many_items(&items).expect("batch gen-func");
    assert!(
        results[1].sv.contains("`include \"gdefs.svh\""),
        "m.sv: {}",
        results[1].sv
    );
}

#[test]
fn f77r4_call_init_bound_defaultarg_walked() {
    // Follow-up review putaran 2: referensi package di posisi ekspresi
    // non-tipe — callee `q::f()`, init `= q::K`, bound `logic[q::W-1:0]`,
    // default-arg `= q::K` — semuanya memicu include.
    let items = vec![
            MvItem::new(
                "package q {\n const K = 2\n const W = 8\n}\nfunc f() -> int {\n return 1\n}\nmodule d1 {\n in clk : bit\n}\n",
                "qdefs",
            ),
            MvItem::new(
                "module m {\n in clk : bit\n out y : logic[q::W-1:0]\n sig s : logic[7:0] = q::K\n comb { y = q::f() + s }\n}\n",
                "m",
            ),
            MvItem::new(
                "module n {\n in clk : bit\n func h(x : int = q::K) -> int {\n return x\n }\n comb { }\n}\n",
                "n",
            ),
        ];
    let results = transpile_many_items(&items).expect("batch expr-refs");
    assert!(
        results[1].sv.contains("`include \"qdefs.svh\""),
        "m.sv: {}",
        results[1].sv
    );
    assert!(
        results[2].sv.contains("`include \"qdefs.svh\""),
        "n.sv: {}",
        results[2].sv
    );
}

#[test]
fn f77r5_class_constraint_walked() {
    // Review F77 putaran 2: `constraint c { seed < p::MAX }` membawa
    // referensi package — wajib memicu include.
    let items = vec![
            MvItem::new("package p {\n const MAX = 200\n}\nmodule d1 {\n in clk : bit\n}\n", "pdefs"),
            MvItem::new(
                "class my_item {\n field seed : int\n constraint c { seed < p::MAX }\n}\nmodule m {\n in clk : bit\n}\n",
                "m",
            ),
        ];
    let results = transpile_many_items(&items).expect("batch constraint");
    assert!(
        results[1].sv.contains("`include \"pdefs.svh\""),
        "m.sv: {}",
        results[1].sv
    );
}

#[test]
fn f78_bind_conns_walked_for_includes() {
    // F78 + F77: koneksi `bind` dengan referensi scoped (`q::W`) ikut
    // di-walk — memicu include pemiliknya.
    let items = vec![
            MvItem::new(
                "package q {\n type W = logic[7:0]\n}\nmodule chk {\n in clk : bit\n in v : W\n}\nmodule d1 {\n in clk : bit\n}\n",
                "qdefs",
            ),
            MvItem::new(
                "module tb {\n use q::*\n sig clk : bit\n sig v : W\n inst chk u (.clk, .v)\n bind u chk ub (.clk, .v(v))\n}\n",
                "tb",
            ),
        ];
    let results = transpile_many_items(&items).expect("batch bind");
    assert!(
        results[1].sv.contains("bind u chk ub ("),
        "bind: {}",
        results[1].sv
    );
    assert!(
        results[1].sv.contains("`include \"qdefs.svh\""),
        "tb.sv: {}",
        results[1].sv
    );
}

#[test]
fn f81_covergroup_scoped_refs_walked() {
    // F81 + F77: coverpoint/bins dengan referensi scoped (`q::W`,
    // `q::HI`) ikut di-walk — memicu include pemiliknya.
    let items = vec![
            MvItem::new(
                "package q {\n type W = logic[7:0]\n const HI = 10\n}\nmodule d1 {\n in clk : bit\n}\n",
                "qdefs",
            ),
            MvItem::new(
                "module tb {\n use q::*\n sig clk : bit\n sig x : W\n covergroup cg @(posedge clk) {\n coverpoint x {\n bins hi = {q::HI}\n }\n }\n}\n",
                "tb",
            ),
        ];
    let results = transpile_many_items(&items).expect("batch covergroup");
    assert!(
        results[1].sv.contains("`include \"qdefs.svh\""),
        "tb.sv: {}",
        results[1].sv
    );
}

#[test]
fn transpile_package_func_task() {
    // E2E: package func/task di-transpile ke .svh dengan function/task SV.
    let src = r#"
package utils_pkg {
    const MAX = 16

    func clog2(x : int) -> int {
        var r : int = 0
        var n : int = x - 1
        while (n > 0) {
            r = r + 1
            n = n >> 1
        }
        return r
    }

    task send(data : logic[7:0], out ok : bit) {
        #10
        ok = 1
    }
}
"#;
    let r = transpile(src, "utils_pkg").expect("transpile package func/task");
    assert!(
        r.svh.contains("package utils_pkg;"),
        "svh package: {}",
        r.svh
    );
    assert!(
        r.svh.contains("function int clog2(input int x);"),
        "svh function: {}",
        r.svh
    );
    assert!(r.svh.contains("endfunction"), "svh endfunction: {}", r.svh);
    assert!(
        r.svh
            .contains("task send(inout logic [7:0] data, output bit ok);"),
        "svh task: {}",
        r.svh
    );
    assert!(r.svh.contains("endtask"), "svh endtask: {}", r.svh);
    assert!(r.svh.contains("endpackage"), "svh endpackage: {}", r.svh);
    assert!(r.sv.is_empty(), "sv harus kosong: {}", r.sv);
}

#[test]
fn transpile_package_func_task_with_module() {
    // E2E: package func dipanggil dari module — .sv include .svh + import.
    let src = r#"
package utils_pkg {
    func clog2(x : int) -> int {
        var r : int = 0
        var n : int = x - 1
        while (n > 0) {
            r = r + 1
            n = n >> 1
        }
        return r
    }
}

module m {
    use utils_pkg::*
    out y : logic[7:0]
    comb {
        y = clog2(8)
    }
}
"#;
    let r = transpile(src, "m").expect("transpile package func + module");
    assert!(
        r.svh.contains("function int clog2(input int x);"),
        "svh function: {}",
        r.svh
    );
    assert!(r.sv.contains("`include \"m.svh\""), "sv include: {}", r.sv);
    assert!(r.sv.contains("import utils_pkg::*;"), "sv import: {}", r.sv);
    assert!(r.sv.contains("module m"), "sv module: {}", r.sv);
    assert!(r.sv.contains("always_comb"), "sv comb: {}", r.sv);
}

#[test]
fn transpile_package_use_star() {
    // E2E: package `use base_pkg::*` → .svh berisi `import base_pkg::*;`.
    let src = r#"
package base_pkg {
    func clog2(x : int) -> int {
        return 0
    }
}
package user_pkg {
    use base_pkg::*
    func use_it(x : int) -> int {
        return clog2(x)
    }
}
"#;
    let r = transpile(src, "user_pkg").expect("transpile package use *");
    assert!(
        r.svh.contains("import base_pkg::*;"),
        "svh import star: {}",
        r.svh
    );
    assert!(
        r.svh.contains("function int clog2(input int x);"),
        "svh imported func: {}",
        r.svh
    );
    assert!(
        r.svh.contains("function int use_it(input int x);"),
        "svh own func: {}",
        r.svh
    );
}

#[test]
fn transpile_package_use_item() {
    // E2E: package `use base_pkg::clog2` → .svh berisi `import base_pkg::clog2;`.
    let src = r#"
package base_pkg {
    func clog2(x : int) -> int {
        return 0
    }
}
package user_pkg {
    use base_pkg::clog2
    func use_it(x : int) -> int {
        return clog2(x)
    }
}
"#;
    let r = transpile(src, "user_pkg").expect("transpile package use item");
    assert!(
        r.svh.contains("import base_pkg::clog2;"),
        "svh import item: {}",
        r.svh
    );
    assert!(
        r.svh.contains("function int use_it(input int x);"),
        "svh own func: {}",
        r.svh
    );
}

// ── E2E integration tests: file .mv nyata → output .sv/.svh valid ──
// Setiap contoh di examples/mv/ harus transpile tanpa error dan menghasilkan
// output yang sama dengan golden file *.sv / *.svh.

fn read_example(base: &str) -> String {
    let path = format!("{}/../../examples/mv/{base}.mv", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|_| panic!("example {path} tidak ditemukan"))
}

fn read_golden(base: &str) -> Option<String> {
    let path = format!("{}/../../examples/mv/{base}.sv", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).ok()
}

#[test]
fn e2e_transpile_all_examples_produce_valid_sv() {
    // Semua .mv di examples/mv/ (kecuali subdirektori negative/)
    // harus transpile tanpa error.
    let examples: Vec<&str> = vec![
        "always_latch",
        "array_item_field",
        "array_lit",
        "array_methods",
        "assume_demo",
        "axi_interface",
        "bind_check",
        "case_inside",
        "case_qualifiers",
        "cast",
        "cast_queue",
        "chained_methods",
        "class_model",
        "compound",
        "counter",
        "cover_demo",
        "cover",
        "disable_label",
        "dowhile",
        "dsl_demo",
        "escape_hatch",
        "features_new",
        "fib",
        "force_release",
        "fork_ctrl",
        "forkjoin",
        "for_step",
        "func_local",
        "gen_case",
        "logic_chain",
        "multidim",
        "nets",
        "param_counter",
        "prefix_incdec",
        "queue",
        "queue_slice",
        "queue_typedef",
        "string_methods",
        "string_mutate",
        "struct_field_width",
        "sva_demo",
        "tb_counter",
        "traffic",
        "type_param",
        "unique_if",
        "wait_example",
        "wire_assign",
    ];
    for base in &examples {
        let src = read_example(base);
        let r = transpile(&src, base).unwrap_or_else(|e| panic!("{base}: transpile gagal: {e}"));
        // Harus punya module/program/class (bukan hanya definisi-only)
        assert!(
            !r.sv.is_empty() || !r.svh.is_empty(),
            "{base}: output kosong (sv dan svh)"
        );
        // .sv harus berisi `module`/`program`/`class` bila ada konten
        if !r.sv.is_empty() {
            assert!(
                r.sv.contains("module ") || r.sv.contains("program ") || r.sv.contains("class "),
                "{base}: .sv tak berisi construct utama: {}",
                r.sv
            );
        }
    }
}

#[test]
fn e2e_golden_match_all_examples() {
    // Output transpile harus byte-identik dengan golden *.sv.
    let examples: Vec<&str> = vec![
        "array_methods",
        "counter",
        "traffic",
        "sva_demo",
        "queue",
        "fib",
        "class_model",
        "cast",
    ];
    for base in &examples {
        let src = read_example(base);
        let r = transpile(&src, base).unwrap_or_else(|e| panic!("{base}: transpile gagal: {e}"));
        if let Some(golden) = read_golden(base) {
            assert_eq!(
                    r.sv, golden,
                    "{base}: .sv tidak match golden — jalankan `mivon gen examples/mv/{base}.mv --stdout > examples/mv/{base}.sv`"
                );
        }
    }
}

#[test]
fn e2e_traffic_fsm_output_structure() {
    // traffic.mv → struktur FSM yang benar (state enum, seq+comb).
    let src = read_example("traffic");
    let r = transpile(&src, "traffic").expect("traffic transpile");
    assert!(r.sv.contains("always_ff"), "traffic: seq → always_ff");
    assert!(r.sv.contains("always_comb"), "traffic: comb → always_comb");
    assert!(r.sv.contains("case (state)"), "traffic: case state");
    assert!(
        r.svh.contains("package traffic_pkg"),
        "traffic: package di svh"
    );
    assert!(
        r.sv.contains("import traffic_pkg::*;"),
        "traffic: import di scope file"
    );
}

#[test]
fn e2e_counter_output_structure() {
    // counter.mv → parameter module dengan reset dan enable.
    let src = read_example("counter");
    let r = transpile(&src, "counter").expect("counter transpile");
    assert!(r.sv.contains("parameter WIDTH = 8"), "counter: param WIDTH");
    assert!(r.sv.contains("parameter MOD = 100"), "counter: param MOD");
    assert!(
        r.sv.contains("always_ff @(posedge clk or negedge rst_n)"),
        "counter: reset async"
    );
    assert!(
        r.svh.contains("package counter_pkg"),
        "counter: package di svh"
    );
}

#[test]
fn e2e_mvh_batch_includes_sv() {
    // F43: `.mvh` → hanya `.svh`, tidak ada `.sv`.
    let src = "type Addr = logic[15:0]\npackage hdr {\n enum St { A, B }\n}\n";
    let r = transpile_header(src, "hdr").expect("mvh transpile");
    assert!(r.svh.contains("package hdr;"));
    assert!(r.sv.is_empty(), "mvh: .sv harus kosong");
}

#[test]
fn e2e_no_check_still_parses() {
    // `--no-check` masih melakukan parse + codegen (lewati type-check).
    let src = "module m {\n in clk : bit\n out y : UnknownType\n comb { y = 1 }\n}\n";
    let r = transpile_no_check(src, "m").expect("no-check transpile");
    assert!(r.sv.contains("module m"));
    assert!(
        r.sv.contains("UnknownType"),
        "no-check: tipe tak dikenal tetap di-emit"
    );
}

// ── E2E test untuk fitur constraint lanjutan (F12) ──
// inside / dist / solve tidak ada contoh .mv terpisah di examples/mv/,
// jadi uji langsung lewat transpile.

#[test]
fn e2e_constraint_inside_dist_solve() {
    // F12: constraint dengan inside, dist, dan solve.
    let src = r#"
class my_item {
    field addr : int
    field data : int
    constraint c {
        addr inside {[1:10], 20, 30},
        data dist { 0 := 1, [1:5] :/ 9 },
        if (addr == 1) { data > 5 } else { data < 100 },
        solve addr before data
    }
}
"#;
    let r = transpile(src, "my_item").expect("constraint transpile");
    assert!(r.sv.contains("class my_item"), "sv: {}", r.sv);
    assert!(r.sv.contains("constraint c"), "sv: {}", r.sv);
    assert!(r.sv.contains("inside"), "sv: {}", r.sv);
    assert!(r.sv.contains("dist"), "sv: {}", r.sv);
    assert!(r.sv.contains("solve addr before data"), "sv: {}", r.sv);
    assert!(r.sv.contains("endclass"), "sv: {}", r.sv);
}

#[test]
fn e2e_constraint_inside_range() {
    // F12: inside dengan range [lo:hi] dan nilai tunggal.
    let src = r#"
class item {
    field x : int
    constraint c { x inside {[0:15], 100} }
}
"#;
    let r = transpile(src, "item").expect("constraint inside transpile");
    assert!(r.sv.contains("inside"), "sv: {}", r.sv);
    assert!(r.sv.contains("endclass"), "sv: {}", r.sv);
}

#[test]
fn e2e_constraint_dist_weighted() {
    // F12: dist dengan bobot := dan :/.
    let src = r#"
class item {
    field x : int
    constraint c { x dist { 0 := 10, [1:5] :/ 50 } }
}
"#;
    let r = transpile(src, "item").expect("constraint dist transpile");
    assert!(r.sv.contains("dist"), "sv: {}", r.sv);
    assert!(r.sv.contains(":="), "sv: {}", r.sv);
    assert!(r.sv.contains(":/"), "sv: {}", r.sv);
    assert!(r.sv.contains("endclass"), "sv: {}", r.sv);
}

#[test]
fn e2e_constraint_solve_order() {
    // F12: solve var before a, b.
    let src = r#"
class item {
    field a : int
    field b : int
    constraint c { solve a before b }
}
"#;
    let r = transpile(src, "item").expect("constraint solve transpile");
    assert!(r.sv.contains("solve a before b"), "sv: {}", r.sv);
    assert!(r.sv.contains("endclass"), "sv: {}", r.sv);
}

// ── E2E test untuk SVA sequence/property declarations (F85) ──
// sva_demo.mv sudah ada di examples/mv/ dan dicakup e2e_golden_match_all_examples,
// tapi tambah test langsung untuk structured assertions.

#[test]
fn e2e_sva_structured_assertion() {
    // F85: assert property (prop) [action] [else action] dengan SvaPropExpr terstruktur.
    let src = r#"
module m {
    in clk : bit
    in req : bit
    in ack : bit
    property p = req |-> ##[1:5] ack;
    assert property (p) $info("ok") else $error("fail")
}
"#;
    let r = transpile(src, "m").expect("sva structured assertion transpile");
    assert!(r.sv.contains("property p"), "sv: {}", r.sv);
    assert!(r.sv.contains("assert property"), "sv: {}", r.sv);
    assert!(r.sv.contains("endmodule"), "sv: {}", r.sv);
}

#[test]
fn e2e_sva_sequence_declaration() {
    // F85: sequence declaration.
    let src = r#"
module m {
    in clk : bit
    in req : bit
    in ack : bit
    sequence s = req ##1 ack;
    assert property (s) $info("ok") else $error("fail")
}
"#;
    let r = transpile(src, "m").expect("sva sequence transpile");
    assert!(r.sv.contains("sequence s"), "sv: {}", r.sv);
    assert!(r.sv.contains("##[1]"), "sv: {}", r.sv);
    assert!(r.sv.contains("endmodule"), "sv: {}", r.sv);
}

// ── E2E test untuk StructLit (F50: struct assignment pattern) ──
// Dokumen mengklaim `'{field: value, ...}` didukung, tetapi parser
// sebelumnya hanya menerima positional `'{e0, e1, ...}`.

#[test]
fn e2e_struct_lit_named() {
    // F50: named struct assignment pattern `'{field: value, ...}`.
    let src = r#"
package spkg {
    packed struct Point {
        x : logic[7:0]
        y : logic[7:0]
    }
}
module m {
    use spkg::*
    in  clk, rst_n : bit
    out p : Point
    reg p : Point
    seq(clk, rst_n) {
        if (!rst_n) {
            p <= '{x: 0, y: 0}
        } else {
            p <= '{x: 0, y: 0}
        }
    }
}
"#;
    let r = transpile(src, "m").expect("struct lit named transpile");
    assert!(r.sv.contains("'{x: 0, y: 0}"), "struct lit named: {}", r.sv);
}

#[test]
fn e2e_struct_lit_mixed_expr() {
    // F50: struct lit dengan ekspresi sebagai nilai field.
    let src = r#"
package spkg2 {
    packed struct Point {
        x : logic[7:0]
        y : logic[7:0]
    }
}
module m2 {
    use spkg2::*
    in  clk, rst_n : bit
    out p : Point
    reg p : Point
    seq(clk, rst_n) {
        if (!rst_n) {
            p <= '{x: 0, y: 0}
        } else {
            p <= '{x: p.x + 1, y: p.y + 1}
        }
    }
}
"#;
    let r = transpile(src, "m2").expect("struct lit mixed expr transpile");
    assert!(
        r.sv.contains("'{x: p.x + 1, y: p.y + 1}"),
        "struct lit mixed expr: {}",
        r.sv
    );
}

#[test]
fn e2e_struct_lit_positional_still_works() {
    // ArrayLit positional tetap berfungsi (tidak regresi).
    let src = r#"
module m3 {
    out rom : logic[8][4]
    sig rom : logic[8][4] = '{1, 2, 3, 4}
}
"#;
    let r = transpile(src, "m3").expect("array lit positional transpile");
    assert!(
        r.sv.contains("'{1, 2, 3, 4}"),
        "array lit positional: {}",
        r.sv
    );
}

// ── E2E test untuk fitur yang diverifikasi lewat demo .mv ──
// Setiap test memverifikasi bahwa fitur yang ditemukan melalui demo
// .mv dapat di-transpile tanpa error dan menghasilkan output SV yang benar.

#[test]
fn e2e_packed_union() {
    // Packed union (F50) — didukung setelah perbaikan parser.
    let src = r#"
package upkg {
    packed union U32 {
        word : logic[31:0]
        bytes : logic[7:0][4]
    }
}
module m {
    use upkg::*
    in  clk, rst_n : bit
    out u : U32
    reg u : U32
    seq(clk, rst_n) {
        if (!rst_n) {
            u.word <= '0
        } else {
            u.word <= 32'hDEADBEEF
        }
    }
}
"#;
    let r = transpile(src, "m").expect("packed union transpile");
    // Package definition di .svh, penggunaan tipe di .sv
    assert!(r.svh.contains("union"), "svh: {}", r.svh);
    assert!(r.sv.contains("U32"), "sv: {}", r.sv);
}

#[test]
fn e2e_fork_join() {
    // Fork/join (F45) — concurrent execution di initial block.
    let src = r#"
module m {
    reg a : logic[7:0] = 0
    reg b : logic[7:0] = 0
    reg done : bit = 0
    initial {
        fork {
            #10
            a = 8'h10
        } {
            #20
            b = 8'h20
        } join_none
        done = 1
        $finish
    }
}
"#;
    let r = transpile(src, "m").expect("fork join transpile");
    assert!(r.sv.contains("fork"), "sv: {}", r.sv);
    assert!(r.sv.contains("join_none"), "sv: {}", r.sv);
}

#[test]
fn e2e_interface_port_type() {
    // Interface sebagai tipe port (F26/F27/F28).
    let src = r#"
interface iface {
    sig clk : bit
    sig awvalid : bit
    sig awready : bit
    modport master {
        out awvalid
        in  awready
    }
}
module m {
    in  clk : bit
    out awready : bit
    in  if_master : iface
    seq(clk) {
        if (if_master.awvalid) {
            awready <= 1
        }
    }
    comb {
        if_master.awready = awready
    }
}
"#;
    let r = transpile(src, "m").expect("interface port transpile");
    assert!(r.sv.contains("iface"), "sv: {}", r.sv);
    assert!(r.svh.contains("modport"), "svh: {}", r.svh);
}

#[test]
fn e2e_generate_for() {
    // Generate for loop (F79) — menggunakan sinyal terpisah untuk
    // output generate agar tidak bentrok dgn driver utama (E3001).
    let src = r#"
module m #(N = 4) {
    in  clk, rst_n : bit
    in  d : bit
    out q : logic[N-1:0]
    out q_gen : logic[N-1:0]
    reg q : logic[N-1:0]
    reg q_gen_r : logic[N-1:0]
    seq(clk, rst_n) {
        if (!rst_n) {
            q <= '0
        } else {
            q[0] <= d
        }
    }
    for i in 1..N {
        seq(clk, rst_n) {
            if (!rst_n) {
                q_gen_r[i] <= 0
            } else {
                q_gen_r[i] <= q[i-1]
            }
        }
    }
    comb {
        q_gen = q_gen_r
    }
}
"#;
    let r = transpile(src, "m").expect("generate for transpile");
    assert!(r.sv.contains("generate"), "sv: {}", r.sv);
    assert!(r.sv.contains("genvar"), "sv: {}", r.sv);
}

#[test]
fn e2e_covergroup() {
    // Cover group (F81).
    let src = r#"
module m {
    in  clk : bit
    in  x   : logic[7:0]
    covergroup cg @(posedge clk) {
        coverpoint x {
            bins lo = {0, 1}
            bins hi = {[2:10]}
        }
    }
}
"#;
    let r = transpile(src, "m").expect("covergroup transpile");
    assert!(r.sv.contains("covergroup"), "sv: {}", r.sv);
    assert!(r.sv.contains("coverpoint"), "sv: {}", r.sv);
}

#[test]
fn e2e_queue_methods() {
    // Queue methods (F40) — push_back, pop_front, size, exists.
    let src = r#"
package qpkg {
    type Q = logic[7:0][$]
}
module m {
    use qpkg::*
    in  clk, rst_n : bit
    out q_out : Q
    reg q : Q = '0
    reg q_out_r : Q
    seq(clk, rst_n) {
        if (!rst_n) {
            q <= '0
        } else {
            q.push_back(8'h10)
            q.push_front(8'h05)
            q.pop_back()
            q_out_r <= q
        }
    }
    comb {
        q_out = q_out_r
    }
}
"#;
    let r = transpile(src, "m").expect("queue methods transpile");
    assert!(r.sv.contains("push_back"), "sv: {}", r.sv);
    assert!(r.sv.contains("push_front"), "sv: {}", r.sv);
    assert!(r.sv.contains("pop_back"), "sv: {}", r.sv);
}

#[test]
fn e2e_array_methods_with_clause() {
    // Array manipulation methods with `with` clause (F41).
    let src = r#"
package apkg {
    type Arr = logic[7:0][8]
}
module m {
    use apkg::*
    in  clk, rst_n : bit
    out sum_r : logic[7:0]
    reg arr : Arr = '{10, 20, 30, 40, 50, 60, 70, 80}
    reg sum_r_r : logic[7:0]
    seq(clk, rst_n) {
        if (!rst_n) {
            sum_r_r <= 0
        } else {
            sum_r_r <= arr.sum() with (item * 2)
        }
    }
    comb {
        sum_r = sum_r_r
    }
}
"#;
    let r = transpile(src, "m").expect("array methods with transpile");
    assert!(r.sv.contains("sum()"), "sv: {}", r.sv);
    assert!(r.sv.contains("with"), "sv: {}", r.sv);
}

#[test]
fn e2e_sva_property() {
    // SVA sequence/property declaration (F85).
    let src = r#"
module m {
    in  clk : bit
    in  req : bit
    in  ack : bit
    sequence s = req ##1 ack;
    property p = req |-> ##[1:5] ack;
    assert property (p) $info("ok") else $error("fail")
}
"#;
    let r = transpile(src, "m").expect("sva property transpile");
    assert!(r.sv.contains("sequence s"), "sv: {}", r.sv);
    assert!(r.sv.contains("property p"), "sv: {}", r.sv);
    assert!(r.sv.contains("assert property"), "sv: {}", r.sv);
}

#[test]
fn e2e_sysfunc_specify() {
    // System functions + specify timing checks (F82).
    let src = r#"
module m {
    in  clk : bit
    in  data_in : logic[7:0]
    out data_out : logic[7:0]
    reg data_out : logic[7:0]
    specify {
        specparam t_setup = 2
        setup(data_in, posedge clk, t_setup)
    }
    seq(clk) {
        data_out <= data_in
    }
}
"#;
    let r = transpile(src, "m").expect("specify transpile");
    assert!(r.sv.contains("specify"), "sv: {}", r.sv);
    assert!(r.sv.contains("specparam"), "sv: {}", r.sv);
}

// ── E2E test untuk fitur tambahan dari demo .mv ──
// F56: tipe real, string.
#[test]
fn e2e_realtime_types() {
    let src = r#"
package rtspkg {
    const DELAY_NS = 10
    const PI = 3.14159
}
module m {
    use rtspkg::*
    in  clk : bit
    in  trig : bit
    out val_r : real
    out val_t : logic[63:0]
    out val_s : string
    reg val_r_r : real
    reg val_t_r : logic[63:0]
    reg val_s_r : string
    seq(clk) {
        if (trig) {
            val_r_r <= 3.14
            val_t_r <= 64'd10
            val_s_r <= "hello"
        }
    }
    comb {
        val_r = val_r_r
        val_t = val_t_r
        val_s = val_s_r
    }
}
"#;
    let r = transpile(src, "m").expect("realtime transpile");
    assert!(r.sv.contains("real"), "sv: {}", r.sv);
    assert!(r.sv.contains("\"hello\""), "sv: {}", r.sv);
}

// F7: class inheritance.
#[test]
fn e2e_class_inheritance() {
    let src = r#"
class base_item {
    field id : logic[7:0]
    func set_id(v : logic[7:0]) { id = v }
    func get_id() -> logic[7:0] { return id }
}
class derived_item extends base_item {
    field prio : logic[1:0]
    func new() { super.new() }
    func set_priority(p : logic[1:0]) { prio = p }
}
module m {
    in  clk, rst_n : bit
    out item_id : logic[7:0]
    reg item : derived_item
    reg item_id_r : logic[7:0]
    seq(clk, rst_n) {
        if (!rst_n) {
            item.id <= 0
            item_id_r <= 0
        } else {
            item.set_id(8'h42)
            item_id_r <= item.get_id()
        }
    }
    comb {
        item_id = item_id_r
    }
}
"#;
    let r = transpile(src, "m").expect("class inherit transpile");
    assert!(r.sv.contains("derived_item"), "sv: {}", r.sv);
    assert!(r.sv.contains("base_item"), "sv: {}", r.sv);
}

// F46: force / release.
#[test]
fn e2e_force_release() {
    let src = r#"
module m {
    in  clk : bit
    in  d : bit
    out q : bit
    reg q : bit = '0
    initial {
        #10
        force q = 1
        #20
        release q
        #30
        $finish
    }
    seq(clk) {
        q <= d
    }
}
"#;
    let r = transpile(src, "m").expect("force release transpile");
    assert!(r.sv.contains("force"), "sv: {}", r.sv);
    assert!(r.sv.contains("release"), "sv: {}", r.sv);
}

// F79: case di dalam seq (behavioral case, generate case di docs 6.8.1).
#[test]
fn e2e_generate_case() {
    let src = r#"
module m #(SEL = 1) {
    in  clk : bit
    in  rst_n : bit
    in  d : logic[7:0]
    out y : logic[7:0]
    reg y : logic[7:0]
    seq(clk, rst_n) {
        if (!rst_n) {
            y <= '0
        } else {
            case (SEL) {
                0: { y <= d }
                1, 2: { y <= d + 1 }
                default: { y <= 8'd99 }
            }
        }
    }
}
"#;
    let r = transpile(src, "m").expect("generate case transpile");
    assert!(r.sv.contains("case"), "sv: {}", r.sv);
    assert!(r.sv.contains("default"), "sv: {}", r.sv);
}

// Multi-dimensional array.
#[test]
fn e2e_md_array() {
    let src = r#"
package mdpkg {
    type Mat = logic[7:0][4][4]
}
module m {
    use mdpkg::*
    in  clk, rst_n : bit
    out sum_r : logic[7:0]
    reg mat : Mat = '{'{1,2,3,4},'{5,6,7,8},'{9,10,11,12},'{13,14,15,16}}
    reg sum_r_r : logic[7:0]
    seq(clk, rst_n) {
        if (!rst_n) {
            sum_r_r <= 0
        } else {
            sum_r_r <= mat[0][0] + mat[1][1] + mat[2][2] + mat[3][3]
        }
    }
    comb {
        sum_r = sum_r_r
    }
}
"#;
    let r = transpile(src, "m").expect("md array transpile");
    assert!(r.sv.contains("mat[0][0]"), "sv: {}", r.sv);
    assert!(r.sv.contains("mat[3][3]"), "sv: {}", r.sv);
}

// Nested struct.
#[test]
fn e2e_nested_struct() {
    let src = r#"
package nspkg {
    packed struct Point {
        x : logic[7:0]
        y : logic[7:0]
    }
    packed struct Rect {
        tl : Point
        br : Point
    }
}
module m {
    use nspkg::*
    in  clk, rst_n : bit
    out rect_out : Rect
    reg rect : Rect
    seq(clk, rst_n) {
        if (!rst_n) {
            rect <= '{tl: '{x: 0, y: 0}, br: '{x: 10, y: 10}}
        } else {
            rect.tl.x <= rect.tl.x + 1
            rect.tl.y <= rect.tl.y + 1
            rect.br.x <= rect.br.x + 1
            rect.br.y <= rect.br.y + 1
        }
    }
    comb {
        rect_out = rect
    }
}
"#;
    let r = transpile(src, "m").expect("nested struct transpile");
    assert!(r.svh.contains("struct packed"), "svh: {}", r.svh);
    assert!(r.sv.contains("rect.tl.x"), "sv: {}", r.sv);
}

// F12 constraint with inside/dist/solve in UVM-style class.
#[test]
fn e2e_uvm_constraint() {
    let src = r#"
class uvm_object {
    func new(name : string) {}
}
class my_seq_item extends uvm_object {
    rand field addr : logic[7:0]
    constraint c_addr { addr inside {[1:10], 20, 30} }
    func new(name : string) {
        super.new(name)
    }
}
module m {
    in  clk, rst_n : bit
    out item_addr : logic[7:0]
    reg item : my_seq_item
    reg item_addr_r : logic[7:0]
    seq(clk, rst_n) {
        if (!rst_n) {
            item.addr <= 0
            item_addr_r <= 0
        } else {
            item_addr_r <= item.addr
        }
    }
    comb {
        item_addr = item_addr_r
    }
}
"#;
    let r = transpile(src, "m").expect("uvm constraint transpile");
    assert!(r.sv.contains("inside"), "sv: {}", r.sv);
    assert!(r.sv.contains("my_seq_item"), "sv: {}", r.sv);
}

// ── E2E test untuk $stop system task (IEEE 1800 §20.8) ──
// $stop menyimulasi/menghentikan eksekusi, serupa dengan $finish dalam
// konteks non-interaktif CLI.

#[test]
fn e2e_dollar_stop() {
    // $stop sebagai statement tunggal di initial block.
    let src = r#"
module m {
    in  clk : bit
    initial {
        #10
        $stop
    }
}
"#;
    let r = transpile(src, "m").expect("$stop transpile");
    assert!(r.sv.contains("$stop"), "sv harus berisi $stop: {}", r.sv);
}

#[test]
fn e2e_dollar_stop_with_parens() {
    // $stop() dengan kurung juga valid.
    let src = r#"
module m {
    in  clk : bit
    initial {
        #10
        $stop()
    }
}
"#;
    let r = transpile(src, "m").expect("$stop() transpile");
    assert!(r.sv.contains("$stop"), "sv harus berisi $stop: {}", r.sv);
}

#[test]
fn e2e_dollar_stop_after_assert() {
    // $stop setelah assert dalam initial block.
    let src = r#"
module m {
    in  clk : bit
    in  trig : bit
    initial {
        clk = 0
        #20
        assert (trig) $info("trig OK") else $error("trig FAIL")
        $stop
    }
}
"#;
    let r = transpile(src, "m").expect("$stop after assert transpile");
    assert!(r.sv.contains("$stop"), "sv harus berisi $stop: {}", r.sv);
    assert!(r.sv.contains("assert"), "sv harus berisi assert: {}", r.sv);
}

// ── E2E test untuk Clocking Block (SV LRM §14) ──
// Clocking block digunakan untuk sinkronisasi testbench terhadap clock.

#[test]
fn e2e_clocking_block() {
    // Clocking block di level file dengan input/output/inout.
    let src = r#"
clocking cb_driver @(posedge clk) {
    in a;
    out b;
    inout c;
}

module m {
    in  clk : bit
    in  a   : bit
    out b   : bit
    inout c : bit

    seq(clk) {
        b <= a
    }
}
"#;
    let r = transpile(src, "m").expect("clocking block transpile");
    assert!(r.sv.contains("clocking cb_driver"), "sv: {}", r.sv);
    assert!(r.sv.contains("@(posedge clk)"), "sv: {}", r.sv);
    assert!(r.sv.contains("input a;"), "sv: {}", r.sv);
    assert!(r.sv.contains("output b;"), "sv: {}", r.sv);
    assert!(r.sv.contains("inout c;"), "sv: {}", r.sv);
    assert!(r.sv.contains("endclocking"), "sv: {}", r.sv);
}

// ── E2E test untuk $exit system task (IEEE 1800 §20.8) ──
// $exit segera menghentikan simulasi, berbeda dengan $finish yang
// menjalankan final block terlebih dahulu.

#[test]
fn e2e_dollar_exit() {
    // $exit sebagai statement tunggal di initial block.
    let src = r#"
module m {
    in  clk : bit
    initial {
        #10
        $exit
    }
}
"#;
    let r = transpile(src, "m").expect("$exit transpile");
    assert!(r.sv.contains("$exit"), "sv harus berisi $exit: {}", r.sv);
}

#[test]
fn e2e_dollar_exit_with_parens() {
    // $exit() dengan kurung juga valid.
    let src = r#"
module m {
    in  clk : bit
    initial {
        #10
        $exit()
    }
}
"#;
    let r = transpile(src, "m").expect("$exit() transpile");
    assert!(r.sv.contains("$exit"), "sv harus berisi $exit: {}", r.sv);
}

// ── E2E test untuk $sformat system function (IEEE 1800 §20.9) ──
// $sformat memformat string dan mengembalikan sebagai logic vector.
// Mirip $sprintf dalam C.

#[test]
fn e2e_dollar_sformat() {
    // $sformat sebagai ekspresi dengan argumen format dan variabel.
    let src = r#"
module m {
    sig s : logic[64:0]
    sig x : logic[7:0]
    initial {
        x = 8'h42
        s = $sformat("x = %0h", x)
        $finish
    }
}
"#;
    let r = transpile(src, "m").expect("$sformat transpile");
    assert!(
        r.sv.contains("$sformat"),
        "sv harus berisi $sformat: {}",
        r.sv
    );
}

#[test]
fn e2e_dollar_sformat_multiple_args() {
    // $sformat dengan multiple arguments dan different radix.
    let src = r#"
module m {
    sig s : logic[64:0]
    sig a : logic[7:0]
    sig b : logic[7:0]
    initial {
        a = 8'd10
        b = 8'd20
        s = $sformat("a=%0d b=%0d hex=%0h", a, b, a + b)
        $finish
    }
}
"#;
    let r = transpile(src, "m").expect("$sformat multiple args transpile");
    assert!(
        r.sv.contains("$sformat"),
        "sv harus berisi $sformat: {}",
        r.sv
    );
}

#[test]
fn e2e_dollar_sformat_empty() {
    // $sformat tanpa argumen mengembalikan 0.
    let src = r#"
module m {
    sig s : logic[64:0]
    initial {
        s = $sformat()
        $finish
    }
}
"#;
    let r = transpile(src, "m").expect("$sformat empty transpile");
    assert!(
        r.sv.contains("$sformat"),
        "sv harus berisi $sformat: {}",
        r.sv
    );
}

// ── E2E test untuk $expect SVA statement (IEEE 1800 §16.14) ──
// $expect adalah concurrent assertion statement prosedural yang
// menunggu properti terjadi.

#[test]
fn e2e_dollar_expect_raw() {
    // $expect dengan properti berbentuk event control (raw SVA).
    let src = r#"
module m {
    in  clk : bit
    in  req : bit
    in  ack : bit
    initial {
        expect property (@(posedge clk) req |-> ##[1:5] ack) $info("OK") else $error("FAIL")
    }
}
"#;
    let r = transpile(src, "m").expect("$expect raw transpile");
    assert!(
        r.sv.contains("expect property"),
        "sv harus berisi expect property: {}",
        r.sv
    );
    assert!(
        r.sv.contains("req |-> ##[1:5] ack"),
        "sv harus berisi property: {}",
        r.sv
    );
}

#[test]
fn e2e_dollar_expect_structured() {
    // $expect dengan SvaPropExpr terstruktur (non-event control).
    let src = r#"
module m {
    in  clk : bit
    in  req : bit
    in  ack : bit
    initial {
        expect property (req |-> ##1 ack) $info("OK") else $error("FAIL")
    }
}
"#;
    let r = transpile(src, "m").expect("$expect structured transpile");
    assert!(
        r.sv.contains("expect property"),
        "sv harus berisi expect property: {}",
        r.sv
    );
    assert!(
        r.sv.contains("req |->"),
        "sv harus berisi property: {}",
        r.sv
    );
    assert!(
        r.sv.contains("##[1] ack"),
        "sv harus berisi delay: {}",
        r.sv
    );
}

#[test]
fn e2e_dollar_expect_no_pass() {
    // $expect tanpa pass block.
    let src = r#"
module m {
    in  clk : bit
    in  req : bit
    initial {
        expect property (@(posedge clk) req)
    }
}
"#;
    let r = transpile(src, "m").expect("$expect no pass transpile");
    assert!(
        r.sv.contains("expect property"),
        "sv harus berisi expect property: {}",
        r.sv
    );
}

// ── E2E test untuk $scale system function (IEEE 1800 §20.17) ──
// $scale mengembalikan timescale multiplier sebagai real number.
// Untuk `timescale 1ns/1ps`, mengembalikan 1e-9.

#[test]
fn e2e_dollar_scale() {
    // $scale() tanpa argumen mengembalikan timescale multiplier.
    let src = r#"
`timescale 1ns/1ps
module m {
    sig s : logic[63:0]
    initial {
        s = $scale()
        $finish
    }
}
"#;
    let r = transpile(src, "m").expect("$scale transpile");
    assert!(r.sv.contains("$scale"), "sv harus berisi $scale: {}", r.sv);
    assert!(
        r.sv.contains("`timescale 1ns 1ps"),
        "sv harus berisi timescale directive: {}",
        r.sv
    );
}

#[test]
fn e2e_dollar_scale_default() {
    // $scale() tanpa `timescale directive mengembalikan default 1e-9 (1ns).
    let src = r#"
module m {
    sig s : logic[63:0]
    initial {
        s = $scale()
        $finish
    }
}
"#;
    let r = transpile(src, "m").expect("$scale default transpile");
    assert!(r.sv.contains("$scale"), "sv harus berisi $scale: {}", r.sv);
}

// ── E2E test untuk $fgetc system function (IEEE 1800 §20.9) ──
// $fgetc(fd) membaca satu karakter dari file handle, kembali
// sebagai integer 0-255, atau 0xFFFFFFFF (-1) untuk EOF.

#[test]
fn e2e_dollar_fgetc() {
    // $fgetc(fd) dengan file handle.
    let src = r#"
module m {
    sig fd : int
    sig ch : logic[31:0]
    initial {
        fd = $fopen("/tmp/kilo/test.txt", "r")
        ch = $fgetc(fd)
        $fclose(fd)
        $finish
    }
}
"#;
    let r = transpile(src, "m").expect("$fgetc transpile");
    assert!(r.sv.contains("$fgetc"), "sv harus berisi $fgetc: {}", r.sv);
}

#[test]
fn e2e_dollar_fgetc_eof() {
    // $fgetc(fd) dengan handle yang tidak valid mengembalikan -1.
    let src = r#"
module m {
    sig ch : logic[31:0]
    initial {
        ch = $fgetc(0)
        $finish
    }
}
"#;
    let r = transpile(src, "m").expect("$fgetc invalid fd transpile");
    assert!(r.sv.contains("$fgetc"), "sv harus berisi $fgetc: {}", r.sv);
}

// ── F56: Associative Array (IEEE 1800 §6.6.3) ──
// `Type[*]` → array asosiatif indeks int; `Type[string]` → indeks string.

#[test]
fn e2e_assoc_array_int_index() {
    // `sig aa : logic[7:0][*]` → SV `logic [7:0] aa[*];`
    let src = r#"
module m {
    sig aa : logic[7:0][*]
    initial {
        aa[0] = 8'h42
        $finish
    }
}
"#;
    let r = transpile(src, "m").expect("assoc int index transpile");
    assert!(
        r.sv.contains("logic [7:0] aa [*]"),
        "sv harus berisi assoc array [*]: {}",
        r.sv
    );
    assert!(
        r.sv.contains("aa[0] = 8'h42"),
        "sv harus berisi assignment: {}",
        r.sv
    );
}

#[test]
fn e2e_assoc_array_string_index() {
    // `sig aa : logic[7:0][string]` → SV `logic [7:0] aa [string];`
    let src = r#"
module m {
    sig aa : logic[7:0][string]
    initial {
        aa["key"] = 8'h42
        $finish
    }
}
"#;
    let r = transpile(src, "m").expect("assoc string index transpile");
    assert!(
        r.sv.contains("logic [7:0] aa [string]"),
        "sv harus berisi assoc array [string]: {}",
        r.sv
    );
    assert!(
        r.sv.contains("aa[\"key\"] = 8'h42"),
        "sv harus berisi assignment: {}",
        r.sv
    );
}

#[test]
fn e2e_assoc_array_typedef() {
    // `type AA = logic[7:0][*]` → SV `typedef logic [7:0] AA [*];`
    let src = r#"
type AA = logic[7:0][*]
module m {
    sig aa : AA
    initial {
        aa[1] = 8'h00
        $finish
    }
}
"#;
    let r = transpile(src, "m").expect("assoc typedef transpile");
    assert!(
        r.svh.contains("typedef logic [7:0] AA [*]"),
        "svh harus berisi typedef assoc: {}",
        r.svh
    );
    assert!(
        r.sv.contains("AA aa"),
        "sv harus berisi signal assoc via typedef: {}",
        r.sv
    );
}

#[test]
fn e2e_assoc_array_multi_name() {
    // `sig aa, bb : logic[7:0][*]` → SV `logic [7:0] aa [*], bb [*];`
    let src = r#"
module m {
    sig aa, bb : logic[7:0][*]
    initial {
        aa[0] = 8'h01
        bb[0] = 8'h02
        $finish
    }
}
"#;
    let r = transpile(src, "m").expect("assoc multi-name transpile");
    assert!(
        r.sv.contains("logic [7:0] aa [*], bb [*]"),
        "sv harus berisi multi-name assoc: {}",
        r.sv
    );
}

#[test]
fn e2e_assoc_array_in_module_port() {
    // Assoc array sebagai port module (out).
    let src = r#"
module m {
    out aa : logic[7:0][*]
    initial {
        aa[5] = 8'h99
        $finish
    }
}
"#;
    let r = transpile(src, "m").expect("assoc port transpile");
    assert!(
        r.sv.contains("output logic [7:0] aa [*]"),
        "sv harus berisi output assoc port: {}",
        r.sv
    );
}

#[test]
fn e2e_assoc_array_nested_in_queue() {
    // `sig q : logic[7:0][*][$]` — queue of assoc arrays (queue harus dim terakhir).
    // Ini harus ditolak karena `[$]` bukan terakhir (assoc array di antara).
    // Parser akan mencoba parse `[*]` sebagai assoc array lalu `[$]` → error atau queue di tengah.
    let src = r#"
module m {
    sig q : logic[7:0][*][$]
    initial {
        $finish
    }
}
"#;
    // Queue of assoc array tidak valid SV → harus error
    assert!(
        transpile(src, "m").is_err(),
        "queue of assoc array harus ditolak"
    );
}

#[test]
fn e2e_assoc_array_in_array_dim() {
    // `sig aa : logic[7:0][*][4]` — assoc array di tengah unpacked dim → invalid
    let src = r#"
module m {
    sig aa : logic[7:0][*][4]
    initial {
        $finish
    }
}
"#;
    // Assoc array bukan terakhir → harus error
    assert!(
        transpile(src, "m").is_err(),
        "assoc array di tengah unpacked dim harus ditolak"
    );
}

// ── F91: shortreal type (IEEE 1800 §6.4) ──
// `shortreal` = floating point 32-bit, beda dari `real` (64-bit).

#[test]
fn e2e_shortreal_signal() {
    // `sig sr : shortreal` → SV `shortreal sr;`
    let src = r#"
module m {
    sig sr : shortreal
    initial {
        sr = 1.5
        $finish
    }
}
"#;
    let r = transpile(src, "m").expect("shortreal signal transpile");
    assert!(r.sv.contains("shortreal sr;"), "sv harus berisi shortreal sr: {}", r.sv);
    assert!(r.sv.contains("sr = 1.5;"), "sv harus berisi assignment: {}", r.sv);
}

#[test]
fn e2e_shortreal_typedef() {
    // `type SR = shortreal` → SV `typedef shortreal SR;`
    let src = r#"
type SR = shortreal
module m {
    sig sr : SR
    initial {
        sr = 2.5
        $finish
    }
}
"#;
    let r = transpile(src, "m").expect("shortreal typedef transpile");
    assert!(r.svh.contains("typedef shortreal SR;"), "svh harus berisi typedef shortreal: {}", r.svh);
    assert!(r.sv.contains("SR sr;"), "sv harus berisi signal via typedef: {}", r.sv);
}

#[test]
fn e2e_shortreal_array() {
    // `sig arr : shortreal[4]` → SV `shortreal arr [0:3];`
    let src = r#"
module m {
    sig arr : shortreal[4]
    initial {
        arr[0] = 3.5
        $finish
    }
}
"#;
    let r = transpile(src, "m").expect("shortreal array transpile");
    assert!(r.sv.contains("shortreal arr [0:3]"), "sv harus berisi shortreal array: {}", r.sv);
    assert!(r.sv.contains("arr[0] = 3.5;"), "sv harus berisi assignment: {}", r.sv);
}

#[test]
fn e2e_shortreal_multi_name() {
    // `sig a, b : shortreal` → SV `shortreal a, b;`
    let src = r#"
module m {
    sig a, b : shortreal
    initial {
        a = 1.5
        b = 2.5
        $finish
    }
}
"#;
    let r = transpile(src, "m").expect("shortreal multi-name transpile");
    assert!(r.sv.contains("shortreal a, b;"), "sv harus berisi shortreal multi-name: {}", r.sv);
}

#[test]
fn e2e_shortreal_in_module_port() {
    // `shortreal` sebagai port module.
    let src = r#"
module m {
    out sr : shortreal
    initial {
        sr = 1.5
        $finish
    }
}
"#;
    let r = transpile(src, "m").expect("shortreal port transpile");
    assert!(r.sv.contains("output shortreal sr"), "sv harus berisi output shortreal port: {}", r.sv);
}

#[test]
fn e2e_shortreal_not_signed() {
    // shortreal signedness = None (floating point).
    let src = r#"
module m {
    sig sr : shortreal
    sig r  : real
    initial {
        sr = 1.5
        r = 2.5
        $finish
    }
}
"#;
    let r = transpile(src, "m").expect("shortreal not signed transpile");
    assert!(r.sv.contains("shortreal sr;"), "sv harus berisi shortreal: {}", r.sv);
    assert!(r.sv.contains("real r;"), "sv harus berisi real: {}", r.sv);
}
