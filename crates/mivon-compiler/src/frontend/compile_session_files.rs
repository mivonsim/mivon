use super::*;

impl CompileSession {
    pub(crate) fn auto_include_missing_packages(&self, files: &mut Vec<PathBuf>) {
        use std::collections::HashSet;
        let mut have: HashSet<PathBuf> = files.iter().cloned().collect();
        let mut basename_set: HashSet<String> = files
            .iter()
            .filter_map(|p| p.file_name().map(|b| b.to_string_lossy().into_owned()))
            .collect();
        // Multi-pass: paket yang baru ditambahkan juga bisa meng-import paket
        // lain yang hilang. Biasanya 1-2 pass sudah selasai.
        for _pass in 0..4 {
            let snapshot = files.clone();
            let mut added = false;
            for src in &snapshot {
                let text = match std::fs::read_to_string(src) {
                    Ok(t) => t,
                    Err(_) => continue,
                };
                let dir = src.parent().map(|d| d.to_path_buf());
                let bytes = text.as_bytes();
                let mut idx = 0usize;
                while idx < bytes.len() {
                    if bytes.get(idx..idx + 6) == Some(b"import") {
                        let after = idx + 6;
                        let mut start = after;
                        while start < bytes.len() && bytes[start].is_ascii_whitespace() {
                            start += 1;
                        }
                        let mut end = start;
                        while end < bytes.len()
                            && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_')
                        {
                            end += 1;
                        }
                        let pkg = &text[start..end];
                        if !pkg.is_empty() {
                            let has = basename_set.contains(&format!("{}.sv", pkg))
                                || basename_set.contains(&format!("{}.svh", pkg));
                            if !has {
                                if let Some(ref d) = dir {
                                    for ext in ["sv", "svh"] {
                                        let cand = d.join(format!("{}.{}", pkg, ext));
                                        if cand.is_file() && have.insert(cand.clone()) {
                                            if let Some(b) = cand
                                                .file_name()
                                                .map(|b| b.to_string_lossy().into_owned())
                                            {
                                                basename_set.insert(b);
                                            }
                                            files.push(cand);
                                            added = true;
                                        }
                                    }
                                }
                            }
                        }
                        idx = end.max(after);
                    } else {
                        idx += 1;
                    }
                }
            }
            if !added {
                break;
            }
        }
    }

    pub fn compile_incremental(
        &mut self,
        force_changed: &[PathBuf],
    ) -> Result<(Design, &ModuleIndex), SimError> {
        // Mark explicitly-changed files as dirty
        for path in force_changed {
            self.incremental.mark_changed(path);
            self.cache.on_file_changed(path);
            // Remove from cache so they get re-processed
            self.prev_checksums.remove(path);
            self.prev_designs.remove(path);
            self.prev_combined_sources.remove(path);
        }

        // Re-compile (will skip unchanged files automatically)
        self.compile()
    }

    pub(crate) fn metadata_fingerprint(&self, path: &PathBuf) -> u64 {
        std::fs::metadata(path)
            .map(|m| {
                let mtime = m
                    .modified()
                    .map(|t| {
                        t.duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_nanos() as u64
                    })
                    .unwrap_or(0);
                let len = m.len();
                // Combine mtime and size into a simple hash
                mtime.wrapping_mul(6364136223846793005).wrapping_add(len)
            })
            .unwrap_or(0)
    }

    pub(crate) fn detect_changed(&self, files: &[PathBuf]) -> HashSet<PathBuf> {
        // If no previous state, everything is "changed" — first-run shortcut
        if self.prev_checksums.is_empty() {
            return files.iter().cloned().collect();
        }

        let mut changed = HashSet::new();
        for path in files {
            let current = self.metadata_fingerprint(path);
            let prev = self.prev_checksums.get(path);
            match prev {
                Some(cksum) if *cksum == current => {
                    // File unchanged — skip
                }
                _ => {
                    // File changed or new — add to changed set
                    changed.insert(path.clone());
                }
            }
        }
        changed
    }

    pub(crate) fn discover_files(&mut self) -> Result<Vec<PathBuf>, SimError> {
        // Fase 6: libfiles ikut dikompilasi (sebelumnya diabaikan discover →
        // `--libfile` diam-diam tak berpengaruh di run_fast). Sources dulu
        // (urutan = semantik override), lalu libfiles yang belum terdaftar.
        let mut files: Vec<PathBuf> = if !self.config.sources.is_empty() {
            // File template (*.tpl*) bukan SystemVerilog — di-skip global.
            // Sebagian besar jalur (filelist/tool) sudah memfilter di source
            // discovery; filter ini pengaman terakhir untuk pemanggil API yang
            // memasang sources manual.
            let has_tpl = self
                .config
                .sources
                .iter()
                .any(|p| mivon_core::template::is_template_source(p));
            let files: Vec<PathBuf> = self
                .config
                .sources
                .iter()
                .filter(|p| !mivon_core::template::is_template_source(p))
                .cloned()
                .collect();
            if has_tpl && files.is_empty() {
                return Err(SimError::with_diag(
                    DiagCode::ModuleNotFound,
                    "semua source file adalah template (*.tpl*) — bukan SystemVerilog",
                ));
            }
            if has_tpl {
                eprintln!(
                    "warning: compile: melewati {} file template (*.tpl*) — bukan SystemVerilog",
                    self.config.sources.len() - files.len()
                );
            }
            files
        } else if self.config.auto_incdirs {
            let result = FileDiscovery::scan_dir(".", &DiscoveryOptions::default());
            self.timing.discovery_us = result.scan_time_ms * 1000;
            result.files.iter().map(|f| f.path.clone()).collect()
        } else {
            return Err(SimError::with_diag(
                DiagCode::ModuleNotFound,
                "no source files configured",
            ));
        };
        // Fase 6: gabung libfiles (bukan template, belum terdaftar).
        for lib in &self.config.libfiles {
            if !mivon_core::template::is_template_source(lib) && !files.contains(lib) {
                files.push(lib.clone());
            }
        }
        Ok(files)
    }

    pub(crate) fn build_index_and_deps(
        &mut self,
        files: &[PathBuf],
        designs: &[Design],
        checksums: &HashMap<PathBuf, u64>,
    ) -> Result<(), SimError> {
        // Temporary mapping: module_name → NodeId (for edge building)
        let mut module_to_node: HashMap<Symbol, crate::scheduler::dag::NodeId> = HashMap::new();

        // ── Pass 1: Insert into index, create DAG nodes, register files ──
        for (i, design) in designs.iter().enumerate() {
            let path = &files[i];
            let checksum = checksums
                .get(path)
                .copied()
                .unwrap_or_else(|| compute_checksum(&std::fs::read(path).unwrap_or_default()));

            let mut module_nodes = Vec::new();

            for module in &design.modules {
                let instance_names: Vec<Symbol> = module
                    .items
                    .iter()
                    .filter_map(|item| {
                        if let mivon_ast::ModuleItem::Instance(inst) = item {
                            Some(inst.module_name)
                        } else {
                            None
                        }
                    })
                    .collect();
                let imports: Vec<(Symbol, Symbol)> = module
                    .items
                    .iter()
                    .filter_map(|item| {
                        if let mivon_ast::ModuleItem::Import {
                            package,
                            item: import_item,
                        } = item
                        {
                            Some((*package, *import_item))
                        } else {
                            None
                        }
                    })
                    .collect();

                self.module_index.insert(
                    module.name,
                    EntryKind::Module,
                    ModuleMeta {
                        name: module.name,
                        file: path.clone(),
                        file_checksum: checksum,
                        ports: module.ports.iter().map(|p| p.name).collect(),
                        params: module
                            .params
                            .iter()
                            .map(|p| ParamMeta {
                                name: p.name,
                                has_default: p.default.is_some(),
                                is_type: p.is_type_param,
                                is_local: false,
                            })
                            .collect(),
                        instances: instance_names.clone(),
                        imports,
                    },
                );

                // Create DAG node for this module
                let node_id = self.dep_graph.add_node(crate::scheduler::Task::ParseFile(
                    path.to_string_lossy().to_string(),
                ));
                module_nodes.push(node_id);
                module_to_node.insert(module.name, node_id);
            }

            for pkg in &design.packages {
                self.module_index.insert(
                    pkg.name,
                    EntryKind::Package,
                    ModuleMeta {
                        name: pkg.name,
                        file: path.clone(),
                        file_checksum: checksum,
                        ports: vec![],
                        params: vec![],
                        instances: vec![],
                        imports: vec![],
                    },
                );
            }

            // Register file in incremental tracker
            self.incremental.register_file(path, module_nodes, checksum);
        }

        // ── Pass 2: Build dependency edges ──
        // Module A instantiates module B → A depends on B (edge B → A)
        for design in designs.iter() {
            for module in &design.modules {
                let mod_sym = module.name;
                let Some(&from) = module_to_node.get(&mod_sym) else {
                    continue;
                };

                for item in &module.items {
                    if let mivon_ast::ModuleItem::Instance(inst) = item {
                        let inst_sym = inst.module_name;
                        if let Some(&to_node) = module_to_node.get(&inst_sym) {
                            // from (instantiator) depends on to (instantiated)
                            self.dep_graph.add_edge(from, to_node);
                        }
                    }
                }
            }
        }

        Ok(())
    }

}
