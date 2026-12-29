//! VHDL statement elaboration: process, signal/variable assign, if, case, loop, for, wait, instance, assert, generate, block, while, return.

use crate::util::*;
use mivon_ir::*;
use mivon_vhdl::parser::*;
use mivon_core::diagnostics::diagnostic::Diagnostic;
use mivon_core::diagnostics::DiagCode;
use mivon_core::intern::Symbol;
use std::collections::HashMap;

use super::expr::*;
use super::decl::get_or_create_signal;

/// Elaborate a statement into an IrStmt.
pub(super) fn elaborate_statement(
    signal_map: &mut HashMap<String, SignalId>,
    type_map: &mut HashMap<String, (usize, bool)>,
    next_signal_id: &mut SignalId,
    stmt: &VhdlStmt,
    module: &mut IrModule,
) -> Result<Option<IrStmt>, Diagnostic> {
    match stmt {
        VhdlStmt::Process { label, sensitivity, declarative_items, stmts, line } => {
            Ok(Some(elaborate_process(
                signal_map, type_map, next_signal_id, label.as_deref(),
                sensitivity, declarative_items, stmts, module, *line,
            )?))
        }
        VhdlStmt::SignalAssign { target, value, line } => {
            Ok(Some(elaborate_signal_assign(
                signal_map, target, value, module, *line,
            )?))
        }
        VhdlStmt::VariableAssign { target, value, line } => {
            Ok(Some(elaborate_variable_assign(
                signal_map, target, value, module, *line,
            )?))
        }
        VhdlStmt::If { condition, then_stmts, elsif_branches, else_stmts, line } => {
            Ok(Some(elaborate_if(
                signal_map, type_map, next_signal_id, condition, then_stmts,
                elsif_branches, else_stmts, module, *line,
            )?))
        }
        VhdlStmt::Case { expression, alternatives, line } => {
            Ok(Some(elaborate_case(
                signal_map, type_map, next_signal_id, expression, alternatives,
                module, *line,
            )?))
        }
        VhdlStmt::Loop { label, stmts, line } => {
            Ok(Some(elaborate_loop(
                signal_map, type_map, next_signal_id, label.as_deref(), stmts,
                module, *line,
            )?))
        }
        VhdlStmt::ForLoop { label, parameter, range, stmts, line } => {
            Ok(Some(elaborate_for_loop(
                signal_map, type_map, next_signal_id, label.as_deref(),
                parameter, range, stmts, module, *line,
            )?))
        }
        VhdlStmt::Wait { sensitivity, condition, timeout, line } => {
            Ok(Some(elaborate_wait(
                signal_map, sensitivity.as_deref(), condition.as_deref(),
                timeout.as_deref(), module, *line,
            )?))
        }
        VhdlStmt::Instance { label, component_name, generic_map, port_map, line } => {
            Ok(Some(elaborate_instance(
                signal_map, label, component_name, generic_map, port_map,
                module, *line,
            )?))
        }
        VhdlStmt::Null { line } => {
            Ok(Some(IrStmt::Null))
        }
        VhdlStmt::Assert { condition, report, severity, line } => {
            Ok(Some(elaborate_assert(
                signal_map, condition, report.as_deref(), severity.as_deref(),
                module, *line,
            )?))
        }
        VhdlStmt::Report { message, severity, line } => {
            let _ = severity;
            Ok(Some(IrStmt::SysCall {
                name: Symbol::intern("report"),
                args: vec![IrExpr::String(message.clone())],
                line: *line,
                col: 0,
            }))
        }
        VhdlStmt::Generate { label, scheme, stmts, line } => {
            Ok(Some(elaborate_generate(
                signal_map, label.as_deref(), scheme, stmts, module, *line,
            )?))
        }
        VhdlStmt::Block { label, stmts, line } => {
            Ok(Some(elaborate_block(
                signal_map, label, stmts, module, *line,
            )?))
        }
        VhdlStmt::WhileLoop { condition, stmts, line } => {
            Ok(Some(elaborate_while_loop(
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
                    let expr = parse_expr_str(signal_map, e)?;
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
pub(super) fn elaborate_process(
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
    let proc_name = label
        .map(|l| Symbol::intern(l))
        .unwrap_or_else(|| Symbol::intern("process"));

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
                let width = get_type_width_static(type_map, &sig.type_name)?;
                for name in &sig.names {
                    let sig_id = get_or_create_signal(
                        signal_map, next_signal_id, name,
                        width,
                        module,
                    )?;
                    if let Some(init) = &sig.initial_value {
                        let init_expr = parse_expr_str(signal_map, init)?;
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
                let width = get_type_width_static(type_map, &var.type_name)?;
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
                    let _init_expr = parse_expr_str(signal_map, init)?;
                }
            }
            _ => {}
        }
    }

    let mut body = decl_stmts;
    for stmt in stmts {
        if let Some(ir_stmt) = elaborate_statement(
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
pub(super) fn elaborate_signal_assign(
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
    let width = module
        .signals
        .iter()
        .find(|s| s.name == Symbol::intern(target))
        .map(|s| s.width)
        .unwrap_or(1);
    let rhs = parse_expr_str(signal_map, value)?;
    Ok(IrStmt::BlockingAssign {
        lhs: IrLValue::Signal(sig_id, width),
        rhs,
        delay: None,
    })
}

/// Elaborate a variable assignment.
pub(super) fn elaborate_variable_assign(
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
    let width = module
        .signals
        .iter()
        .find(|s| s.name == Symbol::intern(target))
        .map(|s| s.width)
        .unwrap_or(1);
    let rhs = parse_expr_str(signal_map, value)?;
    Ok(IrStmt::BlockingAssign {
        lhs: IrLValue::Signal(sig_id, width),
        rhs,
        delay: None,
    })
}

/// Elaborate an if statement.
pub(super) fn elaborate_if(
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
    let cond = parse_expr_str(signal_map, condition)?;

    let mut true_branch = Vec::new();
    for stmt in then_stmts {
        if let Some(ir_stmt) = elaborate_statement(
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
            elaborate_if(
                signal_map, type_map, next_signal_id,
                elsif_cond, elsif_stmts,
                &elsif_branches[1..], else_stmts, module, line,
            )?
        } else {
            let mut stmts = Vec::new();
            for stmt in else_stmts {
                if let Some(ir_stmt) = elaborate_statement(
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
            if let Some(ir_stmt) = elaborate_statement(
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
pub(super) fn elaborate_case(
    signal_map: &mut HashMap<String, SignalId>,
    type_map: &mut HashMap<String, (usize, bool)>,
    next_signal_id: &mut SignalId,
    expression: &str,
    alternatives: &[VhdlCaseAlt],
    module: &mut IrModule,
    line: usize,
) -> Result<IrStmt, Diagnostic> {
    let expr = parse_expr_str(signal_map, expression)?;

    let mut items = Vec::new();
    let mut default = Vec::new();

    for alt in alternatives {
        let mut choice_exprs = Vec::new();
        for choice in &alt.choices {
            if choice == "others" {
                // 'others' is handled as default
            } else {
                let ce = parse_expr_str(signal_map, choice)?;
                choice_exprs.push(ce);
            }
        }

        let mut stmts = Vec::new();
        for stmt in &alt.stmts {
            if let Some(ir_stmt) = elaborate_statement(
                signal_map, type_map, next_signal_id, stmt, module,
            )? {
                stmts.push(ir_stmt);
            }
        }

        if choice_exprs.is_empty() && alt.choices.iter().any(|c| c == "others") {
            default = stmts;
        } else {
            items.push(IrCaseItem {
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
pub(super) fn elaborate_loop(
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
        if let Some(ir_stmt) = elaborate_statement(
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
pub(super) fn elaborate_for_loop(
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
        if let Some(ir_stmt) = elaborate_statement(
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
pub(super) fn elaborate_wait(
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
        Some(parse_expr_str(signal_map, c)?)
    } else {
        None
    };

    Ok(IrStmt::Wait {
        cond: cond.unwrap_or_else(|| IrExpr::Const(mivon_core::LogicVec::from_u64(1, 1))),
        body: vec![IrStmt::Null],
    })
}

/// Elaborate a component/entity instantiation.
pub(super) fn elaborate_instance(
    signal_map: &mut HashMap<String, SignalId>,
    label: &str,
    component_name: &str,
    generic_map: &[(String, String)],
    port_map: &[(String, String)],
    module: &mut IrModule,
    line: usize,
) -> Result<IrStmt, Diagnostic> {
    let _ = signal_map;
    let _ = label;
    let _ = component_name;
    let _ = generic_map;
    let _ = port_map;
    let _ = module;
    let _ = line;
    Ok(IrStmt::Null)
}

/// Elaborate an assert statement.
pub(super) fn elaborate_assert(
    signal_map: &mut HashMap<String, SignalId>,
    condition: &str,
    _report: Option<&str>,
    _severity: Option<&str>,
    module: &mut IrModule,
    line: usize,
) -> Result<IrStmt, Diagnostic> {
    let cond = parse_expr_str(signal_map, condition)?;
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
pub(super) fn elaborate_generate(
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
        if let Some(ir_stmt) = elaborate_statement(
            signal_map, &mut HashMap::new(), &mut 0, stmt, module,
        )? {
            body.push(ir_stmt);
        }
    }
    Ok(IrStmt::Block { stmts: body })
}

/// Elaborate a block statement.
pub(super) fn elaborate_block(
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
        if let Some(ir_stmt) = elaborate_statement(
            signal_map, &mut HashMap::new(), &mut 0, stmt, module,
        )? {
            body.push(ir_stmt);
        }
    }
    Ok(IrStmt::Block { stmts: body })
}

/// Elaborate a while loop statement.
pub(super) fn elaborate_while_loop(
    signal_map: &mut HashMap<String, SignalId>,
    type_map: &mut HashMap<String, (usize, bool)>,
    next_signal_id: &mut SignalId,
    condition: &str,
    stmts: &[VhdlStmt],
    module: &mut IrModule,
    line: usize,
) -> Result<IrStmt, Diagnostic> {
    let cond = parse_expr_str(signal_map, condition)?;
    let mut body = Vec::new();
    for stmt in stmts {
        if let Some(ir_stmt) = elaborate_statement(
            signal_map, type_map, next_signal_id, stmt, module,
        )? {
            body.push(ir_stmt);
        }
    }
    Ok(IrStmt::LoopWhile { cond, body })
}
