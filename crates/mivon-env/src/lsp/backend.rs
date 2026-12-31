//! LSP Backend — tower-lsp LanguageServer implementation for SystemVerilog.
//!
//! Provides:
//! - TextDocumentSyncKind::INCREMENTAL for open/change/close (LSP-18)
//! - publishDiagnostics via the existing parser
//! - go-to-definition (LSP-03 tahap 1): module/interface/package/class/
//!   function/task/parameter + port/signal declaration di file yang sama
//! - Initialize/shutdown lifecycle

use std::collections::HashMap;

pub(crate) use symbol::{DocSymbol, byte_col_to_utf16};

use lsp_types::notification::PublishDiagnostics;
use lsp_types::{
    CodeAction, CodeActionKind, CodeActionOrCommand, CodeActionParams, CodeActionResponse,
    CodeLens, CodeLensParams, ColorInformation, ColorPresentation, ColorPresentationParams,
    Command as LspCommand, CompletionItem, CompletionItemKind, CompletionParams,
    CompletionResponse, Diagnostic, DiagnosticSeverity, DocumentSymbol, FoldingRange,
    FoldingRangeKind, FoldingRangeParams, GotoDefinitionParams, GotoDefinitionResponse, Hover,
    HoverContents, InitializeParams, InitializeResult, InsertTextFormat, LanguageString,
    LinkedEditingRangeParams, LinkedEditingRanges, Location, MarkedString, OneOf, Position,
    PrepareRenameResponse, PublishDiagnosticsParams, Range, ReferenceParams, RenameOptions,
    RenameParams, SelectionRange, SelectionRangeParams, SemanticToken, SemanticTokens,
    SemanticTokensDelta, SemanticTokensDeltaParams, SemanticTokensEdit,
    SemanticTokensFullDeltaResult, SemanticTokensLegend, SemanticTokensOptions,
    SemanticTokensParams, SemanticTokensRangeParams, SemanticTokensRangeResult,
    SemanticTokensResult, ServerCapabilities, ServerInfo, SymbolInformation, SymbolKind,
    TextDocumentPositionParams, TextDocumentSyncCapability, TextDocumentSyncKind,
    TypeHierarchyItem, TypeHierarchyPrepareParams, TypeHierarchySubtypesParams,
    TypeHierarchySupertypesParams, Url, WorkspaceEdit, WorkspaceSymbolParams,
};
use mivon_parser::lexer::Lexer;
use mivon_parser::preprocessor::Preprocessor;
use mivon_parser::Parser;
use tower_lsp::jsonrpc::Result as JsonRpcResult;
use tower_lsp::{Client, LanguageServer, LspService, Server};

mod completions;
mod diag;
mod format;
mod folding;
mod helpers;
pub(crate) use helpers::caret_width_utf16;
pub(crate) use helpers::apply_text_change;
pub(crate) use helpers::position_to_offset;
pub(crate) use helpers::compute_selection_range;
pub(crate) use helpers::compute_document_colors;
mod hierarchy;
mod hover;
mod language_server;
mod symbol;
mod word;
mod outline;
mod references;
mod semantic;
mod workspace_index;

/// LSP-04 tahap 2: batas jumlah referensi lintas file yang dikembalikan
/// (respons `textDocument/references` bisa meledak di workspace besar).
const MAX_CROSS_FILE_REFERENCES: usize = 2000;

/// Hasil workspace symbol search (LSP-11).
#[derive(Debug, Clone)]
pub(crate) struct WsSymbolHit {
    pub uri: String,
    pub name: String,
    pub kind: u8,
    pub line: u32,
    /// Kolom keyword (untuk pengurutan stabil) — JANGAN dipakai sebagai kolom
    /// nama pada kind container (LSP-28).
    pub col: u32,
    /// Kolom nama (offset byte; konversi ke kolom UTF-16 saat membangun Range).
    pub name_col: u32,
}

/// Keyword deklarasi yang tidak termasuk arah/tipe (dipakai
/// `declarator_scan` untuk mengenali awal deklarasi baru setelah ';').
const DECL_START_KW: &[&str] = &["parameter", "localparam", "typedef", "genvar"];

/// Keyword arah/tipe yang menandai awal deklarasi port/signal.
const TYPE_DIR_KW: &[&str] = &[
    // arah port
    "input",
    "output",
    "inout",
    "ref",
    // tipe data
    "wire",
    "reg",
    "logic",
    "bit",
    "int",
    "integer",
    "byte",
    "shortint",
    "longint",
    "real",
    "realtime",
    "time",
    "nettype",
    "enum",
    "struct",
    "union",
    "string",
    "event",
    "chandle",
    "signed",
    "unsigned",
    // net/qualifier lain yang bisa membuka deklarasi kedua pada baris sama
    // (wire a; tri b;) atau field class (rand bit [7:0] x;).
    "tri",
    "tri0",
    "tri1",
    "triand",
    "trior",
    "trireg",
    "wand",
    "wor",
    "supply0",
    "supply1",
    "uwire",
    "var",
    "const",
    "static",
    "automatic",
    "rand",
    "randc",
    "local",
    "protected",
    "virtual",
];


/// LSP backend for SystemVerilog language server.
pub struct LspBackend {
    client: Client,
    /// Dokumen terbuka: uri → teks (LSP-03: sumber goto-definition).
    documents: std::sync::Mutex<HashMap<String, String>>,
    /// LSP-07 tahap 2c: cache token semantik per dokumen —
    /// uri → (result_id, tokens) untuk delta update.
    semantic_cache: std::sync::Mutex<HashMap<String, (String, Vec<SemanticToken>)>>,
    /// Counter result_id token semantik.
    semantic_seq: std::sync::atomic::AtomicU64,
    /// LSP-11 tahap 2: root workspace dari `initialize` (root_uri atau
    /// workspace_folders pertama) — dipakai untuk indeks simbol dari DISK,
    /// bukan hanya dokumen yang sedang terbuka.
    workspace_root: std::sync::Mutex<Option<std::path::PathBuf>>,
    /// LSP-11 tahap 3: cache indeks disk (mtime+len per file) — file yang
    /// tidak berubah tidak dibaca ulang antar permintaan.
    index_cache: std::sync::Arc<std::sync::Mutex<workspace_index::DiskIndexCache>>,
}

impl LspBackend {
    pub fn new(client: Client) -> Self {
        LspBackend {
            client,
            documents: std::sync::Mutex::new(HashMap::new()),
            semantic_cache: std::sync::Mutex::new(HashMap::new()),
            semantic_seq: std::sync::atomic::AtomicU64::new(1),
            workspace_root: std::sync::Mutex::new(None),
            index_cache: std::sync::Arc::new(std::sync::Mutex::new(
                workspace_index::DiskIndexCache::default(),
            )),
        }
    }

    /// Ambil teks dokumen dari cache, fallback baca dari disk (uri file://).
    fn document_text(&self, uri: &lsp_types::Url) -> Option<String> {
        if let Ok(map) = self.documents.lock() {
            if let Some(text) = map.get(uri.as_str()) {
                return Some(text.clone());
            }
        }
        // Fallback: file belum dibuka editor — baca langsung dari path.
        let path = uri.to_file_path().ok()?;
        std::fs::read_to_string(path).ok()
    }

    /// Root workspace (dari `initialize`) untuk indeks simbol dari disk.
    fn workspace_root_path(&self) -> Option<std::path::PathBuf> {
        match self.workspace_root.lock() {
            Ok(g) => g.clone(),
            Err(_) => None,
        }
    }

    /// Dokumen yang bisa dicari: dokumen TERBUKA + indeks file sumber di
    /// DISK (LSP-11 tahap 2 / LSP-04 tahap 2).
    ///
    /// Review R192 BUG-3: pemindaian disk = I/O sinkron berat → jalankan di
    /// spawn_blocking supaya event loop LSP tidak stall. Review R192 BUG-4:
    /// file yang sudah terbuka dilewati saat scan (path terkanonikalisasi)
    /// agar tidak muncul duplikat dgn isi disk yang basi.
    async fn collect_workspace_docs(&self) -> Vec<(String, String)> {
        let open: Vec<(String, String)> = match self.documents.lock() {
            Ok(map) => map.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
            Err(_) => Vec::new(),
        };
        let skip = workspace_index::collect_skip_paths(&open);
        let disk = match self.workspace_root_path() {
            Some(root) => {
                // LSP-11 tahap 3: cache di-share lewat Arc agar bisa dipakai
                // di dalam spawn_blocking (I/O sinkron di luar event loop).
                let cache = std::sync::Arc::clone(&self.index_cache);
                tokio::task::spawn_blocking(move || {
                    // Poison (panic saat memegang lock) tidak boleh membuat
                    // indeks disk kosong permanen — pakai data yang ada.
                    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
                    workspace_index::load_disk_docs_cached(&mut guard, &root, &skip)
                })
                .await
                .unwrap_or_default()
            }
            None => Vec::new(),
        };
        // Review R193 BUG-1: `documents` adalah HashMap (urutan iterasi
        // acak) → tanpa sort, urutan Location DAN himpunan hasil saat cap
        // tercapai berbeda antar request. sorted_docs = deterministik
        // (no-op utk symbol yang sudah mengurutkan hasilnya sendiri).
        workspace_index::sorted_docs(workspace_index::merge_docs(&open, &disk))
    }



    /// Scan segmen daftar port (dipisah koma depth 0). Segmen tanpa
    /// arah/tipe tetap deklarasi bila mewarisi dari segmen sebelumnya
    /// (`input logic a, b`).
    fn port_segments_scan(inner: &[(String, usize)], word: &str) -> Option<usize> {
        let mut seg_start = 0usize;
        let mut depth = 0i32;
        let mut carried = false;
        let mut end = 0usize;
        while end <= inner.len() {
            let at_comma = depth == 0 && end < inner.len() && inner[end].0 == ",";
            if end == inner.len() || at_comma {
                let seg = &inner[seg_start..end];
                let has_dir = seg.iter().any(|(w, _)| TYPE_DIR_KW.contains(&w.as_str()));
                if has_dir {
                    carried = true;
                }
                if has_dir || carried {
                    if let Some(c) = Self::declarator_scan(seg, word) {
                        return Some(c);
                    }
                }
                seg_start = end + 1;
            } else {
                match inner[end].0.as_str() {
                    "(" | "[" | "{" => depth += 1,
                    ")" | "]" | "}" => depth -= 1,
                    _ => {}
                }
            }
            end += 1;
        }
        None
    }

    /// Indeks ')' yang menutup '(' pada `open`.
    fn matching_paren(toks: &[(String, usize)], open: usize) -> Option<usize> {
        let mut depth = 0i32;
        for (i, (w, _)) in toks.iter().enumerate().skip(open) {
            match w.as_str() {
                "(" => depth += 1,
                ")" => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(i);
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// Validasi identifier SV sederhana (LSP-05): [A-Za-z_][A-Za-z0-9_$]*
    /// dan bukan reserved keyword (review R194 NIT-2).
    fn is_valid_identifier(name: &str) -> bool {
        let bytes = name.as_bytes();
        if bytes.is_empty() {
            return false;
        }
        let first = bytes[0];
        if !(first.is_ascii_alphabetic() || first == b'_') {
            return false;
        }
        if !bytes[1..]
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'$')
        {
            return false;
        }
        // Keyword (`always`, `logic`, `endmodule`, ...) di-lex sebagai token
        // keyword, bukan `Ident` — rename ke situ menghasilkan source invalid.
        use mivon_parser::lexer::Token;
        matches!(Lexer::new(name).next_token(), (Token::Ident(_), _, _))
    }

    /// Kata di kursor yang layak di-rename (LSP-05). Menggabungkan
    /// `word_at_position` dengan guard identifier + penolakan fragmen
    /// literal berbasis (`8'd5` → kursor di atas `d5`, review R194 NIT-3).
    fn rename_word_at_position(line_text: &str, character: u32) -> Option<(String, u32, u32)> {
        let (word, s, e) = Self::word_at_position(line_text, character)?;
        if !Self::is_valid_identifier(&word) {
            return None;
        }
        if s > 0 && line_text.as_bytes().get(s as usize - 1) == Some(&b'\'') {
            return None;
        }
        Some((word, s, e))
    }

    /// Rename core (murni, bisa diuji) — LSP-05 tahap 1: hasilkan edit
    /// (range) untuk SEMUA kemunculan identifier di dokumen. Return
    /// Err dengan pesan jelas bila kursor bukan identifier atau nama
    /// baru tidak valid.
    /// LSP-05 tahap 2a: validasi awal rename — kembalikan
    /// (line, start_col, end_col) kata di kursor dalam kolom UTF-16
    /// (bentuk Range LSP, lihat LSP-26), atau None bila kursor tidak di
    /// atas identifier.
    pub(crate) fn prepare_rename_range(
        source: &str,
        line: u32,
        character: u32,
    ) -> Option<(u32, u32, u32)> {
        let line_text = source.lines().nth(line as usize)?;
        // Review R194 NIT-1/NIT-3: jangan tawarkan rename untuk keyword,
        // literal angka, `$display`, atau fragmen literal (`8'd5`).
        let (_, s, e) = Self::rename_word_at_position(line_text, character)?;
        // LSP-26/29: s/e masih offset byte dari tokenizer → konversi ke kolom
        // UTF-16 agar Range prepareRename tidak bergeser pada baris UTF-8.
        Some((
            line,
            byte_col_to_utf16(line_text, s),
            byte_col_to_utf16(line_text, e),
        ))
    }

    #[allow(dead_code)] // API tahap 1 (single-doc) — dipakai test; produksi
                        // memakai compute_rename_edits_multi (tahap 2).
    pub(crate) fn compute_rename_edits(
        source: &str,
        line: u32,
        character: u32,
        new_name: &str,
    ) -> Result<Vec<(u32, u32, u32)>, String> {
        if !Self::is_valid_identifier(new_name) {
            return Err(format!(
                "'{}' bukan identifier SystemVerilog yang valid",
                new_name
            ));
        }
        let Some(line_text) = source.lines().nth(line as usize) else {
            return Err("posisi kursor di luar dokumen".into());
        };
        let Some((word, _, _)) = Self::rename_word_at_position(line_text, character) else {
            return Err("kursor tidak berada di atas identifier yang valid".into());
        };
        if word == new_name {
            return Ok(Vec::new());
        }
        // find_references menjamin token mandiri + word-boundary.
        Ok(Self::find_references(source, line, character)
            .into_iter()
            .collect())
    }

    /// LSP-05 tahap 2: edit rename LINTAS FILE (murni, bisa diuji).
    ///
    /// Validasi identifier baru + kata lama (keduanya wajib identifier SV,
    /// bukan keyword); kemunculan dicari di seluruh `docs` (dokumen terbuka
    /// + indeks disk) memakai aturan find-references (token mandiri,
    ///   komentar `//` dilewati).
    ///
    /// Determinisme: dokumen diurutkan by uri secara internal (tidak
    /// bergantung urutan masukan).
    ///
    /// Error: identifier invalid, atau kemunculan melebihi `max_results`
    /// (rename TIDAK dipotong senyap — user mempersempit dulu).
    pub(crate) fn compute_rename_edits_multi(
        docs: &[(String, String)],
        word: &str,
        new_name: &str,
        max_results: usize,
    ) -> Result<Vec<(String, u32, u32, u32)>, String> {
        if !Self::is_valid_identifier(new_name) {
            return Err(format!(
                "'{}' bukan identifier SystemVerilog yang valid",
                new_name
            ));
        }
        // Review R194 BUG-2: kata yang di-rename juga wajib identifier.
        // word_at_position menerima digit/`$` di awal (mis. `42`,
        // `$display`) — tanpa guard ini rename akan mengganti SEMUA literal
        // 42 / semua `$display` di seluruh workspace.
        if !Self::is_valid_identifier(word) {
            return Err("kursor tidak berada di atas identifier yang valid".into());
        }
        if word == new_name {
            return Ok(Vec::new());
        }
        // Review R194 BUG-1: rename TIDAK BOLEH terpotong senyap. Minta satu
        // lebih dari batas; bila terlampaui → Err (user mempersempit dulu).
        let limit = max_results.saturating_add(1);
        // Deterministik tanpa meng-clone teks: iterasi dokumen terurut uri.
        let mut order: Vec<usize> = (0..docs.len()).collect();
        order.sort_by(|&a, &b| docs[a].0.cmp(&docs[b].0));
        let mut hits: Vec<(String, u32, u32, u32)> = Vec::new();
        for i in order {
            let (uri, text) = &docs[i];
            if !Self::collect_refs_in_text(uri, text, word, &mut hits, limit) {
                break;
            }
        }
        if hits.len() > max_results {
            return Err(format!(
                "rename terlalu besar: lebih dari {} kemunculan — persempit dulu (workspace/berkas)",
                max_results
            ));
        }
        Ok(hits)
    }

    /// Core go-to-definition (murni, bisa diuji): cari lokasi definisi dari
    /// identifier di posisi kursor. Mengembalikan (line, col_start, col_end)
    /// posisi definisi pertama dalam dokumen — kolom UTF-16 (siap dipakai
    /// sebagai `Position.character`, lihat LSP-26).
    pub(crate) fn find_definition(
        source: &str,
        line: u32,
        character: u32,
    ) -> Option<(u32, u32, u32)> {
        let line_text = source.lines().nth(line as usize)?;
        let (word, _, _) = Self::word_at_position(line_text, character)?;

        for (idx, text) in source.lines().enumerate() {
            // Skip baris kursor sendiri bila kemungkinan pemakaian —
            // definisi boleh saja di baris yang sama (deklarasi inline),
            // jadi tetap periksa semua baris.
            if let Some(col) = Self::definition_col(text, &word) {
                // LSP-26: kolom token = offset byte → konversi ke indeks
                // UTF-16 sebelum masuk Range.
                return Some((
                    idx as u32,
                    byte_col_to_utf16(text, col as u32),
                    byte_col_to_utf16(text, (col + word.len()) as u32),
                ));
            }
        }
        None
    }

    /// LSP-03 tahap 2: cari definisi LINTAS FILE (murni, bisa diuji).
    ///
    /// `docs` = dokumen terbuka + indeks disk; `prefer_uri` = dokumen asal
    /// kursor (diperiksa lebih dulu agar definisi lokal tetap menang seperti
    /// tahap 1). Sisanya diurutkan by uri supaya hasil deterministik dan
    /// tidak bergantung urutan masukan. Mengembalikan
    /// (uri, line, start, end) definisi pertama yang ditemukan.
    pub(crate) fn find_definition_in_docs(
        docs: &[(String, String)],
        word: &str,
        prefer_uri: &str,
    ) -> Option<(String, u32, u32, u32)> {
        let mut order: Vec<usize> = (0..docs.len()).collect();
        order.sort_by(|&a, &b| docs[a].0.cmp(&docs[b].0));
        if let Some(p) = order.iter().position(|&i| docs[i].0 == prefer_uri) {
            let p = order.remove(p);
            order.insert(0, p);
        }
        for i in order {
            let (uri, text) = &docs[i];
            // Prefilter murah (review R195 NIT-3): definisi selalu memuat
            // kata secara literal, jadi dokumen tanpa substring itu mustahil
            // cocok — lewati tanpa tokenisasi per baris.
            if !text.contains(word) {
                continue;
            }
            for (idx, line) in text.lines().enumerate() {
                if let Some(col) = Self::definition_col(line, word) {
                    return Some((
                        uri.clone(),
                        idx as u32,
                        byte_col_to_utf16(line, col as u32),
                        byte_col_to_utf16(line, (col + word.len()) as u32),
                    ));
                }
            }
        }
        None
    }
}

/// Run the LSP server with stdio transport.
pub async fn run_lsp_server() {
    let stdin = tokio::io::stdin();
    let stdout = tokio::io::stdout();

    let (service, messages) = LspService::new(LspBackend::new);
    Server::new(stdin, stdout, messages).serve(service).await;
}

// ═══ LSP-09: Inlay Hints (type hints) ═══
#[allow(dead_code)] // scaffolding LSP-09 — belum dipanggil handler LSP (dihasilkan API utk dipakai nanti)
impl LspBackend {
    /// Compute inlay hints for a document (LSP-09).
    /// Returns type hints for variables, parameters, and function return types.
    pub(crate) fn compute_inlay_hints(
        text: &str,
        range: Option<Range>,
    ) -> Vec<lsp_types::InlayHint> {
        let mut hints = Vec::new();
        let lines: Vec<&str> = text.lines().collect();
        let start_line = range.map(|r| r.start.line as usize).unwrap_or(0);
        let end_line = range.map(|r| r.end.line as usize).unwrap_or(lines.len());

        for (line_idx, line) in lines
            .iter()
            .enumerate()
            .skip(start_line)
            .take(end_line - start_line)
        {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with("//") {
                continue;
            }

            // 1. Port/signal declarations: `input logic [7:0] data`
            //    → hint after name: `: logic [7:0]`
            let type_dirs = ["input", "output", "inout"];
            if type_dirs.iter().any(|d| trimmed.starts_with(d)) {
                if let Some((name, type_str)) = Self::parse_port_type_hint(trimmed) {
                    let col = Self::find_word_col(line, &name).unwrap_or(0)
                        + name.encode_utf16().count() as u32;
                    hints.push(Self::make_type_hint(line_idx as u32, col, &type_str));
                }
            }

            // 2. Internal declarations: `logic [7:0] cnt`, `reg [3:0] state`, `wire [15:0] bus`
            let int_types = [
                "logic", "reg", "wire", "bit", "int", "integer", "byte", "shortint", "longint",
            ];
            if int_types.iter().any(|t| trimmed.starts_with(t)) {
                if let Some((name, type_str)) = Self::parse_signal_type_hint(trimmed) {
                    let col = Self::find_word_col(line, &name).unwrap_or(0)
                        + name.encode_utf16().count() as u32;
                    hints.push(Self::make_type_hint(line_idx as u32, col, &type_str));
                }
            }

            // 3. Function/task return type: `function int add(...)`
            //    → hint after function name: `: int`
            if trimmed.starts_with("function") {
                if let Some((name, ret_type)) = Self::parse_function_return_hint(trimmed) {
                    let col = Self::find_word_col(line, &name).unwrap_or(0)
                        + name.encode_utf16().count() as u32;
                    hints.push(Self::make_type_hint(line_idx as u32, col, &ret_type));
                }
            }

            // 4. Parameter declarations inside `#(parameter ...)`
            if trimmed.starts_with("parameter") || trimmed.starts_with("localparam") {
                if let Some((name, type_str)) = Self::parse_param_type_hint(trimmed) {
                    let col = Self::find_word_col(line, &name).unwrap_or(0)
                        + name.encode_utf16().count() as u32;
                    hints.push(Self::make_type_hint(line_idx as u32, col, &type_str));
                }
            }
        }
        hints
    }

    fn make_type_hint(line: u32, col: u32, label: &str) -> lsp_types::InlayHint {
        lsp_types::InlayHint {
            position: Position::new(line, col),
            label: lsp_types::InlayHintLabel::String(format!(": {}", label)),
            kind: Some(lsp_types::InlayHintKind::TYPE),
            text_edits: None,
            tooltip: None,
            padding_left: Some(true),
            padding_right: None,
            data: None,
        }
    }

    /// Find column (UTF-16, LSP-29) of a word in a line — LSP-28.
    fn find_word_col(line: &str, word: &str) -> Option<u32> {
        line.find(word)
            .map(|b| line[..b].encode_utf16().count() as u32)
    }

    /// Parse `input/output/inout [type] [range] name` → (name, type_str).
    fn parse_port_type_hint(line: &str) -> Option<(String, String)> {
        let toks: Vec<&str> = line.split_whitespace().collect();
        if toks.len() < 3 {
            return None;
        }
        // Skip direction (input/output/inout).
        let mut i = 1;
        // Collect type tokens until we hit the variable name.
        let mut type_parts: Vec<&str> = Vec::new();
        while i < toks.len() {
            let t = toks[i];
            // Check if this is the variable name (no type keywords).
            if is_type_keyword(t) || t.starts_with('[') {
                type_parts.push(t);
                i += 1;
            } else if t == "," || t == ";" || t == ")" {
                break;
            } else {
                // This is the variable name.
                let name = t.trim_end_matches(',').to_string();
                if type_parts.is_empty() {
                    return None;
                }
                return Some((name, type_parts.join(" ")));
            }
        }
        None
    }

    /// Parse `logic [range] name` → (name, type_str).
    fn parse_signal_type_hint(line: &str) -> Option<(String, String)> {
        let toks: Vec<&str> = line.split_whitespace().collect();
        if toks.is_empty() {
            return None;
        }
        let mut i = 0;
        let mut type_parts: Vec<&str> = Vec::new();
        while i < toks.len() {
            let t = toks[i];
            if is_type_keyword(t) || t.starts_with('[') {
                type_parts.push(t);
                i += 1;
            } else if t == "," || t == ";" || t == "=" {
                break;
            } else {
                let name = t.trim_end_matches(',').to_string();
                if type_parts.is_empty() {
                    return None;
                }
                return Some((name, type_parts.join(" ")));
            }
        }
        None
    }

    /// Parse `function ret_type name(...)` → (name, ret_type).
    fn parse_function_return_hint(line: &str) -> Option<(String, String)> {
        let toks: Vec<&str> = line.split_whitespace().collect();
        if toks.len() < 3 {
            return None;
        }
        // function <ret_type> <name>
        let ret_type = toks[1];
        let name = toks[2].trim_end_matches('(');
        if ret_type == "void" || ret_type == "automatic" || ret_type == "static" {
            return None;
        }
        Some((name.to_string(), ret_type.to_string()))
    }

    /// Parse `parameter [type] name = value` → (name, type_str).
    fn parse_param_type_hint(line: &str) -> Option<(String, String)> {
        let toks: Vec<&str> = line.split_whitespace().collect();
        if toks.len() < 3 {
            return None;
        }
        let mut i = 1;
        let mut type_parts: Vec<&str> = Vec::new();
        while i < toks.len() {
            let t = toks[i];
            if is_type_keyword(t) || t.starts_with('[') {
                type_parts.push(t);
                i += 1;
            } else if t == "=" || t == ";" {
                break;
            } else {
                let name = t.trim_end_matches(',').to_string();
                if type_parts.is_empty() {
                    return None;
                }
                return Some((name, type_parts.join(" ")));
            }
        }
        None
    }
}

// ═══ LSP-08: Code Lens ═══

impl LspBackend {
    /// Compute code lenses for a document (LSP-08).
    /// Shows:
    /// - Above each module: "Run tests" action
    /// - Above each function/task: reference count
    pub(crate) fn compute_code_lens(text: &str, uri: &Url) -> Vec<CodeLens> {
        let mut lenses = Vec::new();
        let syms = Self::document_symbols(text);

        #[allow(clippy::only_used_in_recursion)]
        fn walk(
            items: &[DocSymbol],
            text: &str,
            lines: &[&str],
            _uri: &Url,
            lenses: &mut Vec<CodeLens>,
        ) {
            for sym in items {
                let line = lines.get(sym.line as usize).copied().unwrap_or("");
                match sym.kind {
                    // Module → "Run tests" lens
                    DocSymbol::KIND_MODULE => {
                        // Count tests (functions starting with "test_" in module body)
                        let test_count = count_tests_in_scope(text, sym);
                        let title = if test_count > 0 {
                            format!(
                                "{} test{}",
                                test_count,
                                if test_count == 1 { "" } else { "s" }
                            )
                        } else {
                            "Run tests".to_string()
                        };
                        lenses.push(CodeLens {
                            range: LspBackend::symbol_name_range(line, sym),
                            command: Some(LspCommand {
                                title,
                                command: format!("mivon.testModule.{}", sym.name),
                                arguments: None,
                            }),
                            data: None,
                        });
                    }
                    // Function/task → reference count + test run lens (LSP-21)
                    DocSymbol::KIND_FUNCTION => {
                        // Estimate reference count (word-boundary match)
                        let ref_count = count_word_occurrences(text, &sym.name).saturating_sub(1); // -1 for decl
                        if ref_count > 0 {
                            lenses.push(CodeLens {
                                range: LspBackend::symbol_name_range(line, sym),
                                command: Some(LspCommand {
                                    title: format!(
                                        "{} reference{}",
                                        ref_count,
                                        if ref_count == 1 { "" } else { "s" }
                                    ),
                                    command: format!("mivon.showReferences.{}", sym.name),
                                    arguments: None,
                                }),
                                data: None,
                            });
                        }
                        // LSP-21: "Run test" lens for test functions (name starts with "test_")
                        if sym.name.starts_with("test_") {
                            lenses.push(CodeLens {
                                range: LspBackend::symbol_name_range(line, sym),
                                command: Some(LspCommand {
                                    title: "▶ Run test".to_string(),
                                    command: format!("mivon.runTest.{}", sym.name),
                                    arguments: None,
                                }),
                                data: None,
                            });
                        }
                    }
                    _ => {}
                }
                // Recurse into children.
                walk(&sym.children, text, lines, _uri, lenses);
            }
        }

        let lines: Vec<&str> = text.lines().collect();
        walk(&syms, text, &lines, uri, &mut lenses);
        lenses
    }
}

/// LSP-16: Find function/task signature from declaration text.
/// Returns (label, param_list) e.g. ("function int add(int a, int b)", ["int a", "int b"]).
impl LspBackend {
    fn find_function_signature(text: &str, name: &str) -> Option<(String, Vec<String>)> {
        for line in text.lines() {
            let trimmed = line.trim();
            if (trimmed.starts_with("function") || trimmed.starts_with("task"))
                && trimmed.contains(name)
                && trimmed.contains('(')
            {
                // Extract the full signature up to ')'.
                if let Some(paren_start) = trimmed.find('(') {
                    if let Some(paren_end) = trimmed.find(')') {
                        let label = trimmed[..=paren_end].to_string();
                        let params_str = &trimmed[paren_start + 1..paren_end];
                        let params: Vec<String> = params_str
                            .split(',')
                            .map(|p| p.trim().to_string())
                            .filter(|p| !p.is_empty())
                            .collect();
                        return Some((label, params));
                    }
                }
            }
        }
        None
    }
}

/// Check if a token is a SystemVerilog type keyword.
fn is_type_keyword(s: &str) -> bool {
    matches!(
        s,
        "logic"
            | "reg"
            | "wire"
            | "bit"
            | "int"
            | "integer"
            | "byte"
            | "shortint"
            | "longint"
            | "real"
            | "realtime"
            | "time"
            | "string"
            | "signed"
            | "unsigned"
            | "void"
    )
}

/// Count test functions (names starting with "test_") in a module scope.
fn count_tests_in_scope(_text: &str, module: &DocSymbol) -> usize {
    let mut count = 0;
    // Look in children for functions starting with "test_"
    fn walk_count(items: &[DocSymbol], count: &mut usize) {
        for s in items {
            if s.kind == DocSymbol::KIND_FUNCTION && s.name.starts_with("test_") {
                *count += 1;
            }
            walk_count(&s.children, count);
        }
    }
    walk_count(&module.children, &mut count);
    count
}

/// Count occurrences of a word in text (word-boundary match).
fn count_word_occurrences(text: &str, word: &str) -> usize {
    let mut count = 0;
    let bytes = text.as_bytes();
    let wbytes = word.as_bytes();
    let wlen = wbytes.len();
    for i in 0..bytes.len() {
        if i + wlen <= bytes.len() && &bytes[i..i + wlen] == wbytes {
            // Check word boundaries.
            let before_ok =
                i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
            let after_ok = i + wlen >= bytes.len()
                || !(bytes[i + wlen].is_ascii_alphanumeric() || bytes[i + wlen] == b'_');
            if before_ok && after_ok {
                count += 1;
            }
        }
    }
    count
}

// ═══ LSP-13: Call Hierarchy ═══

#[allow(dead_code)] // scaffolding LSP-13 — API disiapkan, handler belum di-wire
impl LspBackend {
    /// Compute call hierarchy for a symbol (LSP-13).
    /// Returns incoming calls (callers) and outgoing calls (callees).
    pub(crate) fn compute_call_hierarchy(
        text: &str,
        _name: &str,
    ) -> (
        Vec<lsp_types::CallHierarchyItem>,
        Vec<lsp_types::CallHierarchyItem>,
    ) {
        let mut incoming = Vec::new();
        let mut outgoing = Vec::new();

        // Simple pattern matching for function/task calls
        for (line_idx, line) in text.lines().enumerate() {
            let trimmed = line.trim();
            // LSP-28: kolom UTF-16 (range dimulai setelah indentasi).
            let indent = line[..line.len() - line.trim_start().len()]
                .encode_utf16()
                .count() as u32;
            // Detect function/task declarations
            if trimmed.starts_with("function") || trimmed.starts_with("task") {
                if let Some(name) = Self::extract_symbol_name(trimmed) {
                    let item = lsp_types::CallHierarchyItem {
                        name,
                        kind: SymbolKind::FUNCTION,
                        tags: None,
                        detail: Some(trimmed.chars().take(50).collect()),
                        uri: Url::parse("file:///untitled").unwrap(),
                        range: Range::new(
                            Position::new(line_idx as u32, indent),
                            Position::new(
                                line_idx as u32,
                                indent + trimmed.encode_utf16().count() as u32,
                            ),
                        ),
                        selection_range: Range::new(
                            Position::new(line_idx as u32, indent),
                            Position::new(
                                line_idx as u32,
                                indent + trimmed.encode_utf16().count() as u32,
                            ),
                        ),
                        data: None,
                    };
                    outgoing.push(item);
                }
            }
            // Detect function/task calls
            if trimmed.contains('(')
                && !trimmed.starts_with("function")
                && !trimmed.starts_with("task")
            {
                if let Some(name) = Self::extract_call_name(trimmed) {
                    let item = lsp_types::CallHierarchyItem {
                        name,
                        kind: SymbolKind::FUNCTION,
                        tags: None,
                        detail: Some("caller".to_string()),
                        uri: Url::parse("file:///untitled").unwrap(),
                        range: Range::new(
                            Position::new(line_idx as u32, indent),
                            Position::new(
                                line_idx as u32,
                                indent + trimmed.encode_utf16().count() as u32,
                            ),
                        ),
                        selection_range: Range::new(
                            Position::new(line_idx as u32, indent),
                            Position::new(
                                line_idx as u32,
                                indent + trimmed.encode_utf16().count() as u32,
                            ),
                        ),
                        data: None,
                    };
                    incoming.push(item);
                }
            }
        }

        (incoming, outgoing)
    }

    /// Extract symbol name from a declaration line.
    /// Skips type keywords (int, logic, reg, etc.) to get the actual name.
    fn extract_symbol_name(line: &str) -> Option<String> {
        let parts: Vec<&str> = line.split_whitespace().collect();
        let type_keywords = [
            "int", "logic", "reg", "wire", "bit", "byte", "integer", "shortint", "longint", "real",
            "realtime", "time", "string", "signed", "unsigned", "void",
        ];
        for (i, part) in parts.iter().enumerate() {
            if i == 0 {
                continue;
            }
            let name = part.trim_end_matches('(').trim_end_matches(')');
            if !type_keywords.contains(&name) && !name.is_empty() {
                return Some(name.to_string());
            }
        }
        None
    }

    /// Extract call name from a statement line.
    fn extract_call_name(line: &str) -> Option<String> {
        // Find word before '('
        if let Some(pos) = line.find('(') {
            let before = line[..pos].trim();
            let parts: Vec<&str> = before.split_whitespace().collect();
            if let Some(name) = parts.last() {
                if !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_') {
                    return Some(name.to_string());
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests;
