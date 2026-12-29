//! VHDL expression parsing: parse_expr_str, parse_expr_tokens, parse_primary, type width helpers, generic elaboration.

use crate::util::*;
use mivon_ir::*;
use mivon_core::diagnostics::diagnostic::Diagnostic;
use mivon_core::diagnostics::DiagCode;
use mivon_core::intern::Symbol;
use mivon_core::LogicVal;
use std::collections::HashMap;

/// Elaborate a generic declaration.
pub(super) fn elaborate_generic(
    type_map: &mut HashMap<String, (usize, bool)>,
    generic: &mivon_vhdl::parser::VhdlGeneric,
) -> Result<(), Diagnostic> {
    // For now, just register the type
    let width = get_type_width_static(type_map, &generic.type_name)?;
    type_map.insert(generic.name.clone(), (width, false));
    Ok(())
}

/// Get the width of a type (static version, takes type_map explicitly).
pub(super) fn get_type_width_static(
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

/// Parse an expression string from the VHDL parser into an IrExpr.
/// Expression strings are space-separated token sequences like:
///   "rst Eq '1'" → BinaryOp(Eq, Signal(rst), Const('1'))
///   "( others Arrow '0' )" → FillLit('0')
///   "rising_edge ( clk )" → SysFunc(rising_edge, [Signal(clk)])
pub(super) fn parse_expr_str(
    signal_map: &HashMap<String, SignalId>,
    expr_str: &str,
) -> Result<IrExpr, Diagnostic> {
    let tokens: Vec<&str> = expr_str.split_whitespace().collect();
    let mut pos = 0;
    let result = parse_expr_tokens(signal_map, &tokens, &mut pos)?;
    if pos < tokens.len() {
        return Err(Diagnostic::error(
            DiagCode::InvalidSyntax,
            std::borrow::Cow::from(format!(
                "unexpected tokens at end of expression: {:?}",
                &tokens[pos..]
            )),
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
    let mut lhs = parse_primary(signal_map, tokens, pos)?;

    // Handle binary operations
    while *pos < tokens.len() {
        let op_tok = tokens[*pos];
        let op = match op_tok {
            "Eq" => BinaryIrOp::Eq,
            "Neq" => BinaryIrOp::Neq,
            "Lt" => BinaryIrOp::Lt,
            "Le" => BinaryIrOp::Le,
            "Gt" => BinaryIrOp::Gt,
            "Ge" => BinaryIrOp::Ge,
            "Plus" => BinaryIrOp::Add,
            "Minus" => BinaryIrOp::Sub,
            "Star" => BinaryIrOp::Mul,
            "Slash" => BinaryIrOp::Div,
            "Ampersand" => BinaryIrOp::BitOr,
            "And" => BinaryIrOp::BitAnd,
            "Or" => BinaryIrOp::BitOr,
            "Xor" => BinaryIrOp::BitXor,
            "Downto" | "To" => break, // Range direction - not an expression operator
            _ => break, // Not a binary operator
        };
        *pos += 1;
        let rhs = parse_primary(signal_map, tokens, pos)?;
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
            let operand = parse_primary(signal_map, tokens, pos)?;
            Ok(IrExpr::UnaryOp(
                UnaryIrOp::BitNot,
                Box::new(operand),
            ))
        }
        "Nand" => {
            // Not(and(a, b)) - not directly supported, treat as BitAnd for now
            let operand = parse_primary(signal_map, tokens, pos)?;
            Ok(IrExpr::UnaryOp(
                UnaryIrOp::BitNot,
                Box::new(operand),
            ))
        }
        "Nor" => {
            // Not(or(a, b))
            let operand = parse_primary(signal_map, tokens, pos)?;
            Ok(IrExpr::UnaryOp(
                UnaryIrOp::BitNot,
                Box::new(operand),
            ))
        }
        "Xnor" => {
            // Not(xor(a, b))
            let operand = parse_primary(signal_map, tokens, pos)?;
            Ok(IrExpr::UnaryOp(
                UnaryIrOp::BitNot,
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
                if peek_pos + 3 < tokens.len() && tokens[peek_pos + 1] == "Arrow" {
                    // Skip past ( others Arrow expr )
                    *pos = peek_pos + 2; // skip ( and others
                    if *pos < tokens.len() && tokens[*pos] == "Arrow" {
                        *pos += 1; // skip Arrow
                    }
                    if *pos < tokens.len() {
                        let fill_val = parse_primary(signal_map, tokens, pos)?;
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
            let inner = parse_expr_tokens(signal_map, tokens, pos)?;
            // Skip closing paren
            if *pos < tokens.len() && tokens[*pos] == ")" {
                *pos += 1;
            }
            Ok(inner)
        }
        "others" => {
            Ok(IrExpr::FillLit(LogicVal::Zero))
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
            let s = &tok[1..tok.len() - 1];
            let bits: Vec<LogicVal> = s
                .chars()
                .map(|c| match c {
                    '0' => LogicVal::Zero,
                    '1' => LogicVal::One,
                    _ => LogicVal::X,
                })
                .collect();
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
                    let arg = parse_expr_tokens(signal_map, tokens, pos)?;
                    args.push(arg);
                }
                if *pos < tokens.len() && tokens[*pos] == ")" {
                    *pos += 1; // consume ')'
                }
                Ok(IrExpr::SysFunc {
                    name: Symbol::intern(tok),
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
