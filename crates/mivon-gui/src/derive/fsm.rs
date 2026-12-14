//! Derivasi FSM nyata dari IR desain via `mivon_synth::fsm::extract_fsms`.

use mivon_ir::IrDesign;
use mivon_synth::fsm::extract_fsms;

use crate::state::{FsmInfo, FsmState, FsmTransition};

/// Bangun info FSM dari desain ter-elaborasi. Mengambil FSM pertama yang
/// terdeteksi; bila tidak ada, kembalikan kosong (bukan data karangan).
pub fn fsm(design: Option<&IrDesign>) -> FsmInfo {
    let Some(design) = design else {
        return FsmInfo::default();
    };
    let fsms = extract_fsms(design);
    let Some(first) = fsms.first() else {
        return FsmInfo::default();
    };

    let states: Vec<FsmState> = first
        .states
        .iter()
        .map(|v| FsmState {
            name: v.to_string(),
            is_initial: first
                .transitions
                .iter()
                .any(|t| t.from.is_none() && t.to == *v),
            is_final: false,
            dwell_time_ns: 0.0,
            entry_count: first.transitions.iter().filter(|t| t.to == *v).count() as u64,
            exit_count: first
                .transitions
                .iter()
                .filter(|t| t.from == Some(*v))
                .count() as u64,
        })
        .collect();

    let transitions: Vec<FsmTransition> = first
        .transitions
        .iter()
        .map(|t| FsmTransition {
            from_state: t
                .from
                .map(|v| v.to_string())
                .unwrap_or_else(|| "(reset)".to_string()),
            to_state: t.to.to_string(),
            condition: String::new(),
            transition_count: 1,
            last_transition_ns: None,
        })
        .collect();

    FsmInfo {
        fsm_name: first.process_name.clone(),
        total_states: states.len(),
        total_transitions: transitions.len(),
        states,
        transitions,
        current_state: String::new(),
        illegal_transitions: 0,
        unreachable_states: 0,
        oscillation_detected: false,
    }
}
