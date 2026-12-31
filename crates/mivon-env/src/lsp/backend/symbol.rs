use lsp_types::{CompletionItemKind, DocumentSymbol, Position, Range, SymbolKind};

/// Simbol dokumen yang dihitung dari AST/teks untuk workspace symbol +
/// go-to-definition (LSP-03/LSP-11).
#[derive(Debug)]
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
    pub(crate) const KIND_MODULE: u8 = 0;
    pub(crate) const KIND_INTERFACE: u8 = 1;
    pub(crate) const KIND_PACKAGE: u8 = 2;
    pub(crate) const KIND_CLASS: u8 = 3;
    pub(crate) const KIND_FUNCTION: u8 = 4;
    pub(crate) const KIND_CONSTANT: u8 = 5;
    pub(crate) const KIND_VARIABLE: u8 = 6;
    pub(crate) const KIND_KEYWORD: u8 = 7;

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
    pub(crate) fn to_lsp(&self, lines: &[&str]) -> DocumentSymbol {
        let line = lines.get(self.line as usize).copied().unwrap_or("");
        let line_end = line.encode_utf16().count() as u32;
        let name_start = byte_col_to_utf16(line, self.name_col);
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

/// Konversi kolom byte → kolom UTF-16 (untuk Range LSP).
pub(crate) fn byte_col_to_utf16(line: &str, byte_col: u32) -> u32 {
    let mut b = (byte_col as usize).min(line.len());
    while b > 0 && !line.is_char_boundary(b) {
        b -= 1;
    }
    line[..b].encode_utf16().count() as u32
}
