use super::*;

    fn input(name: &str) -> SecExpr {
        SecExpr::Input(name.to_string())
    }

    fn design(inputs: &[(&str, u32)], output: &str, width: u32, expr: SecExpr) -> SecDesign {
        SecDesign {
            inputs: inputs.iter().map(|(n, w)| (n.to_string(), *w)).collect(),
            outputs: vec![(output.to_string(), width, expr)],
        }
    }

    fn and(l: SecExpr, r: SecExpr) -> SecExpr {
        SecExpr::And(Box::new(l), Box::new(r))
    }
    fn or(l: SecExpr, r: SecExpr) -> SecExpr {
        SecExpr::Or(Box::new(l), Box::new(r))
    }
    /// Ekspresi "operand bukan nol" (seperti konversi && / ||).
    fn nonzero(s: SecExpr) -> SecExpr {
        SecExpr::Not(Box::new(SecExpr::Eq(
            Box::new(s),
            Box::new(SecExpr::Const(0, 1)),
        )))
    }

    #[test]
    fn distributive_forms_are_equivalent() {
        // (a & b) | (a & c)  ==  a & (b | c)
        let lhs = or(and(input("a"), input("b")), and(input("a"), input("c")));
        let rhs = and(input("a"), or(input("b"), input("c")));
        let a = design(&[("a", 1), ("b", 1), ("c", 1)], "y", 1, lhs);
        let b = design(&[("a", 1), ("b", 1), ("c", 1)], "y", 1, rhs);
        assert_eq!(check_equivalence(&a, &b), SecOutcome::Equivalent);
    }

    #[test]
    fn addition_is_commutative_for_8_bits() {
        let a = design(
            &[("x", 8), ("y", 8)],
            "s",
            8,
            SecExpr::Add(Box::new(input("x")), Box::new(input("y"))),
        );
        let b = design(
            &[("x", 8), ("y", 8)],
            "s",
            8,
            SecExpr::Add(Box::new(input("y")), Box::new(input("x"))),
        );
        assert_eq!(check_equivalence(&a, &b), SecOutcome::Equivalent);
    }

    #[test]
    fn mux_matches_boolean_expansion() {
        // Mux(s, t, f) == (s & t) | (~s & f) untuk 1 bit.
        let lhs = SecExpr::Mux(
            Box::new(input("s")),
            Box::new(input("t")),
            Box::new(input("f")),
        );
        let rhs = or(
            and(input("s"), input("t")),
            and(SecExpr::Not(Box::new(input("s"))), input("f")),
        );
        let a = design(&[("s", 1), ("t", 1), ("f", 1)], "y", 1, lhs);
        let b = design(&[("s", 1), ("t", 1), ("f", 1)], "y", 1, rhs);
        assert_eq!(check_equivalence(&a, &b), SecOutcome::Equivalent);
    }

    #[test]
    fn detects_non_equivalence_and_reports_counterexample() {
        // a & b  !=  a | b — model harus memberi a/b yang berbeda.
        let a = design(&[("a", 1), ("b", 1)], "y", 1, and(input("a"), input("b")));
        let b = design(&[("a", 1), ("b", 1)], "y", 1, or(input("a"), input("b")));
        match check_equivalence(&a, &b) {
            SecOutcome::NotEquivalent {
                output,
                counterexample,
            } => {
                assert_eq!(output, "y");
                let values: HashMap<&str, u64> = counterexample
                    .iter()
                    .map(|(n, v)| (n.as_str(), *v))
                    .collect();
                assert_eq!(counterexample.len(), 2, "semua input dilaporkan");
                let av = values["a"];
                let bv = values["b"];
                assert!(av <= 1 && bv <= 1, "nilai 1 bit: {counterexample:?}");
                assert_ne!(av & bv, av | bv, "counterexample harus membedakan output");
            }
            other => panic!("harus NotEquivalent, dapat {other:?}"),
        }
    }

    #[test]
    fn input_width_mismatch_is_unsupported() {
        // 4-bit vs 8-bit adder tidak boleh dianggap ekuivalen.
        let a = design(
            &[("x", 4), ("y", 4)],
            "s",
            8,
            SecExpr::Add(Box::new(input("x")), Box::new(input("y"))),
        );
        let b = design(
            &[("x", 8), ("y", 8)],
            "s",
            8,
            SecExpr::Add(Box::new(input("x")), Box::new(input("y"))),
        );
        match check_equivalence(&a, &b) {
            SecOutcome::Unsupported(msg) => assert!(msg.contains("input"), "{msg}"),
            other => panic!("harus Unsupported, dapat {other:?}"),
        }
    }

    #[test]
    fn output_set_mismatch_is_unsupported() {
        let a = design(&[("a", 1)], "y", 1, input("a"));
        let b = design(&[("a", 1)], "z", 1, input("a"));
        match check_equivalence(&a, &b) {
            SecOutcome::Unsupported(msg) => assert!(msg.contains("output"), "{msg}"),
            other => panic!("harus Unsupported, dapat {other:?}"),
        }
    }

    #[test]
    fn unknown_input_is_unsupported() {
        let a = design(&[("a", 1)], "y", 1, input("ghost"));
        let b = design(&[("a", 1)], "y", 1, input("a"));
        match check_equivalence(&a, &b) {
            SecOutcome::Unsupported(msg) => assert!(msg.contains("tidak dikenal"), "{msg}"),
            other => panic!("harus Unsupported, dapat {other:?}"),
        }
    }

    #[test]
    fn duplicate_input_is_unsupported() {
        let a = SecDesign {
            inputs: vec![("a".to_string(), 1), ("a".to_string(), 2)],
            outputs: vec![("y".to_string(), 1, input("a"))],
        };
        let b = design(&[("a", 1)], "y", 1, input("a"));
        match check_equivalence(&a, &b) {
            SecOutcome::Unsupported(msg) => assert!(msg.contains("duplikat"), "{msg}"),
            other => panic!("harus Unsupported, dapat {other:?}"),
        }
    }

    #[test]
    fn mismatch_in_only_one_output_is_detected() {
        // Miter WAJIB disjungsi: y1 beda hanya saat a=1, y2 selalu sama.
        // Assert per-output (konjungsi) akan salah menyimpulkan Equivalent.
        let a = SecDesign {
            inputs: vec![("a".to_string(), 1)],
            outputs: vec![
                ("y1".to_string(), 1, input("a")),
                ("y2".to_string(), 1, SecExpr::Const(0, 1)),
            ],
        };
        let b = SecDesign {
            inputs: vec![("a".to_string(), 1)],
            outputs: vec![
                ("y1".to_string(), 1, SecExpr::Const(0, 1)),
