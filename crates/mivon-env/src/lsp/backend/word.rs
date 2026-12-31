use super::*;
use super::symbol::{DocSymbol, byte_col_to_utf16};

impl LspBackend {
    /// Ekstrak identifier pada posisi kursor (LSP-03).
    /// Identifier SV: [A-Za-z0-9_$]. Mengembalikan (word, start_col, end_col).
    pub(crate) fn word_at_position(line_text: &str, character: u32) -> Option<(String, u32, u32)> {
        let bytes = line_text.as_bytes();
        // Kolom dari klien = code unit UTF-16, bukan offset byte (LSP-29).
        // Konversi dulu: memakainya langsung menggeser/memotong identifier
        // pada baris ber-UTF-8/emoji sebelum kode.
        let ch = completions::utf16_index_to_byte(line_text, character as usize);
        let is_ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'$';

        if ch > bytes.len() {
            return None;
        }
        // Kursor di atas karakter non-ident → cek karakter sebelumnya
        // (posisi akhir kata).
        let mut start = ch.min(bytes.len());
        while start > 0 && is_ident(bytes[start - 1]) {
            start -= 1;
        }
        let mut end = ch.min(bytes.len());
        while end < bytes.len() && is_ident(bytes[end]) {
            end += 1;
        }
        if start == end {
            return None;
        }
        Some((line_text[start..end].to_string(), start as u32, end as u32))
    }

    /// Konversi offset byte dalam SATU baris ke kolom LSP (UTF-16 code unit).
    ///
    /// LSP-26/LSP-29: `Position.character` adalah code unit UTF-16, bukan
    /// offset byte dan bukan indeks karakter. Tokenizer internal
    /// (`line_tokens`/`definition_col`) bekerja dengan offset byte, jadi
    /// setiap Range yang dibangun dari token WAJIB lewat helper ini — kalau
    /// kolom UTF-16 dibutuhkan, gunakan fungsi ini.
    fn byte_offset_to_utf16_col(line: &str, b: usize) -> u32 {
        line[..b].encode_utf16().count() as u32
    }

    /// Potong `line` memakai kolom UTF-16 (bentuk Range LSP) — LSP-26/29.
    /// Slicing `&str` butuh offset byte, jadi konversi dulu; memakai kolom
    /// langsung sebagai offset bisa jatuh di tengah karakter multi-byte dan
    /// panic (`byte index is not a char boundary`).
    pub(crate) fn char_range_slice(line: &str, start: u32, end: u32) -> String {
        let (a, b) = Self::char_range_bounds(line, start, end);
        line[a..b].to_string()
    }

    /// LSP-28: (nama fungsi, indeks parameter aktif) untuk kursor pada
    /// `line_text`. Murni + kolom UTF-16: kursor dikonversi ke offset byte
    /// sebelum memindai tanda kurung (memakai kolom sebagai byte membuat nama
    /// fungsi tidak ditemukan pada baris ber-UTF-8).
    pub(crate) fn signature_context(line_text: &str, character: u32) -> Option<(String, u32)> {
        let bytes = line_text.as_bytes();
        let cursor = completions::utf16_index_to_byte(line_text, character as usize);
        let mut paren_depth = 0i32;
        let mut active_param = 0u32;
        for i in (0..cursor).rev() {
            match bytes[i] {
                b')' => paren_depth += 1,
                b'(' => {
                    paren_depth -= 1;
                    if paren_depth < 0 {
                        // Kurung buka ditemukan — ambil identifier sebelumnya.
                        let name_end = i;
                        let mut name_start = i;
                        while name_start > 0
                            && (bytes[name_start - 1].is_ascii_alphanumeric()
                                || bytes[name_start - 1] == b'_')
                        {
                            name_start -= 1;
                        }
                        if name_start < name_end {
                            let name = std::str::from_utf8(&bytes[name_start..name_end])
                                .unwrap_or("")
                                .to_string();
                            return Some((name, active_param));
                        }
                        break;
                    }
                }
                b',' if paren_depth == 0 => active_param += 1,
                _ => {}
            }
        }
        None
    }

    /// LSP-28: Range SEMUA kemunculan kata (word boundary) dalam kolom
    /// UTF-16. Pencarian memakai offset byte (str::find) lalu dikonversi.
    pub(crate) fn word_occurrence_ranges(text: &str, word: &str) -> Vec<Range> {
        let is_ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
        let mut ranges = Vec::new();
        for (line_idx, line) in text.lines().enumerate() {
            let mut offset = 0;
            while let Some(pos) = line[offset..].find(word) {
                let abs_pos = offset + pos;
                let before_ok = abs_pos == 0 || !is_ident(line.as_bytes()[abs_pos - 1]);
                let after_ok = abs_pos + word.len() >= line.len()
                    || !is_ident(line.as_bytes()[abs_pos + word.len()]);
                if before_ok && after_ok {
                    let start = line[..abs_pos].encode_utf16().count() as u32;
                    let end = line[..abs_pos + word.len()].encode_utf16().count() as u32;
                    ranges.push(Range::new(
                        Position::new(line_idx as u32, start),
                        Position::new(line_idx as u32, end),
                    ));
                }
                offset = abs_pos + 1;
                if offset >= line.len() {
                    break;
                }
            }
        }
        ranges
    }

    /// LSP-28: Range nama hasil pencarian workspace symbol dalam kolom
    /// UTF-16 (name_col byte; col untuk container menunjuk keyword).
    pub(crate) fn ws_symbol_range(lines: &[&str], hit: &WsSymbolHit) -> Range {
        let line = lines.get(hit.line as usize).copied().unwrap_or("");
        let start = byte_col_to_utf16(line, hit.name_col);
        Range::new(
            Position::new(hit.line, start),
            Position::new(hit.line, start + hit.name.encode_utf16().count() as u32),
        )
    }

    /// Range nama simbol dalam kolom UTF-16 — LSP-28/LSP-29.
    /// name_col adalah offset byte; untuk kind container `col` menunjuk
    /// keyword, jadi JANGAN memakai col untuk selection/range nama.
    pub(crate) fn symbol_name_range(line: &str, sym: &DocSymbol) -> Range {
        let start = byte_col_to_utf16(line, sym.name_col);
        Range::new(
            Position::new(sym.line, start),
            Position::new(sym.line, start + sym.name.encode_utf16().count() as u32),
        )
    }

    /// Batas offset byte (start, end) untuk sepasang kolom UTF-16 — LSP-26.
    pub(crate) fn char_range_bounds(line: &str, start: u32, end: u32) -> (usize, usize) {
        let a = completions::utf16_index_to_byte(line, start as usize);
        let b = completions::utf16_index_to_byte(line, end as usize).max(a);
        (a, b)
    }

    /// Tokenize satu baris menjadi (word, col) — ident [A-Za-z0-9_$] atau
    /// simbol tunggal. Untuk deteksi pola deklarasi.
    pub(crate) fn line_tokens(line: &str) -> Vec<(String, usize)> {
        let mut out = Vec::new();
        let bytes = line.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let c = bytes[i];
            if c.is_ascii_alphanumeric() || c == b'_' || c == b'$' {
                let s = i;
                while i < bytes.len()
                    && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'$')
                {
                    i += 1;
                }
                out.push((line[s..i].to_string(), s));
            } else if c == b' ' || c == b'\t' {
                i += 1;
            } else {
                // Komentar — abaikan sisa baris.
                if c == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                    break;
                }
                out.push((String::from_utf8_lossy(&bytes[i..i + 1]).to_string(), i));
                i += 1;
            }
        }
        out
    }

    /// Deteksi apakah baris adalah DEFINISI dari `word` (LSP-03 tahap 1).
    /// Mengembalikan kolom awal kata bila ya. Pola yang dikenali:
    ///   1. module/interface/package/program/class/checker/function/task/
    ///      property/sequence `<word>` — definisi scope.
    ///   2. parameter/localparam/typedef/genvar ... `<word>` — deklarasi.
    ///   3. Baris diawali direction/type keyword (input/output/inout/reg/
    ///      wire/logic/bit/int/... ) dan memuat `<word>` sebagai token
    ///      berikutnya yang relevan — port/signal declaration.
    pub(crate) fn definition_col(line: &str, word: &str) -> Option<usize> {
        const SCOPE_KW: &[&str] = &[
            "module",
            "macromodule",
            "interface",
            "package",
            "program",
            "class",
            "checker",
            "function",
            "task",
            "property",
            "sequence",
        ];
        let toks = Self::line_tokens(line);
        if toks.is_empty() {
            return None;
        }

        // 0. Deklarasi parameter di mana pun dalam baris (termasuk
        //    `module m #(parameter WIDTH = 8) (`): token parameter/localparam
        //    → cari deklarator SETELAHnya.
        for (i, (w, _)) in toks.iter().enumerate() {
            if matches!(w.as_str(), "parameter" | "localparam") {
                if let Some(c) = Self::declarator_scan(&toks[i + 1..], word) {
                    return Some(c);
                }
            }
        }

        // 1. Definisi scope: <kw> <word>
        let (t0, _) = &toks[0];
        if SCOPE_KW.contains(&t0.as_str()) {
            // function/task: nama = identifier TERAKHIR sebelum '(' — tipe
            // return di depannya adalah pemakaian, bukan deklarasi (review
            // LSP-04 ronde 8 F-4). Argumen header memakai pemindaian port.
            if matches!(t0.as_str(), "function" | "task") {
                let mut name: Option<&(String, usize)> = None;
                for t in toks.iter().skip(1) {
                    if t.0 == "(" || t.0 == ";" {
                        break;
                    }
                    let is_ident =
                        t.0.chars()
                            .next()
                            .is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '$');
                    if is_ident
                        && !TYPE_DIR_KW.contains(&t.0.as_str())
                        && !DECL_START_KW.contains(&t.0.as_str())
                    {
                        name = Some(t);
                    }
                }
                if let Some((w, c)) = name {
                    if w == word {
                        return Some(*c);
                    }
                }
                if let Some(inner) = Self::port_list(&toks) {
                    if let Some(c) = Self::port_segments_scan(inner, word) {
                        return Some(c);
                    }
                }
                return None;
            }
            if let Some((w1, c1)) = toks.get(1) {
                if w1 == word {
                    return Some(*c1);
                }
            }
            // Port ANSI di header: `module m (input logic clk, output q)`.
            // Hanya segmen (dipisah koma) yang memuat keyword arah/tipe yang
            // dianggap deklarasi; pencarian berhenti di '=' (nilai default).
            if matches!(
                t0.as_str(),
                "module" | "macromodule" | "interface" | "program"
            ) {
                if let Some(inner) = Self::port_list(&toks) {
                    if let Some(c) = Self::port_segments_scan(inner, word) {
                        return Some(c);
                    }
                }
            }
            return None;
        }

        // 1b. Lanjutan header multi-baris: baris `) (input logic clk);`.
        if t0 == ")" {
            if let Some(inner) = Self::port_list(&toks) {
                if let Some(c) = Self::port_segments_scan(inner, word) {
                    return Some(c);
                }
            }
        }

        // 1c. body kurung kurawal enum/struct/union (dengan atau tanpa
        //     typedef): anggota di depth 1 dan nama setelah '}' adalah
        //     deklarasi (regresi vs perilaku linear-scan lama — review
        //     LSP-04 ronde 5/7).
        if matches!(t0.as_str(), "typedef" | "enum" | "struct" | "union") {
            if let Some(c) = Self::braced_typedef_scan(&toks, word) {
                return Some(c);
            }
        }

        // 2. parameter/localparam/typedef/genvar ... word ...
        if DECL_START_KW.contains(&t0.as_str()) {
            return Self::declarator_scan(&toks[1..], word);
        }

        // 3. Port/signal decl: baris diawali direction/type keyword dan
        //    memuat word sebagai token berdiri sendiri (bukan nama tipe
        //    pertama). Contoh: `input logic [7:0] data_in`, `reg [3:0] cnt`.
        if TYPE_DIR_KW.contains(&t0.as_str()) {
            return Self::declarator_scan(&toks[1..], word);
        }
        None
    }

    /// Anggota typedef ber-body kurung kurawal (`typedef enum {IDLE, RUN} t;`,
    /// `typedef struct packed { logic f; } s_t;`): identifier di depth 1
    /// dalam kurawal adalah deklarasi anggota; nama tipe setelah '}' juga.
    pub(crate) fn braced_typedef_scan(toks: &[(String, usize)], word: &str) -> Option<usize> {
        let open = toks.iter().position(|(w, _)| w == "{")?;
        let mut depth = 0i32;
        let mut nest = 0i32; // '(' / '[' di dalam kurawal (argumen fungsi)
                             // Kedalaman tempat nilai ('=') dimulai; None = sedang bukan nilai.
                             // Nilai bersarang (A = {P, Q}) tidak boleh dianggap anggota
                             // (review LSP-04 ronde 9).
        let mut value_depth: Option<i32> = None;
        let mut closed_at = None;
        for (i, (w, c)) in toks.iter().enumerate().skip(open) {
            match w.as_str() {
                "{" => {
                    depth += 1;
                    continue;
                }
                "}" => {
                    depth -= 1;
                    if depth == 0 {
                        closed_at = Some(i);
                        break;
                    }
                    continue;
                }
                "(" | "[" if depth >= 1 => {
                    nest += 1;
                    continue;
                }
                ")" | "]" if depth >= 1 => {
                    nest -= 1;
                    continue;
                }
                // Nilai anggota enum (A = W) adalah pemakaian, bukan nama.
                "=" if depth >= 1 && nest == 0 => {
                    value_depth = Some(depth);
                    continue;
                }
                ";" if depth >= 1 && nest == 0 => {
                    value_depth = None;
                    continue;
                }
                "," if depth >= 1 && nest == 0 && value_depth == Some(depth) => {
                    value_depth = None;
                    continue;
                }
                _ => {}
            }
            if depth >= 1
                && nest == 0
                && value_depth.is_none()
                && w == word
                && !TYPE_DIR_KW.contains(&w.as_str())
                && !DECL_START_KW.contains(&w.as_str())
            {
                // Identifier diikuti identifier lain = nama TIPE anggota
                // (typedef struct { my_t f; } — review LSP-04 ronde 7/8).
                if Self::followed_by_ident(toks, i) {
                    continue;
                }
                return Some(*c);
            }
        }
        // Nama setelah '}' penutup (tipe/variabel), berhenti di '=' atau ';'
        // pada depth 0 — initializer adalah pemakaian (review ronde 8 F-3).
        let mut tail_nest = 0i32;
        for (w, c) in toks.iter().skip(closed_at? + 1) {
            match w.as_str() {
                "(" | "[" => {
                    tail_nest += 1;
                    continue;
                }
                ")" | "]" => {
                    tail_nest -= 1;
                    continue;
                }
                "=" | ";" if tail_nest == 0 => break,
                _ => {}
            }
            if tail_nest == 0 && w == word {
                return Some(*c);
            }
        }
        None
    }

    /// Apakah token setelah `idx` (melewati `[...]` dan `::`) memuat
    /// identifier lain sebelum '=', ',', ';', ')' — penanda bahwa token
    /// `idx` adalah nama TIPE, bukan deklarator. Menangani
    /// `my_t [3:0] f;` dan `pkg::my_t f;` (review LSP-04 ronde 8 F-2).
    pub(crate) fn followed_by_ident(toks: &[(String, usize)], idx: usize) -> bool {
        let mut i = idx + 1;
        while i < toks.len() {
            match toks[i].0.as_str() {
                "[" => {
                    let mut d = 0i32;
                    while i < toks.len() {
                        match toks[i].0.as_str() {
                            "[" => d += 1,
                            "]" => {
                                d -= 1;
                                if d == 0 {
                                    i += 1;
                                    break;
                                }
                            }
                            _ => {}
                        }
                        i += 1;
                    }
                    continue;
                }
                ":" => {
                    i += 1;
                    continue;
                }
                "=" | "," | ";" | ")" | "}" | "(" => return false,
                w => {
                    let is_ident = w
                        .chars()
                        .next()
                        .is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '$');
                    return is_ident && !TYPE_DIR_KW.contains(&w) && !DECL_START_KW.contains(&w);
                }
            }
        }
        false
    }

    /// Scan token untuk menemukan `word` sebagai NAMA deklarator: hanya
    /// identifier pada depth bracket 0 dan sebelum '=' (RHS = pemakaian).
    /// Koma depth 0 memulai deklarator baru; ';' mereset status nilai.
    pub(crate) fn declarator_scan(toks: &[(String, usize)], word: &str) -> Option<usize> {
        let mut depth = 0i32;
        let mut in_value = false;
        // Setelah ';' depth 0, hanya deklarasi baru yang DIAWALI keyword
        // arah/tipe yang boleh menghasilkan deklarator — mencegah
        // `wire a; assign b = a;` menganggap `b` sebagai deklarasi
        // (review LSP-04: false negative find-references).
        let mut expect_decl = true;
        for (idx, (w, c)) in toks.iter().enumerate() {
            match w.as_str() {
                "[" | "(" | "{" => {
                    depth += 1;
                    continue;
                }
                "]" | "}" => {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                    continue;
                }
                ")" => {
                    // Keluar dari konstruk (mis. daftar parameter) → berhenti.
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                    continue;
                }
                "=" if depth == 0 => {
                    in_value = true;
                    continue;
                }
                ";" if depth == 0 => {
                    in_value = false;
                    expect_decl = false;
                    continue;
                }
                "," if depth == 0 => {
                    in_value = false;
                    continue;
                }
                _ => {}
            }
            if depth == 0
                && (TYPE_DIR_KW.contains(&w.as_str()) || DECL_START_KW.contains(&w.as_str()))
            {
                expect_decl = true;
                continue;
            }
            if depth == 0 && !in_value && expect_decl && w == word {
                // Lewati pemakaian hierarki (a.b) dan scope resolution
                // (pkg::x, local::x — review LSP-04 ronde 9).
                if idx > 0 && matches!(toks[idx - 1].0.as_str(), "." | ":") {
                    continue;
                }
                // Identifier yang diikuti identifier lain depth 0 adalah nama
                // TIPE, bukan deklarator (mis. static my_t cfg; — review
                // LSP-04 ronde 6/8: tanpa guard ini tipe user-defined ikut
                // dianggap deklarasi dan pemakaiannya hilang dari references).
                if Self::followed_by_ident(toks, idx) {
                    continue;
                }
                return Some(*c);
            }
        }
        None
    }

    /// Daftar port pada header module/interface: lewati `#(...)` (hanya
    /// parameter list SEBELUM '(' pertama) lalu ambil isi `( ... )`
    /// pasangan berikutnya.
    pub(crate) fn port_list(toks: &[(String, usize)]) -> Option<&[(String, usize)]> {
        let first_paren = toks.iter().position(|(w, _)| w == "(")?;
        let mut from = 0usize;
        if let Some(hash) = toks.iter().position(|(w, _)| w == "#") {
            if hash < first_paren && toks.get(hash + 1).map(|(w, _)| w.as_str()) == Some("(") {
                from = Self::matching_paren(toks, hash + 1)? + 1;
            }
        }
        let open = (from..toks.len()).find(|&k| toks[k].0 == "(")?;
        let close = Self::matching_paren(toks, open)?;
        Some(&toks[open + 1..close])
    }
}
