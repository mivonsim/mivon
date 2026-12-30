// Parser submodule: declaration parsing
// Tanggung jawab: parse_decl, parse_decl_names, parse_enum_members, parse_struct_body,
// parse_typedef, parse_scoped_type_name, parse_type_expr, parse_param_list, parse_range

use super::Parser;
use crate::lexer::*;
use mivon_ast::types::const_eval_simple;
use mivon_ast::*;
use mivon_core::diagnostics::DiagCode;
use mivon_core::error::SimError;
use mivon_core::intern::Symbol;


#[path = "decl_basic.rs"]
mod decl_basic;
#[path = "decl_names.rs"]
mod decl_names;
#[path = "decl_struct.rs"]
mod decl_struct;
#[path = "decl_type_def.rs"]
mod decl_type_def;
#[path = "decl_type_expr.rs"]
mod decl_type_expr;
mod tmp_decl_tests {
    fn lex_for_test(src: &str) -> Vec<(crate::lexer::Token, usize, usize)> {
        let mut lx = crate::lexer::Lexer::new(src);
        let mut out = Vec::new();
        loop {
            let (t, l, c) = lx.next_token();
            let done = matches!(t, crate::lexer::Token::Eof);
            out.push((t, l, c));
            if done {
                break;
            }
        }
        out
    }
    #[test]
    fn tmp_dump_user_defined_array_decl() {
        let src = "typedef struct packed { logic [3:0] a; } P;\nmodule tb;\n  P p_range [0:1];\n  P p_size [2];\n  P p_single;\n  logic [3:0] l_range [0:1];\nendmodule\n";
        // dump juga: parser Elaboration? tidak — hanya AST.
        let toks = lex_for_test(src);
        let mut p = crate::Parser::new(toks, "t.sv");
        let d = p.parse_design().expect("parse");
        let m = d.modules.first().expect("module");
        for it in &m.decls {
            for v in &it.names {
                eprintln!(
                    "TMPDECL name={} dtype={:?} array_range={:?} array_size={:?} range={:?} expr_range={:?} extra_packed={:?}",
                    v.name.as_str(), it.dtype, v.array_range, v.array_size_expr, v.range, v.expr_range, v.extra_packed_dims
                );
            }
        }
    }

    #[cfg(test)]
    mod checker_port_tests {
        use mivon_ast::types::{CheckerDecl, ModuleItem, PortDirection, Range};

        fn parse_checker(src: &str) -> CheckerDecl {
            let mut lx = crate::lexer::Lexer::new(src);
            let mut toks = Vec::new();
            loop {
                let (t, l, c) = lx.next_token();
                let done = matches!(t, crate::lexer::Token::Eof);
                toks.push((t, l, c));
                if done {
                    break;
                }
            }
            let mut p = crate::Parser::new(toks, "t.sv");
            let d = p.parse_design().expect("parse design");
            let m = d.modules.first().expect("has module");
            let cd = m
                .items
                .iter()
                .find_map(|it| match it {
                    ModuleItem::Checker(cd) => Some(cd.clone()),
                    _ => None,
                })
                .expect("expected ModuleItem::Checker in module items");
            cd
        }

        #[test]
        fn test_checker_ports_capture_direction_and_type() {
            let src = "module m;\n  checker chk(input logic a, output reg b, inout wire c, int d);\n    assert property (@(posedge a) b);\n  endchecker\nendmodule\n";
            let cd = parse_checker(src);
            assert_eq!(cd.name.as_str(), "chk");
            assert_eq!(cd.ports.len(), 4);

            // input logic a
            let p0 = &cd.ports[0];
            assert_eq!(p0.name.as_str(), "a");
            assert_eq!(p0.direction, PortDirection::Input);
            assert_eq!(p0.dtype_name.as_ref().map(|s| s.as_str()), Some("logic"));

            // output reg b
            let p1 = &cd.ports[1];
            assert_eq!(p1.name.as_str(), "b");
            assert_eq!(p1.direction, PortDirection::Output);
            assert_eq!(p1.dtype_name.as_ref().map(|s| s.as_str()), Some("reg"));

            // inout wire c
            let p2 = &cd.ports[2];
            assert_eq!(p2.name.as_str(), "c");
            assert_eq!(p2.direction, PortDirection::Inout);
            assert_eq!(p2.dtype_name.as_ref().map(|s| s.as_str()), Some("wire"));

            // int d (no explicit net type; 'int' is the type keyword itself)
            let p3 = &cd.ports[3];
            assert_eq!(p3.name.as_str(), "d");
            assert_eq!(p3.direction, PortDirection::Input); // default
            assert_eq!(p3.dtype_name.as_ref().map(|s| s.as_str()), Some("int"));
        }

        #[test]
        fn test_checker_ports_default_direction_input() {
            let src = "module m;\n  checker chk(a, b);\n  endchecker\nendmodule\n";
            let cd = parse_checker(src);
            assert_eq!(cd.ports.len(), 2);
            for p in &cd.ports {
                assert_eq!(p.direction, PortDirection::Input);
                assert_eq!(p.dtype_name, None);
            }
            assert_eq!(cd.ports[0].name.as_str(), "a");
            assert_eq!(cd.ports[1].name.as_str(), "b");
        }

        #[test]
        fn test_checker_ports_no_ports() {
            let src =
                "module m;\n  checker chk;\n    assert property (1'b1);\n  endchecker\nendmodule\n";
            let cd = parse_checker(src);
            assert!(cd.ports.is_empty());
            assert_eq!(cd.name.as_str(), "chk");
        }

        #[test]
        fn test_checker_ports_packed_range() {
            let src = "module m;\n  checker chk(logic [3:0] d, input [7:0] v);\n  endchecker\nendmodule\n";
            let cd = parse_checker(src);
            assert_eq!(cd.ports.len(), 2);
            let p0 = &cd.ports[0];
            assert_eq!(p0.name.as_str(), "d");
            assert_eq!(p0.direction, PortDirection::Input);
            assert_eq!(p0.dtype_name.as_ref().map(|s| s.as_str()), Some("logic"));
            assert_eq!(p0.packed_range, Some(Range { msb: 3, lsb: 0 }));
            let p1 = &cd.ports[1];
            assert_eq!(p1.name.as_str(), "v");
            assert_eq!(p1.direction, PortDirection::Input);
            assert_eq!(p1.dtype_name, None);
            assert_eq!(p1.packed_range, Some(Range { msb: 7, lsb: 0 }));
        }
    }
}
