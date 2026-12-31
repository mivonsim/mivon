use super::*;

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
        let col = byte_col_to_utf16(name_line, col);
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
        Ok(Some(CompletionResponse::Array(items)))
    }
}
