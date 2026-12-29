//! VHDL Elaborator core: struct, lifecycle, and top-level entity/architecture/package/configuration elaboration.

use super::decl;
use super::expr;
use super::statement;

use crate::util::*;
use mivon_ir::*;
use mivon_vhdl::parser::*;
use mivon_core::diagnostics::diagnostic::{DiagSink, Diagnostic};
use mivon_core::diagnostics::DiagCode;
use mivon_core::intern::Symbol;
use std::collections::HashMap;

use super::decl::*;
use super::expr::*;
use super::statement::*;

/// VHDL Elaborator — converts VHDL AST to IR.
pub struct VhdlElaborator {
    /// The IR design being built.
    design: IrDesign,
    /// Mapping from VHDL signal names to IR signal IDs.
    signal_map: HashMap<String, SignalId>,
    /// Mapping from VHDL type names to IR type info.
    type_map: HashMap<String, (usize, bool)>, // (width, is_signed)
    /// Current module being elaborated.
    current_module: Option<Symbol>,
    /// Current entity name.
    current_entity: Option<Symbol>,
    /// Current architecture name.
    current_architecture: Option<Symbol>,
    /// Next signal ID to assign.
    next_signal_id: SignalId,
    /// Diagnostic sink.
    diag_sink: DiagSink,
}

impl VhdlElaborator {
    /// Create a new VHDL elaborator.
    pub fn new() -> Self {
        Self {
            design: IrDesign::default(),
            signal_map: HashMap::new(),
            type_map: HashMap::new(),
            current_module: None,
            current_entity: None,
            current_architecture: None,
            next_signal_id: 0,
            diag_sink: DiagSink::new(),
        }
    }

    /// Elaborate a VHDL AST into IR.
    pub fn elaborate(mut self, nodes: Vec<VhdlNode>) -> Result<IrDesign, Vec<Diagnostic>> {
        // First pass: collect entities and packages
        for node in &nodes {
            match node {
                VhdlNode::Entity { name, generics, ports, line } => {
                    if let Err(e) = self.elaborate_entity(name, generics, ports, *line) {
                        self.diag_sink.push(e);
                    }
                }
                VhdlNode::Architecture { name, entity_name, declarative_items, statements, line } => {
                    if let Err(e) = self.elaborate_architecture(name, entity_name, declarative_items, statements, *line) {
                        self.diag_sink.push(e);
                    }
                }
                VhdlNode::Package { name, items, line } => {
                    if let Err(e) = self.elaborate_package(name, items, *line) {
                        self.diag_sink.push(e);
                    }
                }
                VhdlNode::PackageBody { name, items, line } => {
                    if let Err(e) = self.elaborate_package_body(name, items, *line) {
                        self.diag_sink.push(e);
                    }
                }
                VhdlNode::Configuration { name, entity_name, line } => {
                    if let Err(e) = self.elaborate_configuration(name, entity_name, *line) {
                        self.diag_sink.push(e);
                    }
                }
            }
        }

        // Check for errors
        if self.diag_sink.has_errors() {
            return Err(self.diag_sink.diagnostics());
        }

        // Set top module to the last elaborated entity/module
        if let Some(&last_module) = self.design.modules.keys().last() {
            if let Some(top_module) = self.design.modules.get(&last_module).cloned() {
                self.design.top = top_module;
            }
        }

        Ok(self.design)
    }

    /// Elaborate an entity declaration.
    fn elaborate_entity(
        &mut self,
        name: &str,
        generics: &[VhdlGeneric],
        ports: &[VhdlPort],
        line: usize,
    ) -> Result<(), Diagnostic> {
        let entity_name = Symbol::intern(name);
        self.current_entity = Some(entity_name);

        // Create a module for this entity
        let module_name = entity_name;
        let mut module = IrModule {
            name: module_name,
            signals: Vec::new(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            inouts: Vec::new(),
            processes: Vec::new(),
            sub_instances: Vec::new(),
        };

        // Elaborate generics
        for generic in generics {
            expr::elaborate_generic(&mut self.type_map, generic)?;
        }

        // Elaborate ports
        for port in ports {
            Self::elaborate_port(
                &mut self.signal_map,
                &mut self.type_map,
                &mut self.next_signal_id,
                port,
                &mut module,
            )?;
        }

        // Register the module
        self.design.modules.insert(module_name, module);
        self.current_module = Some(module_name);

        Ok(())
    }

    /// Elaborate a generic declaration.
    fn elaborate_generic(
        type_map: &mut HashMap<String, (usize, bool)>,
        generic: &VhdlGeneric,
    ) -> Result<(), Diagnostic> {
        // For now, just register the type
        let width = expr::get_type_width_static(type_map, &generic.type_name)?;
        type_map.insert(generic.name.clone(), (width, false));
        Ok(())
    }

    /// Elaborate a port declaration.
    fn elaborate_port(
        signal_map: &mut HashMap<String, SignalId>,
        type_map: &mut HashMap<String, (usize, bool)>,
        next_signal_id: &mut SignalId,
        port: &VhdlPort,
        module: &mut IrModule,
    ) -> Result<(), Diagnostic> {
        let port_name = Symbol::intern(&port.name);
        let width = expr::get_type_width_static(type_map, &port.type_name)?;

        let kind = match port.mode.as_str() {
            "in" => SignalKind::Input,
            "out" => SignalKind::Output,
            "inout" => SignalKind::Inout,
            "buffer" => SignalKind::Output,
            "linkage" => SignalKind::Wire,
            _ => SignalKind::Wire,
        };

        let kind_for_match = kind.clone();

        let signal_id = *next_signal_id;
        *next_signal_id += 1;

        let signal_info = SignalInfo {
            name: port_name,
            width,
            kind,
            net_type: NetType::Wire,
            multi_driver: false,
            init_val: LogicVec::from_u64(0, width),
            array_depth: 0,
            elem_width: width,
            array_dims: Vec::new(),
            class_name: None,
            is_string: false,
            is_real: false,
            is_mailbox: false,
            is_semaphore: false,
            is_2state: false,
            is_dynamic: false,
            is_queue: false,
            is_associative: false,
            is_signed: false,
            is_const: false,
            msb: width.saturating_sub(1),
            lsb: 0,
            struct_fields: Vec::new(),
            packed_dims: Vec::new(),
            delay_rise: None,
            delay_fall: None,
            iface_type: None,
            iface_modport: None,
        };

        module.signals.push(signal_info);

        match kind_for_match {
            SignalKind::Input => module.inputs.push(signal_id),
            SignalKind::Output => module.outputs.push(signal_id),
            SignalKind::Inout => module.inouts.push(signal_id),
            _ => {}
        }

        signal_map.insert(port.name.clone(), signal_id);
        Ok(())
    }

    /// Elaborate an architecture.
    fn elaborate_architecture(
        &mut self,
        name: &str,
        entity_name: &str,
        declarative_items: &[VhdlDeclItem],
        statements: &[VhdlStmt],
        line: usize,
    ) -> Result<(), Diagnostic> {
        let arch_name = Symbol::intern(name);
        let entity_sym = Symbol::intern(entity_name);
        self.current_architecture = Some(arch_name);

        // Get the module for this entity
        let module_name = entity_sym;

        // Check if module exists first
        if !self.design.modules.contains_key(&module_name) {
            return Err(Diagnostic::error(
                mivon_core::diagnostics::DiagCode::InternalError,
                format!("Module '{}' not found for architecture '{}'", entity_name, name)
            ));
        }

        // Process declarative items
        for item in declarative_items {
            let module = self.design.modules.get_mut(&module_name).unwrap();
            decl::elaborate_decl_item(
                &mut self.signal_map,
                &mut self.type_map,
                &mut self.next_signal_id,
                item,
                module,
            )?;
        }

        // Process statements
        for stmt in statements {
            let module = self.design.modules.get_mut(&module_name).unwrap();
            statement::elaborate_statement(
                &mut self.signal_map,
                &mut self.type_map,
                &mut self.next_signal_id,
                stmt,
                module,
            )?;
        }

        Ok(())
    }

    /// Elaborate a package.
    fn elaborate_package(&mut self, name: &str, items: &[VhdlDeclItem], line: usize) -> Result<(), Diagnostic> {
        let _pkg_name = Symbol::intern(name);
        let _line = line;
        let mut dummy_module = IrModule::default();
        for item in items {
            decl::elaborate_decl_item(
                &mut self.signal_map,
                &mut self.type_map,
                &mut self.next_signal_id,
                item,
                &mut dummy_module,
            )?;
        }
        Ok(())
    }

    /// Elaborate a package body.
    fn elaborate_package_body(&mut self, name: &str, items: &[VhdlDeclItem], line: usize) -> Result<(), Diagnostic> {
        let _pkg_name = Symbol::intern(name);
        let _line = line;
        let mut dummy_module = IrModule::default();
        for item in items {
            decl::elaborate_decl_item(
                &mut self.signal_map,
                &mut self.type_map,
                &mut self.next_signal_id,
                item,
                &mut dummy_module,
            )?;
        }
        Ok(())
    }

    /// Elaborate a configuration.
    fn elaborate_configuration(&mut self, name: &str, entity_name: &str, line: usize) -> Result<(), Diagnostic> {
        let _name = Symbol::intern(name);
        let _entity_name = Symbol::intern(entity_name);
        let _line = line;
        Ok(())
    }
}

/// Public API: Elaborate VHDL AST nodes into IR.
pub fn elaborate_vhdl(nodes: Vec<VhdlNode>) -> Result<IrDesign, Vec<Diagnostic>> {
    let elaborator = VhdlElaborator::new();
    elaborator.elaborate(nodes)
}
