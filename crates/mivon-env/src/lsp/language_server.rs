use super::*;

impl LanguageServer for LspBackend {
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
}
