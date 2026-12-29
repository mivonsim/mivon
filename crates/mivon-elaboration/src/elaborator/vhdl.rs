//! VHDL Elaboration — Convert VHDL AST to IR.

use crate::util::*;
use mivon_ir::*;
use mivon_vhdl::parser::*;
use mivon_core::diagnostics::diagnostic::{DiagSink, Diagnostic};
use mivon_core::diagnostics::DiagCode;
use mivon_core::intern::Symbol;
use mivon_core::LogicVal;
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
        let width = Self::get_type_width_static(type_map, &sig.type_name)?;
        
        for name in &sig.names {
            let signal_id = *next_signal_id;
            *next_signal_id += 1;

            let signal_info = SignalInfo {
                name: Symbol::intern(name),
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
            signal_map.insert(name.clone(), signal_id);
        }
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

    /// Elaborate a statement into an IrStmt.
    fn elaborate_statement(
        signal_map: &mut HashMap<String, SignalId>,
        type_map: &mut HashMap<String, (usize, bool)>,
        next_signal_id: &mut SignalId,
        stmt: &VhdlStmt,
        module: &mut IrModule,
    ) -> Result<Option<IrStmt>, Diagnostic> {
        match stmt {
            VhdlStmt::Process { label, sensitivity, declarative_items, stmts, line } => {
                Ok(Some(Self::elaborate_process(
                    signal_map, type_map, next_signal_id, label.as_deref(),
                    sensitivity, declarative_items, stmts, module, *line,
                )?))
            }
            VhdlStmt::SignalAssign { target, value, line } => {
                Ok(Some(Self::elaborate_signal_assign(
                    signal_map, target, value, module, *line,
                )?))
            }
            VhdlStmt::VariableAssign { target, value, line } => {
                Ok(Some(Self::elaborate_variable_assign(
                    signal_map, target, value, module, *line,
                )?))
            }
            VhdlStmt::If { condition, then_stmts, elsif_branches, else_stmts, line } => {
                Ok(Some(Self::elaborate_if(
                    signal_map, type_map, next_signal_id, condition, then_stmts,
                    elsif_branches, else_stmts, module, *line,
                )?))
            }
            VhdlStmt::Case { expression, alternatives, line } => {
                Ok(Some(Self::elaborate_case(
                    signal_map, type_map, next_signal_id, expression, alternatives,
                    module, *line,
                )?))
            }
            VhdlStmt::Loop { label, stmts, line } => {
                Ok(Some(Self::elaborate_loop(
                    signal_map, type_map, next_signal_id, label.as_deref(), stmts,
                    module, *line,
                )?))
            }
            VhdlStmt::ForLoop { label, parameter, range, stmts, line } => {
                Ok(Some(Self::elaborate_for_loop(
                    signal_map, type_map, next_signal_id, label.as_deref(),
                    parameter, range, stmts, module, *line,
                )?))
            }
            VhdlStmt::Wait { sensitivity, condition, timeout, line } => {
                Ok(Some(Self::elaborate_wait(
                    signal_map, sensitivity.as_deref(), condition.as_deref(),
                    timeout.as_deref(), module, *line,
                )?))
            }
            VhdlStmt::Instance { label, component_name, generic_map, port_map, line } => {
                Ok(Some(Self::elaborate_instance(
                    signal_map, label, component_name, generic_map, port_map,
                    module, *line,
                )?))
            }
            VhdlStmt::Null { line } => {
                Ok(Some(IrStmt::Null))
            }
            VhdlStmt::Assert { condition, report, severity, line } => {
                Ok(Some(Self::elaborate_assert(
                    signal_map, condition, report.as_deref(), severity.as_deref(),
                    module, *line,
                )?))
            }
            VhdlStmt::Report { message, severity, line } => {
                Ok(Some(IrStmt::SysCall {
                    name: Symbol::intern("report"),
                    args: vec![IrExpr::String(message.clone())],
                    line: *line,
                    col: 0,
                }))
            }
            VhdlStmt::Generate { label, scheme, stmts, line } => {
                Ok(Some(Self::elaborate_generate(
                    signal_map, label.as_deref(), scheme, stmts, module, *line,
                )?))
            }
            VhdlStmt::Block { label, stmts, line } => {
                Ok(Some(Self::elaborate_block(
                    signal_map, label, stmts, module, *line,
                )?))
            }
            VhdlStmt::WhileLoop { condition, stmts, line } => {
                Ok(Some(Self::elaborate_while_loop(
                    signal_map, type_map, next_signal_id, condition, stmts,
                    module, *line,
                )?))
            }
            VhdlStmt::Exit { label, condition, line } => {
                let _ = label;
                let _ = condition;
                let _ = line;
                Ok(Some(IrStmt::Continue))
            }
            VhdlStmt::Next { label, condition, line } => {
                let _ = label;
                let _ = condition;
                let _ = line;
                Ok(Some(IrStmt::Continue))
            }
            VhdlStmt::Return { value, line } => {
                let args = match value {
                    Some(e) => {
                        let expr = Self::parse_expr_str(signal_map, e)?;
                        vec![expr]
                    }
                    None => Vec::new(),
                };
                Ok(Some(IrStmt::SysCall {
                    name: Symbol::intern("return"),
                    args,
                    line: *line,
                    col: 0,
                }))
            }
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
    ) -> Result<IrStmt, Diagnostic> {
        let proc_name = label.map(|l| Symbol::intern(l)).unwrap_or_else(|| Symbol::intern("process"));

        let mut sensitivity_list: Vec<mivon_ir::SignalSensitivity> = Vec::new();
        for sig_name in sensitivity {
            if let Some(&sig_id) = signal_map.get(sig_name) {
                sensitivity_list.push(mivon_ir::SignalSensitivity::whole(sig_id));
            }
        }

        // Elaborate declarative items (signals, variables, etc.)
        let mut decl_stmts = Vec::new();
        for item in declarative_items {
            match item {
                VhdlDeclItem::Signal(sig) => {
                    let width = Self::get_type_width_static(type_map, &sig.type_name)?;
                    for name in &sig.names {
                        let sig_id = Self::get_or_create_signal(
                            signal_map, next_signal_id, name,
                            width,
                            module,
                        )?;
                        if let Some(init) = &sig.initial_value {
                            let init_expr = Self::parse_expr_str(signal_map, init)?;
                            decl_stmts.push(IrStmt::BlockingAssign {
                                lhs: IrLValue::Signal(sig_id, width),
                                rhs: init_expr,
                                delay: None,
                            });
                        }
                    }
                }
                VhdlDeclItem::Variable(var) => {
                    // Variables are stored as signals in IR for simplicity
                    let width = Self::get_type_width_static(type_map, &var.type_name)?;
                    let sig_id = *next_signal_id;
                    *next_signal_id += 1;
                    signal_map.insert(var.name.clone(), sig_id);
                    module.signals.push(mivon_ir::SignalInfo {
                        name: Symbol::intern(&var.name),
                        width,
                        kind: mivon_ir::SignalKind::Wire,
                        net_type: mivon_ir::NetType::Wire,
                        multi_driver: false,
                        init_val: mivon_core::LogicVec::from_u64(0, width),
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
                    });
                    if let Some(init) = &var.initial_value {
                        let _init_expr = Self::parse_expr_str(signal_map, init)?;
                    }
                }
                _ => {}
            }
        }

        let mut body = decl_stmts;
        for stmt in stmts {
            if let Some(ir_stmt) = Self::elaborate_statement(
                signal_map, type_map, next_signal_id, stmt, module,
            )? {
                body.push(ir_stmt);
            }
        }

        let process = Process::Combinational {
            name: proc_name,
            sensitivity: sensitivity_list.clone(),
            body,
        };

        module.processes.push(process);

        // Return the process as an EventControl IrStmt so it can be nested
        let event_sigs: Vec<(SignalId, Option<mivon_ir::ClockEdge>)> = sensitivity_list
            .iter()
            .map(|s| (s.sig_id, None))
            .collect();
        Ok(IrStmt::EventControl {
            sigs: event_sigs,
            body: vec![IrStmt::NamedBlock {
                name: proc_name,
                stmts: vec![IrStmt::SysCall {
                    name: Symbol::intern("process_body"),
                    args: vec![],
                    line,
                    col: 0,
                }],
                decls: Vec::new(),
            }],
            iff: None,
        })
    }

    /// Elaborate a signal assignment.
    fn elaborate_signal_assign(
        signal_map: &mut HashMap<String, SignalId>,
        target: &str,
        value: &str,
        module: &mut IrModule,
        line: usize,
    ) -> Result<IrStmt, Diagnostic> {
        let sig_id = *signal_map.get(target).ok_or_else(|| {
            Diagnostic::error(
                DiagCode::UndefinedSignal,
                std::borrow::Cow::from(format!("signal '{}' not declared", target)),
            )
        })?;
        let width = module.signals.iter()
            .find(|s| s.name == Symbol::intern(target))
            .map(|s| s.width)
            .unwrap_or(1);
        let rhs = Self::parse_expr_str(signal_map, value)?;
        Ok(IrStmt::BlockingAssign {
            lhs: IrLValue::Signal(sig_id, width),
            rhs,
            delay: None,
        })
    }

    /// Elaborate a variable assignment.
    fn elaborate_variable_assign(
        signal_map: &mut HashMap<String, SignalId>,
        target: &str,
        value: &str,
        module: &mut IrModule,
        line: usize,
    ) -> Result<IrStmt, Diagnostic> {
        // Variables are stored as signals in IR for simplicity
        let sig_id = *signal_map.get(target).ok_or_else(|| {
            Diagnostic::error(
                DiagCode::UndefinedVariable,
                std::borrow::Cow::from(format!("variable '{}' not declared", target)),
            )
        })?;
        let width = module.signals.iter()
            .find(|s| s.name == Symbol::intern(target))
            .map(|s| s.width)
            .unwrap_or(1);
        let rhs = Self::parse_expr_str(signal_map, value)?;
        Ok(IrStmt::BlockingAssign {
            lhs: IrLValue::Signal(sig_id, width),
            rhs,
            delay: None,
        })
    }

    /// Elaborate an if statement.
    fn elaborate_if(
        signal_map: &mut HashMap<String, SignalId>,
        type_map: &mut HashMap<String, (usize, bool)>,
        next_signal_id: &mut SignalId,
        condition: &str,
        then_stmts: &[VhdlStmt],
        elsif_branches: &[(String, Vec<VhdlStmt>)],
        else_stmts: &[VhdlStmt],
        module: &mut IrModule,
        line: usize,
    ) -> Result<IrStmt, Diagnostic> {
        let cond = Self::parse_expr_str(signal_map, condition)?;

        let mut true_branch = Vec::new();
        for stmt in then_stmts {
            if let Some(ir_stmt) = Self::elaborate_statement(
                signal_map, type_map, next_signal_id, stmt, module,
            )? {
                true_branch.push(ir_stmt);
            }
        }

        let mut false_branch = Vec::new();
        // Handle elsif chains as nested ifs
        if !elsif_branches.is_empty() || !else_stmts.is_empty() {
            let (elsif_cond, elsif_stmts) = elsif_branches.first()
                .map(|(c, s)| (c.as_str(), s.as_slice()))
                .unwrap_or(("", &[]));
            let inner_if = if !elsif_cond.is_empty() {
                Self::elaborate_if(
                    signal_map, type_map, next_signal_id,
                    elsif_cond, elsif_stmts,
                    &elsif_branches[1..], else_stmts, module, line,
                )?
            } else {
                let mut stmts = Vec::new();
                for stmt in else_stmts {
                    if let Some(ir_stmt) = Self::elaborate_statement(
                        signal_map, type_map, next_signal_id, stmt, module,
                    )? {
                        stmts.push(ir_stmt);
                    }
                }
                IrStmt::Block { stmts }
            };
            false_branch.push(inner_if);
        } else {
            for stmt in else_stmts {
                if let Some(ir_stmt) = Self::elaborate_statement(
                    signal_map, type_map, next_signal_id, stmt, module,
                )? {
                    false_branch.push(ir_stmt);
                }
            }
        }

        Ok(IrStmt::If {
            cond,
            true_branch,
            false_branch,
        })
    }

    /// Elaborate a case statement.
    fn elaborate_case(
        signal_map: &mut HashMap<String, SignalId>,
        type_map: &mut HashMap<String, (usize, bool)>,
        next_signal_id: &mut SignalId,
        expression: &str,
        alternatives: &[VhdlCaseAlt],
        module: &mut IrModule,
        line: usize,
    ) -> Result<IrStmt, Diagnostic> {
        let expr = Self::parse_expr_str(signal_map, expression)?;

        let mut items = Vec::new();
        let mut default = Vec::new();

        for alt in alternatives {
            let mut choice_exprs = Vec::new();
            for choice in &alt.choices {
                if choice == "others" {
                    // 'others' is handled as default
                } else {
                    let ce = Self::parse_expr_str(signal_map, choice)?;
                    choice_exprs.push(ce);
                }
            }

            let mut stmts = Vec::new();
            for stmt in &alt.stmts {
                if let Some(ir_stmt) = Self::elaborate_statement(
                    signal_map, type_map, next_signal_id, stmt, module,
                )? {
                    stmts.push(ir_stmt);
                }
            }

            if choice_exprs.is_empty() && alt.choices.iter().any(|c| c == "others") {
                default = stmts;
            } else {
                items.push(mivon_ir::IrCaseItem {
                    labels: choice_exprs,
                    body: stmts,
                });
            }
        }

        Ok(IrStmt::Case {
            case_type: mivon_ir::CaseType::Normal,
            expr,
            items,
            default,
        })
    }

    /// Elaborate a loop statement.
    fn elaborate_loop(
        signal_map: &mut HashMap<String, SignalId>,
        type_map: &mut HashMap<String, (usize, bool)>,
        next_signal_id: &mut SignalId,
        label: Option<&str>,
        stmts: &[VhdlStmt],
        module: &mut IrModule,
        line: usize,
    ) -> Result<IrStmt, Diagnostic> {
        let mut body = Vec::new();
        for stmt in stmts {
            if let Some(ir_stmt) = Self::elaborate_statement(
                signal_map, type_map, next_signal_id, stmt, module,
            )? {
                body.push(ir_stmt);
            }
        }
        Ok(IrStmt::LoopWhile {
            cond: IrExpr::Const(mivon_core::LogicVec::from_u64(1, 1)),
            body,
        })
    }

    /// Elaborate a for loop.
    fn elaborate_for_loop(
        signal_map: &mut HashMap<String, SignalId>,
        type_map: &mut HashMap<String, (usize, bool)>,
        next_signal_id: &mut SignalId,
        label: Option<&str>,
        parameter: &str,
        range: &str,
        stmts: &[VhdlStmt],
        module: &mut IrModule,
        line: usize,
    ) -> Result<IrStmt, Diagnostic> {
        let mut body = Vec::new();
        for stmt in stmts {
            if let Some(ir_stmt) = Self::elaborate_statement(
                signal_map, type_map, next_signal_id, stmt, module,
            )? {
                body.push(ir_stmt);
            }
        }
        Ok(IrStmt::LoopFor {
            init: None,
            cond: IrExpr::Const(mivon_core::LogicVec::from_u64(1, 1)),
            step: None,
            body,
        })
    }

    /// Elaborate a wait statement.
    fn elaborate_wait(
        signal_map: &mut HashMap<String, SignalId>,
        sensitivity: Option<&str>,
        condition: Option<&str>,
        timeout: Option<&str>,
        module: &mut IrModule,
        line: usize,
    ) -> Result<IrStmt, Diagnostic> {
        let mut sigs: Vec<mivon_ir::SignalSensitivity> = Vec::new();
        if let Some(sens) = sensitivity {
            for sig_name in sens.split(',') {
                let sig_name = sig_name.trim();
                if let Some(&sig_id) = signal_map.get(sig_name) {
                    sigs.push(mivon_ir::SignalSensitivity::whole(sig_id));
                }
            }
        }

        let cond = if let Some(c) = condition {
            Some(Self::parse_expr_str(signal_map, c)?)
        } else {
            None
        };

        Ok(IrStmt::Wait {
            cond: cond.unwrap_or_else(|| IrExpr::Const(mivon_core::LogicVec::from_u64(1, 1))),
            body: vec![IrStmt::Null],
        })
    }

    /// Elaborate a component/entity instantiation.
    fn elaborate_instance(
        signal_map: &mut HashMap<String, SignalId>,
        label: &str,
        component_name: &str,
        generic_map: &[(String, String)],
        port_map: &[(String, String)],
        module: &mut IrModule,
        line: usize,
    ) -> Result<IrStmt, Diagnostic> {
        let _ = label;
        let _ = component_name;
        let _ = generic_map;
        let _ = port_map;
        let _ = module;
        let _ = line;
        Ok(IrStmt::Null)
    }

    /// Elaborate an assert statement.
    fn elaborate_assert(
        signal_map: &mut HashMap<String, SignalId>,
        condition: &str,
        _report: Option<&str>,
        _severity: Option<&str>,
        module: &mut IrModule,
        line: usize,
    ) -> Result<IrStmt, Diagnostic> {
        let cond = Self::parse_expr_str(signal_map, condition)?;
        let _ = module;
        Ok(IrStmt::Assert {
            cond,
            pass_stmt: Vec::new(),
            fail_stmt: Vec::new(),
            clock_event: None,
            disable_iff: None,
            sequence: None,
            line,
            col: 0,
        })
    }

    /// Elaborate a generate statement.
    fn elaborate_generate(
        signal_map: &mut HashMap<String, SignalId>,
        label: Option<&str>,
        scheme: &str,
        stmts: &[VhdlStmt],
        module: &mut IrModule,
        _line: usize,
    ) -> Result<IrStmt, Diagnostic> {
        let _ = signal_map;
        let _ = label;
        let _ = scheme;
        let mut body = Vec::new();
        for stmt in stmts {
            if let Some(ir_stmt) = Self::elaborate_statement(
                signal_map, &mut HashMap::new(), &mut 0, stmt, module,
            )? {
                body.push(ir_stmt);
            }
        }
        Ok(IrStmt::Block { stmts: body })
    }

    /// Elaborate a block statement.
    fn elaborate_block(
        signal_map: &mut HashMap<String, SignalId>,
        label: &str,
        stmts: &[VhdlStmt],
        module: &mut IrModule,
        line: usize,
    ) -> Result<IrStmt, Diagnostic> {
        let _ = label;
        let _ = line;
        let mut body = Vec::new();
        for stmt in stmts {
            if let Some(ir_stmt) = Self::elaborate_statement(
                signal_map, &mut HashMap::new(), &mut 0, stmt, module,
            )? {
                body.push(ir_stmt);
            }
        }
        Ok(IrStmt::Block { stmts: body })
    }

    /// Elaborate a while loop statement.
    fn elaborate_while_loop(
        signal_map: &mut HashMap<String, SignalId>,
        type_map: &mut HashMap<String, (usize, bool)>,
        next_signal_id: &mut SignalId,
        condition: &str,
        stmts: &[VhdlStmt],
        module: &mut IrModule,
        line: usize,
    ) -> Result<IrStmt, Diagnostic> {
        let cond = Self::parse_expr_str(signal_map, condition)?;
        let mut body = Vec::new();
        for stmt in stmts {
            if let Some(ir_stmt) = Self::elaborate_statement(
                signal_map, type_map, next_signal_id, stmt, module,
            )? {
                body.push(ir_stmt);
            }
        }
        Ok(IrStmt::LoopWhile { cond, body })
    }

    /// Get or create a signal ID for a named signal.
    fn get_or_create_signal(
        signal_map: &mut HashMap<String, SignalId>,
        next_signal_id: &mut SignalId,
        name: &str,
        width: usize,
        module: &mut IrModule,
    ) -> Result<SignalId, Diagnostic> {
        if let Some(&sig_id) = signal_map.get(name) {
            Ok(sig_id)
        } else {
            let sig_id = *next_signal_id;
            *next_signal_id += 1;
            signal_map.insert(name.to_string(), sig_id);
            module.signals.push(mivon_ir::SignalInfo {
                name: Symbol::intern(name),
                width,
                kind: mivon_ir::SignalKind::Wire,
                net_type: mivon_ir::NetType::Wire,
                multi_driver: false,
                init_val: mivon_core::LogicVec::from_u64(0, width),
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
            });
            Ok(sig_id)
        }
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

    /// Parse an expression string from the VHDL parser into an IrExpr.
    /// Expression strings are space-separated token sequences like:
    ///   "rst Eq '1'" → BinaryOp(Eq, Signal(rst), Const('1'))
    ///   "( others Arrow '0' )" → FillLit('0')
    ///   "rising_edge ( clk )" → SysFunc(rising_edge, [Signal(clk)])
    fn parse_expr_str(
        signal_map: &HashMap<String, SignalId>,
        expr_str: &str,
    ) -> Result<IrExpr, Diagnostic> {
        let tokens: Vec<&str> = expr_str.split_whitespace().collect();
        let mut pos = 0;
        let result = Self::parse_expr_tokens(signal_map, &tokens, &mut pos)?;
        if pos < tokens.len() {
            return Err(Diagnostic::error(
                DiagCode::InvalidSyntax,
                std::borrow::Cow::from(format!("unexpected tokens at end of expression: {:?}", &tokens[pos..])),
            ));
        }
        Ok(result)
    }

    fn parse_expr_tokens(
        signal_map: &HashMap<String, SignalId>,
        tokens: &[&str],
        pos: &mut usize,
    ) -> Result<IrExpr, Diagnostic> {
        // Parse a primary expression first
        let mut lhs = Self::parse_primary(signal_map, tokens, pos)?;

        // Handle binary operations
        while *pos < tokens.len() {
            let op_tok = tokens[*pos];
            let op = match op_tok {
                "Eq" => mivon_ir::BinaryIrOp::Eq,
                "Neq" => mivon_ir::BinaryIrOp::Neq,
                "Lt" => mivon_ir::BinaryIrOp::Lt,
                "Le" => mivon_ir::BinaryIrOp::Le,
                "Gt" => mivon_ir::BinaryIrOp::Gt,
                "Ge" => mivon_ir::BinaryIrOp::Ge,
                "Plus" => mivon_ir::BinaryIrOp::Add,
                "Minus" => mivon_ir::BinaryIrOp::Sub,
                "Star" => mivon_ir::BinaryIrOp::Mul,
                "Slash" => mivon_ir::BinaryIrOp::Div,
                "Ampersand" => mivon_ir::BinaryIrOp::BitOr,
                "And" => mivon_ir::BinaryIrOp::BitAnd,
                "Or" => mivon_ir::BinaryIrOp::BitOr,
                "Xor" => mivon_ir::BinaryIrOp::BitXor,
                "Downto" | "To" => break, // Range direction - not an expression operator
                _ => break, // Not a binary operator
            };
            *pos += 1;
            let rhs = Self::parse_primary(signal_map, tokens, pos)?;
            lhs = IrExpr::BinaryOp(op, Box::new(lhs), Box::new(rhs));
        }

        Ok(lhs)
    }

    fn parse_primary(
        signal_map: &HashMap<String, SignalId>,
        tokens: &[&str],
        pos: &mut usize,
    ) -> Result<IrExpr, Diagnostic> {
        if *pos >= tokens.len() {
            return Err(Diagnostic::error(
                DiagCode::InvalidSyntax,
                std::borrow::Cow::from("unexpected end of expression"),
            ));
        }

        let tok = tokens[*pos];
        *pos += 1;

        match tok {
            "Not" => {
                // Unary not operator
                let operand = Self::parse_primary(signal_map, tokens, pos)?;
                Ok(IrExpr::UnaryOp(
                    mivon_ir::UnaryIrOp::BitNot,
                    Box::new(operand),
                ))
            }
            "Nand" => {
                // Not(and(a, b)) - not directly supported, treat as BitAnd for now
                let operand = Self::parse_primary(signal_map, tokens, pos)?;
                Ok(IrExpr::UnaryOp(
                    mivon_ir::UnaryIrOp::BitNot,
                    Box::new(operand),
                ))
            }
            "Nor" => {
                // Not(or(a, b))
                let operand = Self::parse_primary(signal_map, tokens, pos)?;
                Ok(IrExpr::UnaryOp(
                    mivon_ir::UnaryIrOp::BitNot,
                    Box::new(operand),
                ))
            }
            "Xnor" => {
                // Not(xor(a, b))
                let operand = Self::parse_primary(signal_map, tokens, pos)?;
                Ok(IrExpr::UnaryOp(
                    mivon_ir::UnaryIrOp::BitNot,
                    Box::new(operand),
                ))
            }
            "(" => {
                // Check for aggregate: ( others Arrow expr )
                let saved_pos = *pos;
                // Peek ahead to see if this is an aggregate
                let peek_pos = *pos;
                if peek_pos < tokens.len() && tokens[peek_pos] == "others" {
                    // Check if pattern is: ( others Arrow expr )
                    if peek_pos + 3 < tokens.len()
                        && tokens[peek_pos + 1] == "Arrow"
                    {
                        // Skip past ( others Arrow expr )
                        *pos = peek_pos + 2; // skip ( and others
                        if *pos < tokens.len() && tokens[*pos] == "Arrow" {
                            *pos += 1; // skip Arrow
                        }
                        if *pos < tokens.len() {
                            let fill_val = Self::parse_primary(signal_map, tokens, pos)?;
                            // Skip closing paren
                            if *pos < tokens.len() && tokens[*pos] == ")" {
                                *pos += 1;
                            }
                            // Extract the fill value from the primary
                            if let IrExpr::Const(fill_lv) = &fill_val {
                                return Ok(IrExpr::FillLit(fill_lv.bits[0]));
                            }
                            return Ok(fill_val);
                        }
                    }
                }
                // Not an aggregate, restore position and parse as parenthesized expr
                *pos = saved_pos;
                let inner = Self::parse_expr_tokens(signal_map, tokens, pos)?;
                // Skip closing paren
                if *pos < tokens.len() && tokens[*pos] == ")" {
                    *pos += 1;
                }
                Ok(inner)
            }
            "others" => {
                Ok(IrExpr::FillLit(mivon_core::LogicVal::Zero))
            }
            "Arrow" | "Comma" => {
                return Err(Diagnostic::error(
                    DiagCode::InvalidSyntax,
                    std::borrow::Cow::from(format!("unexpected '{}' in expression", tok)),
                ));
            }
            "Downto" | "To" => {
                return Err(Diagnostic::error(
                    DiagCode::InvalidSyntax,
                    std::borrow::Cow::from(format!("unexpected '{}' in expression", tok)),
                ));
            }
            tok if tok.starts_with('\'') && tok.ends_with('\'') && tok.len() == 3 => {
                // Char literal like '0', '1'
                let ch = tok.chars().nth(1).unwrap_or('0');
                let val = match ch {
                    '0' => LogicVal::Zero,
                    '1' => LogicVal::One,
                    'Z' | 'z' => LogicVal::Z,
                    'X' | 'x' => LogicVal::X,
                    _ => LogicVal::Zero,
                };
                Ok(IrExpr::Const(LogicVec::fill(val, 1)))
            }
            tok if tok.starts_with('"') && tok.ends_with('"') => {
                // String literal like "00", "01"
                let s = &tok[1..tok.len()-1];
                let bits: Vec<LogicVal> = s.chars().map(|c| {
                    match c {
                        '0' => LogicVal::Zero,
                        '1' => LogicVal::One,
                        _ => LogicVal::X,
                    }
                }).collect();
                let mut lv = LogicVec::new(s.len());
                for (i, b) in bits.iter().enumerate() {
                    lv.bits[i] = *b;
                }
                Ok(IrExpr::Const(lv))
            }
            tok if tok.chars().all(|c| c.is_ascii_digit()) => {
                // Integer literal
                let val: u64 = tok.parse().unwrap_or(0);
                let width = if val == 0 { 1 } else { (64 - val.leading_zeros()) as usize };
                Ok(IrExpr::Const(mivon_core::LogicVec::from_u64(val, width)))
            }
            _ => {
                // Could be a signal name or function name
                // Check if next token is '(' → function call or indexed access
                if *pos < tokens.len() && tokens[*pos] == "(" {
                    *pos += 1; // consume '('
                    let mut args = Vec::new();
                    while *pos < tokens.len() && tokens[*pos] != ")" {
                        if tokens[*pos] == "Comma" {
                            *pos += 1;
                            continue;
                        }
                        // Skip range direction tokens (downto/to) and their operand
                        if tokens[*pos] == "Downto" || tokens[*pos] == "To" {
                            *pos += 1; // skip downto/to
                            if *pos < tokens.len() {
                                *pos += 1; // skip the bound operand
                            }
                            continue;
                        }
                        let arg = Self::parse_expr_tokens(signal_map, tokens, pos)?;
                        args.push(arg);
                    }
                    if *pos < tokens.len() && tokens[*pos] == ")" {
                        *pos += 1; // consume ')'
                    }
                    Ok(IrExpr::SysFunc {
                        name: mivon_core::intern::Symbol::intern(tok),
                        args,
                        line: 0,
                        col: 0,
                    })
                } else {
                    // Signal reference
                    if let Some(&sig_id) = signal_map.get(tok) {
                        Ok(IrExpr::Signal(sig_id, 0))
                    } else {
                        // Unknown identifier - treat as signal with id 0
                        Ok(IrExpr::Signal(0, 0))
                    }
                }
            }
        }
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