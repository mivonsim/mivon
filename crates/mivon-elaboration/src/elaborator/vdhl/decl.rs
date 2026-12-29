//! VHDL declarative item elaboration: signal, variable, constant, type, subtype, component, function, procedure, attribute, alias, file.

use crate::util::*;
use mivon_ir::*;
use mivon_vhdl::parser::*;
use mivon_core::diagnostics::diagnostic::Diagnostic;
use mivon_core::diagnostics::DiagCode;
use mivon_core::intern::Symbol;
use std::collections::HashMap;

use super::expr::*;

/// Elaborate a declarative item.
pub(super) fn elaborate_decl_item(
    signal_map: &mut HashMap<String, SignalId>,
    type_map: &mut HashMap<String, (usize, bool)>,
    next_signal_id: &mut SignalId,
    item: &VhdlDeclItem,
    module: &mut IrModule,
) -> Result<(), Diagnostic> {
    match item {
        VhdlDeclItem::Signal(sig) => elaborate_signal(signal_map, type_map, next_signal_id, sig, module),
        VhdlDeclItem::Variable(var) => elaborate_variable(type_map, var),
        VhdlDeclItem::Constant(c) => elaborate_constant(type_map, c),
        VhdlDeclItem::TypeDecl(td) => elaborate_type_decl(type_map, td),
        VhdlDeclItem::SubtypeDecl(sd) => elaborate_subtype_decl(type_map, sd),
        VhdlDeclItem::Component(c) => elaborate_component(type_map, c),
        VhdlDeclItem::Function(f) => elaborate_function(type_map, f),
        VhdlDeclItem::Procedure(p) => elaborate_procedure(type_map, p),
        VhdlDeclItem::Attribute(a) => elaborate_attribute(a),
        VhdlDeclItem::Alias(a) => elaborate_alias(a),
        VhdlDeclItem::FileDecl(f) => elaborate_file_decl(f),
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
    let width = get_type_width_static(type_map, &sig.type_name)?;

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
    let width = get_type_width_static(type_map, &var.type_name)?;
    type_map.insert(var.name.clone(), (width, false));
    Ok(())
}

/// Elaborate a constant declaration.
fn elaborate_constant(
    type_map: &mut HashMap<String, (usize, bool)>,
    c: &VhdlConstant,
) -> Result<(), Diagnostic> {
    let width = get_type_width_static(type_map, &c.type_name)?;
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
        VhdlTypeDef::ScalarRange { left, right, direction: _ } => {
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
            fields.iter().map(|f| get_type_width_static(type_map, &f.type_name).unwrap_or(0)).sum()
        }
        VhdlTypeDef::Array { index_left, index_right, index_direction, element_type } => {
            let _index_range = (index_left.clone(), index_right.clone(), index_direction.clone());
            let index_width = get_type_width_static(type_map, index_left).unwrap_or(1);
            let elem_width = get_type_width_static(type_map, element_type).unwrap_or(1);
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
    let base_width = get_type_width_static(type_map, &sd.base_type)?;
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
        let _ = get_type_width_static(type_map, &port.type_name)?;
    }
    for generic in &c.generics {
        crate::elaborator::vdhl::expr::elaborate_generic(type_map, generic)?;
    }
    Ok(())
}

/// Elaborate a function declaration.
fn elaborate_function(
    type_map: &mut HashMap<String, (usize, bool)>,
    f: &VhdlSubprogram,
) -> Result<(), Diagnostic> {
    if let Some(ret_type) = &f.return_type {
        let _ = get_type_width_static(type_map, ret_type)?;
    }
    for param in &f.parameters {
        let _ = get_type_width_static(type_map, &param.type_name)?;
    }
    Ok(())
}

/// Elaborate a procedure declaration.
fn elaborate_procedure(
    type_map: &mut HashMap<String, (usize, bool)>,
    p: &VhdlSubprogram,
) -> Result<(), Diagnostic> {
    for param in &p.parameters {
        let _ = get_type_width_static(type_map, &param.type_name)?;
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

/// Get or create a signal ID for a named signal.
pub(super) fn get_or_create_signal(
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
