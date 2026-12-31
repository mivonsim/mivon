use super::*;
use super::symbol::byte_col_to_utf16;

impl LspBackend {
    pub(crate) fn actions_from_diagnostic(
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
    pub(crate) fn parse_diagnostics(source: &str) -> Vec<Diagnostic> {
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
                .map(|l| byte_col_to_utf16(l, byte_col))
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
}
