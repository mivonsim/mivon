    use super::*;

    const SAMPLE: &str = "\
module counter #(parameter WIDTH = 8) (
    input logic clk,
    input logic rst_n,
    output logic [WIDTH-1:0] count
);
    logic [3:0] state;
    reg enable;

    counter_aux aux (.clk(clk));

    always_ff @(posedge clk) begin
        if (!rst_n) count <= 0;
        else if (enable) count <= count + 1;
    end
endmodule

module counter_aux (
    input logic clk
);
endmodule
";

    /// Baris pertama yang memuat `needle` (untuk ekspektasi robust).
    fn line_of(needle: &str) -> u32 {
        SAMPLE.lines().position(|l| l.contains(needle)).unwrap() as u32
    }

    #[test]
    fn test_word_at_position() {
        // Kursor di tengah "counter" baris 0.
        let (w, s, e) = LspBackend::word_at_position("module counter;", 11).unwrap();
        assert_eq!(w, "counter");
        assert_eq!(s, 7);
        assert_eq!(e, 14);
        // Kursor di akhir kata.
        let (w, _, _) = LspBackend::word_at_position("module counter;", 14).unwrap();
        assert_eq!(w, "counter");
        // Bukan identifier.
        assert!(LspBackend::word_at_position("   ;", 1).is_none());
        // $ dalam identifier SV.
        let (w, _, _) = LspBackend::word_at_position("wire a$b;", 6).unwrap();
        assert_eq!(w, "a$b");
    }

    #[test]
    fn test_find_definition_module() {
        // Kursor di nama module sendiri → definisi tetap ditemukan.
        let (line, col, _) = LspBackend::find_definition(SAMPLE, 0, 10).unwrap();
        assert_eq!(line, line_of("module counter"), "definisi module counter");
        assert!(SAMPLE.lines().nth(line as usize).unwrap()[col as usize..].starts_with("counter"));

        // Instance `counter_aux aux` (baris pemakaian) → definisi module
        // counter_aux.
        let use_line = line_of("counter_aux aux");
        let aux_col = SAMPLE
            .lines()
            .nth(use_line as usize)
            .unwrap()
            .find("counter_aux")
            .unwrap() as u32;
        let (line, col, _) = LspBackend::find_definition(SAMPLE, use_line, aux_col + 3).unwrap();
        assert_eq!(line, line_of("module counter_aux"));
        assert!(
            SAMPLE.lines().nth(line as usize).unwrap()[col as usize..].starts_with("counter_aux")
        );
    }

    #[test]
    fn test_find_definition_signal_and_port() {
        // Pemakaian `enable` di always_ff → deklarasi `reg enable;`.
        let use_line = line_of("else if (enable)");
        let enable_col = SAMPLE
            .lines()
            .nth(use_line as usize)
            .unwrap()
            .find("enable")
            .unwrap() as u32;
        let (line, col, _) = LspBackend::find_definition(SAMPLE, use_line, enable_col).unwrap();
        assert_eq!(line, line_of("reg enable"));
        assert!(SAMPLE.lines().nth(line as usize).unwrap()[col as usize..].starts_with("enable"));

        // Pemakaian `clk` di port connection `.clk(clk)` → port decl
        // `input logic clk,` di module counter.
        let inst_line = line_of(".clk(clk)");
        let clk_col = SAMPLE
            .lines()
            .nth(inst_line as usize)
            .unwrap()
            .rfind("(clk)")
            .map(|p| p as u32 + 1)
            .unwrap();
        let (line, col, _) = LspBackend::find_definition(SAMPLE, inst_line, clk_col).unwrap();
        assert_eq!(line, line_of("input logic clk,"));
        assert!(SAMPLE.lines().nth(line as usize).unwrap()[col as usize..].starts_with("clk"));

        // Signal `state` dipakai? Tidak ada pemakaian; deklarasinya sendiri
        // tetap ditemukan.
        let decl_line = line_of("logic [3:0] state;");
        let st_col = SAMPLE
            .lines()
            .nth(decl_line as usize)
            .unwrap()
            .find("state")
            .unwrap() as u32;
        let (line, col, _) = LspBackend::find_definition(SAMPLE, decl_line, st_col).unwrap();
        assert_eq!(line, decl_line);
        assert!(SAMPLE.lines().nth(line as usize).unwrap()[col as usize..].starts_with("state"));
    }

    #[test]
    fn test_find_definition_parameter() {
        // `[WIDTH-1:0]` pada port output → parameter WIDTH baris pertama.
        let out_line = line_of("[WIDTH-1:0] count");
        let w_col = SAMPLE
            .lines()
            .nth(out_line as usize)
            .unwrap()
            .find("WIDTH")
            .unwrap() as u32;
        let (line, col, _) = LspBackend::find_definition(SAMPLE, out_line, w_col).unwrap();
        assert_eq!(line, line_of("parameter WIDTH"));
        assert!(SAMPLE.lines().nth(line as usize).unwrap()[col as usize..].starts_with("WIDTH"));
    }

    #[test]
    fn test_find_definition_in_docs_cross_file() {
        // LSP-03 tahap 2: definisi lintas file. top.sv memakai `sub` dan
        // `clk`; deklarasi `sub` hanya ada di sub.sv.
        let top = [
            "module top;",
            "  logic clk;",
            "  sub u0 (.clk(clk));",
            "endmodule",
        ]
        .join("\n");
        let sub = ["module sub (", "  input logic clk", ");", "endmodule"].join("\n");
        let docs = vec![
            ("file:///top.sv".to_string(), top.clone()),
            ("file:///sub.sv".to_string(), sub.clone()),
        ];

        // `sub` tidak didefinisikan di top.sv → ketemu di sub.sv baris 0.
        let hit = LspBackend::find_definition_in_docs(&docs, "sub", "file:///top.sv")
            .expect("module sub ada di sub.sv");
        assert_eq!(hit.0, "file:///sub.sv");
        assert_eq!(hit.1, 0);
        assert_eq!(
            &sub.lines().nth(hit.1 as usize).unwrap()[hit.2 as usize..hit.3 as usize],
            "sub"
        );

        // `clk` didefinisikan di KEDUA file → dokumen asal (prefer) menang.
        let local = LspBackend::find_definition_in_docs(&docs, "clk", "file:///top.sv")
            .expect("clk ada di top.sv");
        assert_eq!(local.0, "file:///top.sv");
        assert_eq!(local.1, 1);
        assert_eq!(
            &top.lines().nth(local.1 as usize).unwrap()[local.2 as usize..local.3 as usize],
            "clk"
        );
        let other = LspBackend::find_definition_in_docs(&docs, "clk", "file:///sub.sv")
            .expect("clk ada di sub.sv");
        assert_eq!(other.0, "file:///sub.sv");
        assert_eq!(other.1, 1);

        // Determinisme: urutan masukan tidak mengubah hasil. Prefer yang
        // tidak ada di himpunan → urutan uri menang (sub.sv < top.sv).
        let mut rev = docs.clone();
        rev.reverse();
        assert_eq!(
            LspBackend::find_definition_in_docs(&docs, "sub", "file:///top.sv"),
            LspBackend::find_definition_in_docs(&rev, "sub", "file:///top.sv")
        );
        let by_uri = LspBackend::find_definition_in_docs(&docs, "clk", "file:///other.sv")
            .expect("clk tetap ketemu");
        assert_eq!(by_uri.0, "file:///sub.sv");
        assert_eq!(
            by_uri,
            LspBackend::find_definition_in_docs(&rev, "clk", "file:///other.sv")
                .expect("clk tetap ketemu")
        );

        // Dua definisi dalam SATU file → yang pertama (baris terkecil) menang,
        // dan prefilter substring tidak mengubah hasil.
        let dup = ["module d;", "  logic clk;", "  logic clk;", "endmodule"].join("\n");
        let dup_docs = vec![("file:///dup.sv".to_string(), dup)];
        let first = LspBackend::find_definition_in_docs(&dup_docs, "clk", "file:///dup.sv")
            .expect("clk ada");
        assert_eq!(first.1, 1);
        // Kata yang hanya muncul sebagai substring (bukan token) tidak
        // menghasilkan definisi — prefilter hanya optimisasi, hasil sama.
        assert!(LspBackend::find_definition_in_docs(&docs, "cl", "file:///top.sv").is_none());

        // Tidak ada definisi / tanpa dokumen → None.
        assert!(
            LspBackend::find_definition_in_docs(&docs, "tidak_ada", "file:///top.sv").is_none()
        );
        assert!(LspBackend::find_definition_in_docs(&[], "clk", "file:///top.sv").is_none());
    }

    #[test]
    fn test_find_references() {
        // Referensi `clk`: port decl + instance connection + always_ff.
        let decl_line = line_of("input logic clk,");
        let inst_line = line_of(".clk(clk)");
        let ff_line = line_of("always_ff @(posedge clk)");
        let refs = LspBackend::find_references(SAMPLE, inst_line, 26);
        let refs = if refs.is_empty() {
            // fallback: kolom clk kedua di baris instance.
            let col = SAMPLE
                .lines()
                .nth(inst_line as usize)
                .unwrap()
                .rfind("(clk)")
                .unwrap() as u32
                + 1;
            LspBackend::find_references(SAMPLE, inst_line, col)
        } else {
            refs
        };
        assert_eq!(refs.len(), 5, "clk muncul 5x: {:?}", refs);
        let lines: Vec<u32> = refs.iter().map(|(l, _, _)| *l).collect();
        assert!(lines.contains(&decl_line));
        assert!(lines.contains(&inst_line));
        assert!(lines.contains(&ff_line));
        assert!(lines.contains(&line_of("input logic clk"))); // port counter_aux

        // Referensi `enable` (decl + pemakaian di else-if).
        let en_line = line_of("reg enable;");
        let use_line = line_of("else if (enable)");
        let col = SAMPLE
            .lines()
            .nth(use_line as usize)
            .unwrap()
            .find("enable")
            .unwrap() as u32;
        let refs2 = LspBackend::find_references(SAMPLE, use_line, col);
        assert_eq!(refs2.len(), 2, "enable muncul 2x: {:?}", refs2);
        let lines2: Vec<u32> = refs2.iter().map(|(l, _, _)| *l).collect();
        assert!(lines2.contains(&en_line));
        assert!(lines2.contains(&use_line));

        // Word boundary: `count` TIDAK match dengan `counter`/`count_aux`.
        let cnt_line = line_of("output logic [WIDTH-1:0] count");
        let c_col = SAMPLE
            .lines()
            .nth(cnt_line as usize)
            .unwrap()
            .rfind("count")
            .unwrap() as u32;
        let refs3 = LspBackend::find_references(SAMPLE, cnt_line, c_col);
        assert!(!refs3.is_empty(), "count harus ditemukan");
        for (l, s, e) in &refs3 {
            let text = SAMPLE.lines().nth(*l as usize).unwrap();
            assert!(
                !text[*s as usize..*e as usize].contains("counter"),
                "word boundary bocor: {}",
                text
            );
        }
    }

    #[test]
    fn test_find_references_empty_and_miss() {
        // Kursor bukan identifier → kosong.
        assert!(LspBackend::find_references(SAMPLE, 7, 0).is_empty());
        // Baris di luar dokumen → kosong.
        assert!(LspBackend::find_references(SAMPLE, 999, 0).is_empty());
    }

    #[test]
    fn test_references_hits_removes_only_declaration_hits() {
        // LSP-04: include_declaration=false → hanya hit deklarasi (port ANSI
        // di header) yang dibuang; pemakaian tetap.
        let docs = vec![(
            "file:///m.sv".to_string(),
            "module m (input logic clk, output logic q);\n  always_ff @(posedge clk) q <= clk;\nendmodule\n"
                .to_string(),
        )];
        let hits = LspBackend::find_references_in_docs(&docs, "clk", 100);
        assert_eq!(hits.len(), 3, "port header + 2 pemakaian: {hits:?}");
        let filtered = LspBackend::references_hits(&docs, "clk", false, 100);
        assert_eq!(filtered.len(), 2, "deklarasi dibuang: {filtered:?}");
        assert!(
            filtered.iter().all(|h| h.1 == 1),
            "hanya baris pemakaian: {filtered:?}"
        );
    }

    #[test]
    fn test_references_hits_keeps_width_usage() {
        // Pemakaian parameter W di lebar port BUKAN deklarasi — tidak boleh
        // dibuang saat include_declaration=false.
        let src = "module m #(\n  parameter W = 8\n) (\n  input logic [W-1:0] d\n);\nendmodule\n";
        let docs = vec![("file:///w.sv".to_string(), src.to_string())];
        let hits = LspBackend::find_references_in_docs(&docs, "W", 100);
        assert_eq!(hits.len(), 2, "deklarasi + pemakaian lebar: {hits:?}");
        let filtered = LspBackend::references_hits(&docs, "W", false, 100);
        assert_eq!(
            filtered.len(),
            1,
            "pemakaian W di lebar port dipertahankan: {filtered:?}"
        );
        assert_eq!(filtered[0].1, 3, "baris port: {filtered:?}");
    }

    #[test]
    fn test_references_hits_keeps_rhs_usage() {
        // RHS setelah '=' adalah pemakaian, bukan deklarasi.
        let src = "module m;\n  logic [7:0] a = b;\nendmodule\n";
        let docs = vec![("file:///r.sv".to_string(), src.to_string())];
        let hits = LspBackend::find_references_in_docs(&docs, "b", 100);
        assert_eq!(hits.len(), 1, "{hits:?}");
        let filtered = LspBackend::references_hits(&docs, "b", false, 100);
        assert_eq!(filtered.len(), 1, "RHS dipertahankan: {filtered:?}");
    }

    #[test]
    fn test_references_hits_inherited_direction_port() {
        // `input logic a, b` — b mewarisi arah/tipe → deklarasi juga.
        let src = "module m (input logic a, b);\n  assign b = a;\nendmodule\n";
        let docs = vec![("file:///i.sv".to_string(), src.to_string())];
        let hits = LspBackend::find_references_in_docs(&docs, "b", 100);
        assert_eq!(hits.len(), 2, "port b + pemakaian: {hits:?}");
        let filtered = LspBackend::references_hits(&docs, "b", false, 100);
        assert_eq!(filtered.len(), 1, "deklarasi port b dibuang: {filtered:?}");
        assert_eq!(filtered[0].1, 1, "tinggal pemakaian: {filtered:?}");
    }

    #[test]
    fn test_definition_col_ignores_width_and_rhs_tokens() {
        // Guard false positive: token di dalam lebar, RHS, dan argumen call
        // BUKAN deklarasi (dipakai filter include_declaration).
        let w_line = "localparam [W-1:0] MASK = '1;";
        assert_eq!(LspBackend::definition_col(w_line, "W"), None, "W di lebar");
        let mask_col = w_line.find("MASK").unwrap();
        assert_eq!(LspBackend::definition_col(w_line, "MASK"), Some(mask_col));

        let rhs = "wire [7:0] w = {a, b};";
        assert_eq!(
            LspBackend::definition_col(rhs, "b"),
            None,
            "b di konkatenasi"
        );
        let call = "int y = f(a, b);";
        assert_eq!(
            LspBackend::definition_col(call, "b"),
            None,
            "b argumen call"
        );

        // Multi-statement: deklarasi kedua pada baris yang sama tetap dikenali.
        let two = "logic a = 0; logic b;";
        assert_eq!(
            LspBackend::definition_col(two, "b"),
            Some(two.rfind('b').unwrap()),
            "deklarasi setelah ';'"
        );
    }

    #[test]
    fn test_definition_col_header_continuation_and_int_port() {
        // Lanjutan header multi-baris: baris diawali ')'.
        let cont = ") (input logic clk);";
        let clk = cont.find("clk").unwrap();
        assert_eq!(LspBackend::definition_col(cont, "clk"), Some(clk));

        // Port tanpa arah dengan tipe `int` tetap deklarasi.
        let int_port = "module m (int a);";
        let a = int_port.find("a)").unwrap();
        assert_eq!(LspBackend::definition_col(int_port, "a"), Some(a));

        // '#' setelah '(' (bukan parameter list) tidak menggeser port list.
        let mixed = "module m (input logic clk); initial #(5) x = 0;";
        let c = mixed.find("clk").unwrap();
        assert_eq!(LspBackend::definition_col(mixed, "clk"), Some(c));
    }

    #[test]
    fn test_definition_col_statement_after_semicolon_not_declaration() {
        // Review LSP-04: statement SETELAH ';' pada baris yang sama bukan
        // deklarasi — LHS `assign` adalah pemakaian, bukan deklarator.
        let wire = "wire a; assign b = a;";
        assert_eq!(
            LspBackend::definition_col(wire, "b"),
            None,
            "LHS assign setelah ';'"
        );
        let param = "localparam N = 4; assign y = N;";
        assert_eq!(
            LspBackend::definition_col(param, "y"),
            None,
            "LHS assign setelah localparam"
        );
        // Deklarasi kedua yang diawali keyword tetap dikenali.
        let two = "logic a; reg b;";
        assert_eq!(
            LspBackend::definition_col(two, "b"),
            Some(two.rfind('b').unwrap()),
            "deklarasi setelah ';' berkeyword"
        );
    }

    #[test]
    fn test_definition_col_typedef_braced_members() {
        // Regresi review LSP-04: anggota enum/field struct di dalam kurung
        // kurawal dan nama tipe setelah '}' tetap deklarasi.
        let en = "typedef enum logic [1:0] {IDLE, RUN} state_t;";
        assert_eq!(
            LspBackend::definition_col(en, "IDLE"),
            Some(en.find("IDLE").unwrap()),
            "anggota enum pertama"
        );
        assert_eq!(
            LspBackend::definition_col(en, "RUN"),
            Some(en.find("RUN").unwrap()),
            "anggota enum kedua"
        );
        assert_eq!(
            LspBackend::definition_col(en, "state_t"),
            Some(en.find("state_t").unwrap()),
            "nama tipe setelah kurung kurawal"
        );

        // Nilai bersarang (A = {P, Q}) seluruhnya pemakaian (F-2 ronde 9).
        let nested_val = "typedef enum {A = {P, Q}} e;";
        assert_eq!(
            LspBackend::definition_col(nested_val, "P"),
            None,
            "nilai nested pertama"
        );
        assert_eq!(
            LspBackend::definition_col(nested_val, "Q"),
            None,
            "nilai nested kedua"
        );
        assert_eq!(
            LspBackend::definition_col(nested_val, "A"),
            Some(nested_val.find('A').unwrap()),
            "anggota sebelum nilai nested"
        );

        // Nilai anggota enum adalah pemakaian, bukan nama anggota.
        let val = "typedef enum {A = W} t;";
        assert_eq!(
            LspBackend::definition_col(val, "A"),
            Some(val.find('A').unwrap()),
            "anggota enum sebelum '='"
        );
        assert_eq!(
            LspBackend::definition_col(val, "W"),
            None,
            "nilai enum bukan deklarasi"
        );

        // Tanpa typedef: anggota + nama variabel setelah '}' tetap deklarasi.
        let anon = "enum {IDLE, RUN} state;";
        assert_eq!(
            LspBackend::definition_col(anon, "IDLE"),
            Some(anon.find("IDLE").unwrap()),
            "anggota enum anonim"
        );
        assert_eq!(
            LspBackend::definition_col(anon, "state"),
            Some(anon.find("state").unwrap()),
            "variabel enum anonim"
        );

        // Tipe user-defined anggota BUKAN deklarasi; field sesudahnya ya.
        let typed = "typedef struct packed { my_t f; } s_t;";
        assert_eq!(
            LspBackend::definition_col(typed, "my_t"),
            None,
            "tipe user-defined field"
        );
        assert_eq!(
            LspBackend::definition_col(typed, "f"),
            Some(typed.find(" f;").unwrap() + 1),
            "field bertipe user-defined"
        );

        // Identifier di dalam lebar field struct bukan nama anggota.
        let width = "typedef struct { logic [W-1:0] f; } s_t;";
        assert_eq!(
            LspBackend::definition_col(width, "W"),
            None,
            "parameter lebar field struct"
        );
        assert_eq!(
            LspBackend::definition_col(width, "f"),
            Some(width.find(" f;").unwrap() + 1),
            "field setelah lebar"
        );

        // Struct bersarang: anggota depth >= 2 tetap deklarasi (F-1).
        let nested = "typedef struct { struct { logic x; } inner; } outer;";
        assert_eq!(
            LspBackend::definition_col(nested, "x"),
            Some(nested.find("x;").unwrap()),
            "field struct bersarang"
        );
        assert_eq!(
            LspBackend::definition_col(nested, "inner"),
            Some(nested.find("inner").unwrap()),
            "field struct dalam"
        );
        assert_eq!(
            LspBackend::definition_col(nested, "outer"),
            Some(nested.find("outer").unwrap()),
            "nama tipe luar"
        );

        // Nama tipe dengan dimensi packed / scope (F-2).
        let packed = "typedef struct packed { my_t [3:0] f; } s_t;";
        assert_eq!(
            LspBackend::definition_col(packed, "my_t"),
            None,
            "tipe dengan dimensi"
        );
        assert_eq!(
            LspBackend::definition_col(packed, "f"),
            Some(packed.find(" f;").unwrap() + 1),
            "field setelah tipe berdimensi"
        );
        let scoped = "typedef struct { pkg::my_t f; } s_t;";
        assert_eq!(
            LspBackend::definition_col(scoped, "pkg"),
            None,
            "paket pada tipe berscope"
        );
        let port_d = "input my_t [3:0] d;";
        assert_eq!(
            LspBackend::definition_col(port_d, "my_t"),
            None,
            "tipe port"
        );
        assert_eq!(
            LspBackend::definition_col(port_d, "d"),
            Some(port_d.find("d;").unwrap()),
            "nama port bertipe berdimensi"
        );

        // Initializer setelah '}' bukan deklarasi (F-3).
        let init = "enum {A, B} state = get_state();";
        assert_eq!(
            LspBackend::definition_col(init, "get_state"),
            None,
            "initializer bukan deklarasi"
        );
        assert_eq!(
            LspBackend::definition_col(init, "state"),
            Some(init.find("state").unwrap()),
            "variabel enum"
        );
        let arr = "enum {A, B} state [N];";
        assert_eq!(
            LspBackend::definition_col(arr, "N"),
            None,
            "dimensi unpacked bukan deklarasi"
        );

        // Koma di dalam argumen fungsi bukan pemisah anggota enum.
        let call = "typedef enum {A = f(x, y), B} t;";
        assert_eq!(
            LspBackend::definition_col(call, "y"),
            None,
            "argumen fungsi di nilai enum"
        );
        assert_eq!(
            LspBackend::definition_col(call, "B"),
            Some(call.find("B}").unwrap()),
            "anggota setelah nilai berargumen"
        );

        let st = "typedef struct packed { logic [7:0] f; } s_t;";
        assert_eq!(
            LspBackend::definition_col(st, "f"),
            Some(st.find(" f;").unwrap() + 1),
            "field struct"
        );
        assert_eq!(
            LspBackend::definition_col(st, "s_t"),
            Some(st.find("s_t").unwrap()),
            "nama struct setelah kurung kurawal"
        );
    }

    #[test]
    fn test_definition_col_second_statement_net_and_qualifier() {
        // Deklarasi kedua setelah ';' yang diawali net/qualifier keyword.
        let tri = "wire a; tri b;";
        assert_eq!(
            LspBackend::definition_col(tri, "b"),
            Some(tri.rfind('b').unwrap()),
            "tri setelah ';'"
        );
        let sup = "wire a; supply0 gnd;";
        assert_eq!(
            LspBackend::definition_col(sup, "gnd"),
            Some(sup.find("gnd").unwrap()),
            "supply0 setelah ';'"
        );
        let field = "rand bit [7:0] x;";
        assert_eq!(
            LspBackend::definition_col(field, "x"),
            Some(field.find("x;").unwrap()),
            "field class berprefix rand"
        );

        // Scope resolution (local::x, pkg::x) bukan deklarasi (F-1 ronde 9).
        let scope = "local::gen_error == (m_error ||";
        assert_eq!(
            LspBackend::definition_col(scope, "gen_error"),
            None,
            "local:: bukan deklarasi"
        );
        assert_eq!(
            LspBackend::definition_col(scope, "m_error"),
            None,
            "argumen dalam kurung"
        );

        // Nama tipe user-defined BUKAN deklarator; identifier sesudahnya ya.
        let user = "static my_t cfg;";
        assert_eq!(
            LspBackend::definition_col(user, "my_t"),
            None,
            "nama tipe user-defined"
        );
        assert_eq!(
            LspBackend::definition_col(user, "cfg"),
            Some(user.find("cfg").unwrap()),
            "deklarator setelah nama tipe"
        );
        let port = "input my_t d;";
        assert_eq!(LspBackend::definition_col(port, "my_t"), None, "tipe port");
        assert_eq!(
            LspBackend::definition_col(port, "d"),
            Some(port.find("d;").unwrap()),
            "nama port bertipe user-defined"
        );
    }

    #[test]
    fn test_references_hits_include_declaration_toggle() {
        // Wiring LSP-04: parameter include_declaration menentukan apakah
        // deklarasi ikut (menggantikan cabang if di handler).
        let src = "module m (input logic clk);\n  always_ff @(posedge clk) q <= clk;\nendmodule\n";
        let docs = vec![("file:///t.sv".to_string(), src.to_string())];
        let with_decl = LspBackend::references_hits(&docs, "clk", true, 100);
        let no_decl = LspBackend::references_hits(&docs, "clk", false, 100);
        assert_eq!(with_decl.len(), 3, "deklarasi + 2 pemakaian: {with_decl:?}");
        assert_eq!(no_decl.len(), 2, "tanpa deklarasi: {no_decl:?}");
        assert!(
            with_decl.iter().any(|h| h.1 == 0),
            "deklarasi ikut saat true: {with_decl:?}"
        );
        assert!(
            no_decl.iter().all(|h| h.1 != 0),
            "deklarasi dibuang saat false: {no_decl:?}"
        );
    }

    #[test]
    fn test_references_hits_filters_declarations_before_cap() {
        // Review LSP-04: filter deklarasi SEBELUM memotong ke max, agar
        // kuota tidak dihabiskan hit deklarasi.
        let src = "module m (input logic a, b);\n  assign a = b;\n  assign b = a;\nendmodule\n";
        let docs = vec![("file:///c.sv".to_string(), src.to_string())];
        let hits = LspBackend::references_hits(&docs, "b", false, 2);
        assert_eq!(hits.len(), 2, "dua pemakaian tersisa: {hits:?}");
        assert!(
            hits.iter().all(|h| h.1 >= 1),
            "cap tidak dihabiskan deklarasi: {hits:?}"
        );
    }

    #[test]
    fn test_find_definition_port_after_parameter_list() {
        // Header dengan #(...) sebaris: '(' pertama adalah daftar parameter,
        // port list ada di '(' berikutnya.
        let src = "module m #(parameter W = 8) (input logic clk);\n  always_ff @(posedge clk) ;\nendmodule\n";
        let col = src.lines().next().unwrap().find("clk").unwrap() as u32;
        let d = LspBackend::find_definition(src, 1, 22).expect("definisi port header");
        assert_eq!((d.0, d.1), (0, col), "port setelah #(...)");
    }

    #[test]
    fn test_definition_col_function_return_type_not_declaration() {
        // F-4: tipe return function bukan deklarasi; nama fungsi + argumen ya.
        let f = "function my_t f(input my_t x);";
        assert_eq!(
            LspBackend::definition_col(f, "my_t"),
            None,
            "tipe return bukan deklarasi"
        );
        assert_eq!(
            LspBackend::definition_col(f, "f"),
            Some(f.find("f(").unwrap()),
            "nama fungsi"
        );
        assert_eq!(
            LspBackend::definition_col(f, "x"),
            Some(f.rfind('x').unwrap()),
            "argumen header fungsi"
        );
    }

    #[test]
    fn test_find_definition_ansi_port_in_header() {
        // LSP-03: port ANSI di header module kini punya definisi (dipakai
        // juga oleh filter include_declaration).
        let src = "module m (input logic clk);\n  always_ff @(posedge clk) ;\nendmodule\n";
        let d = LspBackend::find_definition(src, 1, 22).expect("definisi port header");
        assert_eq!((d.0, d.1, d.2), (0, 22, 25), "kolom nama port di header");
    }

    #[test]
    fn test_find_references_across_documents() {
        // LSP-04 tahap 2: referensi lintas file (dokumen terbuka + disk).
        let docs = vec![
            (
                "file:///top.sv".to_string(),
                "module top;\n  logic clk;\n  // clk di komentar\n  sub u0 (.clk(clk));\nendmodule\n"
                    .to_string(),
            ),
            (
                "file:///sub.sv".to_string(),
                "module sub (input logic clk);\n  always_ff @(posedge clk) ;\n  logic clk_counter;\nendmodule\n"
                    .to_string(),
            ),
        ];
        let hits = LspBackend::find_references_in_docs(&docs, "clk", 100);
        // top: decl + 2x di instance line = 3 (komentar dilewati);
        // sub: port decl + posedge = 2; clk_counter TIDAK match (word-boundary).
        assert_eq!(hits.len(), 5, "{hits:?}");
        assert_eq!(hits.iter().filter(|h| h.0 == "file:///top.sv").count(), 3);
        assert_eq!(hits.iter().filter(|h| h.0 == "file:///sub.sv").count(), 2);
        // Kolom & baris akurat utk satu hit yang diketahui.
        assert!(
            hits.iter().any(|h| h.0 == "file:///sub.sv" && h.1 == 0),
            "{hits:?}"
        );
        // end = start + len(word)
        assert!(hits.iter().all(|h| h.3 == h.2 + 3));
        // Kolom ABSOLUT (bukan hanya relatif): baris "  logic clk;" → clk
        // mulai kolom 8 (0-based).
        let decl = hits
            .iter()
            .find(|h| h.0 == "file:///top.sv" && h.1 == 1)
            .expect("hit deklarasi clk di top.sv baris 1");
        assert_eq!((decl.2, decl.3), (8, 11), "kolom absolut salah: {decl:?}");

        // LSP-04: include_declaration=false → hit deklarasi dibuang.
        let filtered = LspBackend::references_hits(&docs, "clk", false, 100);
        assert_eq!(filtered.len(), 3, "dua deklarasi dibuang: {filtered:?}");
        assert!(
            filtered.iter().any(|h| h.0 == "file:///top.sv" && h.1 == 3),
            "pemakaian di instance tetap ada: {filtered:?}"
        );
        assert!(
            filtered.iter().any(|h| h.0 == "file:///sub.sv" && h.1 == 1),
            "posedge clk tetap ada: {filtered:?}"
        );
        assert!(
            !filtered.iter().any(|h| h.0 == "file:///top.sv" && h.1 == 1),
            "deklarasi top.sv dibuang: {filtered:?}"
        );

        // Batas hasil (cap) dihormati.
        let capped = LspBackend::find_references_in_docs(&docs, "clk", 2);
        assert_eq!(capped.len(), 2, "{capped:?}");
        // Word kosong / cap 0 → kosong.
        assert!(LspBackend::find_references_in_docs(&docs, "", 10).is_empty());
        assert!(LspBackend::find_references_in_docs(&docs, "clk", 0).is_empty());
        // Tidak ada dokumen → kosong.
        assert!(LspBackend::find_references_in_docs(&[], "clk", 10).is_empty());
    }

    /// Review R193 BUG-1: urutan hasil dan himpunan hasil saat cap tercapai
    /// harus deterministik — handler mengurutkan docs by uri sebelum
    /// memanggil core (sumber urutan acak = HashMap documents).
    #[test]
    fn test_find_references_docs_order_is_deterministic() {
        let a = (
            "file:///a.sv".to_string(),
            "module a;\n  logic clk;\n  logic clk2;\nendmodule\n".to_string(),
        );
        let b = (
            "file:///b.sv".to_string(),
            "module b;\n  logic clk;\nendmodule\n".to_string(),
        );
        // Masukan SENGAJA tak terurut; helper produksi (sorted_docs) yang
        // wajib mengurutkan — bila sort dihapus dari helper, test gagal.
        let docs1 = workspace_index::sorted_docs(vec![a.clone(), b.clone()]);
        let docs2 = workspace_index::sorted_docs(vec![b, a]);

        let h1 = LspBackend::find_references_in_docs(&docs1, "clk", 100);
        let h2 = LspBackend::find_references_in_docs(&docs2, "clk", 100);
        assert_eq!(h1, h2, "urutan dokumen masukan tidak boleh mengubah hasil");

        // Urutan keluaran mengikuti urutan dokumen (uri menaik).
        let uris: Vec<&str> = h1.iter().map(|h| h.0.as_str()).collect();
        let mut sorted = uris.clone();
        sorted.sort();
        assert_eq!(uris, sorted, "{h1:?}");

        // Cap juga deterministik: cap 1 selalu memilih hit pertama dokumen
        // pertama (bukan acak).
        let c1 = LspBackend::find_references_in_docs(&docs1, "clk", 1);
        let c2 = LspBackend::find_references_in_docs(&docs2, "clk", 1);
        assert_eq!(c1, c2, "{c1:?} vs {c2:?}");
        assert_eq!(c1.len(), 1);
        assert_eq!(c1[0].0, "file:///a.sv");
    }

    #[test]
    fn test_rename_edits() {
        // Rename `enable` (2 lokusi) → `en`.
        let decl_line = line_of("reg enable;");
        let use_line = line_of("else if (enable)");
        let col = SAMPLE
            .lines()
            .nth(use_line as usize)
            .unwrap()
            .find("enable")
            .unwrap() as u32;
        let edits = LspBackend::compute_rename_edits(SAMPLE, use_line, col, "en").unwrap();
        assert_eq!(edits.len(), 2, "enable di-rename 2 lokusi: {:?}", edits);
        let lines: Vec<u32> = edits.iter().map(|(l, _, _)| *l).collect();
        assert!(lines.contains(&decl_line));
        assert!(lines.contains(&use_line));
        // Simulasi apply edit (dari bawah ke atas agar offset aman).
        let mut lines_mut: Vec<String> = SAMPLE.lines().map(|s| s.to_string()).collect();
        for (l, s, e) in edits.iter().rev() {
            let text = lines_mut[*l as usize].clone();
            // Kolom edit adalah kolom UTF-16 (LSP-26/29), sedangkan slicing
            // &str butuh offset byte.
            let (a, b) = LspBackend::char_range_bounds(&text, *s, *e);
            lines_mut[*l as usize] = format!("{}{}{}", &text[..a], "en", &text[b..]);
        }
        assert!(lines_mut[decl_line as usize].contains("reg en;"));
        assert!(lines_mut[use_line as usize].contains("if (en)"));

        // Nama tidak valid → Err.
        assert!(LspBackend::compute_rename_edits(SAMPLE, use_line, col, "1bad").is_err());
        assert!(LspBackend::compute_rename_edits(SAMPLE, use_line, col, "").is_err());

        // Kursor bukan identifier → Err.
        assert!(LspBackend::compute_rename_edits(SAMPLE, 7, 0, "x").is_err());

        // Word boundary: rename `count` TIDAK menyentuh `counter_aux`/
        // `count <=`. count muncul: port decl + 3 pemakaian always_ff.
        let cnt_decl = line_of("[WIDTH-1:0] count");
        let cnt_use = line_of("count <= count + 1");
        let c_col = SAMPLE
            .lines()
            .nth(cnt_use as usize)
            .unwrap()
            .find("count")
            .unwrap() as u32;
        let edits_cnt = LspBackend::compute_rename_edits(SAMPLE, cnt_use, c_col, "cnt").unwrap();
        assert_eq!(
            edits_cnt.len(),
            4,
            "count 4 lokusi (decl+3): {:?}",
            edits_cnt
        );
        assert!(edits_cnt.iter().all(|(l, _, _)| *l >= cnt_decl));
    }

    #[test]
    fn test_rename_edits_across_documents() {
        // LSP-05 tahap 2: rename lintas file (dokumen terbuka + disk).
        let docs = vec![
            (
                "file:///top.sv".to_string(),
                "module top;\n  logic clk;\n  sub u0 (.clk(clk));\nendmodule\n".to_string(),
            ),
            (
                "file:///sub.sv".to_string(),
                "module sub (input logic clk);\n  always_ff @(posedge clk) ;\nendmodule\n"
                    .to_string(),
            ),
        ];
        let hits = LspBackend::compute_rename_edits_multi(&docs, "clk", "clock", 100).unwrap();
        // top: decl + 2x di baris instance = 3; sub: port + posedge = 2.
        assert_eq!(hits.len(), 5, "{hits:?}");
        assert_eq!(hits.iter().filter(|h| h.0 == "file:///top.sv").count(), 3);
        assert_eq!(hits.iter().filter(|h| h.0 == "file:///sub.sv").count(), 2);

        // Pengelompokan per-uri (seperti handler): tiap file punya edit
        // terurut baris menaik dan rentang = panjang nama lama.
        let mut per_uri: std::collections::HashMap<&str, Vec<(u32, u32, u32)>> =
            std::collections::HashMap::new();
        for (u, line, start, end) in &hits {
            per_uri
                .entry(u.as_str())
                .or_default()
                .push((*line, *start, *end));
        }
        assert_eq!(per_uri.len(), 2, "harus ada edit di 2 file: {per_uri:?}");
        for edits in per_uri.values() {
            let lines: Vec<u32> = edits.iter().map(|e| e.0).collect();
            let mut sorted = lines.clone();
            sorted.sort();
            assert_eq!(lines, sorted, "edit per file harus urut baris");
            assert!(edits.iter().all(|e| e.2 == e.1 + 3), "rentang = len(clk)");
        }

        // Validasi & no-op.
        assert!(LspBackend::compute_rename_edits_multi(&docs, "clk", "1bad", 100).is_err());
        assert!(LspBackend::compute_rename_edits_multi(&docs, "clk", "", 100).is_err());
        assert!(LspBackend::compute_rename_edits_multi(&docs, "", "clock", 100).is_err());
        assert!(
            LspBackend::compute_rename_edits_multi(&docs, "clk", "clk", 100)
                .unwrap()
                .is_empty()
        );
        // Nama yang tidak ada di dokumen mana pun → kosong (bukan error).
        assert!(
            LspBackend::compute_rename_edits_multi(&docs, "tidak_ada", "x", 100)
                .unwrap()
                .is_empty()
        );
        // Review R194 BUG-2: kata target wajib identifier — `42` / `$display`
        // (diterima word_at_position) HARUS ditolak agar literal/system task
        // tidak di-rename massal.
        assert!(LspBackend::compute_rename_edits_multi(&docs, "42", "x", 100).is_err());
        assert!(LspBackend::compute_rename_edits_multi(&docs, "$display", "x", 100).is_err());

        // Review R194 BUG-1: batas TIDAK boleh memotong senyap → Err.
        let err = LspBackend::compute_rename_edits_multi(&docs, "clk", "clock", 2)
            .expect_err("rename terpotong harus Err, bukan sukses parsial");
        assert!(err.contains("terlalu besar"), "{err}");
        // Tepat di batas (5 kemunculan, max=5) → tetap Ok (bukan off-by-one).
        assert_eq!(
            LspBackend::compute_rename_edits_multi(&docs, "clk", "clock", 5)
                .unwrap()
                .len(),
            5
        );
    }

    #[test]
    fn test_prepare_rename_range() {
        // Di atas identifier → range kata; di luar → None.
        let use_line = line_of("else if (enable)");
        let col = SAMPLE
            .lines()
            .nth(use_line as usize)
            .unwrap()
            .find("enable")
            .unwrap() as u32;
        let (l, s, e) =
            LspBackend::prepare_rename_range(SAMPLE, use_line, col).expect("range ketemu");
        assert_eq!(l, use_line);
        assert_eq!(
            &SAMPLE.lines().nth(l as usize).unwrap()[s as usize..e as usize],
            "enable"
        );
        assert!(LspBackend::prepare_rename_range(SAMPLE, 7, 0).is_none());
        assert!(LspBackend::prepare_rename_range(SAMPLE, 999, 0).is_none());
    }
    #[test]
    fn test_rename_rejects_keyword_and_literal_fragment() {
        // Review R194 NIT-2: keyword SV bukan identifier sah untuk rename.
        let docs = vec![(
            "file:///a.sv".to_string(),
            "module m;\n  logic clk;\nendmodule\n".to_string(),
        )];
        let keywords = [
            "al".to_string() + "ways",
            "logic".into(),
            "endmodule".into(),
        ];
        for kw in &keywords {
            assert!(!LspBackend::is_valid_identifier(kw), "`{kw}` keyword");
            assert!(
                LspBackend::compute_rename_edits_multi(&docs, "clk", kw, 100).is_err(),
                "rename ke keyword `{kw}` harus ditolak"
            );
        }
        // Identifier sah tetap diterima.
        assert!(LspBackend::is_valid_identifier("clk_2$"));
        assert!(LspBackend::is_valid_identifier("_tmp"));

        // Review R194 NIT-3: fragmen literal berbasis bukan identifier —
        // kursor di `8'd5` menghasilkan kata `d5` yang tampak sah.
        let line = "  assign y = 8'd5;";
        let col_d5 = line.find("d5").unwrap() as u32;
        assert!(
            LspBackend::rename_word_at_position(line, col_d5).is_none(),
            "`d5` pada 8'd5 adalah fragmen literal"
        );
        let col_y = line.find("y =").unwrap() as u32;
        assert_eq!(
            LspBackend::rename_word_at_position(line, col_y)
                .map(|t| t.0)
                .as_deref(),
            Some("y")
        );

        // NIT-1: prepare_rename tidak menawarkan rename di posisi invalid.
        let src = ["module m;", line, "endmodule"].join("\n");
        assert!(LspBackend::prepare_rename_range(&src, 1, col_d5).is_none());
        let kline = "  logic clk;";
        let kcol = kline.find("logic").unwrap() as u32;
        let ksrc = ["module m;", kline, "endmodule"].join("\n");
        assert!(LspBackend::prepare_rename_range(&ksrc, 1, kcol).is_none());
        let dline = "  $display(\"hi\");";
        assert!(LspBackend::prepare_rename_range(dline, 0, 3).is_none());

        // NIT-4: core single-doc juga menolak kata non-identifier.
        let num = ["module m;", "  x = 42;", "endmodule"].join("\n");
        let ncol = num.lines().nth(1).unwrap().find("42").unwrap() as u32;
        assert!(LspBackend::compute_rename_edits(&num, 1, ncol, "y").is_err());
    }

    #[test]
    fn byte_col_to_utf16_counts_utf16_units() {
        assert_eq!(LspBackend::byte_col_to_utf16("abc", 2), 2);
        assert_eq!(LspBackend::byte_col_to_utf16("éab", 2), 1);
        // LSP-29: emoji non-BMP = 4 byte UTF-8 tapi 2 unit UTF-16.
        assert_eq!(LspBackend::byte_col_to_utf16("😀ab", 4), 2);
        assert_eq!(LspBackend::byte_col_to_utf16("😀ab", 5), 3);
        // Offset di tengah karakter multi-byte → mundur ke batas sebelumnya.
        assert_eq!(LspBackend::byte_col_to_utf16("éab", 1), 0);
        assert_eq!(LspBackend::byte_col_to_utf16("😀ab", 2), 0);
        // Di-clamp ke akhir baris.
        assert_eq!(LspBackend::byte_col_to_utf16("éab", 99), 3);
        assert_eq!(LspBackend::byte_col_to_utf16("", 5), 0);
    }

    #[test]
    fn char_range_slice_uses_utf16_columns() {
        // Kolom 3..6 pada "éééabc" = "abc"; memakai offset byte 3..6 jatuh di
        // tengah karakter dan panic.
        assert_eq!(LspBackend::char_range_slice("éééabc", 3, 6), "abc");
        assert_eq!(LspBackend::char_range_slice("clk", 0, 3), "clk");
        assert_eq!(LspBackend::char_range_slice("clk", 2, 99), "k");
        assert_eq!(LspBackend::char_range_slice("abc", 2, 2), "");
        // LSP-29: kolom UTF-16 — "😀abc" kolom 2..5 = "abc" (kolom karakter
        // 1..4, kolom byte 4..7).
        assert_eq!(LspBackend::char_range_slice("😀abc", 2, 5), "abc");
        assert_eq!(LspBackend::char_range_slice("😀abc", 0, 2), "😀");
        // start > end tidak boleh panic (di-clamp ke rentang kosong).
        assert_eq!(LspBackend::char_range_slice("clk", 2, 0), "");
    }

    /// Kolom KARAKTER dari `needle` di `line` (bukan offset byte).
    /// Baris uji LSP-26 memuat `é` (2 byte) SEBELUM identifier sehingga
    /// kolom byte dan kolom karakter berbeda — itulah yang membedakan
    /// implementasi benar dari yang salah.
    fn char_col(line: &str, needle: &str) -> u32 {
        let byte = line.find(needle).expect("needle ada di baris");
        line[..byte].chars().count() as u32
    }

    /// Kolom UTF-16 (unit code) dari `needle` di `line` — LSP-29.
    /// Berbeda dari `char_col` hanya bila baris memuat karakter non-BMP
    /// (emoji): 1 karakter = 2 unit UTF-16.
    fn utf16_col(line: &str, needle: &str) -> u32 {
        let byte = line.find(needle).expect("needle ada di baris");
        line[..byte].encode_utf16().count() as u32
    }

    #[test]
    fn definition_range_uses_character_columns_on_multibyte_line() {
        // `B` adalah anggota enum setelah komentar ber-UTF-8 di baris sama.
        let src = "typedef enum {A /* é */, B} t;\nmodule m;\nendmodule\n";
        let line = src.lines().next().unwrap();
        let b = char_col(line, "B}");
        assert_ne!(b, line.find('B').unwrap() as u32, "prasyarat: byte ≠ char");
        assert_eq!(LspBackend::find_definition(src, 0, b), Some((0, b, b + 1)));
    }

    #[test]
    fn find_references_uses_character_columns_on_multibyte_line() {
        // Jalur core single-doc (dipakai compute_rename_edits).
        let line = "initial $display(\"é\"); clk = 1;";
        let src = format!("module m;\n{}\nendmodule\n", line);
        let c = char_col(line, "clk");
        assert_ne!(
            c,
            line.find("clk").unwrap() as u32,
            "prasyarat: byte ≠ char"
        );
        let hits = LspBackend::find_references(&src, 1, c);
        assert_eq!(
            hits,
            vec![(1, c, c + 3)],
            "find_references harus memakai kolom karakter"
        );
    }

    #[test]
    fn cross_file_definition_uses_character_columns_on_multibyte_line() {
        // Jalur fallback goto_definition lintas file.
        let def_line = "typedef enum {A /* é */, B} t;";
        let docs = vec![
            (
                "file:///a.sv".to_string(),
                "module m;\nendmodule\n".to_string(),
            ),
            ("file:///b.sv".to_string(), format!("{}\n", def_line)),
        ];
        let b = char_col(def_line, "B}");
        assert_ne!(
            b,
            def_line.find('B').unwrap() as u32,
            "prasyarat: byte ≠ char"
        );
        assert_eq!(
            LspBackend::find_definition_in_docs(&docs, "B", "file:///a.sv"),
            Some(("file:///b.sv".to_string(), 0, b, b + 1))
        );
    }

    #[test]
    fn references_range_uses_character_columns_on_multibyte_line() {
        // Pemakaian `clk` setelah string ber-UTF-8 di baris yang sama.
        let use_line = "initial $display(\"é\"); clk = 1;";
        let docs = vec![(
            "file:///a.sv".to_string(),
            format!("module m;\n{}\nlogic clk;\nendmodule\n", use_line),
        )];
        let c = char_col(use_line, "clk");
        assert_ne!(
            c,
            use_line.find("clk").unwrap() as u32,
            "prasyarat: byte ≠ char"
        );
        // Himpunan LENGKAP (bukan `any`) supaya konversi parsial — sebagian
        // hit byte, sebagian karakter — juga gagal.
        let hits = LspBackend::references_hits(&docs, "clk", true, 100);
        assert_eq!(
            hits,
            vec![
                ("file:///a.sv".to_string(), 1, c, c + 3),
                ("file:///a.sv".to_string(), 2, 6, 9),
            ],
            "references harus memakai kolom karakter"
        );
        // Jalur include_declaration=false memakai collector terpisah
        // (collect_uses_in_text) — kolomnya juga wajib karakter.
        let uses = LspBackend::references_hits(&docs, "clk", false, 100);
        assert_eq!(
            uses,
            vec![("file:///a.sv".to_string(), 1, c, c + 3)],
            "pemakaian tanpa deklarasi harus memakai kolom karakter"
        );
    }

    #[test]
    fn rename_edits_use_character_columns_on_multibyte_line() {
        let use_line = "initial $display(\"é\"); clk = 1;";
        let docs = vec![(
            "file:///a.sv".to_string(),
            format!("module m;\n{}\nlogic clk;\nendmodule\n", use_line),
        )];
        let c = char_col(use_line, "clk");
        assert_ne!(
            c,
            use_line.find("clk").unwrap() as u32,
            "prasyarat: byte ≠ char"
        );
        let edits = LspBackend::compute_rename_edits_multi(&docs, "clk", "clock", 100).unwrap();
        assert_eq!(
            edits,
            vec![
                ("file:///a.sv".to_string(), 1, c, c + 3),
                ("file:///a.sv".to_string(), 2, 6, 9),
            ],
            "edit rename harus memakai kolom karakter"
        );
    }

    #[test]
    fn prepare_rename_range_uses_character_columns_on_multibyte_line() {
        // Kata setelah komentar blok ber-UTF-8.
        let line = "  /* é */ wire clk;";
        let src = format!("module m;\n{}\nendmodule\n", line);
        let c = char_col(line, "clk");
        assert_ne!(
            c,
            line.find("clk").unwrap() as u32,
            "prasyarat: byte ≠ char"
        );
        assert_eq!(
            LspBackend::prepare_rename_range(&src, 1, c),
            Some((1, c, c + 3))
        );
    }

    // ---- LSP-29: kolom LSP = UTF-16 code unit (non-BMP = 2 unit) ----

    #[test]
    fn definition_range_uses_utf16_columns_with_non_bmp_line() {
        // `B` adalah anggota enum setelah komentar ber-emoji di baris sama.
        // Emoji: 1 karakter, 4 byte, 2 unit UTF-16 → tiga kolom berbeda.
        let src = "typedef enum {A /* 😀 */, B} t;\nmodule m;\nendmodule\n";
        let line = src.lines().next().unwrap();
        let b = utf16_col(line, "B}");
        assert_ne!(b, char_col(line, "B}"), "prasyarat: char ≠ utf16");
        assert_ne!(b, line.find('B').unwrap() as u32, "prasyarat: byte ≠ utf16");
        assert_eq!(LspBackend::find_definition(src, 0, b), Some((0, b, b + 1)));
    }

    #[test]
    fn references_range_uses_utf16_columns_with_non_bmp_line() {
        // Pemakaian `clk` setelah string ber-emoji di baris yang sama.
        let use_line = "initial $display(\"😀\"); clk = 1;";
        let docs = vec![(
            "file:///a.sv".to_string(),
            format!("module m;\n{}\nlogic clk;\nendmodule\n", use_line),
        )];
        let c = utf16_col(use_line, "clk");
        assert_ne!(c, char_col(use_line, "clk"), "prasyarat: char ≠ utf16");
        assert_ne!(
            c,
            use_line.find("clk").unwrap() as u32,
            "prasyarat: byte ≠ utf16"
        );
        let hits = LspBackend::references_hits(&docs, "clk", true, 100);
        assert_eq!(
            hits,
            vec![
                ("file:///a.sv".to_string(), 1, c, c + 3),
                ("file:///a.sv".to_string(), 2, 6, 9),
            ],
            "references harus memakai kolom UTF-16"
        );
        let uses = LspBackend::references_hits(&docs, "clk", false, 100);
        assert_eq!(
            uses,
            vec![("file:///a.sv".to_string(), 1, c, c + 3)],
            "collect_uses_in_text juga wajib UTF-16"
        );
    }

    #[test]
    fn rename_edits_use_utf16_columns_with_non_bmp_line() {
        let use_line = "initial $display(\"😀\"); clk = 1;";
        let docs = vec![(
            "file:///a.sv".to_string(),
            format!("module m;\n{}\nlogic clk;\nendmodule\n", use_line),
        )];
        let c = utf16_col(use_line, "clk");
        assert_ne!(c, char_col(use_line, "clk"), "prasyarat: char ≠ utf16");
        let edits = LspBackend::compute_rename_edits_multi(&docs, "clk", "clock", 100).unwrap();
        assert_eq!(
            edits,
            vec![
                ("file:///a.sv".to_string(), 1, c, c + 3),
                ("file:///a.sv".to_string(), 2, 6, 9),
            ],
            "edit rename harus memakai kolom UTF-16"
        );
    }

    #[test]
    fn prepare_rename_range_uses_utf16_columns_with_non_bmp_line() {
        // Kata setelah komentar blok ber-emoji.
        let line = "  /* 😀 */ wire clk;";
        let src = format!("module m;\n{}\nendmodule\n", line);
        let c = utf16_col(line, "clk");
        assert_ne!(c, char_col(line, "clk"), "prasyarat: char ≠ utf16");
        assert_eq!(
            LspBackend::prepare_rename_range(&src, 1, c),
            Some((1, c, c + 3))
        );
    }

    #[test]
    fn word_at_position_uses_utf16_column_with_non_bmp_line() {
        // "😀clk": kolom UTF-16 2 (= awal "clk") = byte 4. Tanpa konversi,
        // kolom 2 jatuh di tengah emoji → tidak ada kata.
        let (word, start, end) = LspBackend::word_at_position("😀clk", 2).expect("kata harus ada");
        assert_eq!(word, "clk");
        assert_eq!((start, end), (4, 7), "start/end tetap offset byte");
    }

    #[test]
    fn position_to_offset_uses_utf16_column_with_non_bmp_line() {
        // LSP-29: kolom 3 pada "😀ab" = byte 5 (emoji 4 byte, 2 unit).
        assert_eq!(position_to_offset("😀ab", Position::new(0, 3)), 5);
        assert_eq!(position_to_offset("😀ab", Position::new(0, 2)), 4);
    }

    #[test]
    fn test_hover_info() {
        // Hover di pemakaian `enable` → konteks deklarasi reg.
        let use_line = line_of("else if (enable)");
        let col = SAMPLE
            .lines()
            .nth(use_line as usize)
            .unwrap()
            .find("enable")
            .unwrap() as u32;
        let info = LspBackend::hover_info(SAMPLE, use_line, col).unwrap();
        assert!(info.contains("enable"), "{}", info);
        assert!(info.contains("reg enable;"), "{}", info);

        // Hover di nama module instance → konteks module.
        let inst_line = line_of("counter_aux aux");
        let aux_col = SAMPLE
            .lines()
            .nth(inst_line as usize)
            .unwrap()
            .find("counter_aux")
            .unwrap() as u32;
        let info2 = LspBackend::hover_info(SAMPLE, inst_line, aux_col).unwrap();
        assert!(info2.contains("**module**"), "{}", info2);

        // Bukan identifier → None.
        assert!(LspBackend::hover_info(SAMPLE, 7, 0).is_none());
    }

    #[test]
    fn test_hover_doc_comment() {
        // Doc comment `//` di atas definisi muncul di hover.
        let src = "// Counter utama.\n// Hitung naik.\nmodule counter;\nendmodule\n";
        let doc = LspBackend::doc_comment_above(src, 2).expect("doc ketemu");
        assert!(doc.contains("Counter utama"), "{doc}");
        assert!(doc.contains("Hitung naik"), "{doc}");
        assert!(LspBackend::doc_comment_above(src, 3).is_none());
        let info = LspBackend::hover_info(src, 2, 8).expect("hover modul");
        assert!(info.contains("Counter utama"), "{info}");
    }

    #[test]
    fn test_hover_port_detail() {
        // LSP-06 tahap 2b: direction + range eksplisit untuk port.
        assert_eq!(
            LspBackend::port_detail("port input", "input logic [7:0] clk,").as_deref(),
            Some("direction: input · range: `[7:0]`")
        );
        assert_eq!(
            LspBackend::port_detail("port output", "output bit o").as_deref(),
            Some("direction: output · scalar")
        );
        assert!(LspBackend::port_detail("module", "module m;").is_none());
        assert_eq!(
            LspBackend::port_detail("port inout", "inout wire [3:0] b").as_deref(),
            Some("direction: inout · range: `[3:0]`")
        );
        let src = "module m(\n  input logic [7:0] d\n);\n  assign x = d;\nendmodule\n";
        let uline = 3u32;
        let ucol = src.lines().nth(3).unwrap().find("d;").unwrap() as u32;
        let info = LspBackend::hover_info(src, uline, ucol).expect("hover port");
        assert!(info.contains("direction: input · range: `[7:0]`"), "{info}");
    }

    #[test]
    fn test_document_symbols_outline() {
        let syms = LspBackend::document_symbols(SAMPLE);
        // 2 module di root.
        assert_eq!(
            syms.len(),
            2,
            "root: {:?}",
            syms.iter().map(|s| &s.name).collect::<Vec<_>>()
        );
        assert_eq!(syms[0].name, "counter");
        assert_eq!(syms[0].kind, DocSymbol::KIND_MODULE);
        assert_eq!(syms[0].line, line_of("module counter"));
        assert_eq!(syms[1].name, "counter_aux");

        // Children module counter: port + signal + param.
        let counter = &syms[0];
        let names: Vec<&str> = counter.children.iter().map(|c| c.name.as_str()).collect();
        assert!(names.contains(&"WIDTH"), "{:?}", names);
        assert!(names.contains(&"clk"), "{:?}", names);
        assert!(names.contains(&"count"), "{:?}", names);
        assert!(names.contains(&"state"), "{:?}", names);
        assert!(names.contains(&"enable"), "{:?}", names);

        // Kind per jenis.
        let width = counter.children.iter().find(|c| c.name == "WIDTH").unwrap();
        assert_eq!(width.kind, DocSymbol::KIND_CONSTANT);
        let clk = counter.children.iter().find(|c| c.name == "clk").unwrap();
        assert_eq!(clk.kind, DocSymbol::KIND_VARIABLE);

        // Dokumen rusak (module tak ditutup) — tetap menghasilkan symbol.
        let broken = "module m;\n  reg x;\n";
        let syms2 = LspBackend::document_symbols(broken);
        assert_eq!(syms2.len(), 1);
        assert_eq!(syms2[0].name, "m");
        assert!(syms2[0].children.iter().any(|c| c.name == "x"));

        // Konversi ke lsp_types: kind + selection range benar.
        let lsp = syms2[0].to_lsp(&broken.lines().collect::<Vec<_>>());
        assert_eq!(lsp.kind, SymbolKind::MODULE);
    }

    #[test]
    fn test_document_symbols_function_scope() {
        // LSP-12 tahap 2a: lokal di badan function jadi anak function.
        let src = "module m;\n  function int add(input int a);\n    logic tmp;\n    return a;\n  endfunction\nendmodule\n";
        let syms = LspBackend::document_symbols(src);
        assert_eq!(syms.len(), 1);
        let m = &syms[0];
        let f = m
            .children
            .iter()
            .find(|c| c.name == "add")
            .expect("function ada");
        assert_eq!(f.kind, DocSymbol::KIND_FUNCTION);
        assert!(f.children.iter().any(|c| c.name == "tmp"), "{f:?}");
        assert!(!m.children.iter().any(|c| c.name == "tmp"), "{m:?}");
        // Tanpa endfunction (dokumen rusak) tetap nested via cleanup.
        let broken = "module m;\n  function int add();\n    logic tmp;\n";
        let b = &LspBackend::document_symbols(broken)[0];
        let bf = b.children.iter().find(|c| c.name == "add").expect("fn ada");
        assert!(bf.children.iter().any(|c| c.name == "tmp"), "{bf:?}");
        // Sinyal setelah endfunction kembali ke module (bukan anak function).
        let after = "module m;\n  function int add();\n    logic tmp;\n  endfunction\n  logic after;\nendmodule\n";
        let am = &LspBackend::document_symbols(after)[0];
        assert!(am.children.iter().any(|c| c.name == "after"), "{am:?}");
        let af = am
            .children
            .iter()
            .find(|c| c.name == "add")
            .expect("fn ada");
        assert!(!af.children.iter().any(|c| c.name == "after"), "{af:?}");
        // Task/endtask sama.
        let tsrc = "module m;\n  task run();\n    logic t;\n  endtask\nendmodule\n";
        let tm = &LspBackend::document_symbols(tsrc)[0];
        let tf = tm
            .children
            .iter()
            .find(|c| c.name == "run")
            .expect("task ada");
        assert_eq!(tf.kind, DocSymbol::KIND_FUNCTION);
        assert!(tf.children.iter().any(|c| c.name == "t"), "{tf:?}");
    }

    #[test]
    fn test_document_symbols_qualified_members() {
        // LSP-12 tahap 2b: qualifier deklarasi (rand/protected/static/
        // virtual/...) tidak boleh menyembunyikan field/method class dari
        // outline — pola standar class UVM.
        let src = "class pkt;\n  rand bit [7:0] addr;\n  protected int cnt;\n  static int hits;\n  virtual function void write();\n    int tmp;\n  endfunction\nendclass\n";
        let syms = LspBackend::document_symbols(src);
        assert_eq!(syms.len(), 1);
        let names: Vec<&str> = syms[0].children.iter().map(|c| c.name.as_str()).collect();
        assert!(names.contains(&"addr"), "rand bit → field: {names:?}");
        assert!(names.contains(&"cnt"), "protected int → field: {names:?}");
        assert!(names.contains(&"hits"), "static int → field: {names:?}");
        let f = syms[0]
            .children
            .iter()
            .find(|c| c.name == "write")
            .expect("virtual function harus ter-outline");
        assert_eq!(f.kind, DocSymbol::KIND_FUNCTION);
        assert!(
            f.children.iter().any(|c| c.name == "tmp"),
            "lokal di badan virtual function tetap anak function"
        );
        // Prototype `extern`/`pure` TIDAK membuka frame (tanpa endfunction) —
        // simbol berikutnya tidak boleh tertelan.
        let proto = "class c;\n  extern function void foo();\n  int after;\nendclass\n";
        let p = &LspBackend::document_symbols(proto)[0];
        assert!(
            p.children.iter().any(|c| c.name == "after"),
            "simbol setelah prototype: {:?}",
            p.children.iter().map(|c| &c.name).collect::<Vec<_>>()
        );

        // Review R197 NIT-2: qualifier lain + baris yang seluruhnya qualifier.
        let more = "class q;\n  randc bit [1:0] r;\n  local int l;\n  const int k = 1;\n  var logic v;\n  automatic int a;\n  virtual\n  localparam int LP = 2;\nendclass\n";
        let qs = &LspBackend::document_symbols(more)[0];
        let qn: Vec<&str> = qs.children.iter().map(|c| c.name.as_str()).collect();
        for n in ["r", "l", "k", "v", "a", "LP"] {
            assert!(qn.contains(&n), "`{n}` hilang dari outline: {qn:?}");
        }
        assert_eq!(qn.len(), 6, "baris `virtual` sendirian: {qn:?}");

        // `pure virtual function` = prototype → tidak menghasilkan simbol dan
        // tidak membuka frame.
        let pv = "class c2;\n  pure virtual function void f();\n  int after2;\nendclass\n";
        let c2 = &LspBackend::document_symbols(pv)[0];
        assert!(
            c2.children.iter().any(|c| c.name == "after2"),
            "{:?}",
            c2.children
        );
        assert!(
            !c2.children.iter().any(|c| c.name == "f"),
            "{:?}",
            c2.children
        );

        // Review R197 BUG-1: `virtual interface <tipe> <var>;` adalah
        // deklarasi variabel, bukan pembukaan scope interface (tidak ada
        // endinterface) — jangan sampai menelan simbol berikutnya.
        let vif = "class c3;\n  virtual interface bus_if vif;\n  int after3;\nendclass\n";
        let c3 = &LspBackend::document_symbols(vif)[0];
        assert!(
            c3.children.iter().any(|c| c.name == "after3"),
            "virtual interface tidak boleh membuka frame: {:?}",
            c3.children.iter().map(|c| &c.name).collect::<Vec<_>>()
        );
        assert!(
            !c3.children
                .iter()
                .any(|c| c.kind == DocSymbol::KIND_INTERFACE),
            "virtual interface bukan container interface"
        );

        // NIT-5: guard yang sama berlaku di dalam module.
        let vif_m = "module m;\n  virtual interface bus_if vif;\n  int after4;\nendmodule\n";
        let m4 = &LspBackend::document_symbols(vif_m)[0];
        assert!(
            m4.children.iter().any(|c| c.name == "after4"),
            "{:?}",
            m4.children
        );

        // NIT-4: `interface class` adalah scope CLASS (bukan interface) —
        // endclass menutup frame yang benar.
        let ic = "interface class ic;\n  pure virtual function void f();\nendclass\nclass after_ic;\nendclass\n";
        let syms_ic = LspBackend::document_symbols(ic);
        assert_eq!(
            syms_ic.len(),
            2,
            "{:?}",
            syms_ic.iter().map(|s| &s.name).collect::<Vec<_>>()
        );
        assert_eq!(syms_ic[0].name, "ic");
        assert_eq!(syms_ic[0].kind, DocSymbol::KIND_CLASS);
        assert_eq!(syms_ic[1].name, "after_ic");
        assert_eq!(syms_ic[1].kind, DocSymbol::KIND_CLASS);
    }

    #[test]
    fn test_document_symbols_no_fake_var_in_range() {
        // NIT-3: identifier di dalam range bit `[W-1:0]` tidak boleh
        // muncul sebagai variabel palsu; nama sesungguhnya (setelah `]`)
        // harus tetap ter-outline. Test ini DISKRIMINATIF: tanpa fix,
        // `W`/`N` jadi variabel dan nama fungsi salah.
        let src = "module m;\n  logic [W-1:0] data;\n  reg [3:0] q;\n  wire signed [N:0] bus;\nendmodule\n";
        let m = &LspBackend::document_symbols(src)[0];
        let names: Vec<&str> = m.children.iter().map(|c| c.name.as_str()).collect();
        assert!(
            !names.contains(&"W"),
            "W di range tak boleh jadi variabel: {names:?}"
        );
        assert!(
            !names.contains(&"N"),
            "N di range tak boleh jadi variabel: {names:?}"
        );
        assert!(names.contains(&"data"), "data harus ada: {names:?}");
        assert!(names.contains(&"q"), "q harus ada: {names:?}");
        assert!(names.contains(&"bus"), "bus harus ada: {names:?}");
        assert_eq!(names.len(), 3, "hanya 3 variabel riil: {names:?}");

        // parameter ber-range: nama param (bukan token range) yang di-outline.
        let p = "module p #(parameter [3:0] WIDTH = 4);\n  logic [WIDTH-1:0] x;\nendmodule\n";
        let pm = &LspBackend::document_symbols(p)[0];
        let pn: Vec<&str> = pm.children.iter().map(|c| c.name.as_str()).collect();
        assert!(pn.contains(&"WIDTH"), "WIDTH param harus ada: {pn:?}");
        assert!(pn.contains(&"x"), "x harus ada: {pn:?}");
        assert_eq!(pn.len(), 2, "WIDTH + x: {pn:?}");

        // function return ber-range: nama fungsi bukan token di range.
        let f = "module f_mod;\n  function [W:0] myfn;\n  endfunction\nendmodule\n";
        let fm = &LspBackend::document_symbols(f)[0];
        let fnm: Vec<&str> = fm.children.iter().map(|c| c.name.as_str()).collect();
        assert!(fnm.contains(&"myfn"), "myfn harus ter-outline: {fnm:?}");
        assert!(
            !fnm.contains(&"W"),
            "token range tak boleh jadi nama fungsi: {fnm:?}"
        );
    }

    #[test]
    fn test_type_hierarchy_extends() {
        // LSP-14 tahap 2a: rantai extends + supertypes/subtypes.
        let src = "class base;\nendclass\nclass mid extends base;\nendclass\nclass leaf extends mid;\nendclass\nclass lone;\nendclass\n";
        let syms = LspBackend::document_symbols(src);
        assert_eq!(
            LspBackend::type_supertypes(&syms, "leaf"),
            vec!["mid", "base"]
        );
        assert!(LspBackend::type_supertypes(&syms, "lone").is_empty());
        assert!(LspBackend::type_supertypes(&syms, "tak_ada").is_empty());
        let sub = LspBackend::type_subtypes(&syms, "base");
        assert_eq!(sub, vec!["mid", "leaf"], "{sub:?}");
        assert!(LspBackend::type_subtypes(&syms, "leaf").is_empty());
        // Parameterized: `class p #(int W) extends base`.
        let psrc = "class base;\nendclass\nclass p #(int W) extends base;\nendclass\n";
        let psyms = LspBackend::document_symbols(psrc);
        assert_eq!(LspBackend::type_supertypes(&psyms, "p"), vec!["base"]);
        // Base tak terdefinisi: rantai berhenti, tidak dimasukkan.
        let usrc = "class a extends Unknown;\nendclass\n";
        let usyms = LspBackend::document_symbols(usrc);
        assert!(LspBackend::type_supertypes(&usyms, "a").is_empty());
        // Cycle A↔B: berhenti tanpa hang, peminta dikecualikan.
        let csrc = "class a extends b;\nendclass\nclass b extends a;\nendclass\n";
        let csyms = LspBackend::document_symbols(csrc);
        assert_eq!(LspBackend::type_supertypes(&csyms, "a"), vec!["b"]);
        assert_eq!(LspBackend::type_subtypes(&csyms, "a"), vec!["b"]);
        // Self-extends: kosong dua arah.
        let ssrc = "class s extends s;\nendclass\n";
        let ssys = LspBackend::document_symbols(ssrc);
        assert!(LspBackend::type_supertypes(&ssys, "s").is_empty());
        assert!(LspBackend::type_subtypes(&ssys, "s").is_empty());
        // selection_range menutupi NAMA (bukan keyword `class`).
        let uri = lsp_types::Url::parse("file:///t.sv").unwrap();
        let items = LspBackend::hierarchy_items(&uri, src, &syms, &["mid".to_string()]);
        assert_eq!(items.len(), 1);
        let r = &items[0].selection_range;
        assert_eq!(
            (r.start.line, r.start.character, r.end.character),
            (2, 6, 9),
            "{r:?}"
        );
        // col keyword vs name_col nama.
        let mid = syms.iter().find(|s| s.name == "mid").unwrap();
        assert_eq!((mid.col, mid.name_col), (0, 6));
        // Unknown difilter di items.
        assert!(LspBackend::hierarchy_items(&uri, src, &syms, &["Ghost".to_string()]).is_empty());
    }

    #[test]
    fn test_folding_ranges() {
        let folds = LspBackend::compute_folding_ranges(SAMPLE);
        // Module counter (0 → endmodule) dan counter_aux.
        let m0 = line_of("module counter");
        let _m1 = line_of("module counter_aux");
        let e1 = line_of("endmodule");
        assert!(
            folds.contains(&(m0, e1)),
            "fold module pertama sampai endmodule terakhir: {:?}",
            folds
        );
        // begin always_ff (baris always_ff) → `end`-nya.
        let ff_line = line_of("always_ff @(posedge clk) begin");
        assert!(
            folds.iter().any(|(s, _)| *s == ff_line),
            "blok begin always_ff terlipat: {:?}",
            folds
        );
        // Urut & start ≤ end.
        assert!(folds.iter().all(|(s, e)| s <= e));
        assert!(
            folds.windows(2).all(|w| w[0] <= w[1]),
            "hasil urut: {:?}",
            folds
        );

        // Case block.
        let case_src = "module c;\n\
            case (x)\n\
                2'd0: y = 1;\n\
                default: y = 0;\n\
            endcase\n\
        endmodule\n";
        let f2 = LspBackend::compute_folding_ranges(case_src);
        assert!(f2.contains(&(1, 4)), "case 1..endcase 4: {:?}", f2);
        assert!(f2.contains(&(0, 5)), "module 0..endmodule 5: {:?}", f2);

        // End else begin: dua blok begin bertumpuk di baris sama.
        let nested = "module n;\n\
            if (a) begin\n\
                x = 1;\n\
            end else begin\n\
                x = 2;\n\
            end\n\
        endmodule\n";
        let f3 = LspBackend::compute_folding_ranges(nested);
        assert_eq!(f3.len(), 3, "{:?}", f3); // if-begin, else-begin, module
    }

    #[test]
    fn test_folding_comment_region() {
        // Blok komentar /* */ multi-baris + marker #region terlipat.
        let src = "/* lisensi\nspdx\n*/\nmodule m;\n// #region ports\ninput clk;\n// #endregion\nendmodule\n";
        let f = LspBackend::compute_folding_ranges(src);
        assert!(f.contains(&(0, 2)), "blok komentar 0..2: {f:?}");
        assert!(f.contains(&(4, 6)), "region 4..6: {f:?}");
        assert!(f.contains(&(3, 7)), "module tetap: {f:?}");
        // Single-line /* */ tidak jadi fold (tolak semua start==0).
        let single = "/* satu */\nmodule m;\nendmodule\n";
        let fs = LspBackend::compute_folding_ranges(single);
        assert!(!fs.iter().any(|(s, _)| *s == 0), "{fs:?}");
        // Unclosed /* dan unclosed region: tidak panic, tidak emit.
        let unclosed = "/* buka\nmodule m;\nendmodule\n";
        let fu = LspBackend::compute_folding_ranges(unclosed);
        assert!(!fu.iter().any(|(s, _)| *s == 0), "{fu:?}");
        let unreg = "// #region x\nmodule m;\nendmodule\n";
        assert!(
            !LspBackend::compute_folding_ranges(unreg)
                .iter()
                .any(|(s, e)| (*s, *e) == (0, 2)),
            "{unreg}"
        );
        // Alias tanpa `#` + `// regional` bukan marker.
        let alias = "// region io\ninput clk;\n// endregion\n";
        let fa = LspBackend::compute_folding_ranges(alias);
        assert!(fa.contains(&(0, 2)), "{fa:?}");
        let notreg = "// regional bus\nmodule m;\n// #endregion\nendmodule\n";
        let fnr = LspBackend::compute_folding_ranges(notreg);
        assert!(!fnr.iter().any(|(s, e)| *e == 2 && *s == 0), "{fnr:?}");
    }

    #[test]
    fn test_folding_import_group() {
        // LSP-15 tahap 2b: 2+ baris import berurutan terlipat.
        let src = "import pkg_a::*;\nimport pkg_b::*;\nmodule m;\nendmodule\n";
        let f = LspBackend::compute_folding_ranges(src);
        assert!(f.contains(&(0, 1)), "{f:?}");
        assert!(f.contains(&(2, 3)), "{f:?}");
        // Tunggal tidak dilipat; baris kosong di dalam grup dilewati.
        let single = "import pkg_a::*;\nmodule m;\nendmodule\n";
        assert!(!LspBackend::compute_folding_ranges(single)
            .iter()
            .any(|(s, _)| *s == 0));
        let gap = "import pkg_a::*;\n\nimport pkg_b::*;\nmodule m;\nendmodule\n";
        assert!(LspBackend::compute_folding_ranges(gap).contains(&(0, 2)));
        // Komentar di dalam grup ikut; grup di EOF ter-flush.
        let cmt = "import pkg_a::*;\n// usein\nimport pkg_b::*;\nmodule m;\nendmodule\n";
        assert!(LspBackend::compute_folding_ranges(cmt).contains(&(0, 2)));
        let eof = "module m;\nendmodule\nimport pkg_a::*;\nimport pkg_b::*;\n";
        assert!(LspBackend::compute_folding_ranges(eof).contains(&(2, 3)));
    }

    #[test]
    fn test_workspace_symbol_search() {
        let doc_a = ("file:///a.sv".to_string(), SAMPLE.to_string());
        let doc_b = (
            "file:///b.sv".to_string(),
            "module alu;\n  wire carry;\nendmodule\n".to_string(),
        );
        let docs = vec![doc_a, doc_b];

        // Query "count" → module counter + counter_aux + signal count.
        let hits = LspBackend::search_workspace_symbols(&docs, "count");
        assert!(hits.len() >= 3, "{:?}", hits);
        assert!(hits.iter().all(|h| h.name.to_lowercase().contains("count")));

        // Query case-insensitive.
        let hits2 = LspBackend::search_workspace_symbols(&docs, "ALU");
        assert!(hits2.iter().any(|h| h.name == "alu"));

        // Query kosong → semua simbol (>= jumlah outline kedua dokumen).
        let all = LspBackend::search_workspace_symbols(&docs, "");
        assert!(all.len() > hits.len());

        // Tidak ada match → kosong.
        assert!(LspBackend::search_workspace_symbols(&docs, "zzz").is_empty());
    }

    #[test]
    fn test_workspace_symbol_from_disk_index() {
        // LSP-11 tahap 2: simbol dari file di DISK (belum dibuka editor).
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        std::fs::create_dir_all(root.join("rtl")).unwrap();
        std::fs::write(
            root.join("rtl/counter.sv"),
            "module counter;\n  logic [7:0] count;\nendmodule\n",
        )
        .unwrap();
        std::fs::write(
            root.join("alu.v"),
            "module alu;\n  wire carry;\nendmodule\n",
        )
        .unwrap();
        // File non-sumber & direktori ter-skip tidak boleh ikut.
        std::fs::write(root.join("notes.txt"), "module ghost; endmodule\n").unwrap();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join(".git/ghost.sv"), "module ghost; endmodule\n").unwrap();

        let files = workspace_index::collect_source_files(
            root,
            workspace_index::MAX_INDEX_FILES,
            workspace_index::MAX_INDEX_DEPTH,
        );
        assert_eq!(files.len(), 2, "{files:?}");

        // Bangun dokumen disk seperti handler (uri file:// + isi file).
        let disk: Vec<(String, String)> = files
            .iter()
            .map(|p| {
                let uri = Url::from_file_path(p).expect("uri").as_str().to_string();
                let text = std::fs::read_to_string(p).expect("baca");
                (uri, text)
            })
            .collect();
        let docs = workspace_index::merge_docs(&[], &disk);
        assert_eq!(docs.len(), 2);

        let hits = LspBackend::search_workspace_symbols(&docs, "counter");
        assert!(hits.iter().any(|h| h.name == "counter"), "{hits:?}");
        // Simbol dari file .v di direktori lain juga ditemukan.
        let hits = LspBackend::search_workspace_symbols(&docs, "alu");
        assert!(hits.iter().any(|h| h.name == "alu"), "{hits:?}");
        // Dokumen terbuka menang atas disk utk uri yang sama.
        let open = vec![(
            docs[0].0.clone(),
            "module dari_editor;\nendmodule\n".to_string(),
        )];
        let merged = workspace_index::merge_docs(&open, &docs);
        let hits = LspBackend::search_workspace_symbols(&merged, "dari_editor");
        assert_eq!(hits.len(), 1, "{hits:?}");
        let hits = LspBackend::search_workspace_symbols(&merged, "ghost");
        assert!(
            hits.is_empty(),
            "file .git/txt tidak boleh terindeks: {hits:?}"
        );
    }

    #[test]
    fn selection_range_line_end_uses_character_column() {
        // "// café" = 7 karakter (8 byte). Akhir range baris harus 7.
        let sr = compute_selection_range("// café\n", 0, 4);
        // Spec LSP: top-level = range terkecil (kata), parent = lebih besar.
        assert_eq!(sr.range.start.character, 3, "top-level harus kata (caf)");
        let line_range = sr.parent.as_ref().expect("range baris");
        assert_eq!(
            line_range.range.end.character, 7,
            "akhir baris = jumlah karakter, bukan byte"
        );
        assert!(
            sr.parent.as_ref().and_then(|p| p.parent.as_ref()).is_some(),
            "scope harus jadi parent terluar"
        );
    }

    #[test]
    fn selection_range_uses_utf16_columns_on_non_bmp_line() {
        // LSP-29: "😀 abc" — emoji 2 unit UTF-16. Kursor di emoji (tanpa
        // identifier) → fallback selebar karakter (2), bukan 1.
        let sr = compute_selection_range("😀 abc\n", 0, 0);
        assert_eq!(
            (sr.range.start.character, sr.range.end.character),
            (0, 2),
            "fallback harus melebar selebar emoji"
        );
        let line_range = sr.parent.as_ref().expect("range baris");
        assert_eq!(
            line_range.range.end.character, 6,
            "akhir baris = 2 + 1 + 3 unit UTF-16"
        );
    }

    #[test]
    fn selection_range_at_eof_after_trailing_newline_does_not_panic() {
        // "module m;\nendmodule\n" → lines() = 2 baris; posisi (2,0) sah
        // (Expand Selection di ujung file).
        let sr = compute_selection_range("module m;\nendmodule\n", 2, 0);
        assert!(sr.parent.is_some());
    }

    #[test]
    fn word_at_position_uses_character_column_on_multibyte_line() {
        // "éclk": kolom karakter 1 (= awal "clk") = byte 2. Tanpa konversi,
        // kolom 1 jatuh di tengah é → tidak ada kata.
        let (word, _, _) = LspBackend::word_at_position("éclk", 1).expect("kata harus ada");
        assert_eq!(word, "clk");
    }

    #[test]
    fn test_completions() {
        // Prefix "cou" → counter + counter_aux (simbol), bukan keyword.
        let use_line = line_of("counter_aux aux");
        let comps = LspBackend::compute_completions(SAMPLE, use_line, 7);
        let names: Vec<&str> = comps.iter().map(|(n, _)| n.as_str()).collect();
        assert!(names.contains(&"counter"), "{:?}", names);
        assert!(names.contains(&"counter_aux"), "{:?}", names);

        // Prefix "en" di dalam module → signal enable + keyword end/endcase.
        let en_line = line_of("reg enable;");
        let comps2 = LspBackend::compute_completions(SAMPLE, en_line, 10);
        let names2: Vec<&str> = comps2.iter().map(|(n, _)| n.as_str()).collect();
        assert!(names2.contains(&"enable"), "{:?}", names2);
        assert!(names2.contains(&"end"), "{:?}", names2);
        assert!(names2.contains(&"endcase"), "{:?}", names2);

        // Kind benar: enable VARIABLE, end KEYWORD.
        for (n, k) in &comps2 {
            if n == "enable" {
                assert_eq!(*k, DocSymbol::KIND_VARIABLE);
            }
            if n == "end" {
                assert_eq!(*k, DocSymbol::KIND_KEYWORD);
            }
        }

        // Prefix kosong (kursor setelah spasi) → tidak ada kandidat (MVP).
        assert!(LspBackend::compute_completions(SAMPLE, 7, 0).is_empty());
    }

    #[test]
    fn test_snippet_for_keyword() {
        let s = LspBackend::snippet_for_keyword("module").expect("module punya snippet");
        assert!(s.contains("endmodule"), "{s}");
        assert!(s.contains("$1"), "{s}");
        assert!(LspBackend::snippet_for_keyword("always_ff")
            .unwrap()
            .contains("posedge"));
        assert!(LspBackend::snippet_for_keyword("endmodule").is_none());
        assert!(LspBackend::snippet_for_keyword("counter").is_none());
    }

    #[test]
    fn test_completion_context_rank() {
        // Deteksi konteks baris.
        assert_eq!(LspBackend::completion_context("input l"), "port");
        assert_eq!(LspBackend::completion_context("  output logic o"), "port");
        assert_eq!(LspBackend::completion_context("#(parameter l"), "param");
        assert_eq!(LspBackend::completion_context("  logic clk;"), "code");
        assert_eq!(LspBackend::completion_context("INPUT l"), "port");
        assert_eq!(LspBackend::completion_context("inputs x;"), "code");
        // Prefix "l": port → tipe dulu (logic), code → alfabet (localparam).
        // Catatan: outline juga menemukan simbol parsial "l" (rank 0) —
        // assert ranking relatif antar keyword, bukan posisi absolut.
        let port_src = "module m;\ninput l";
        let pc = LspBackend::compute_completions(port_src, 1, 7);
        let names: Vec<&str> = pc.iter().map(|(n, _)| n.as_str()).collect();
        assert!(names.contains(&"logic"), "{names:?}");
        let (li, pi) = (
            names.iter().position(|n| *n == "logic").unwrap(),
            names.iter().position(|n| *n == "localparam").unwrap(),
        );
        assert!(li < pi, "port: logic sebelum localparam: {names:?}");
        let code_src = "module m;\n  l";
        let cc = LspBackend::compute_completions(code_src, 1, 3);
        let cnames: Vec<&str> = cc.iter().map(|(n, _)| n.as_str()).collect();
        let (cli, cpi) = (
            cnames.iter().position(|n| *n == "logic").unwrap(),
            cnames.iter().position(|n| *n == "localparam").unwrap(),
        );
        assert!(
            cpi < cli,
            "code: alfabet localparam sebelum logic: {cnames:?}"
        );
    }

    #[test]
    fn test_semantic_tokens() {
        let src = "module counter;\n  logic clk;\n  assign a = b;\nendmodule\n";
        let toks = LspBackend::compute_semantic_tokens(src);
        assert!(!toks.is_empty());
        // Ada token module (type=0) di line 0.
        assert!(
            toks.iter().any(|t| t.delta_line == 0 && t.token_type == 0),
            "module keyword: {:?}",
            toks
        );
        // Ada token variable (type=5) untuk `clk`.
        assert!(
            toks.iter().any(|t| t.token_type == 5),
            "variable: {:?}",
            toks
        );
        // Ada token keyword (type=7) untuk endmodule.
        assert!(
            toks.iter().any(|t| t.token_type == 7),
            "keyword: {:?}",
            toks
        );
    }

    #[test]
    fn test_semantic_tokens_modifiers() {
        // LSP-07 tahap 2d: definisi bawa declaration; parameter juga
        // readonly; keyword 0.
        let src = "module counter #(parameter WIDTH = 8);\n  logic clk;\nendmodule\n";
        let toks = LspBackend::compute_semantic_tokens(src);
        assert!(
            toks.iter().any(|t| t.token_modifiers_bitset
                == LspBackend::MOD_DECLARATION | LspBackend::MOD_READONLY
                && t.token_type == 6),
            "{toks:?}"
        );
        assert!(
            toks.iter()
                .any(|t| t.token_modifiers_bitset == LspBackend::MOD_DECLARATION
                    && t.token_type == 5),
            "{toks:?}"
        );
        assert!(
            toks.iter()
                .any(|t| t.token_modifiers_bitset == 0 && t.token_type == 7),
            "{toks:?}"
        );
    }

    #[test]
    fn test_semantic_tokens_range() {
        let src = "module counter;\n  logic clk;\n  assign a = b;\nendmodule\n";
        let full = LspBackend::compute_semantic_tokens(src);
        // Range baris 0..0 = subset tak-kosong dari full, tanpa token baris 3.
        let r0 = LspBackend::semantic_tokens_in_range(src, 0, 0);
        assert!(
            !r0.is_empty() && r0.len() < full.len(),
            "{r0:?} vs {full:?}"
        );
        assert!(r0.iter().any(|t| t.delta_line == 0 && t.token_type == 0));
        // Delta rebase: token pertama range selalu delta_line 0.
        assert_eq!(r0[0].delta_line, 0);
        // Range terbalik / di luar dokumen → kosong.
        assert!(LspBackend::semantic_tokens_in_range(src, 2, 1).is_empty());
        assert!(LspBackend::semantic_tokens_in_range(src, 9, 12).is_empty());
        // Range non-nol: decode delta → absolut tetap dalam [1,1].
        let r1 = LspBackend::semantic_tokens_in_range(src, 1, 1);
        assert!(!r1.is_empty(), "{r1:?}");
        let mut line = 0u32;
        for t in &r1 {
            line += t.delta_line;
            assert_eq!(line, 1, "{r1:?}");
        }
    }

    #[test]
    fn test_semantic_tokens_delta() {
        // LSP-07 tahap 2c: diff token identik/sisip/tengah.
        let tok = |dl: u32, ds: u32| SemanticToken {
            delta_line: dl,
            delta_start: ds,
            length: 3,
            token_type: 5,
            token_modifiers_bitset: 0,
        };
        let a = vec![tok(0, 0), tok(1, 0), tok(1, 4)];
        // Identik → tanpa edit.
        assert!(LspBackend::semantic_tokens_delta(&a, &a).is_empty());
        // Sisip 1 di tengah → 1 edit {start 1, delete 0, data 1}.
        let mut b = a.clone();
        b.insert(1, tok(9, 9));
        let e = LspBackend::semantic_tokens_delta(&a, &b);
        assert_eq!(e.len(), 1);
        assert_eq!((e[0].start, e[0].delete_count), (1, 0));
        assert_eq!(e[0].data.as_ref().unwrap().len(), 1);
        // Hapus tengah → delete 1 tanpa data.
        let e2 = LspBackend::semantic_tokens_delta(&b, &a);
        assert_eq!(e2.len(), 1);
        assert_eq!((e2[0].start, e2[0].delete_count), (1, 1));
        // Terapkan edit ke prev → sama dengan next (roundtrip).
        let mut applied = a.clone();
        let (s, d) = (e[0].start as usize, e[0].delete_count as usize);
        applied.splice(s..s + d, e[0].data.clone().unwrap());
        assert_eq!(applied, b);
        // Kosong → kosong.
        assert!(LspBackend::semantic_tokens_delta(&[], &[]).is_empty());
        // Replace total → 1 edit hapus semua + data penuh.
        let e3 = LspBackend::semantic_tokens_delta(&a, &[tok(7, 7)]);
        assert_eq!((e3[0].start, e3[0].delete_count), (0, 3));
        assert_eq!(e3[0].data.as_ref().unwrap().len(), 1);
        // Overlap suffix [A,A]→[A]: prefix 1, hapus 1, tanpa data.
        let dup = vec![tok(0, 0), tok(0, 0)];
        let e4 = LspBackend::semantic_tokens_delta(&dup, &[tok(0, 0)]);
        assert_eq!((e4[0].start, e4[0].delete_count), (1, 1));
        assert!(e4[0].data.as_ref().unwrap().is_empty());
        // Kosong → isi: insert di 0.
        let e5 = LspBackend::semantic_tokens_delta(&[], &a);
        assert_eq!((e5[0].start, e5[0].delete_count), (0, 0));
        assert_eq!(e5[0].data.as_ref().unwrap().len(), 3);
        // Roundtrip delete: terapkan e2 ke b → a.
        let mut back = b.clone();
        let (s2, d2) = (e2[0].start as usize, e2[0].delete_count as usize);
        back.splice(s2..s2 + d2, e2[0].data.clone().unwrap());
        assert_eq!(back, a);
    }

    #[test]
    fn test_find_definition_not_found() {
        // Identifier tanpa definisi (rst_n hanya ada di decl+usage... pakai
        // nama yang benar-benar tak ada).
        assert!(LspBackend::find_definition(SAMPLE, 0, 0).is_none()); // "module" bukan ident target? word="module" → def module <word>? tidak match
        assert!(LspBackend::find_definition("module m;\nendmodule\n", 1, 2).is_none());
        // Baris di luar dokumen.
        assert!(LspBackend::find_definition(SAMPLE, 999, 0).is_none());
    }

    #[test]
    fn test_selection_range() {
        let src = "module m;\n  logic a;\nendmodule\n";
        let range = compute_selection_range(src, 1, 5);
        // Spec LSP: top-level = range TERKECIL (kata), lalu baris, lalu scope.
        let word = &range.range;
        assert_eq!(
            (word.start.line, word.start.character),
            (1, 2),
            "top-level harus kata logic: {word:?}"
        );
        let line = range.parent.as_ref().expect("range baris");
        assert_eq!(
            (line.range.start.line, line.range.start.character),
            (1, 0),
            "parent kedua = seluruh baris"
        );
        let scope = line.parent.as_ref().expect("range scope");
        assert_eq!(
            (scope.range.start.line, scope.range.start.character),
            (0, 0),
            "parent terluar = scope module"
        );
        assert!(scope.parent.is_none(), "scope harus parent terakhir");
    }

    #[test]
    fn test_document_colors() {
        let src = "module m;\n  parameter COLOR = #FF0000;\nendmodule\n";
        let colors = compute_document_colors(src);
        assert_eq!(colors.len(), 1, "one color: {:?}", colors);
        assert!(colors[0].range.start.line == 1, "color on line 1");
    }

    #[test]
    fn test_linked_editing_range() {
        // When cursor is on 'counter', all occurrences should be linked.
        let src = "module counter #(parameter WIDTH = 8) (
    input logic clk,
    output counter_aux aux
);
endmodule
";
        // Manually find all word occurrences (simulating the handler logic).
        let word = "counter";
        let mut ranges = Vec::new();
        for (line_idx, line) in src.lines().enumerate() {
            let mut offset = 0;
            while let Some(pos) = line[offset..].find(word) {
                let abs_pos = offset + pos;
                let is_ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
                let before_ok = abs_pos == 0 || !is_ident(line.as_bytes()[abs_pos - 1]);
                let after_ok = abs_pos + word.len() >= line.len()
                    || !is_ident(line.as_bytes()[abs_pos + word.len()]);
                if before_ok && after_ok {
                    ranges.push((line_idx, abs_pos));
                }
                offset = abs_pos + 1;
            }
        }
        // LSP-28: bandingkan dengan implementasi PRODUKSI (bukan hanya salinan
        // algoritma) — regresi kolom di word_occurrence_ranges ikut tertangkap.
        let prod = LspBackend::word_occurrence_ranges(src, "counter");
        assert_eq!(prod.len(), 1, "hanya counter mandiri: {:?}", prod);
        assert_eq!(prod[0].start, Position::new(0, 7));
        assert_eq!(prod[0].end, Position::new(0, 14));
        assert_eq!(ranges.len(), prod.len(), "salinan test vs produksi");
    }

    #[test]
    fn test_document_colors_no_match() {
        let src = "module m;\n  parameter x = 1;\nendmodule\n";
        let colors = compute_document_colors(src);
        assert!(colors.is_empty(), "no colors: {:?}", colors);
    }

    #[test]
    fn test_incremental_text_change() {
        // Insert: add "abc" at position (0, 5) in "0123456789"
        let mut text = "0123456789".to_string();
        apply_text_change(
            &mut text,
            Range::new(Position::new(0, 5), Position::new(0, 5)),
            "abc",
        );
        assert_eq!(text, "01234abc56789");

        // Replace: replace range (0,2)..(0,5) with "X"
        let mut text2 = "0123456789".to_string();
        apply_text_change(
            &mut text2,
            Range::new(Position::new(0, 2), Position::new(0, 5)),
            "X",
        );
        assert_eq!(text2, "01X56789");

        // Delete: replace range with empty
        let mut text3 = "0123456789".to_string();
        apply_text_change(
            &mut text3,
            Range::new(Position::new(0, 0), Position::new(0, 5)),
            "",
        );
        assert_eq!(text3, "56789");
    }

    #[test]
    fn test_position_to_offset() {
        let text = "hello
world";
        assert_eq!(position_to_offset(text, Position::new(0, 0)), 0);
        assert_eq!(position_to_offset(text, Position::new(0, 5)), 5);
        assert_eq!(position_to_offset(text, Position::new(1, 0)), 6);
        assert_eq!(position_to_offset(text, Position::new(1, 3)), 9);
    }

    #[test]
    fn position_to_offset_uses_character_columns() {
        // "aé b": a=byte 0, é=byte 1..3, spasi=byte 3, b=byte 4.
        let text = "aé b";
        assert_eq!(position_to_offset(text, Position::new(0, 1)), 1);
        assert_eq!(position_to_offset(text, Position::new(0, 2)), 3);
        assert_eq!(position_to_offset(text, Position::new(0, 3)), 4);
        // Lewat akhir baris -> clamp ke panjang byte.
        assert_eq!(position_to_offset(text, Position::new(0, 99)), 5);
    }

    #[test]
    fn position_to_offset_handles_crlf() {
        // Basis baris: "a\r\n" + "b\r\n" = 6 byte (str::lines() akan
        // membuang '\r' sehingga rumus len+1 menghasilkan 4).
        let text = "a\r\nb\r\né\r\nc";
        assert_eq!(position_to_offset(text, Position::new(0, 1)), 1);
        assert_eq!(position_to_offset(text, Position::new(1, 0)), 3);
        assert_eq!(position_to_offset(text, Position::new(2, 0)), 6);
        assert_eq!(position_to_offset(text, Position::new(3, 0)), 10);
        // Kolom setelah karakter multi-byte pada baris CRLF.
        assert_eq!(position_to_offset(text, Position::new(2, 1)), 8);
        // Baris di luar jangkauan -> akhir teks.
        assert_eq!(position_to_offset(text, Position::new(99, 0)), text.len());
    }

    #[test]
    fn apply_text_change_crlf_does_not_panic() {
        // Baris 3 kolom 0: rumus len+1 memberi offset 7, tepat di tengah é
        // (byte 6..8) -> replace_range panic.
        let mut text = "a\r\nb\r\né\r\nc".to_string();
        apply_text_change(
            &mut text,
            Range::new(Position::new(3, 0), Position::new(3, 1)),
            "C",
        );
        assert_eq!(text, "a\r\nb\r\né\r\nC");
    }

    #[test]
    fn semantic_tokens_use_character_columns() {
        // "if" setelah string ber-UTF-8: kolom karakter 17 (byte 18).
        let src = "module m;\ninitial x = \"é\"; if (a) b = 1;\nendmodule\n";
        let raw = LspBackend::semantic_raw_tokens(src);
        assert!(
            raw.iter()
                .any(|(l, c, len, t, _)| *l == 1 && *c == 17 && *len == 2 && *t == 7),
            "token keyword harus kolom karakter: {:?}",
            raw
        );
    }

    #[test]
    fn semantic_tokens_use_name_column_for_container() {
        // Token modul harus mulai di nama (7), bukan keyword (0).
        let raw = LspBackend::semantic_raw_tokens("module top;\nendmodule\n");
        assert!(
            raw.iter()
                .any(|(l, c, len, t, _)| *l == 0 && *c == 7 && *len == 3 && *t == 0),
            "token modul harus mulai di nama: {:?}",
            raw
        );
    }

    #[test]
    fn document_symbol_selection_range_uses_name_column() {
        // Container: selection_range = nama (7..10), bukan keyword (0..3).
        let src = "module top;\nendmodule\n";
        let lsp = LspBackend::document_symbols(src)[0].to_lsp(&src.lines().collect::<Vec<_>>());
        assert_eq!(lsp.selection_range.start.character, 7);
        assert_eq!(lsp.selection_range.end.character, 10);

        // Deklarator setelah karakter UTF-8: kolom karakter 14 (byte 15).
        let src2 = "module m;\nlogic /* é */ x;\nendmodule\n";
        let syms = LspBackend::document_symbols(src2);
        let child = syms[0].children.iter().find(|c| c.name == "x").unwrap();
        let lsp2 = child.to_lsp(&src2.lines().collect::<Vec<_>>());
        assert_eq!(lsp2.selection_range.start.character, 14);
        assert_eq!(lsp2.selection_range.end.character, 15);
    }

    #[test]
    fn code_lens_range_uses_name_column() {
        use lsp_types::Url;
        let uri = Url::parse("file:///test.sv").unwrap();
        let lenses = LspBackend::compute_code_lens("module top;\nendmodule\n", &uri);
        assert_eq!(lenses.len(), 1);
        assert_eq!(lenses[0].range.start.character, 7);
        assert_eq!(lenses[0].range.end.character, 10);
    }

    #[test]
    fn code_lens_function_range_uses_name_column() {
        use lsp_types::Url;
        let uri = Url::parse("file:///t.sv").unwrap();
        // "test_a" mulai kolom karakter 23 (byte 24) pada baris function.
        // Komentar UTF-8 sebelum nama membuat kolom byte ≠ karakter; satu
        // pemanggilan agar lens "N references" ikut muncul (ref_count > 0).
        let src = "module m;\n  function int /* é */ test_a();\n  endfunction\n  initial x = test_a();\nendmodule\n";
        let lenses = LspBackend::compute_code_lens(src, &uri);
        let run = lenses
            .iter()
            .find(|l| {
                l.command
                    .as_ref()
                    .is_some_and(|c| c.title.contains("Run test"))
            })
            .expect("lens Run test");
        assert_eq!(run.range.start.character, 23);
        assert_eq!(run.range.end.character, 29);
        let refs = lenses
            .iter()
            .find(|l| {
                l.command
                    .as_ref()
                    .is_some_and(|c| c.title.contains("reference"))
            })
            .expect("lens reference");
        assert_eq!(refs.range.start.character, 23);
        assert_eq!(refs.range.end.character, 29);
    }

    #[test]
    fn hierarchy_items_use_character_columns() {
        use lsp_types::Url;
        let uri = Url::parse("file:///t.sv").unwrap();
        // name_col byte 15 (é 2 byte) → kolom karakter 14.
        let sym = DocSymbol {
            name: "A".to_string(),
            kind: DocSymbol::KIND_CLASS,
            line: 0,
            col: 0,
            children: Vec::new(),
            base: None,
            name_col: 15,
        };
        let src = "/* é */ class A;";
        let items = LspBackend::hierarchy_items(&uri, src, &[sym], &["A".to_string()]);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].selection_range.start.character, 14);
        assert_eq!(items[0].selection_range.end.character, 15);
    }

    #[test]
    fn workspace_symbol_range_uses_name_column() {
        let docs = vec![(
            "file:///a.sv".to_string(),
            "module top;\nendmodule\n".to_string(),
        )];
        let hits = LspBackend::search_workspace_symbols(&docs, "top");
        let hit = hits.iter().find(|h| h.name == "top").unwrap();
        let lines: Vec<&str> = docs[0].1.lines().collect();
        let r = LspBackend::ws_symbol_range(&lines, hit);
        assert_eq!((r.start.character, r.end.character), (7, 10));

        // Multibyte sebelum nama: kolom karakter 14 (byte 15).
        let docs2 = vec![(
            "file:///b.sv".to_string(),
            "module m;\nlogic /* é */ x;\nendmodule\n".to_string(),
        )];
        let hits2 = LspBackend::search_workspace_symbols(&docs2, "x");
        let hit2 = hits2.iter().find(|h| h.name == "x").unwrap();
        let lines2: Vec<&str> = docs2[0].1.lines().collect();
        let r2 = LspBackend::ws_symbol_range(&lines2, hit2);
        assert_eq!((r2.start.character, r2.end.character), (14, 15));
    }

    #[test]
    fn find_word_col_uses_character_columns() {
        let line = "x = \"é\"; clk = 1;";
        assert_eq!(LspBackend::find_word_col(line, "clk"), Some(9));
        assert_eq!(LspBackend::find_word_col("clk", "clk"), Some(0));
        assert_eq!(LspBackend::find_word_col("abc", "z"), None);
    }

    #[test]
    fn word_occurrence_ranges_use_utf16_columns() {
        let text = "x = \"é\"; clk = 1;\nclk2 clk\n";
        let ranges = LspBackend::word_occurrence_ranges(text, "clk");
        assert_eq!(ranges.len(), 2, "{:?}", ranges);
        assert_eq!(
            (ranges[0].start.character, ranges[0].end.character),
            (9, 12)
        );
        assert_eq!((ranges[1].start.character, ranges[1].end.character), (5, 8));

        // LSP-29: emoji (2 unit UTF-16) menggeser kolom dari 9 ke 10.
        let emo = "x = \"😀\"; clk = 1;\n";
        let er = LspBackend::word_occurrence_ranges(emo, "clk");
        assert_eq!(er.len(), 1, "{:?}", er);
        assert_eq!(
            (er[0].start.character, er[0].end.character),
            (10, 13),
            "kolom wajib UTF-16"
        );
    }

    #[test]
    fn signature_context_uses_utf16_columns() {
        let line = "x = \"é\"; foo(a, b)";
        let open = line.find("(a").unwrap();
        let c = line[..open].chars().count() as u32 + 1;
        assert_eq!(
            LspBackend::signature_context(line, c),
            Some(("foo".to_string(), 0))
        );
        let comma = line.find(", b").unwrap();
        let c2 = line[..comma].chars().count() as u32 + 2;
        assert_eq!(
            LspBackend::signature_context(line, c2),
            Some(("foo".to_string(), 1))
        );

        // LSP-29: emoji di argumen pertama. Catatan kejujuran: active_param
        // TIDAK berubah antara kolom karakter dan UTF-16 (pemindaian mundur
        // monotonik), jadi kasus ini bukan discriminator char vs UTF-16 — ia
        // menjaga kolom BYTE tidak dipakai langsung (byte 14 = koma → 0).
        let emo = "x = foo(\"😀\", b)";
        let b = utf16_col(emo, "b)");
        assert_eq!(
            LspBackend::signature_context(emo, b),
            Some(("foo".to_string(), 1))
        );
    }

    #[test]
    fn apply_text_change_reversed_range_is_ignored() {
        // start > end: guard menolak edit (dokumen tidak berubah, tanpa panic).
        let mut text = "abc".to_string();
        apply_text_change(
            &mut text,
            Range::new(Position::new(0, 2), Position::new(0, 1)),
            "X",
        );
        assert_eq!(text, "abc");
    }

    #[test]
    fn apply_text_change_multibyte_range_uses_character_columns() {
        // Mengganti karakter é (kolom 1..2). Memakai kolom sebagai offset byte
        // jatuh di tengah é -> replace_range panic.
        let mut text = "aé b\n".to_string();
        apply_text_change(
            &mut text,
            Range::new(Position::new(0, 1), Position::new(0, 2)),
            "e",
        );
        assert_eq!(text, "ae b\n");

        // Baris kedua: offset dasar memakai panjang BYTE baris pertama.
        let mut text2 = "é\nab".to_string();
        apply_text_change(
            &mut text2,
            Range::new(Position::new(1, 1), Position::new(1, 2)),
            "X",
        );
        assert_eq!(text2, "é\naX");
    }

    #[test]
    fn document_colors_use_character_columns_and_ignore_multibyte() {
        // '#' berada setelah string ber-UTF-8: kolom karakter 11, byte 12.
        let src = "module m;\n  x = \"é\"; #FF0000;\nendmodule\n";
        let colors = compute_document_colors(src);
        assert_eq!(colors.len(), 1, "satu warna: {:?}", colors);
        assert_eq!(colors[0].range.start, Position::new(1, 11));
        assert_eq!(colors[0].range.end, Position::new(1, 18));

        // é di tengah kandidat heksadesimal: dulu panic (byte index 7 di tengah
        // é), sekarang diabaikan karena bukan hexdigit.
        assert!(compute_document_colors("x = #abcdeé;\n").is_empty());
    }

    #[test]
    fn test_code_lens() {
        use lsp_types::Url;
        let uri = Url::parse("file:///test.sv").unwrap();
        let src = "module counter;\n  function test_add(input int a, input int b);\n    return a + b;\n  endfunction\nendmodule\n";
        let lenses = LspBackend::compute_code_lens(src, &uri);
        // Module counter → 1 lens
        assert!(
            lenses
                .iter()
                .any(|l| l.command.as_ref().is_some_and(|c| c.title.contains("test"))),
            "module lens: {:?}",
            lenses
                .iter()
                .map(|l| l.command.as_ref().map(|c| c.title.as_str()))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn test_inlay_hints_improved() {
        let src = "module m(
    input logic clk,
    input [7:0] data_in,
    output logic [3:0] state
);
    logic [7:0] cnt;
    reg enable;
    function int add(input int a, input int b);
        return a + b;
    endfunction
endmodule
";
        let hints = LspBackend::compute_inlay_hints(src, None);
        // Should have type hints for ports, signals, and function return type.
        assert!(!hints.is_empty(), "hints: {:?}", hints);
        // Check that at least one hint contains a type keyword.
        let has_logic = hints.iter().any(|h| match &h.label {
            lsp_types::InlayHintLabel::String(s) => s.contains("logic"),
            _ => false,
        });
        assert!(has_logic, "should have logic type hint");
        // Check function return type hint.
        let has_int = hints.iter().any(|h| match &h.label {
            lsp_types::InlayHintLabel::String(s) => s.contains(": int"),
            _ => false,
        });
        assert!(
            has_int,
            "should have function return type hint: {:?}",
            hints
        );
    }

    #[test]
    fn test_count_word_occurrences() {
        assert_eq!(count_word_occurrences("foo bar foo", "foo"), 2);
        assert_eq!(count_word_occurrences("foobar foo", "foo"), 1);
        assert_eq!(count_word_occurrences("foo", "bar"), 0);
        assert_eq!(count_word_occurrences("", "foo"), 0);
        // Word boundary: "counter" should NOT match "counter_aux".
        assert_eq!(count_word_occurrences("counter counter_aux", "counter"), 1);
    }

    // LSP-21: test run code lens for individual test functions
    #[test]
    fn test_code_lens_test_run() {
        use lsp_types::Url;
        let uri = Url::parse("file:///test.sv").unwrap();
        let src = "module counter;\n  function test_add(input int a, input int b);\n    return a + b;\n  endfunction\n  function not_a_test(input int x);\n    return x;\n  endfunction\nendmodule\n";
        let lenses = LspBackend::compute_code_lens(src, &uri);
        // Module counter -> test count lens
        assert!(
            lenses
                .iter()
                .any(|l| l.command.as_ref().is_some_and(|c| c.title.contains("test"))),
            "module lens: {:?}",
            lenses
                .iter()
                .map(|l| l.command.as_ref().map(|c| c.title.as_str()))
                .collect::<Vec<_>>()
        );
        // test_add -> 'Run test' lens (LSP-21)
        assert!(
            lenses
                .iter()
                .any(|l| l.command.as_ref().is_some_and(
                    |c| c.command.contains("runTest") && c.command.contains("test_add")
                )),
            "test_add should have runTest lens: {:?}",
            lenses
                .iter()
                .map(|l| l.command.as_ref().map(|c| (&c.title, &c.command)))
                .collect::<Vec<_>>()
        );
        // not_a_test -> NO runTest lens
        assert!(
            !lenses.iter().any(|l| l
                .command
                .as_ref()
                .is_some_and(|c| c.command.contains("not_a_test"))),
            "not_a_test should NOT have runTest lens"
        );
    }

    // LSP-13: call hierarchy tests (using sync compute_call_hierarchy)
    #[test]
    fn test_call_hierarchy_declarations_and_calls() {
        let src = "module m;
  function int helper(input int x);
    return x + 1;
  endfunction
  function int main(input int a);
    return helper(a);
  endfunction
endmodule
";
        let (incoming, outgoing) = LspBackend::compute_call_hierarchy(src, "any");
        // outgoing = declarations found (helper, main)
        assert_eq!(
            outgoing.len(),
            2,
            "should find 2 declarations: {:?}",
            outgoing.iter().map(|i| i.name.as_str()).collect::<Vec<_>>()
        );
        // incoming = call sites (helper(a) call found)
        assert!(
            !incoming.is_empty(),
            "should find call sites: {:?}",
            incoming
        );
    }

    #[test]
    fn test_call_hierarchy_no_calls() {
        let src = "module m;
  function int plain(input int x);
    return x;
  endfunction
endmodule
";
        let (_incoming, outgoing) = LspBackend::compute_call_hierarchy(src, "plain");
        // No call sites (return x doesn't have function call)
        assert_eq!(outgoing.len(), 1, "should find 1 declaration");
    }

    #[test]
    fn test_format_source() {
        // Simple module — tokenized and re-joined with spaces.
        let src = "module counter(input logic clk, output logic [7:0] cnt);\nendmodule\n";
        let formatted = LspBackend::format_source(src, 4);
        // Must contain key tokens.
        assert!(formatted.contains("module"), "has module: {}", formatted);
        assert!(
            formatted.contains("endmodule"),
            "has endmodule: {}",
            formatted
        );
        assert!(formatted.contains("input"), "has input: {}", formatted);
        assert!(formatted.contains("logic"), "has logic: {}", formatted);
        assert!(formatted.contains("output"), "has output: {}", formatted);
    }

    #[test]
    fn test_format_source_indent_dedent() {
        // Module body indented, endmodule dedented.
        let src = "module m;\n  logic a;\nendmodule\n";
        let formatted = LspBackend::format_source(src, 4);
        let lines: Vec<&str> = formatted.lines().collect();
        // First line (module) — no indent.
        assert!(lines[0].starts_with("module"), "first: {}", lines[0]);
        // Last line (endmodule) — no indent (dedented).
        assert!(
            lines.last().unwrap().starts_with("endmodule"),
            "last: {}",
            lines.last().unwrap()
        );
    }

    #[test]
    fn test_format_source_empty() {
        // Empty source → empty output.
        let formatted = LspBackend::format_source("", 4);
        assert!(
            formatted.is_empty() || formatted.trim().is_empty(),
            "empty in: '{}', out: '{}'",
            "",
            formatted
        );
    }

    #[test]
    fn test_completion_detail() {
        use lsp_types::{CompletionItemKind, InsertTextFormat};
        for (kind, want) in [
            (CompletionItemKind::MODULE, "module"),
            (CompletionItemKind::FUNCTION, "function"),
            (CompletionItemKind::CLASS, "class"),
            (CompletionItemKind::INTERFACE, "interface"),
            (CompletionItemKind::KEYWORD, "keyword"),
            (CompletionItemKind::VARIABLE, "signal"),
            (CompletionItemKind::CONSTANT, "parameter"),
        ] {
            assert_eq!(
                LspBackend::completion_detail(kind, false).as_deref(),
                Some(want),
                "{kind:?}"
            );
        }
        assert_eq!(
            LspBackend::completion_detail(CompletionItemKind::KEYWORD, true).as_deref(),
            Some("keyword · snippet")
        );
        assert!(LspBackend::completion_detail(CompletionItemKind::TEXT, false).is_none());
        // Fallback resolve: kosong terisi, ada dipertahankan, tanpa kind tetap None.
        assert_eq!(
            LspBackend::resolve_detail(None, Some(CompletionItemKind::MODULE), None).as_deref(),
            Some("module")
        );
        assert_eq!(
            LspBackend::resolve_detail(Some("keep".into()), Some(CompletionItemKind::MODULE), None)
                .as_deref(),
            Some("keep")
        );
        assert!(LspBackend::resolve_detail(None, None, None).is_none());
        assert_eq!(
            LspBackend::resolve_detail(
                None,
                Some(CompletionItemKind::KEYWORD),
                Some(InsertTextFormat::SNIPPET)
            )
            .as_deref(),
            Some("keyword · snippet")
        );
    }

    #[test]
    fn test_completion_resolve() {
        use lsp_types::{CompletionItem, CompletionItemKind};
        let item = CompletionItem {
            label: "counter".to_string(),
            kind: Some(CompletionItemKind::MODULE),
            ..Default::default()
        };
        // Simulate resolve by calling the static core logic.
        let doc = match item.kind {
            Some(CompletionItemKind::MODULE) => Some(lsp_types::Documentation::String(format!(
                "SystemVerilog module `{}`",
                item.label
            ))),
            _ => None,
        };
        assert!(doc.is_some(), "module should have documentation");
        if let Some(lsp_types::Documentation::String(s)) = doc {
            assert!(s.contains("counter"));
        }
    }

    #[test]
    fn test_signature_help_find_function() {
        let src = "module m;\n  function int add(input int a, input int b);\n    return a + b;\n  endfunction\nendmodule\n";
        let sig = LspBackend::find_function_signature(src, "add");
        assert!(sig.is_some(), "should find add function");
        let (label, params) = sig.unwrap();
        assert!(label.contains("add"), "label: {}", label);
        assert!(label.contains('(') && label.contains(')'));
        assert!(params.len() == 2, "2 params: {:?}", params);
    }

    #[test]
    fn test_actions_from_diagnostic_missing_semicolon() {
        use lsp_types::Url;
        let uri = Url::parse("file:///test.sv").unwrap();
        let diag = Diagnostic {
            range: Range {
                start: Position::new(2, 5),
                end: Position::new(2, 6),
            },
            severity: Some(DiagnosticSeverity::ERROR),
            source: Some("mivon".to_string()),
            message: "Expected ';'".to_string(),
            ..Default::default()
        };
        let actions = LspBackend::actions_from_diagnostic("", &diag, &uri).unwrap();
        assert_eq!(actions.len(), 1, "one action for missing semicolon");
        if let lsp_types::CodeActionOrCommand::CodeAction(action) = &actions[0] {
            assert!(
                action.title.contains("semicolon"),
                "title: {}",
                action.title
            );
            assert!(action.edit.is_some(), "has edit");
        } else {
            panic!("expected CodeAction");
        }
    }

    #[test]
    fn test_actions_from_diagnostic_missing_endmodule() {
        use lsp_types::Url;
        let uri = Url::parse("file:///test.sv").unwrap();
        let diag = Diagnostic {
            range: Range {
                start: Position::new(5, 0),
                end: Position::new(5, 0),
            },
            severity: Some(DiagnosticSeverity::ERROR),
            source: Some("mivon".to_string()),
            message: "Expected 'endmodule'".to_string(),
            ..Default::default()
        };
        let actions = LspBackend::actions_from_diagnostic("", &diag, &uri).unwrap();
        assert_eq!(actions.len(), 1, "one action for missing endmodule");
        if let lsp_types::CodeActionOrCommand::CodeAction(action) = &actions[0] {
            assert!(
                action.title.contains("endmodule"),
                "title: {}",
                action.title
            );
            assert!(action.edit.is_some(), "has edit");
        } else {
            panic!("expected CodeAction");
        }
    }

    #[test]
    fn test_actions_from_diagnostic_no_match() {
        use lsp_types::Url;
        let uri = Url::parse("file:///test.sv").unwrap();
        let diag = Diagnostic {
            range: Range {
                start: Position::new(0, 0),
                end: Position::new(0, 1),
            },
            severity: Some(DiagnosticSeverity::WARNING),
            source: Some("mivon".to_string()),
            message: "Some unrelated warning".to_string(),
            ..Default::default()
        };
        let actions = LspBackend::actions_from_diagnostic("", &diag, &uri);
        assert!(actions.is_none(), "no actions for unrelated diagnostic");
    }

    #[test]
    fn diagnostics_use_utf16_columns_on_multibyte_line() {
        // LSP-29: kolom lexer = offset BYTE (preprocessor memetakan 1 byte →
        // 1 char). Baris 1: ';' ada di kolom UTF-16 18 (byte 19 karena é 2
        // byte). Baris emoji: ';' kolom UTF-16 19 (byte 22, karakter 18).
        for (line_src, want) in [
            ("  logic x = \"é\" + ;", 18u32),
            ("  logic x = \"😀\" + ;", 19u32),
        ] {
            let src = format!("module m;\n{}\nendmodule\n", line_src);
            let diags = LspBackend::parse_diagnostics(&src);
            let d = diags
                .iter()
                .find(|d| d.message.contains("expected expression"))
                .unwrap_or_else(|| panic!("diagnostic tidak ada untuk {line_src:?}: {diags:?}"));
            assert_eq!(d.range.start.line, 1, "baris diagnostic untuk {line_src:?}");
            assert_eq!(
                d.range.start.character, want,
                "kolom wajib UTF-16 untuk {line_src:?}"
            );
            assert_eq!(d.range.end.character, want + 1);
        }

        // CRLF: posisi sama (source.lines() membuang \r; kolom token tidak
        // terpengaruh).
        let crlf = "module m;\r\n  logic x = \"é\" + ;\r\nendmodule\r\n";
        let d = LspBackend::parse_diagnostics(crlf)
            .into_iter()
            .find(|d| d.message.contains("expected expression"))
            .expect("diagnostic CRLF");
        assert_eq!((d.range.start.line, d.range.start.character), (1, 18));
    }

    #[test]
    fn diagnostics_line_matches_source_with_directives() {
        // PARSER-16: baris direktif kini menyumbang baris kosong, jadi error
        // di baris sumber ke-3 dilaporkan di baris 2 (0-based), bukan 1.
        let src = "\u{60}define W 8\nmodule m;\n  logic x = \"é\" + ;\nendmodule\n";
        let d = LspBackend::parse_diagnostics(src)
            .into_iter()
            .find(|d| d.message.contains("expected expression"))
            .expect("diagnostic harus ada");
        assert_eq!(d.range.start.line, 2, "baris harus sama dengan sumber");
        assert_eq!(d.range.start.character, 18, "kolom UTF-16 pada baris itu");
    }

    #[test]
    fn caret_width_uses_utf16_units() {
        // Lebar caret untuk range diagnostic: emoji 2 unit, ASCII 1.
        assert_eq!(caret_width_utf16("😀abc", 0), 2);
        assert_eq!(caret_width_utf16("abc", 1), 1);
        // Kolom di luar baris / bukan batas karakter → 1 (tidak panic).
        assert_eq!(caret_width_utf16("abc", 99), 1);
        assert_eq!(caret_width_utf16("", 0), 1);
        // Byte di tengah emoji (tidak mungkin dari kolom lexer) → 1.
        assert_eq!(caret_width_utf16("😀abc", 2), 1);
    }

    // NIT-5 (ROUND 240): test harness LspService — jalankan handler rename
    // end-to-end lewat service tower-lsp sungguhan (JSON-RPC dispatch →
    // handler → respons), menutup celah "wiring handler hanya divalidasi
    // manual" (ROUND 194 NIT-5 ditunda).
    //
    // Catatan (review R240): `compute_rename_edits_multi` JUGA memvalidasi
    // new_name, jadi test ini membuktikan WIRING dispatch + kode error
    // (InvalidParams) — bukan semata urutan validasi-sebelum-scan.
    #[tokio::test(flavor = "current_thread")]
    async fn test_lsp_service_rename_invalid_name_errors() {
        use lsp_types::Url;
        use tower::{Service, ServiceExt};
        use tower_lsp::jsonrpc::{ErrorCode, Id, Request};
        use tower_lsp::LspService;

        // Batas waktu: cegah hang bila handler tak pernah resolve
        // (mis. notifikasi memblokir kanal klien). NIT review R240.
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            let (mut service, _socket) = LspService::new(LspBackend::new);

            // 1) initialize — wajib sebelum request lainnya.
            let init = Request::build("initialize")
                .params(serde_json::json!({"capabilities": {}}))
                .id(1)
                .finish();
            let resp = service.ready().await.unwrap().call(init).await.unwrap();
            assert!(resp.is_some(), "initialize harus mengembalikan Response");

            // 2) buka dokumen SV kecil lewat notifikasi didOpen. Path di
            //    tempdir yang dijamin KOSONG agar `document_text` tak
            //    membaca dari disk — membuktikan cache didOpen yang dipakai.
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("nit5_rename.sv");
            let uri = Url::from_file_path(&file).unwrap();
            let text = "module m; reg clk; endmodule\n";
            let did_open = Request::build("textDocument/didOpen")
                .params(serde_json::json!({
                    "textDocument": {
                        "uri": uri,
                        "languageId": "systemverilog",
                        "version": 1,
                        "text": text
                    }
                }))
                .finish();
            let _ = service.ready().await.unwrap().call(did_open).await.unwrap();

            // 3) rename dengan new_name tidak valid ("1bad") -> InvalidParams.
            let rename = Request::build("textDocument/rename")
                .id(2)
                .params(serde_json::json!({
                    "textDocument": {"uri": uri},
                    "position": {"line": 0, "character": 14},
                    "newName": "1bad"
                }))
                .finish();
            let resp = service
                .ready()
                .await
                .unwrap()
                .call(rename)
                .await
                .unwrap()
                .expect("rename harus mengembalikan Response");
            let (id, result) = resp.into_parts();
            assert_eq!(id, Id::from(2i64), "id respons harus sama dgn request");
            match result {
                Err(e) => {
                    assert_eq!(
                        e.code,
                        ErrorCode::InvalidParams,
                        "rename new_name invalid harus InvalidParams"
                    );
                    assert!(
                        e.message.contains("1bad"),
                        "pesan error harus menyebut nama invalid: {}",
                        e.message
                    );
                }
                Ok(_) => panic!("rename new_name '1bad' seharusnya error, bukan Ok"),
            }
        })
        .await
        .expect("test tidak boleh hang (timeout 10s)");
    }
