//! VHDL Elaboration — Convert VHDL AST to IR.

use crate::util::*;
use mivon_ir::*;
use mivon_vhdl::parser::*;
use mivon_core::diagnostics::diagnostic::{DiagSink, Diagnostic};
use mivon_core::intern::Symbol;
use std::collections::HashMap;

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
            Self::elaborate_generic(&mut self.type_map, generic)?;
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
        let width = Self::get_type_width_static(type_map, &generic.type_name)?;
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
        let width = Self::get_type_width_static(type_map, &port.type_name)?;
        let is_signed = false;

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
            Self::elaborate_decl_item(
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
            Self::elaborate_statement(
                &mut self.signal_map,
                &mut self.type_map,
                &mut self.next_signal_id,
                stmt,
                module,
            )?;
        }

        Ok(())
    }

    /// Elaborate a declarative item.
    fn elaborate_decl_item(
        signal_map: &mut HashMap<String, SignalId>,
        type_map: &mut HashMap<String, (usize, bool)>,
        next_signal_id: &mut SignalId,
        item: &VhdlDeclItem,
        module: &mut IrModule,
    ) -> Result<(), Diagnostic> {
        match item {
            VhdlDeclItem::Signal(sig) => Self::elaborate_signal(signal_map, type_map, next_signal_id, sig, module),
            VhdlDeclItem::Variable(var) => Self::elaborate_variable(type_map, var),
            VhdlDeclItem::Constant(c) => Self::elaborate_constant(type_map, c),
            VhdlDeclItem::TypeDecl(td) => Self::elaborate_type_decl(type_map, td),
            VhdlDeclItem::SubtypeDecl(sd) => Self::elaborate_subtype_decl(type_map, sd),
            VhdlDeclItem::Component(c) => Self::elaborate_component(type_map, c),
            VhdlDeclItem::Function(f) => Self::elaborate_function(type_map, f),
            VhdlDeclItem::Procedure(p) => Self::elaborate_procedure(type_map, p),
            VhdlDeclItem::Attribute(a) => Self::elaborate_attribute(a),
            VhdlDeclItem::Alias(a) => Self::elaborate_alias(a),
            VhdlDeclItem::FileDecl(f) => Self::elaborate_file_decl(f),
        }
    }

    /// Elaborate a signal declaration.
    fn elaborate_signal(
        signal_map: &mut HashMap<String, SignalId>,
        type_map: &mut HashMap<String, (usize, bool)>,
        next_signal_id: &mut SignalId,
        sig: &VhdlSignal,
        module: &mut IrModule,
    ) -> Result<(), Diagnostic> {
        let name = Symbol::intern(&sig.name);
        let width = Self::get_type_width_static(type_map, &sig.type_name)?;
        
        let signal_id = *next_signal_id;
        *next_signal_id += 1;

        let signal_info = SignalInfo {
            name,
            width,
            kind: SignalKind::Wire,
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
        signal_map.insert(sig.name.clone(), signal_id);
        Ok(())
    }

    /// Elaborate a variable declaration.
    fn elaborate_variable(
        type_map: &mut HashMap<String, (usize, bool)>,
        var: &VhdlVariable,
    ) -> Result<(), Diagnostic> {
        let width = Self::get_type_width_static(type_map, &var.type_name)?;
        type_map.insert(var.name.clone(), (width, false));
        Ok(())
    }

    /// Elaborate a constant declaration.
    fn elaborate_constant(
        type_map: &mut HashMap<String, (usize, bool)>,
        c: &VhdlConstant,
    ) -> Result<(), Diagnostic> {
        let width = Self::get_type_width_static(type_map, &c.type_name)?;
        type_map.insert(c.name.clone(), (width, false));
        Ok(())
    }

    /// Elaborate a type declaration.
    fn elaborate_type_decl(
        type_map: &mut HashMap<String, (usize, bool)>,
        td: &VhdlTypeDecl,
    ) -> Result<(), Diagnostic> {
        // For now, just register the type
        let width = match &td.type_def {
            VhdlTypeDef::ScalarRange { left, right, direction } => {
                let left_val = left.parse::<usize>().unwrap_or(0);
                let right_val = right.parse::<usize>().unwrap_or(0);
                if left_val > right_val {
                    left_val - right_val + 1
                } else {
                    right_val - left_val + 1
                }
            }
            VhdlTypeDef::Enum(values) => {
                (values.len() as f64).log2().ceil() as usize
            }
            VhdlTypeDef::Record(fields) => {
                fields.iter().map(|f| Self::get_type_width_static(type_map, &f.type_name).unwrap_or(0)).sum()
            }
            VhdlTypeDef::Array { index_left, index_right, index_direction, element_type } => {
                let _index_range = (index_left.clone(), index_right.clone(), index_direction.clone());
                let index_width = Self::get_type_width_static(type_map, index_left).unwrap_or(1);
                let elem_width = Self::get_type_width_static(type_map, element_type).unwrap_or(1);
                index_width * elem_width
            }
            VhdlTypeDef::Access(_) => 64,
            VhdlTypeDef::File(_) => 0,
        };
        type_map.insert(td.name.clone(), (width, false));
        Ok(())
    }

    /// Elaborate a subtype declaration.
    fn elaborate_subtype_decl(
        type_map: &mut HashMap<String, (usize, bool)>,
        sd: &VhdlSubtypeDecl,
    ) -> Result<(), Diagnostic> {
        let base_width = Self::get_type_width_static(type_map, &sd.base_type)?;
        type_map.insert(sd.name.clone(), (base_width, false));
        Ok(())
    }

    /// Elaborate a component declaration.
    fn elaborate_component(
        type_map: &mut HashMap<String, (usize, bool)>,
        c: &VhdlComponent,
    ) -> Result<(), Diagnostic> {
        // For now, just register the component
        // In a full implementation, this would create a submodule
        for port in &c.ports {
            let _ = Self::get_type_width_static(type_map, &port.type_name)?;
        }
        for generic in &c.generics {
            Self::elaborate_generic(type_map, generic)?;
        }
        Ok(())
    }

    /// Elaborate a function declaration.
    fn elaborate_function(
        type_map: &mut HashMap<String, (usize, bool)>,
        f: &VhdlSubprogram,
    ) -> Result<(), Diagnostic> {
        if let Some(ret_type) = &f.return_type {
            let _ = Self::get_type_width_static(type_map, ret_type)?;
        }
        for param in &f.parameters {
            let _ = Self::get_type_width_static(type_map, &param.type_name)?;
        }
        Ok(())
    }

    /// Elaborate a procedure declaration.
    fn elaborate_procedure(
        type_map: &mut HashMap<String, (usize, bool)>,
        p: &VhdlSubprogram,
    ) -> Result<(), Diagnostic> {
        for param in &p.parameters {
            let _ = Self::get_type_width_static(type_map, &param.type_name)?;
        }
        Ok(())
    }

    /// Elaborate an attribute declaration.
    fn elaborate_attribute(_a: &VhdlAttribute) -> Result<(), Diagnostic> {
        Ok(())
    }

    /// Elaborate an alias declaration.
    fn elaborate_alias(_a: &VhdlAlias) -> Result<(), Diagnostic> {
        Ok(())
    }

    /// Elaborate a file declaration.
    fn elaborate_file_decl(_f: &VhdlFileDecl) -> Result<(), Diagnostic> {
        Ok(())
    }

    /// Elaborate a package.
    fn elaborate_package(&mut self, name: &str, items: &[VhdlDeclItem], line: usize) -> Result<(), Diagnostic> {
        let pkg_name = Symbol::intern(name);
        let mut dummy_module = IrModule::default();
        for item in items {
            Self::elaborate_decl_item(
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
        let pkg_name = Symbol::intern(name);
        let mut dummy_module = IrModule::default();
        for item in items {
            Self::elaborate_decl_item(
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
        Ok(())
    }

    /// Elaborate a statement.
    fn elaborate_statement(
        signal_map: &mut HashMap<String, SignalId>,
        type_map: &mut HashMap<String, (usize, bool)>,
        next_signal_id: &mut SignalId,
        stmt: &VhdlStmt,
        module: &mut IrModule,
    ) -> Result<(), Diagnostic> {
        match stmt {
            VhdlStmt::Process { label, sensitivity, declarative_items, stmts, line } => {
                Self::elaborate_process(signal_map, type_map, next_signal_id, label.as_deref(), sensitivity, declarative_items, stmts, module, *line)
            }
            VhdlStmt::SignalAssign { target, value, line } => {
                Self::elaborate_signal_assign(target, value, module, *line)
            }
            VhdlStmt::VariableAssign { target, value, line } => {
                Self::elaborate_variable_assign(target, value, module, *line)
            }
            VhdlStmt::If { condition, then_stmts, elsif_branches, else_stmts, line } => {
                Self::elaborate_if(condition, then_stmts, elsif_branches, else_stmts, module, *line)
            }
            VhdlStmt::Case { expression, alternatives, line } => {
                Self::elaborate_case(expression, alternatives, module, *line)
            }
            VhdlStmt::Loop { label, stmts, line } => {
                Self::elaborate_loop(label.as_deref(), stmts, module, *line)
            }
            VhdlStmt::ForLoop { label, parameter, range, stmts, line } => {
                Self::elaborate_for_loop(label.as_deref(), parameter, range, stmts, module, *line)
            }
            VhdlStmt::Wait { sensitivity, condition, timeout, line } => {
                Self::elaborate_wait(sensitivity.as_deref(), condition.as_deref(), timeout.as_deref(), module, *line)
            }
            VhdlStmt::Instance { label, component_name, generic_map, port_map, line } => {
                Self::elaborate_instance(label, component_name, generic_map, port_map, module, *line)
            }
            VhdlStmt::Null { line } => Ok(()),
            VhdlStmt::Assert { condition, report, severity, line } => {
                Self::elaborate_assert(condition, report.as_deref(), severity.as_deref(), module, *line)
            }
            VhdlStmt::Report { message, severity, line } => Ok(()),
            VhdlStmt::Generate { label, scheme, stmts, line } => {
                Self::elaborate_generate(label.as_deref(), scheme, stmts, module, *line)
            }
            VhdlStmt::Block { label, stmts, line } => {
                Self::elaborate_block(&label, stmts, module, *line)
            }
            _ => Ok(()),
        }
    }

    /// Elaborate a process.
    fn elaborate_process(
        signal_map: &mut HashMap<String, SignalId>,
        type_map: &mut HashMap<String, (usize, bool)>,
        next_signal_id: &mut SignalId,
        label: Option<&str>,
        sensitivity: &[String],
        declarative_items: &[VhdlDeclItem],
        stmts: &[VhdlStmt],
        module: &mut IrModule,
        line: usize,
    ) -> Result<(), Diagnostic> {
        let proc_name = label.map(|l| Symbol::intern(l)).unwrap_or_else(|| Symbol::intern("process"));

        let mut sensitivity_list = Vec::new();
        for sig_name in sensitivity {
            if let Some(&sig_id) = signal_map.get(sig_name) {
                sensitivity_list.push(SignalSensitivity::whole(sig_id));
            }
        }

        let mut body = Vec::new();
        for stmt in stmts {
            let mut dummy = IrModule::default();
            Self::elaborate_statement(signal_map, type_map, next_signal_id, stmt, &mut dummy)?; // TODO: accumulate into body
        }

        let process = Process::Combinational {
            name: proc_name,
            sensitivity: sensitivity_list,
            body,
        };

        module.processes.push(process);
        Ok(())
    }

    /// Elaborate a signal assignment.
    fn elaborate_signal_assign(
        target: &str,
        value: &str,
        module: &mut IrModule,
        line: usize,
    ) -> Result<(), Diagnostic> {
        // TODO: Implement signal assignment elaboration
        Ok(())
    }

    /// Elaborate a variable assignment.
    fn elaborate_variable_assign(
        target: &str,
        value: &str,
        module: &mut IrModule,
        line: usize,
    ) -> Result<(), Diagnostic> {
        Ok(())
    }

    /// Elaborate an if statement.
    fn elaborate_if(
        condition: &str,
        then_stmts: &[VhdlStmt],
        elsif_branches: &[(String, Vec<VhdlStmt>)],
        else_stmts: &[VhdlStmt],
        module: &mut IrModule,
        line: usize,
    ) -> Result<(), Diagnostic> {
        Ok(())
    }

    /// Elaborate a case statement.
    fn elaborate_case(
        expression: &str,
        alternatives: &[VhdlCaseAlt],
        module: &mut IrModule,
        line: usize,
    ) -> Result<(), Diagnostic> {
        Ok(())
    }

    /// Elaborate a loop.
    fn elaborate_loop(
        label: Option<&str>,
        stmts: &[VhdlStmt],
        module: &mut IrModule,
        line: usize,
    ) -> Result<(), Diagnostic> {
        Ok(())
    }

    /// Elaborate a for loop.
    fn elaborate_for_loop(
        label: Option<&str>,
        parameter: &str,
        range: &str,
        stmts: &[VhdlStmt],
        module: &mut IrModule,
        line: usize,
    ) -> Result<(), Diagnostic> {
        Ok(())
    }

    /// Elaborate a wait statement.
    fn elaborate_wait(
        sensitivity: Option<&str>,
        condition: Option<&str>,
        timeout: Option<&str>,
        module: &mut IrModule,
        line: usize,
    ) -> Result<(), Diagnostic> {
        Ok(())
    }

    /// Elaborate a component/entity instantiation.
    fn elaborate_instance(
        label: &str,
        component_name: &str,
        generic_map: &[(String, String)],
        port_map: &[(String, String)],
        module: &mut IrModule,
        line: usize,
    ) -> Result<(), Diagnostic> {
        Ok(())
    }

    /// Elaborate an assert statement.
    fn elaborate_assert(
        condition: &str,
        report: Option<&str>,
        severity: Option<&str>,
        module: &mut IrModule,
        line: usize,
    ) -> Result<(), Diagnostic> {
        Ok(())
    }

    /// Elaborate a generate statement.
    fn elaborate_generate(
        label: Option<&str>,
        scheme: &str,
        stmts: &[VhdlStmt],
        module: &mut IrModule,
        _line: usize,
    ) -> Result<(), Diagnostic> {
        Ok(())
    }

    /// Elaborate a block statement.
    fn elaborate_block(
        label: &str,
        stmts: &[VhdlStmt],
        _module: &mut IrModule,
        _line: usize,
    ) -> Result<(), Diagnostic> {
        Ok(())
    }

    /// Get the width of a type (static version, takes type_map explicitly).
    fn get_type_width_static(
        type_map: &mut HashMap<String, (usize, bool)>,
        type_name: &str,
    ) -> Result<usize, Diagnostic> {
        // Check if we already know this type
        if let Some((width, _)) = type_map.get(type_name) {
            return Ok(*width);
        }

        // Built-in VHDL types
        let width = match type_name.to_lowercase().as_str() {
            "bit" | "boolean" | "std_logic" | "std_ulogic" => 1,
            "integer" => 32,
            "real" => 64,
            "time" => 64,
            "natural" => 32,
            "positive" => 32,
            "character" => 8,
            "string" => 8,
            "bit_vector" | "std_logic_vector" | "std_ulogic_vector" => 1,
            _ => {
                if let Some((width, _)) = type_map.get(type_name) {
                    *width
                } else {
                    32
                }
            }
        };

        type_map.insert(type_name.to_string(), (width, false));
        Ok(width)
    }

    /// Get the width of a type.
    fn get_type_width(&mut self, type_name: &str) -> Result<usize, Diagnostic> {
        Self::get_type_width_static(&mut self.type_map, type_name)
    }
}

impl Default for VhdlElaborator {
    fn default() -> Self {
        Self::new()
    }
}

/// Public API: Elaborate VHDL AST nodes into IR.
pub fn elaborate_vhdl(nodes: Vec<VhdlNode>) -> Result<IrDesign, Vec<Diagnostic>> {
    let elaborator = VhdlElaborator::new();
    elaborator.elaborate(nodes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mivon_vhdl::parser::parse_vhdl;

    #[test]
    fn test_elaborate_simple_entity() {
        let src = "entity test is port (a : in bit); end entity;";
        let nodes = parse_vhdl(src).unwrap();
        let design = elaborate_vhdl(nodes).unwrap();
        assert!(design.modules.contains_key(&Symbol::intern("test")));
    }

    #[test]
    fn test_elaborate_entity_with_ports() {
        let src = "entity test is port (a : in bit; b : out bit); end entity;";
        let nodes = parse_vhdl(src).unwrap();
        let design = elaborate_vhdl(nodes).unwrap();
        let module = design.modules.get(&Symbol::intern("test")).unwrap();
        assert_eq!(module.inputs.len(), 1);
        assert_eq!(module.outputs.len(), 1);
    }

    #[test]
    fn test_elaborate_entity_with_generic() {
        let src = "entity test is generic (WIDTH : integer := 8); port (a : in bit); end entity;";
        let nodes = parse_vhdl(src).unwrap();
        let design = elaborate_vhdl(nodes).unwrap();
        let module = design.modules.get(&Symbol::intern("test")).unwrap();
        assert_eq!(module.signals.len(), 1);
    }

    #[test]
    fn test_elaborate_architecture_with_signal() {
        let src = "entity test is end entity; architecture rtl of test is signal a : bit; begin end architecture;";
        let nodes = parse_vhdl(src).unwrap();
        let design = elaborate_vhdl(nodes).unwrap();
        // Should have processed the architecture
        assert!(design.modules.contains_key(&Symbol::intern("test")));
    }
}