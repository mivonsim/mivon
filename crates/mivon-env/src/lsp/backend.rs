//! LSP Backend — tower-lsp LanguageServer implementation for SystemVerilog.
//!
//! Provides:
//! - TextDocumentSyncKind::INCREMENTAL for open/change/close (LSP-18)
//! - publishDiagnostics via the existing parser
//! - go-to-definition (LSP-03 tahap 1): module/interface/package/class/
//!   function/task/parameter + port/signal declaration di file yang sama
//! - Initialize/shutdown lifecycle

use std::collections::HashMap;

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
mod folding;
mod hierarchy;
mod hover;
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

/// Simbol dokumen versi lite (LSP-12) — dikonversi ke
/// lsp_types::DocumentSymbol oleh handler.
#[derive(Debug, Clone)]
pub(crate) struct DocSymbol {
    pub name: String,
    pub kind: u8,
    pub line: u32,
    pub col: u32,
    pub children: Vec<DocSymbol>,
    /// LSP-14 tahap 2a: parent class (`class A extends B`) — None bila
    /// tanpa extends / bukan class.
    pub base: Option<String>,
    /// LSP-14 tahap 2a: kolom NAMA (selection_range akurat). `col` adalah
    /// kolom keyword untuk kind container dan SAMA dengan name_col untuk
    /// function/task/parameter/variable. Sejak LSP-28 `col` tidak dipakai
    /// untuk Range apa pun (semantic token, to_lsp, code lens, workspace
    /// symbol memakai name_col); sisanya hanya pengurutan WsSymbolHit.
    pub name_col: u32,
}

impl DocSymbol {
    const KIND_MODULE: u8 = 0;
    const KIND_INTERFACE: u8 = 1;
    const KIND_PACKAGE: u8 = 2;
    const KIND_CLASS: u8 = 3;
    const KIND_FUNCTION: u8 = 4;
    const KIND_CONSTANT: u8 = 5;
    const KIND_VARIABLE: u8 = 6;
    const KIND_KEYWORD: u8 = 7;

    pub(crate) fn lsp_kind(&self) -> SymbolKind {
        match self.kind {
            DocSymbol::KIND_INTERFACE => SymbolKind::INTERFACE,
            DocSymbol::KIND_PACKAGE => SymbolKind::PACKAGE,
            DocSymbol::KIND_CLASS => SymbolKind::CLASS,
            DocSymbol::KIND_FUNCTION => SymbolKind::FUNCTION,
            DocSymbol::KIND_CONSTANT => SymbolKind::CONSTANT,
            DocSymbol::KIND_VARIABLE => SymbolKind::VARIABLE,
            DocSymbol::KIND_KEYWORD => SymbolKind::KEY,
            _ => SymbolKind::MODULE,
        }
    }

    /// Konversi kind internal → CompletionItemKind (LSP-02).
    pub(crate) fn completion_kind(kind: u8) -> CompletionItemKind {
        match kind {
            DocSymbol::KIND_INTERFACE => CompletionItemKind::INTERFACE,
            DocSymbol::KIND_PACKAGE => CompletionItemKind::MODULE,
            DocSymbol::KIND_CLASS => CompletionItemKind::CLASS,
            DocSymbol::KIND_FUNCTION => CompletionItemKind::FUNCTION,
            DocSymbol::KIND_CONSTANT => CompletionItemKind::CONSTANT,
            DocSymbol::KIND_VARIABLE => CompletionItemKind::VARIABLE,
            DocSymbol::KIND_KEYWORD => CompletionItemKind::KEYWORD,
            _ => CompletionItemKind::MODULE,
        }
    }

    /// Konversi rekursif ke lsp_types::DocumentSymbol.
    /// Range = satu baris deklarasi; selection_range = nama saja.
    ///
    /// LSP-28: selection_range memakai name_col (kolom byte) yang dikonversi
    /// ke kolom UTF-16 — untuk kind container, col menunjuk KEYWORD sehingga
    /// selection_range lama memilih "mod" pada "module top;". name_end dihitung
    /// dari jumlah unit UTF-16 nama, bukan byte.
    fn to_lsp(&self, lines: &[&str]) -> DocumentSymbol {
        let line = lines.get(self.line as usize).copied().unwrap_or("");
        let line_end = line.encode_utf16().count() as u32;
        let name_start = LspBackend::byte_col_to_utf16(line, self.name_col);
        let name_end = (name_start + self.name.encode_utf16().count() as u32)
            .min(line_end)
            .max(name_start);
        DocumentSymbol {
            name: self.name.clone(),
            detail: None,
            kind: self.lsp_kind(),
            tags: None,
            #[allow(deprecated)]
            deprecated: None,
            range: Range {
                start: Position {
                    line: self.line,
                    character: 0,
                },
                end: Position {
                    line: self.line,
                    character: line_end,
                },
            },
            selection_range: Range {
                start: Position {
                    line: self.line,
                    character: name_start,
                },
                end: Position {
                    line: self.line,
                    character: name_end,
                },
            },
            children: Some(self.children.iter().map(|c| c.to_lsp(lines)).collect()),
        }
    }
}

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

    /// LSP-20: Format SystemVerilog source text.
    /// Uses lexer-based token grouping and indent/dedent logic.
    fn format_source(src: &str, indent_width: usize) -> String {
        use mivon_parser::lexer::Token;

        // 1. Tokenize.
        let mut lexer = Lexer::new(src);
        let mut tokens: Vec<(Token, usize, usize)> = Vec::new();
        loop {
            let (tok, line, col) = lexer.next_token();
            if matches!(tok, Token::Eof) {
                break;
            }
            if matches!(tok, Token::Error(_)) {
                continue;
            }
            tokens.push((tok, line, col));
        }

        // 2. Group tokens by source line.
        let mut lines: Vec<Vec<(Token, usize)>> = Vec::new();
        let mut cur: Vec<(Token, usize)> = Vec::new();
        let mut cur_line = 0usize;
        for (tok, line, col) in tokens {
            if cur_line == 0 {
                cur_line = line;
            }
            if line != cur_line {
                if !cur.is_empty() {
                    lines.push(std::mem::take(&mut cur));
                }
                cur_line = line;
            }
            cur.push((tok, col));
        }
        if !cur.is_empty() {
            lines.push(cur);
        }

        // 3. Render with dynamic indentation.
        let mut out = String::new();
        let mut base: usize = 0;
        for line_tokens in &lines {
            if line_tokens.is_empty() {
                continue;
            }
            let first = &line_tokens[0].0;
            let last = &line_tokens[line_tokens.len() - 1].0;

            // Dedent for closing keywords.
            if Self::is_dedent_token(first) {
                base = base.saturating_sub(1);
            }

            let text = Self::render_line_tokens(line_tokens);
            if text.trim().is_empty() {
                continue;
            }
            let indent = base;
            out.push_str(&" ".repeat(indent * indent_width));
            out.push_str(&text);
            out.push('\n');

            // Indent for block-opening keywords.
            if Self::is_indent_token(first) || Self::is_begin_token(last) {
                base += 1;
            }
        }
        out
    }

    fn is_indent_token(tok: &mivon_parser::lexer::Token) -> bool {
        use mivon_parser::lexer::Token;
        matches!(
            tok,
            Token::Module
                | Token::Interface
                | Token::Package
                | Token::Class
                | Token::Function
                | Token::Task
                | Token::Program
        )
    }

    fn is_dedent_token(tok: &mivon_parser::lexer::Token) -> bool {
        use mivon_parser::lexer::Token;
        matches!(
            tok,
            Token::Endmodule
                | Token::EndInterface
                | Token::EndPackage
                | Token::EndClass
                | Token::EndFunction
                | Token::EndTask
                | Token::EndProgram
                | Token::Endcase
                | Token::End
        )
    }

    fn is_begin_token(tok: &mivon_parser::lexer::Token) -> bool {
        use mivon_parser::lexer::Token;
        matches!(tok, Token::Begin)
    }

    /// Render a line of tokens into text.
    fn render_line_tokens(tokens: &[(mivon_parser::lexer::Token, usize)]) -> String {
        use mivon_parser::lexer::Token;
        let mut parts: Vec<String> = Vec::new();
        for (tok, _col) in tokens {
            let s: String = match tok {
                Token::Module => "module".into(),
                Token::Endmodule => "endmodule".into(),
                Token::Interface => "interface".into(),
                Token::EndInterface => "endinterface".into(),
                Token::Package => "package".into(),
                Token::EndPackage => "endpackage".into(),
                Token::Class => "class".into(),
                Token::EndClass => "endclass".into(),
                Token::Function => "function".into(),
                Token::EndFunction => "endfunction".into(),
                Token::Task => "task".into(),
                Token::EndTask => "endtask".into(),
                Token::Program => "program".into(),
                Token::Begin => "begin".into(),
                Token::End => "end".into(),
                Token::Endcase => "endcase".into(),
                Token::If => "if".into(),
                Token::Else => "else".into(),
                Token::Case => "case".into(),
                Token::CaseX => "casex".into(),
                Token::CaseZ => "casez".into(),
                Token::Default => "default".into(),
                Token::AlwaysComb => "always_comb".into(),
                Token::AlwaysFF => "always_ff".into(),
                Token::AlwaysLatch => "always_latch".into(),
                Token::Always => "always".into(),
                Token::Initial => "initial".into(),
                Token::Assign => "assign".into(),
                Token::Logic => "logic".into(),
                Token::Reg => "reg".into(),
                Token::Wire => "wire".into(),
                Token::Input => "input".into(),
                Token::Output => "output".into(),
                Token::Inout => "inout".into(),
                Token::Parameter => "parameter".into(),
                Token::LocalParam => "localparam".into(),
                Token::Signed => "signed".into(),
                Token::Unsigned => "unsigned".into(),
                Token::For => "for".into(),
                Token::While => "while".into(),
                Token::Repeat => "repeat".into(),
                Token::Foreach => "foreach".into(),
                Token::Return => "return".into(),
                Token::Generate => "generate".into(),
                Token::EndGenerate => "endgenerate".into(),
                Token::GenVar => "genvar".into(),
                Token::PosEdge => "posedge".into(),
                Token::NegEdge => "negedge".into(),
                Token::Import => "import".into(),
                Token::Export => "export".into(),
                Token::Ident(s) => {
                    parts.push(s.to_string());
                    continue;
                }
                Token::Number { value, .. } => {
                    parts.push(value.to_string());
                    continue;
                }
                Token::RealNum(s) => {
                    parts.push(s.to_string());
                    continue;
                }
                Token::StringLit(s) => {
                    // Re-escape: nilai tersimpan hasil decode lexer — render
                    // apa adanya membuat literal newline di tengah baris LSP
                    // (kelas bug sama dgn fmt roundtrip, fuzzer O3).
                    parts.push(Lexer::escape_string_literal(s.as_str()));
                    continue;
                }
                Token::Semi => ";".into(),
                Token::Colon => ":".into(),
                Token::Comma => ",".into(),
                Token::Dot => ".".into(),
                Token::LParen => "(".into(),
                Token::RParen => ")".into(),
                Token::LBrack => "[".into(),
                Token::RBrack => "]".into(),
                Token::LBrace => "{".into(),
                Token::RBrace => "}".into(),
                Token::Eq => "==".into(),
                Token::Equiv => "===".into(),
                Token::Neq => "!=".into(),
                Token::Lt => "<".into(),
                Token::NonBlockingAssign => "<=".into(),
                Token::Le => "<=".into(),
                Token::Gt => ">".into(),
                Token::Ge => ">=".into(),
                Token::Plus => "+".into(),
                Token::Minus => "-".into(),
                Token::Star => "*".into(),
                Token::Slash => "/".into(),
                Token::Percent => "%".into(),
                Token::Amp => "&".into(),
                Token::Pipe => "|".into(),
                Token::Caret => "^".into(),
                Token::Tilde => "~".into(),
                Token::Not => "!".into(),
                Token::Hash => "#".into(),
                Token::HashHash => "##".into(),
                Token::Arrow => "->".into(),
                Token::At => "@".into(),
                Token::Scope => "::".into(),
                Token::EndPrimitive => "endprimitive".into(),
                Token::Primitive => "primitive".into(),
                Token::EndProgram => "endprogram".into(),
                Token::BlockingAssign => "=".into(),
                Token::Null => "null".into(),
                _ => continue,
            };
            parts.push(s);
        }
        parts.join(" ")
    }

    /// LSP-10: Generate code actions from a diagnostic.
    fn actions_from_diagnostic(
        _text: &str,
        diag: &Diagnostic,
        uri: &lsp_types::Url,
    ) -> Option<Vec<CodeActionOrCommand>> {
        let mut actions = Vec::new();
        let msg = diag.message.to_string();
        let range = diag.range;

        // Quick-fix: missing semicolon (suggested: add ';')
        if msg.to_lowercase().contains("expected ';'") || msg.to_lowercase().contains("missing ';'")
        {
            actions.push(CodeActionOrCommand::CodeAction(CodeAction {
                title: "Add missing semicolon".to_string(),
                kind: Some(CodeActionKind::QUICKFIX),
                diagnostics: Some(vec![diag.clone()]),
                edit: Some(WorkspaceEdit::new(std::collections::HashMap::from([(
                    uri.clone(),
                    vec![lsp_types::TextEdit {
                        range: Range {
                            start: Position::new(range.end.line, range.end.character),
                            end: Position::new(range.end.line, range.end.character),
                        },
                        new_text: ";".to_string(),
                    }],
                )]))),
                command: None,
                is_preferred: Some(true),
                disabled: None,
                data: None,
            }));
        }

        // Quick-fix: missing 'endmodule' (suggested: add 'endmodule')
        if msg.to_lowercase().contains("expected 'endmodule'")
            || msg.to_lowercase().contains("unterminated module")
        {
            let last_line = diag.message.lines().last().unwrap_or(&msg).to_string();
            let _ = last_line;
            actions.push(CodeActionOrCommand::CodeAction(CodeAction {
                title: "Add missing endmodule".to_string(),
                kind: Some(CodeActionKind::QUICKFIX),
                diagnostics: Some(vec![diag.clone()]),
                edit: Some(WorkspaceEdit::new(std::collections::HashMap::from([(
                    uri.clone(),
                    vec![lsp_types::TextEdit {
                        range: Range {
                            start: Position::new(range.end.line + 1, 0),
                            end: Position::new(range.end.line + 1, 0),
                        },
                        new_text: "endmodule\n".to_string(),
                    }],
                )]))),
                command: None,
                is_preferred: Some(true),
                disabled: None,
                data: None,
            }));
        }

        // Quick-fix: missing 'endfunction' (suggested: add 'endfunction')
        if msg.to_lowercase().contains("expected 'endfunction'") {
            actions.push(CodeActionOrCommand::CodeAction(CodeAction {
                title: "Add missing endfunction".to_string(),
                kind: Some(CodeActionKind::QUICKFIX),
                diagnostics: Some(vec![diag.clone()]),
                edit: Some(WorkspaceEdit::new(std::collections::HashMap::from([(
                    uri.clone(),
                    vec![lsp_types::TextEdit {
                        range: Range {
                            start: Position::new(range.end.line + 1, 0),
                            end: Position::new(range.end.line + 1, 0),
                        },
                        new_text: "endfunction\n".to_string(),
                    }],
                )]))),
                command: None,
                is_preferred: Some(true),
                disabled: None,
                data: None,
            }));
        }

        // Quick-fix: missing 'endclass' (suggested: add 'endclass')
        if msg.to_lowercase().contains("expected 'endclass'") {
            actions.push(CodeActionOrCommand::CodeAction(CodeAction {
                title: "Add missing endclass".to_string(),
                kind: Some(CodeActionKind::QUICKFIX),
                diagnostics: Some(vec![diag.clone()]),
                edit: Some(WorkspaceEdit::new(std::collections::HashMap::from([(
                    uri.clone(),
                    vec![lsp_types::TextEdit {
                        range: Range {
                            start: Position::new(range.end.line + 1, 0),
                            end: Position::new(range.end.line + 1, 0),
                        },
                        new_text: "endclass\n".to_string(),
                    }],
                )]))),
                command: None,
                is_preferred: Some(true),
                disabled: None,
                data: None,
            }));
        }

        if actions.is_empty() {
            None
        } else {
            Some(actions)
        }
    }

    /// Parse SystemVerilog source text and return diagnostics.
    fn parse_diagnostics(source: &str) -> Vec<Diagnostic> {
        let mut diagnostics = Vec::new();

        // 1. Preprocess
        let mut pp = Preprocessor::new();
        pp.quiet = true;
        let preprocessed = match pp.preprocess(source, None) {
            Ok(s) => s,
            Err(e) => {
                diagnostics.push(Diagnostic {
                    range: Range {
                        start: Position {
                            line: 0,
                            character: 0,
                        },
                        end: Position {
                            line: 0,
                            character: 0,
                        },
                    },
                    severity: Some(DiagnosticSeverity::ERROR),
                    source: Some("mivon".to_string()),
                    message: format!("Preprocessor error: {}", e),
                    ..Default::default()
                });
                return diagnostics;
            }
        };

        // 2. Lex
        let mut lexer = Lexer::new(&preprocessed);
        let mut tokens = Vec::new();
        loop {
            let (tok, line, col) = lexer.next_token();
            if tok == mivon_parser::lexer::Token::Eof {
                break;
            }
            tokens.push((tok, line, col));
        }

        if tokens.is_empty() {
            return diagnostics;
        }

        // 3. Parse with diagnostics collection
        let file_line_map = lexer.file_line_map.clone();
        let file_path = "<buffer>".to_string();
        let mut parser = Parser::new(tokens, &file_path)
            .with_source_lines(&preprocessed)
            .with_file_line_map(file_line_map);

        let _design = parser.parse_design();

        // 4. Convert parser diagnostics to LSP diagnostics
        // LSP-29: lexer berjalan di atas teks hasil preprocess yang memetakan
        // 1 byte UTF-8 → 1 char (`Preprocessor` menyalin `bytes[i] as char`),
        // sehingga kolom lexer/span = offset BYTE 1-based. Position.character
        // butuh kolom UTF-16 → konversi memakai baris SUMBER asli (bukan teks
        // hasil preprocess, yang bisa bergeser karena ekspansi makro).
        let src_lines: Vec<&str> = source.lines().collect();
        for diag in &parser.errors {
            let severity = if diag.is_error() {
                DiagnosticSeverity::ERROR
            } else {
                DiagnosticSeverity::WARNING
            };

            // Posisi dari source_snippet (line:col 1-based) → fallback DiagSpan
            // (file_id + line:col, terisi lintas modul) → (0,0) bila benar-benar
            // tanpa lokasi. Dulu span diabaikan → squiggle salah di 0:0.
            let (line, byte_col) = if let Some(snippet) = &diag.source_snippet {
                (
                    snippet.line.saturating_sub(1) as u32,
                    snippet.col.saturating_sub(1) as u32,
                )
            } else if let Some(sp) = diag.spans.first() {
                (sp.start.saturating_sub(1), sp.end.saturating_sub(1))
            } else {
                (0, 0)
            };
            // Byte → UTF-16 pada baris sumber. Baris di luar dokumen / kolom
            // melewati panjang baris (mis. hasil ekspansi makro) memakai nilai
            // apa adanya — jangan di-clamp, clamp justru menggeser lebih jauh.
            let src_line = src_lines
                .get(line as usize)
                .filter(|l| (byte_col as usize) <= l.len());
            let character = src_line
                .map(|l| Self::byte_col_to_utf16(l, byte_col))
                .unwrap_or(byte_col);
            // Lebar caret = unit UTF-16 karakter di kolom itu (emoji = 2) agar
            // range tidak membelah surrogate pair.
            let width = src_line
                .map(|l| caret_width_utf16(l, byte_col))
                .unwrap_or(1);

            diagnostics.push(Diagnostic {
                range: Range {
                    start: Position { line, character },
                    end: Position {
                        line,
                        character: character + width,
                    },
                },
                severity: Some(severity),
                source: Some("mivon".to_string()),
                message: diag.message.to_string(),
                ..Default::default()
            });
        }

        diagnostics
    }

    /// Ekstrak identifier pada posisi kursor (LSP-03).
    /// Identifier SV: [A-Za-z0-9_$]. Mengembalikan (word, start_col, end_col).
    fn word_at_position(line_text: &str, character: u32) -> Option<(String, u32, u32)> {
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
    /// tidak, range bergeser pada baris yang memuat UTF-8/emoji sebelum
    /// identifier.
    fn byte_col_to_utf16(line: &str, byte_col: u32) -> u32 {
        let mut b = (byte_col as usize).min(line.len());
        while b > 0 && !line.is_char_boundary(b) {
            b -= 1;
        }
        line[..b].encode_utf16().count() as u32
    }

    /// Potong `line` memakai kolom UTF-16 (bentuk Range LSP) — LSP-26/29.
    /// Slicing `&str` butuh offset byte, jadi konversi dulu; memakai kolom
    /// langsung sebagai offset bisa jatuh di tengah karakter multi-byte dan
    /// panic (`byte index is not a char boundary`).
    fn char_range_slice(line: &str, start: u32, end: u32) -> String {
        let (a, b) = Self::char_range_bounds(line, start, end);
        line[a..b].to_string()
    }

    /// LSP-28: (nama fungsi, indeks parameter aktif) untuk kursor pada
    /// `line_text`. Murni + kolom UTF-16: kursor dikonversi ke offset byte
    /// sebelum memindai tanda kurung (memakai kolom sebagai byte membuat nama
    /// fungsi tidak ditemukan pada baris ber-UTF-8).
    fn signature_context(line_text: &str, character: u32) -> Option<(String, u32)> {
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
    fn word_occurrence_ranges(text: &str, word: &str) -> Vec<Range> {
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
    fn ws_symbol_range(lines: &[&str], hit: &WsSymbolHit) -> Range {
        let line = lines.get(hit.line as usize).copied().unwrap_or("");
        let start = Self::byte_col_to_utf16(line, hit.name_col);
        Range::new(
            Position::new(hit.line, start),
            Position::new(hit.line, start + hit.name.encode_utf16().count() as u32),
        )
    }

    /// Range nama simbol dalam kolom UTF-16 — LSP-28/LSP-29.
    /// name_col adalah offset byte; untuk kind container `col` menunjuk
    /// keyword, jadi JANGAN memakai col untuk selection/range nama.
    fn symbol_name_range(line: &str, sym: &DocSymbol) -> Range {
        let start = Self::byte_col_to_utf16(line, sym.name_col);
        Range::new(
            Position::new(sym.line, start),
            Position::new(sym.line, start + sym.name.encode_utf16().count() as u32),
        )
    }

    /// Batas offset byte (start, end) untuk sepasang kolom UTF-16 — LSP-26.
    fn char_range_bounds(line: &str, start: u32, end: u32) -> (usize, usize) {
        let a = completions::utf16_index_to_byte(line, start as usize);
        let b = completions::utf16_index_to_byte(line, end as usize).max(a);
        (a, b)
    }

    /// Tokenize satu baris menjadi (word, col) — ident [A-Za-z0-9_$] atau
    /// simbol tunggal. Untuk deteksi pola deklarasi.
    fn line_tokens(line: &str) -> Vec<(String, usize)> {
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
    fn definition_col(line: &str, word: &str) -> Option<usize> {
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
    fn braced_typedef_scan(toks: &[(String, usize)], word: &str) -> Option<usize> {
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
    fn followed_by_ident(toks: &[(String, usize)], idx: usize) -> bool {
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
    fn declarator_scan(toks: &[(String, usize)], word: &str) -> Option<usize> {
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
    fn port_list(toks: &[(String, usize)]) -> Option<&[(String, usize)]> {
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
            Self::byte_col_to_utf16(line_text, s),
            Self::byte_col_to_utf16(line_text, e),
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
                    Self::byte_col_to_utf16(text, col as u32),
                    Self::byte_col_to_utf16(text, (col + word.len()) as u32),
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
                        Self::byte_col_to_utf16(line, col as u32),
                        Self::byte_col_to_utf16(line, (col + word.len()) as u32),
                    ));
                }
            }
        }
        None
    }
}

#[tower_lsp::async_trait]
impl LanguageServer for LspBackend {
    /// Initialize the LSP server — advertises capabilities.
    async fn initialize(&self, params: InitializeParams) -> JsonRpcResult<InitializeResult> {
        // LSP-11 tahap 2: simpan root workspace utk indeks simbol dari disk
        // (root_uri diutamakan, fallback workspace_folders pertama).
        if let Ok(mut guard) = self.workspace_root.lock() {
            *guard = workspace_index::workspace_root_from_params(&params);
        }
        Ok(InitializeResult {
            capabilities: ServerCapabilities {
                text_document_sync: Some(TextDocumentSyncCapability::Kind(
                    TextDocumentSyncKind::INCREMENTAL,
                )),
                definition_provider: Some(OneOf::Left(true)),
                references_provider: Some(OneOf::Left(true)),
                rename_provider: Some(OneOf::Right(RenameOptions {
                    prepare_provider: Some(true),
                    work_done_progress_options: Default::default(),
                })),
                hover_provider: Some(lsp_types::HoverProviderCapability::Simple(true)),
                document_symbol_provider: Some(OneOf::Left(true)),
                workspace_symbol_provider: Some(OneOf::Left(true)),
                completion_provider: Some(lsp_types::CompletionOptions {
                    resolve_provider: Some(true),
                    trigger_characters: Some(vec![".".to_string(), "::".to_string()]),
                    all_commit_characters: None,
                    work_done_progress_options: Default::default(),
                    completion_item: Default::default(),
                }),
                semantic_tokens_provider: Some(
                    lsp_types::SemanticTokensServerCapabilities::SemanticTokensOptions(
                        SemanticTokensOptions {
                            work_done_progress_options: Default::default(),
                            legend: SemanticTokensLegend {
                                token_types: vec![
                                    lsp_types::SemanticTokenType::NAMESPACE,
                                    lsp_types::SemanticTokenType::TYPE,
                                    lsp_types::SemanticTokenType::CLASS,
                                    lsp_types::SemanticTokenType::INTERFACE,
                                    lsp_types::SemanticTokenType::FUNCTION,
                                    lsp_types::SemanticTokenType::VARIABLE,
                                    lsp_types::SemanticTokenType::PARAMETER,
                                    lsp_types::SemanticTokenType::KEYWORD,
                                ],
                                token_modifiers: vec![
                                    lsp_types::SemanticTokenModifier::DECLARATION,
                                    lsp_types::SemanticTokenModifier::READONLY,
                                ],
                            },
                            range: Some(true),
                            full: Some(lsp_types::SemanticTokensFullOptions::Delta {
                                delta: Some(true),
                            }),
                        },
                    ),
                ),
                folding_range_provider: Some(lsp_types::FoldingRangeProviderCapability::Simple(
                    true,
                )),
                // LSP-09: Inlay hints (type hints)
                inlay_hint_provider: Some(OneOf::Left(true)),
                // LSP-13: Call hierarchy
                call_hierarchy_provider: Some(lsp_types::CallHierarchyServerCapability::Simple(
                    true,
                )),
                // LSP-20: Document formatting
                document_formatting_provider: Some(OneOf::Left(true)),
                // LSP-10: Code actions (quick-fix)
                code_action_provider: Some(lsp_types::CodeActionProviderCapability::Simple(true)),
                // LSP-08: Code lens
                code_lens_provider: Some(lsp_types::CodeLensOptions {
                    resolve_provider: Some(false),
                }),
                // LSP-16: Signature help
                signature_help_provider: Some(lsp_types::SignatureHelpOptions {
                    trigger_characters: Some(vec![("(").to_string()]),
                    retrigger_characters: Some(vec![",".to_string()]),
                    work_done_progress_options: Default::default(),
                }),
                // LSP-22: Color provider
                color_provider: Some(lsp_types::ColorProviderCapability::Simple(true)),
                // LSP-24: Selection range
                selection_range_provider: Some(
                    lsp_types::SelectionRangeProviderCapability::Simple(true),
                ),
                // LSP-23: Linked editing range
                linked_editing_range_provider: Some(
                    lsp_types::LinkedEditingRangeServerCapabilities::Simple(true),
                ),
                ..Default::default()
            },
            server_info: Some(ServerInfo {
                name: "mivon-lsp".to_string(),
                version: Some("0.3.0".to_string()),
            }),
        })
    }

    /// Called when the server is shut down.
    async fn shutdown(&self) -> JsonRpcResult<()> {
        Ok(())
    }

    /// Text document didOpen — parse and emit diagnostics.
    async fn did_open(&self, params: lsp_types::DidOpenTextDocumentParams) {
        let uri = params.text_document.uri;
        let source = &params.text_document.text;
        if let Ok(mut map) = self.documents.lock() {
            map.insert(uri.to_string(), source.clone());
        }
        let diagnostics = Self::parse_diagnostics(source);
        self.client
            .send_notification::<PublishDiagnostics>(PublishDiagnosticsParams {
                uri,
                diagnostics,
                version: Some(1),
            })
            .await;
    }

    /// Text document didChange — re-parse and emit diagnostics.
    /// LSP-18: Incremental document sync — apply range-based text changes.
    async fn did_change(&self, params: lsp_types::DidChangeTextDocumentParams) {
        let uri = params.text_document.uri;
        // Apply all incremental changes in order.
        if let Ok(mut map) = self.documents.lock() {
            let text = map.entry(uri.to_string()).or_default();
            for change in params.content_changes {
                if let Some(range) = change.range {
                    // Incremental: apply range-based edit.
                    apply_text_change(text, range, &change.text);
                } else {
                    // Fallback: full document replacement.
                    *text = change.text;
                }
            }
        }
        // Re-parse with the updated document.
        let source = self
            .documents
            .lock()
            .ok()
            .and_then(|m| m.get(uri.as_str()).cloned())
            .unwrap_or_default();
        let diagnostics = Self::parse_diagnostics(&source);
        self.client
            .send_notification::<PublishDiagnostics>(PublishDiagnosticsParams {
                uri,
                diagnostics,
                version: Some(params.text_document.version),
            })
            .await;
    }

    /// Text document didSave — re-parse and emit diagnostics.
    async fn did_save(&self, params: lsp_types::DidSaveTextDocumentParams) {
        if let Some(source) = &params.text {
            let uri = params.text_document.uri;
            let diagnostics = Self::parse_diagnostics(source);
            self.client
                .send_notification::<PublishDiagnostics>(PublishDiagnosticsParams {
                    uri,
                    diagnostics,
                    version: None,
                })
                .await;
        }
    }

    /// Go-to-definition (LSP-03 tahap 1+2): jalur cepat di dokumen aktif,
    /// lalu — bila tidak ketemu — pencarian LINTAS FILE di seluruh workspace.
    async fn goto_definition(
        &self,
        params: GotoDefinitionParams,
    ) -> JsonRpcResult<Option<GotoDefinitionResponse>> {
        let uri = &params.text_document_position_params.text_document.uri;
        let pos = params.text_document_position_params.position;
        let Some(text) = self.document_text(uri) else {
            return Ok(None);
        };
        // LSP-03 tahap 2: definisi bisa berada di file lain. Jalur cepat:
        // cari di dokumen aktif dulu (tanpa scan disk); hanya bila tidak
        // ketemu baru sapu workspace (dokumen terbuka + indeks disk).
        let found = match Self::find_definition(&text, pos.line, pos.character) {
            Some((line, start, end)) => Some((uri.to_string(), line, start, end)),
            None => {
                let line_text = text.lines().nth(pos.line as usize).unwrap_or("");
                let Some((word, _, _)) = Self::word_at_position(line_text, pos.character) else {
                    return Ok(None);
                };
                // Review R195 NIT-3: kata non-identifier (`$display`, `42`,
                // fragmen literal `8'd5`) tidak punya deklarasi — jangan
                // bayar pemindaian workspace penuh.
                if !Self::is_valid_identifier(&word) {
                    return Ok(None);
                }
                let docs = workspace_index::ensure_doc(
                    self.collect_workspace_docs().await,
                    uri.as_str(),
                    &text,
                );
                Self::find_definition_in_docs(&docs, &word, uri.as_str())
            }
        };
        let Some((target, line, start, end)) = found else {
            return Ok(None);
        };
        let Ok(target_uri) = Url::parse(&target) else {
            return Ok(None);
        };
        Ok(Some(GotoDefinitionResponse::Scalar(Location {
            uri: target_uri,
            range: Range {
                start: Position {
                    line,
                    character: start,
                },
                end: Position {
                    line,
                    character: end,
                },
            },
        })))
    }

    /// Find-references (LSP-04 tahap 1): semua kemunculan identifier di
    /// dokumen yang sama.
    async fn references(&self, params: ReferenceParams) -> JsonRpcResult<Option<Vec<Location>>> {
        let uri = &params.text_document_position.text_document.uri;
        let pos = params.text_document_position.position;
        let Some(text) = self.document_text(uri) else {
            return Ok(None);
        };
        // LSP-04 tahap 2: referensi LINTAS FILE (dokumen terbuka + indeks
        // disk). Kata dicari dulu di dokumen aktif (word-boundary sama
        // seperti tahap 1), lalu disapu ke seluruh workspace.
        let line_text = text.lines().nth(pos.line as usize).unwrap_or("");
        let Some((word, _, _)) = Self::word_at_position(line_text, pos.character) else {
            return Ok(None);
        };
        let docs =
            workspace_index::ensure_doc(self.collect_workspace_docs().await, uri.as_str(), &text);
        // LSP-04: hormati context.include_declaration (default klien = true).
        let hits = Self::references_hits(
            &docs,
            &word,
            params.context.include_declaration,
            MAX_CROSS_FILE_REFERENCES,
        );
        let refs: Vec<Location> = hits
            .into_iter()
            .filter_map(|(u, line, start, end)| {
                let uri = Url::parse(&u).ok()?;
                Some(Location {
                    uri,
                    range: Range {
                        start: Position {
                            line,
                            character: start,
                        },
                        end: Position {
                            line,
                            character: end,
                        },
                    },
                })
            })
            .collect();
        if refs.is_empty() {
            return Ok(None);
        }
        Ok(Some(refs))
    }

    /// LSP-14 tahap 2a: siapkan item hierarki tipe untuk class di kursor.
    /// Batasan: capability `typeHierarchyProvider` belum ada di lsp-types
    /// 0.94 ServerCapabilities → belum diiklankan; handler siap dipakai
    /// saat upgrade lsp-types.
    async fn prepare_type_hierarchy(
        &self,
        params: TypeHierarchyPrepareParams,
    ) -> JsonRpcResult<Option<Vec<TypeHierarchyItem>>> {
        let uri = &params.text_document_position_params.text_document.uri;
        let pos = params.text_document_position_params.position;
        let Some(text) = self.document_text(uri) else {
            return Ok(None);
        };
        let line_text = text.lines().nth(pos.line as usize).unwrap_or("");
        let Some((word, _, _)) = Self::word_at_position(line_text, pos.character) else {
            return Ok(None);
        };
        let syms = Self::document_symbols(&text);
        let Some((line, col)) = Self::find_class_symbol(&syms, &word) else {
            return Ok(None);
        };
        // LSP-28/29: kolom nama = byte → UTF-16.
        let name_line = text.lines().nth(line as usize).unwrap_or("");
        let col = Self::byte_col_to_utf16(name_line, col);
        let len = word.encode_utf16().count() as u32;
        Ok(Some(vec![TypeHierarchyItem {
            name: word,
            kind: SymbolKind::CLASS,
            tags: None,
            detail: None,
            uri: uri.clone(),
            range: Range {
                start: Position { line, character: 0 },
                end: Position {
                    line,
                    character: col + len,
                },
            },
            selection_range: Range {
                start: Position {
                    line,
                    character: col,
                },
                end: Position {
                    line,
                    character: col + len,
                },
            },
            data: None,
        }]))
    }

    /// LSP-14 tahap 2a: supertypes dari item hierarki.
    async fn supertypes(
        &self,
        params: TypeHierarchySupertypesParams,
    ) -> JsonRpcResult<Option<Vec<TypeHierarchyItem>>> {
        let Some(text) = self.document_text(&params.item.uri) else {
            return Ok(None);
        };
        let syms = Self::document_symbols(&text);
        let names = Self::type_supertypes(&syms, &params.item.name);
        let items = Self::hierarchy_items(&params.item.uri, &text, &syms, &names);
        if items.is_empty() {
            return Ok(None);
        }
        Ok(Some(items))
    }

    /// LSP-14 tahap 2a: subtypes dari item hierarki.
    async fn subtypes(
        &self,
        params: TypeHierarchySubtypesParams,
    ) -> JsonRpcResult<Option<Vec<TypeHierarchyItem>>> {
        let Some(text) = self.document_text(&params.item.uri) else {
            return Ok(None);
        };
        let syms = Self::document_symbols(&text);
        let names = Self::type_subtypes(&syms, &params.item.name);
        let items = Self::hierarchy_items(&params.item.uri, &text, &syms, &names);
        if items.is_empty() {
            return Ok(None);
        }
        Ok(Some(items))
    }

    /// LSP-05 tahap 2a: prepare_rename — validasi kursor + kembalikan
    /// range kata dan placeholder (nama saat ini).
    async fn prepare_rename(
        &self,
        params: TextDocumentPositionParams,
    ) -> JsonRpcResult<Option<PrepareRenameResponse>> {
        let uri = &params.text_document.uri;
        let pos = params.position;
        let Some(text) = self.document_text(uri) else {
            return Ok(None);
        };
        let Some((line, s, e)) = Self::prepare_rename_range(&text, pos.line, pos.character) else {
            return Ok(None);
        };
        let placeholder = text
            .lines()
            .nth(line as usize)
            // LSP-26: s/e adalah kolom UTF-16 (bentuk Range), jadi
            // pemotongan placeholder memakai helper char→byte.
            .map(|l| Self::char_range_slice(l, s, e))
            .unwrap_or_default();
        Ok(Some(PrepareRenameResponse::RangeWithPlaceholder {
            range: Range {
                start: Position { line, character: s },
                end: Position { line, character: e },
            },
            placeholder,
        }))
    }

    /// Rename (LSP-05 tahap 1+2): rename identifier di seluruh dokumen DAN
    /// lintas file (dokumen terbuka + indeks disk).
    async fn rename(&self, params: RenameParams) -> JsonRpcResult<Option<WorkspaceEdit>> {
        let uri = &params.text_document_position.text_document.uri;
        let pos = params.text_document_position.position;
        let Some(text) = self.document_text(uri) else {
            return Ok(None);
        };
        // Review R194 BUG-3: validasi (nama baru + kata lama) SEBELUM scan
        // disk — input invalid / no-op tidak boleh membayar pemindaian
        // workspace penuh.
        if !Self::is_valid_identifier(&params.new_name) {
            return Err(tower_lsp::jsonrpc::Error::invalid_params(format!(
                "'{}' bukan identifier SystemVerilog yang valid",
                params.new_name
            )));
        }
        let line_text = text.lines().nth(pos.line as usize).unwrap_or("");
        // Review R194 NIT-1/NIT-3: satu guard untuk kursor bukan identifier,
        // keyword, literal angka, dan fragmen literal (`8'd5`).
        let Some((word, _, _)) = Self::rename_word_at_position(line_text, pos.character) else {
            return Err(tower_lsp::jsonrpc::Error::invalid_params(
                "kursor tidak berada di atas identifier yang valid",
            ));
        };
        if word == params.new_name {
            return Ok(Some(WorkspaceEdit::new(Default::default())));
        }
        let docs =
            workspace_index::ensure_doc(self.collect_workspace_docs().await, uri.as_str(), &text);
        match Self::compute_rename_edits_multi(
            &docs,
            &word,
            &params.new_name,
            MAX_CROSS_FILE_REFERENCES,
        ) {
            Ok(hits) => {
                let mut changes: std::collections::HashMap<
                    lsp_types::Url,
                    Vec<lsp_types::TextEdit>,
                > = std::collections::HashMap::new();
                for (u, line, start, end) in hits {
                    let Ok(file_uri) = Url::parse(&u) else {
                        continue;
                    };
                    let edit = lsp_types::TextEdit {
                        range: Range {
                            start: Position {
                                line,
                                character: start,
                            },
                            end: Position {
                                line,
                                character: end,
                            },
                        },
                        new_text: params.new_name.clone(),
                    };
                    changes.entry(file_uri).or_default().push(edit);
                }
                Ok(Some(WorkspaceEdit::new(changes)))
            }
            Err(msg) => Err(tower_lsp::jsonrpc::Error::invalid_params(msg)),
        }
    }

    /// Hover (LSP-06 tahap 1): konteks deklarasi identifier.
    async fn hover(&self, params: lsp_types::HoverParams) -> JsonRpcResult<Option<Hover>> {
        let uri = &params.text_document_position_params.text_document.uri;
        let pos = params.text_document_position_params.position;
        let Some(text) = self.document_text(uri) else {
            return Ok(None);
        };
        match Self::hover_info(&text, pos.line, pos.character) {
            Some(markdown) => Ok(Some(Hover {
                contents: HoverContents::Scalar(MarkedString::LanguageString(LanguageString {
                    language: "markdown".into(),
                    value: markdown,
                })),
                range: None,
            })),
            None => Ok(None),
        }
    }

    /// Document symbol / outline (LSP-12 tahap 1).
    async fn document_symbol(
        &self,
        params: lsp_types::DocumentSymbolParams,
    ) -> JsonRpcResult<Option<lsp_types::DocumentSymbolResponse>> {
        let uri = &params.text_document.uri;
        let Some(text) = self.document_text(uri) else {
            return Ok(None);
        };
        // LSP-28: kumpulkan baris SEKALI (to_lsp dipanggil per simbol).
        let lines: Vec<&str> = text.lines().collect();
        let symbols: Vec<DocumentSymbol> = Self::document_symbols(&text)
            .into_iter()
            .map(|s| s.to_lsp(&lines))
            .collect();
        Ok(Some(lsp_types::DocumentSymbolResponse::Nested(symbols)))
    }

    /// Autocomplete (LSP-02 tahap 1).
    async fn completion(
        &self,
        params: CompletionParams,
    ) -> JsonRpcResult<Option<CompletionResponse>> {
        let uri = &params.text_document_position.text_document.uri;
        let pos = params.text_document_position.position;
        let Some(text) = self.document_text(uri) else {
            return Ok(None);
        };
        let items: Vec<CompletionItem> = Self::compute_completions(&text, pos.line, pos.character)
            .into_iter()
            .map(|(label, kind)| {
                let snippet = Self::snippet_for_keyword(&label);
                let lsp_kind = DocSymbol::completion_kind(kind);
                let detail = Self::completion_detail(lsp_kind, snippet.is_some());
                CompletionItem {
                    label,
                    kind: Some(lsp_kind),
                    detail,
                    insert_text: snippet.map(|s| s.to_string()),
                    insert_text_format: snippet.map(|_| InsertTextFormat::SNIPPET),
                    ..Default::default()
                }
            })
            .collect();
        if items.is_empty() {
            return Ok(None);
        }
        Ok(Some(CompletionResponse::Array(items)))
    }

    /// LSP-17: Completion resolve — add documentation/detail to a completion item.
    async fn completion_resolve(&self, mut item: CompletionItem) -> JsonRpcResult<CompletionItem> {
        // LSP-02 tahap 2c: isi detail bila handler lama (atau klien) belum ada.
        item.detail = Self::resolve_detail(item.detail, item.kind, item.insert_text_format);
        // Add documentation based on kind.
        let doc =
            match item.kind {
                Some(CompletionItemKind::MODULE) => Some(lsp_types::Documentation::String(
                    format!("SystemVerilog module `{}`", item.label),
                )),
                Some(CompletionItemKind::FUNCTION) => Some(lsp_types::Documentation::String(
                    format!("SystemVerilog function `{}`", item.label),
                )),
                Some(CompletionItemKind::CLASS) => Some(lsp_types::Documentation::String(format!(
                    "SystemVerilog class `{}`",
                    item.label
                ))),
                Some(CompletionItemKind::INTERFACE) => Some(lsp_types::Documentation::String(
                    format!("SystemVerilog interface `{}`", item.label),
                )),
                Some(CompletionItemKind::KEYWORD) => Some(lsp_types::Documentation::String(
                    format!("SystemVerilog keyword `{}`", item.label),
                )),
                Some(CompletionItemKind::VARIABLE) => Some(lsp_types::Documentation::String(
                    format!("Signal/variable `{}`", item.label),
                )),
                Some(CompletionItemKind::CONSTANT) => Some(lsp_types::Documentation::String(
                    format!("Parameter `{}`", item.label),
                )),
                _ => None,
            };
        if doc.is_some() {
            item.documentation = doc;
        }
        Ok(item)
    }

    /// LSP-16: Signature help — parameter hints saat typing function call.
    async fn signature_help(
        &self,
        params: lsp_types::SignatureHelpParams,
    ) -> JsonRpcResult<Option<lsp_types::SignatureHelp>> {
        let uri = &params.text_document_position_params.text_document.uri;
        let pos = params.text_document_position_params.position;
        let Some(text) = self.document_text(uri) else {
            return Ok(None);
        };
        let Some(line_text) = text.lines().nth(pos.line as usize) else {
            return Ok(None);
        };
        let Some((func_name, active_param)) = Self::signature_context(line_text, pos.character)
        else {
            return Ok(None);
        };
        let Some((label, params_list)) = Self::find_function_signature(&text, &func_name) else {
            return Ok(None);
        };
        let parameters: Vec<lsp_types::ParameterInformation> = params_list
            .iter()
            .map(|p| lsp_types::ParameterInformation {
                label: lsp_types::ParameterLabel::Simple(p.clone()),
                documentation: None,
            })
            .collect();
        Ok(Some(lsp_types::SignatureHelp {
            signatures: vec![lsp_types::SignatureInformation {
                label,
                documentation: None,
                parameters: Some(parameters),
                active_parameter: None,
            }],
            active_signature: Some(0),
            active_parameter: Some(active_param),
        }))
    }

    /// Workspace symbol search (LSP-11 tahap 1+2): dokumen terbuka + indeks
    /// file sumber di DISK (di bawah root workspace dari `initialize`).
    async fn symbol(
        &self,
        params: WorkspaceSymbolParams,
    ) -> JsonRpcResult<Option<Vec<SymbolInformation>>> {
        let docs = self.collect_workspace_docs().await;
        let hits = Self::search_workspace_symbols(&docs, &params.query);
        // LSP-28: baris per dokumen dikumpulkan SEKALI (bukan per hit).
        let lines_by_uri: std::collections::HashMap<&str, Vec<&str>> = docs
            .iter()
            .map(|(u, t)| (u.as_str(), t.lines().collect()))
            .collect();
        let mut out = Vec::new();
        for h in hits {
            let Ok(uri) = Url::parse(&h.uri) else {
                continue;
            };
            let lines = lines_by_uri
                .get(h.uri.as_str())
                .map(|v| v.as_slice())
                .unwrap_or(&[]);
            let range = Self::ws_symbol_range(lines, &h);
            out.push(SymbolInformation {
                name: h.name,
                kind: DocSymbol {
                    name: String::new(),
                    kind: h.kind,
                    line: 0,
                    col: 0,
                    children: Vec::new(),
                    base: None,
                    name_col: 0,
                }
                .lsp_kind(),
                tags: None,
                #[allow(deprecated)]
                deprecated: None,
                location: Location { uri, range },
                container_name: None,
            });
        }
        if out.is_empty() {
            return Ok(None);
        }
        Ok(Some(out))
    }

    /// Folding range (LSP-15).
    async fn folding_range(
        &self,
        params: FoldingRangeParams,
    ) -> JsonRpcResult<Option<Vec<FoldingRange>>> {
        let uri = &params.text_document.uri;
        let Some(text) = self.document_text(uri) else {
            return Ok(None);
        };
        let ranges = Self::compute_folding_ranges(&text)
            .into_iter()
            .map(|(start, end)| FoldingRange {
                start_line: start,
                start_character: None,
                end_line: end,
                end_character: None,
                kind: Some(FoldingRangeKind::Region),
                collapsed_text: None,
            })
            .collect();
        Ok(Some(ranges))
    }

    /// Semantic tokens full (LSP-07 tahap 1+2c: simpan cache + result_id
    /// untuk delta update).
    async fn semantic_tokens_full(
        &self,
        params: SemanticTokensParams,
    ) -> JsonRpcResult<Option<SemanticTokensResult>> {
        let uri = &params.text_document.uri;
        let Some(text) = self.document_text(uri) else {
            return Ok(None);
        };
        let tokens = Self::compute_semantic_tokens(&text);
        let rid = self
            .semantic_seq
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            .to_string();
        if let Ok(mut cache) = self.semantic_cache.lock() {
            cache.insert(uri.as_str().to_string(), (rid.clone(), tokens.clone()));
        }
        Ok(Some(SemanticTokensResult::Tokens(SemanticTokens {
            result_id: Some(rid),
            data: tokens,
        })))
    }

    /// Semantic tokens delta (LSP-07 tahap 2c): edit dari previous_result_id.
    /// Id tak dikenal → full Tokens (bukan error, sesuai LSP).
    async fn semantic_tokens_full_delta(
        &self,
        params: SemanticTokensDeltaParams,
    ) -> JsonRpcResult<Option<SemanticTokensFullDeltaResult>> {
        let uri = &params.text_document.uri;
        let Some(text) = self.document_text(uri) else {
            return Ok(None);
        };
        let tokens = Self::compute_semantic_tokens(&text);
        let prev = self
            .semantic_cache
            .lock()
            .ok()
            .and_then(|c| c.get(uri.as_str()).cloned());
        // Cache miss / id mismatch → full Tokens DENGAN result_id baru
        // (agar client bisa delta berikutnya; cache ikut diperbarui).
        let matched = matches!(
            &prev,
            Some((prev_id, _)) if *prev_id == params.previous_result_id
        );
        if !matched {
            let rid = self
                .semantic_seq
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                .to_string();
            if let Ok(mut cache) = self.semantic_cache.lock() {
                cache.insert(uri.as_str().to_string(), (rid.clone(), tokens.clone()));
            }
            return Ok(Some(SemanticTokensFullDeltaResult::Tokens(
                SemanticTokens {
                    result_id: Some(rid),
                    data: tokens,
                },
            )));
        }
        let prev_tokens = prev.map(|(_, t)| t).unwrap_or_default();
        let edits = Self::semantic_tokens_delta(&prev_tokens, &tokens);
        let rid = self
            .semantic_seq
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            .to_string();
        if let Ok(mut cache) = self.semantic_cache.lock() {
            cache.insert(uri.as_str().to_string(), (rid.clone(), tokens));
        }
        Ok(Some(SemanticTokensFullDeltaResult::TokensDelta(
            SemanticTokensDelta {
                result_id: Some(rid),
                edits,
            },
        )))
    }

    /// Semantic tokens range (LSP-07 tahap 2b).
    async fn semantic_tokens_range(
        &self,
        params: SemanticTokensRangeParams,
    ) -> JsonRpcResult<Option<SemanticTokensRangeResult>> {
        let uri = &params.text_document.uri;
        let Some(text) = self.document_text(uri) else {
            return Ok(None);
        };
        let tokens =
            Self::semantic_tokens_in_range(&text, params.range.start.line, params.range.end.line);
        Ok(Some(SemanticTokensRangeResult::Tokens(SemanticTokens {
            result_id: None,
            data: tokens,
        })))
    }

    /// LSP-20: Document formatting — format the entire document.
    async fn formatting(
        &self,
        params: lsp_types::DocumentFormattingParams,
    ) -> JsonRpcResult<Option<Vec<lsp_types::TextEdit>>> {
        let uri = &params.text_document.uri;
        let Some(text) = self.document_text(uri) else {
            return Ok(None);
        };
        let indent_width = params.options.tab_size as usize;
        let formatted = Self::format_source(&text, indent_width);
        if formatted == text {
            return Ok(None);
        }
        // Replace entire document.
        let line_count = text.lines().count() as u32;
        let last_line_len = text
            .lines()
            .last()
            .map(|l| l.encode_utf16().count() as u32)
            .unwrap_or(0);
        Ok(Some(vec![lsp_types::TextEdit {
            range: Range {
                start: Position::new(0, 0),
                end: Position::new(line_count, last_line_len),
            },
            new_text: formatted,
        }]))
    }

    /// LSP-10: Code actions — quick-fix from diagnostic FixItHint.
    async fn code_action(
        &self,
        params: CodeActionParams,
    ) -> JsonRpcResult<Option<CodeActionResponse>> {
        let uri = &params.text_document.uri;
        let Some(text) = self.document_text(uri) else {
            return Ok(None);
        };
        let mut actions: CodeActionResponse = Vec::new();
        for diag in &params.context.diagnostics {
            // Generate code actions from diagnostic message patterns.
            if let Some(actions_for_diag) = Self::actions_from_diagnostic(&text, diag, uri) {
                actions.extend(actions_for_diag);
            }
        }
        if actions.is_empty() {
            return Ok(None);
        }
        Ok(Some(actions))
    }

    /// LSP-08: Code lens — inline annotations above modules and functions.
    async fn code_lens(&self, params: CodeLensParams) -> JsonRpcResult<Option<Vec<CodeLens>>> {
        let uri = &params.text_document.uri;
        let Some(text) = self.document_text(uri) else {
            return Ok(None);
        };
        let lenses = Self::compute_code_lens(&text, uri);
        if lenses.is_empty() {
            return Ok(None);
        }
        Ok(Some(lenses))
    }

    /// LSP-24: Selection range — smart selection (word → statement → scope).
    async fn selection_range(
        &self,
        params: SelectionRangeParams,
    ) -> JsonRpcResult<Option<Vec<SelectionRange>>> {
        let uri = &params.text_document.uri;
        let Some(text) = self.document_text(uri) else {
            return Ok(None);
        };
        let mut result = Vec::new();
        for pos in &params.positions {
            let range = compute_selection_range(&text, pos.line, pos.character);
            result.push(range);
        }
        if result.is_empty() {
            return Ok(None);
        }
        Ok(Some(result))
    }

    /// LSP-22: Color provider — detect hex color literals (#RRGGBB).
    async fn document_color(
        &self,
        params: lsp_types::DocumentColorParams,
    ) -> JsonRpcResult<Vec<ColorInformation>> {
        let uri = &params.text_document.uri;
        let Some(text) = self.document_text(uri) else {
            return Ok(Vec::new());
        };
        Ok(compute_document_colors(&text))
    }

    /// LSP-22: Color presentation — convert color to hex string.
    async fn color_presentation(
        &self,
        params: ColorPresentationParams,
    ) -> JsonRpcResult<Vec<ColorPresentation>> {
        let r = (params.color.red * 255.0) as u8;
        let g = (params.color.green * 255.0) as u8;
        let b = (params.color.blue * 255.0) as u8;
        let label = format!("#{:02X}{:02X}{:02X}", r, g, b);
        Ok(vec![ColorPresentation {
            label: label.clone(),
            text_edit: Some(lsp_types::TextEdit {
                range: params.range,
                new_text: label,
            }),
            additional_text_edits: None,
        }])
    }

    /// LSP-23: Linked editing range — select matching words for simultaneous edit.
    async fn linked_editing_range(
        &self,
        params: LinkedEditingRangeParams,
    ) -> JsonRpcResult<Option<LinkedEditingRanges>> {
        let uri = &params.text_document_position_params.text_document.uri;
        let pos = params.text_document_position_params.position;
        let Some(text) = self.document_text(uri) else {
            return Ok(None);
        };
        let Some(line_text) = text.lines().nth(pos.line as usize) else {
            return Ok(None);
        };
        // Extract word at cursor (pos.character = kolom UTF-16, LSP-29).
        let bytes = line_text.as_bytes();
        let ch = completions::utf16_index_to_byte(line_text, pos.character as usize);
        let is_ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
        if ch >= bytes.len() || !is_ident(bytes[ch]) {
            return Ok(None);
        }
        let mut start = ch;
        while start > 0 && is_ident(bytes[start - 1]) {
            start -= 1;
        }
        let mut end = ch;
        while end < bytes.len() && is_ident(bytes[end]) {
            end += 1;
        }
        if start >= end {
            return Ok(None);
        }
        let word = &line_text[start..end];
        if word.len() < 2 {
            return Ok(None);
        }
        let ranges = Self::word_occurrence_ranges(&text, word);
        if ranges.len() < 2 {
            return Ok(None);
        }
        Ok(Some(LinkedEditingRanges {
            ranges,
            word_pattern: Some(format!("\\b{}\\b", word)),
        }))
    }

    /// Text document didClose — clear diagnostics + evict caches
    /// (LSP-07 tahap 2c: semantic_cache ikut dibuang agar tak basi).
    async fn did_close(&self, params: lsp_types::DidCloseTextDocumentParams) {
        let key = params.text_document.uri.as_str().to_string();
        if let Ok(mut docs) = self.documents.lock() {
            docs.remove(&key);
        }
        if let Ok(mut cache) = self.semantic_cache.lock() {
            cache.remove(&key);
        }
        self.client
            .send_notification::<PublishDiagnostics>(PublishDiagnosticsParams {
                uri: params.text_document.uri,
                diagnostics: vec![],
                version: None,
            })
            .await;
    }

    // ── LSP-13: Call Hierarchy (core function — sync) ──
    // NOTE: tower-lsp 0.20 tidak expose call_hierarchy_incoming/outgoing
    // di trait LanguageServer. Capability didaftarkan di ServerCapabilities
    // untuk client yang mendukung, tapi handler belum ter-wire.
    // Core logic tersedia via compute_call_hierarchy() untuk testing.

    // ── LSP-14: Type Hierarchy ──
    // NOTE: SystemVerilog has no class inheritance tree exposed via LSP natively.
    // This provides a simple supertype/subtype view for class extends chains.
}

/// Apply an incremental text change to a document string (LSP-18).
fn apply_text_change(text: &mut String, range: Range, new_text: &str) {
    // Convert (line, character) to byte offset.
    let start_offset = position_to_offset(text, range.start);
    let end_offset = position_to_offset(text, range.end);

    // Replace the byte range.
    if start_offset <= end_offset && end_offset <= text.len() {
        text.replace_range(start_offset..end_offset, new_text);
    }
}

/// Convert a Position (line, character) to a byte offset in the text.
///
/// LSP-27/29: pos.character adalah kolom UTF-16, sedangkan slicing String
/// butuh offset byte. Fungsi ini juga menangani LF maupun CRLF: str::lines()
/// membuang '\r', sehingga akumulasi len+1 menggeser offset pada dokumen
/// CRLF — edit mendarat di tengah karakter dan replace_range panic.
/// Lebar (unit UTF-16) karakter pada kolom byte `byte_col` — untuk range
/// caret diagnostic. Emoji = 2 agar range tidak membelah surrogate pair.
/// Kolom di luar baris / bukan batas karakter = 1 (kolom lexer selalu di
/// batas karakter, jadi kasus itu hanya jaring pengaman).
fn caret_width_utf16(line: &str, byte_col: u32) -> u32 {
    line.get(byte_col as usize..)
        .and_then(|rest| rest.chars().next())
        .map(|c| c.len_utf16() as u32)
        .unwrap_or(1)
}

fn position_to_offset(text: &str, pos: Position) -> usize {
    let mut line_start = 0usize;
    for (i, raw) in text.split_inclusive('\n').enumerate() {
        if i == pos.line as usize {
            // '\r' hanya bagian pemisah bila chunk memang diakhiri '\n'
            // (lone CR di akhir file tetap dihitung sebagai karakter).
            let content = match raw.strip_suffix('\n') {
                Some(rest) => rest.strip_suffix('\r').unwrap_or(rest),
                None => raw,
            };
            let byte = completions::utf16_index_to_byte(content, pos.character as usize);
            return line_start + byte;
        }
        line_start += raw.len();
    }
    // Baris di luar jangkauan -> clamp ke akhir teks (edit dianggap di EOF).
    text.len()
}

/// LSP-24: Compute selection range — nested ranges from word → line → scope.
fn compute_selection_range(text: &str, line: u32, character: u32) -> SelectionRange {
    let lines: Vec<&str> = text.lines().collect();
    let line_idx = line as usize;

    // Innermost: the word at cursor.
    let word_range = if let Some(line_text) = lines.get(line_idx) {
        let bytes = line_text.as_bytes();
        let ch = completions::utf16_index_to_byte(line_text, character as usize);
        let is_ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
        let mut start = ch.min(bytes.len());
        while start > 0 && is_ident(bytes[start - 1]) {
            start -= 1;
        }
        let mut end = ch.min(bytes.len());
        while end < bytes.len() && is_ident(bytes[end]) {
            end += 1;
        }
        if start < end {
            // start/end = offset byte hasil walk; LSP memakai kolom UTF-16.
            let start_col = line_text[..start].encode_utf16().count() as u32;
            let end_col = line_text[..end].encode_utf16().count() as u32;
            Range::new(Position::new(line, start_col), Position::new(line, end_col))
        } else {
            // Tidak ada identifier: pilih karakter di kursor. Lebar = unit
            // UTF-16 karakter itu (emoji = 2) agar tidak membelah surrogate
            // pair; kursor di akhir baris memakai lebar 1.
            let width = line_text
                .get(ch..)
                .and_then(|rest| rest.chars().next())
                .map(|c| c.len_utf16() as u32)
                .unwrap_or(1);
            Range::new(
                Position::new(line, character),
                Position::new(line, character + width),
            )
        }
    } else {
        Range::new(
            Position::new(line, character),
            Position::new(line, character + 1),
        )
    };

    // Middle: the entire line (kolom = jumlah unit UTF-16, bukan byte).
    let line_range = Range::new(
        Position::new(line, 0),
        Position::new(
            line,
            lines
                .get(line_idx)
                .map(|l| l.encode_utf16().count() as u32)
                .unwrap_or(0),
        ),
    );

    // Outermost: enclosing scope (module/class/function/end → start).
    let scope_range = find_enclosing_scope(&lines, line_idx).unwrap_or(Range::new(
        Position::new(0, 0),
        Position::new(lines.len() as u32, 0),
    ));

    // Spec LSP: range teratas = yang TERKECIL; parent = range yang memuatnya.
    // Urutan: word → line → scope (sebelumnya terbalik sehingga Expand
    // Selection langsung memilih seluruh module).
    SelectionRange {
        range: word_range,
        parent: Some(Box::new(SelectionRange {
            range: line_range,
            parent: Some(Box::new(SelectionRange {
                range: scope_range,
                parent: None,
            })),
        })),
    }
}

/// Find the enclosing scope range for a given line.
fn find_enclosing_scope(lines: &[&str], target_line: usize) -> Option<Range> {
    // EOF setelah newline terakhir: posisi sah tapi tidak ada baris →
    // tanpa guard ini lines[i] panic (request selectionRange di ujung file).
    if target_line >= lines.len() {
        return None;
    }
    const OPEN_KW: &[&str] = &[
        "module",
        "macromodule",
        "interface",
        "package",
        "class",
        "checker",
        "function",
        "task",
        "program",
    ];
    const CLOSE_KW: &[&str] = &[
        "endmodule",
        "endinterface",
        "endpackage",
        "endclass",
        "endchecker",
        "endfunction",
        "endtask",
        "endprogram",
    ];

    // Walk backward from target line to find opening keyword.
    let mut depth = 0i32;
    for i in (0..=target_line).rev() {
        let trimmed = lines[i].trim();
        let first = trimmed.split_whitespace().next().unwrap_or("");
        if CLOSE_KW.contains(&first) {
            depth += 1;
        } else if OPEN_KW.contains(&first) {
            if depth == 0 {
                // Found the opening keyword. Now find the matching end.
                let mut end_depth = 0i32;
                for (j, line) in lines.iter().enumerate().skip(i) {
                    let t = line.trim();
                    let f = t.split_whitespace().next().unwrap_or("");
                    if OPEN_KW.contains(&f) {
                        end_depth += 1;
                    } else if CLOSE_KW.contains(&f) {
                        end_depth -= 1;
                        if end_depth == 0 {
                            return Some(Range::new(
                                Position::new(i as u32, 0),
                                // Kolom akhir = jumlah unit UTF-16 (bukan byte).
                                Position::new(j as u32, line.encode_utf16().count() as u32),
                            ));
                        }
                    }
                }
                // Unclosed scope.
                return Some(Range::new(
                    Position::new(i as u32, 0),
                    Position::new(lines.len() as u32, 0),
                ));
            } else {
                depth -= 1;
            }
        }
    }
    None
}

/// LSP-22: Compute document colors from hex color literals.
fn compute_document_colors(text: &str) -> Vec<ColorInformation> {
    let mut colors = Vec::new();
    for (line_idx, line) in text.lines().enumerate() {
        // Skip comments.
        let trimmed = line.trim_start();
        if trimmed.starts_with("//") {
            continue;
        }
        // Find #RRGGBB patterns.
        // LSP-27: i dari match_indices adalah offset BYTE, sedangkan kolom LSP
        // adalah kolom UTF-16. Ambil 6 karakter (bukan 6 byte) supaya
        // pemotongan tidak panic di tengah karakter multi-byte (#abcdee-acute).
        for (i, _) in line.match_indices('#') {
            let start_char = line[..i].encode_utf16().count() as u32;
            let hex: String = line[i + 1..].chars().take(6).collect();
            if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
                continue;
            }
            let parse = |s: &str| u8::from_str_radix(s, 16).ok();
            if let (Some(r), Some(g), Some(b)) =
                (parse(&hex[0..2]), parse(&hex[2..4]), parse(&hex[4..6]))
            {
                colors.push(ColorInformation {
                    range: Range::new(
                        Position::new(line_idx as u32, start_char),
                        Position::new(line_idx as u32, start_char + 7),
                    ),
                    color: lsp_types::Color {
                        red: r as f32 / 255.0,
                        green: g as f32 / 255.0,
                        blue: b as f32 / 255.0,
                        alpha: 1.0,
                    },
                });
            }
        }
    }
    colors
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
