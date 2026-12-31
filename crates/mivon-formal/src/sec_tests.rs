use super::*;

#[test]
fn sec_design_creates() {
    let d = SecDesign {
        inputs: vec![("a".to_string(), 1)],
        outputs: vec![("y".to_string(), 1, mivon_ir::IrExpr::Const(0))],
    };
    assert_eq!(d.inputs.len(), 1);
    assert_eq!(d.outputs.len(), 1);
}

#[test]
fn sec_outcome_variants() {
    let e = SecOutcome::Equivalent;
    let ne = SecOutcome::NotEquivalent {
        output: "y".to_string(),
        counterexample: vec![],
    };
    let u = SecOutcome::Unsupported("test".to_string());
    let _ = (e, ne, u);
}

#[test]
fn design_from_module_returns_empty() {
    let module = mivon_ir::IrModule {
        name: "test".to_string(),
        ports: vec![],
        items: vec![],
    };
    let result = design_from_module(&module);
    assert!(result.is_ok());
    let d = result.unwrap();
    assert_eq!(d.inputs.len(), 0);
    assert_eq!(d.outputs.len(), 0);
}
