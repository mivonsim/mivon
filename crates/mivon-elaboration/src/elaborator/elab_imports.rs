use super::super::util::*;
use super::Elaborator;
use super::*;
use mivon_ast::*;
use mivon_core::diagnostics::diagnostic::DiagCode;
use mivon_core::error::SimError;
use mivon_core::intern::Symbol;
use mivon_ir::*;
use std::collections::HashMap;

// Kumpulan impor package dan pemanggilan fungsi package.

impl Elaborator {
    pub(crate) fn collect_import_sets(&self) -> Vec<(Symbol, Symbol)> {
        let mut import_sets: Vec<(Symbol, Symbol)> = self.design.unit_imports.clone();
        if let Some(mod_name) = self.current_module {
            if let Some(module) = self.design.modules.iter().find(|m| m.name == mod_name) {
                for item in &module.items {
                    if let ModuleItem::Import {
                        package,
                        item: import_item,
                    } = item
                    {
                        import_sets.push((*package, *import_item));
                    }
                }
            }
        }
        import_sets
    }

    //     Cari package yang mengimpor fungsi plain-name (via `import pkg::*`/`import pkg::item`
    //     di $unit atau body module), lalu resolve fungsi package tersebut.
    pub(crate) fn elaborate_imported_package_func_call(
        &self,
        name: &str,
        args: &[Expr],
        signal_map: &HashMap<Symbol, SignalId>,
        signals: &[SignalInfo],
        line: usize,
        col: usize,
    ) -> Result<Option<IrExpr>, SimError> {
        let import_sets = self.collect_import_sets();
        let name_sym = Symbol::intern(name);
        for (package, import_item) in import_sets {
            let Some(pkg_items) = self.package_symbols.get(&package) else {
                continue;
            };
            let matched = if import_item.as_str() == "*" {
                matches!(pkg_items.get(&name_sym), Some(PackageItem::Function(_)))
            } else {
                import_item == name
                    && matches!(pkg_items.get(&name_sym), Some(PackageItem::Function(_)))
            };
            if matched {
                let ir = self.elaborate_package_func(
                    package.as_str(),
                    name,
                    args,
                    signal_map,
                    signals,
                    line,
                    col,
                )?;
                return Ok(Some(ir));
            }
        }
        // Fallback: fungsi plain-name yang dipanggil dari dalam body function
        // package (inline). Simbol di scope package harus ter-resolve dari
        // package asal, bukan hanya dari import module.
        if let Some(inline_pkg) = self.inline_func_pkg.get() {
            if let Some(pkg_items) = self.package_symbols.get(&inline_pkg) {
                if matches!(pkg_items.get(&name_sym), Some(PackageItem::Function(_))) {
                    let ir = self.elaborate_package_func(
                        inline_pkg.as_str(),
                        name,
                        args,
                        signal_map,
                        signals,
                        line,
                        col,
                    )?;
                    return Ok(Some(ir));
                }
            }
        }
        // Fallback 2: fungsi package yang disalin ke body module via `import pkg::func`.
        // Setelah AST inline pass, body function berisi panggilan fungsi saudara plain-name
        // yang berasal dari package yang sama dengan fungsi yang disalin.
        if let Some(mod_name) = self.current_module {
            if let Some(src_pkgs) = self.func_source_pkg.get(&mod_name) {
                let mut seen: Vec<Symbol> = Vec::new();
                for &pkg in src_pkgs.values() {
                    if seen.contains(&pkg) {
                        continue;
                    }
                    seen.push(pkg);
                    if let Some(pkg_items) = self.package_symbols.get(&pkg) {
                        if matches!(pkg_items.get(&name_sym), Some(PackageItem::Function(_))) {
                            let ir = self.elaborate_package_func(
                                pkg.as_str(),
                                name,
                                args,
                                signal_map,
                                signals,
                                line,
                                col,
                            )?;
                            return Ok(Some(ir));
                        }
                    }
                }
            }
        }
        Ok(None)
    }

    //     Hitung total bit untuk referensi array utuh (param package) dalam `$bits`,
    //     mis. `$bits(pkg::ARR)` atau `$bits(ARR)` via `import pkg::*`.
    //     Mengembalikan `elem_width * num_elements` bila ter-resolve, selain itu None.
}
