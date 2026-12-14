//! Derivasi data nyata untuk panel analisis: coverage bin, failure, verifikasi.

use crate::state::{
    AssertionRow, CoverageBin, CoverageInfo, DiagEntry, DiagLevel, FailureCategory, FailureInfo,
    FailureSeverity, TestResult, TestRun, VerificationMatrixRow, VerificationStatus,
};

/// Bangun coverage bin dari ringkasan coverage nyata + covergroup.
pub fn coverage_bins(cov: &CoverageInfo) -> Vec<CoverageBin> {
    let mut bins = vec![
        CoverageBin {
            name: "Line".to_string(),
            cover_type: "Line".to_string(),
            covered: cov.line_hits,
            total: cov.line_items,
            hit_count: cov.line_hits,
            last_hit: None,
            is_covered: cov.line_items > 0 && cov.line_hits >= cov.line_items,
        },
        CoverageBin {
            name: "Toggle".to_string(),
            cover_type: "Toggle".to_string(),
            covered: cov.toggle_transitions,
            total: cov.toggle_signals,
            hit_count: cov.toggle_transitions,
            last_hit: None,
            is_covered: cov.toggle_signals > 0 && cov.toggle_transitions >= cov.toggle_signals,
        },
        CoverageBin {
            name: "Branch".to_string(),
            cover_type: "Branch".to_string(),
            covered: cov.branch_covered,
            total: cov.branch_total,
            hit_count: cov.branch_covered,
            last_hit: None,
            is_covered: cov.branch_total > 0 && cov.branch_covered >= cov.branch_total,
        },
        CoverageBin {
            name: "FSM".to_string(),
            cover_type: "FSM".to_string(),
            covered: cov.fsm_states,
            total: cov.fsm_signals,
            hit_count: cov.fsm_states,
            last_hit: None,
            is_covered: cov.fsm_signals > 0 && cov.fsm_states >= cov.fsm_signals,
        },
    ];

    for cg in &cov.covergroups {
        bins.push(CoverageBin {
            name: cg.name.clone(),
            cover_type: "Functional".to_string(),
            covered: cg.hits.min(cg.total),
            total: cg.total,
            hit_count: cg.hits,
            last_hit: None,
            is_covered: cg.total > 0 && cg.hits >= cg.total,
        });
    }

    bins
}

/// Bangun daftar failure nyata dari assertion yang gagal dan diagnostik error.
pub fn failures(assertions: &[AssertionRow], diagnostics: &[DiagEntry]) -> Vec<FailureInfo> {
    let mut out = Vec::new();

    for a in assertions.iter().filter(|a| a.fail > 0) {
        out.push(FailureInfo {
            id: format!("assert-{}-{}", a.line, a.col),
            category: FailureCategory::AssertionFailure,
            severity: FailureSeverity::Major,
            timestamp: String::new(),
            sim_time: 0,
            module: String::new(),
            instance: String::new(),
            related_signals: Vec::new(),
            previous_transitions: Vec::new(),
            next_transitions: Vec::new(),
            triggering_event: format!("assertion at {}:{}", a.line, a.col),
            assertion: Some(format!("line {}:{}", a.line, a.col)),
            related_transactions: Vec::new(),
            state_before: String::new(),
            state_after: String::new(),
            dependency_chain: Vec::new(),
            run_metadata: String::new(),
            seed: None,
            build_version: String::new(),
            diagnostics: vec![format!("{} fail / {} pass", a.fail, a.pass)],
            status: "Open".to_string(),
        });
    }

    for (idx, d) in diagnostics.iter().enumerate() {
        if !matches!(
            d.level,
            DiagLevel::Fatal | DiagLevel::Bug | DiagLevel::Error
        ) {
            continue;
        }
        let critical = matches!(d.level, DiagLevel::Fatal | DiagLevel::Bug);
        out.push(FailureInfo {
            id: format!("diag-{}", idx),
            category: FailureCategory::FunctionalFailure,
            severity: if critical {
                FailureSeverity::Critical
            } else {
                FailureSeverity::Major
            },
            timestamp: String::new(),
            sim_time: 0,
            module: String::new(),
            instance: String::new(),
            related_signals: Vec::new(),
            previous_transitions: Vec::new(),
            next_transitions: Vec::new(),
            triggering_event: d.message.clone(),
            assertion: None,
            related_transactions: Vec::new(),
            state_before: String::new(),
            state_after: String::new(),
            dependency_chain: Vec::new(),
            run_metadata: String::new(),
            seed: None,
            build_version: String::new(),
            diagnostics: vec![format!("{}:{} — {}", d.file, d.line, d.message)],
            status: "Open".to_string(),
        });
    }

    out
}

/// Bangun test run + verification matrix dari assertion dan coverage nyata.
pub fn verification(
    assertions: &[AssertionRow],
    coverage: &CoverageInfo,
) -> (Vec<TestRun>, Vec<VerificationMatrixRow>) {
    let runs: Vec<TestRun> = assertions
        .iter()
        .map(|a| TestRun {
            id: format!("assert-{}-{}", a.line, a.col),
            name: format!("assertion @ {}:{}", a.line, a.col),
            seed: 0,
            configuration: "simulation".to_string(),
            result: if a.fail == 0 {
                TestResult::Pass
            } else {
                TestResult::Fail
            },
        })
        .collect();

    if assertions.is_empty() {
        return (runs, Vec::new());
    }

    let pass = assertions.iter().filter(|a| a.fail == 0).count() as u64;
    let fail = assertions.iter().filter(|a| a.fail > 0).count() as u64;
    let matrix = vec![VerificationMatrixRow {
        subsystem: "assertions".to_string(),
        tests: assertions.len() as u64,
        pass,
        fail,
        coverage: coverage.line_percent(),
        status: if fail == 0 {
            VerificationStatus::Pass
        } else {
            VerificationStatus::Fail
        },
    }];

    (runs, matrix)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coverage_bins_include_core_categories() {
        let cov = CoverageInfo {
            line_items: 10,
            line_hits: 5,
            toggle_signals: 4,
            toggle_transitions: 2,
            branch_total: 6,
            branch_covered: 3,
            ..CoverageInfo::default()
        };
        let bins = coverage_bins(&cov);
        assert_eq!(bins.len(), 4);
        assert_eq!(bins[0].name, "Line");
        assert!(!bins[0].is_covered);
        assert!(bins[0].covered == 5 && bins[0].total == 10);
    }

    #[test]
    fn failures_from_failed_assertion() {
        let assertions = vec![AssertionRow {
            line: 12,
            col: 4,
            pass: 1,
            fail: 2,
        }];
        let failures = failures(&assertions, &[]);
        assert_eq!(failures.len(), 1);
        assert_eq!(failures[0].id, "assert-12-4");
        assert_eq!(failures[0].severity, FailureSeverity::Major);
    }

    #[test]
    fn verification_matrix_marks_fail() {
        let assertions = vec![AssertionRow {
            line: 1,
            col: 0,
            pass: 0,
            fail: 1,
        }];
        let (runs, matrix) = verification(&assertions, &CoverageInfo::default());
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].result, TestResult::Fail);
        assert_eq!(matrix.len(), 1);
        assert_eq!(matrix[0].fail, 1);
        assert_eq!(matrix[0].status, VerificationStatus::Fail);
    }
}
