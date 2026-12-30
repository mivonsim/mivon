use super::*;

impl SimulationEngine {
    pub(crate) fn report_severity_summary(&self) {
        if self.sev_warning_count == 0 && self.sev_error_count == 0 && self.sev_fatal_count == 0 {
            return;
        }
        eprintln!("\n── Severity Summary ──");
        if self.sev_fatal_count > 0 {
            eprintln!("  fatals:  {}", self.sev_fatal_count);
        }
        if self.sev_error_count > 0 {
            eprintln!("  errors:  {}", self.sev_error_count);
        }
        if self.sev_warning_count > 0 {
            eprintln!("  warnings: {}", self.sev_warning_count);
        }
        if self.sev_info_count > 0 {
            eprintln!("  info:    {}", self.sev_info_count);
        }
    }

    pub(crate) fn clock_edge_signal(&self, edge: &ClockEdge) -> Option<SignalId> {
        match edge {
            ClockEdge::PosEdge(id) | ClockEdge::NegEdge(id) => Some(*id),
            ClockEdge::PosEdgeHier(s) | ClockEdge::NegEdgeHier(s) => {
                self.design.hier_signal_map.get(s).copied()
            }
        }
    }

    pub(crate) fn normalize_event_sigs(
        &self,
        sigs: &[(SignalId, Option<ClockEdge>)],
    ) -> Vec<(SignalId, Option<ClockEdge>)> {
        sigs.iter()
            .filter_map(|(sid, edge)| {
                let real = match edge {
                    Some(ClockEdge::PosEdgeHier(s)) | Some(ClockEdge::NegEdgeHier(s)) => {
                        self.design.hier_signal_map.get(s).copied()
                    }
                    _ => Some(*sid),
                }?;
                let norm_edge = edge.as_ref().map(|e| match e {
                    ClockEdge::PosEdgeHier(_) => ClockEdge::PosEdge(real),
                    ClockEdge::NegEdgeHier(_) => ClockEdge::NegEdge(real),
                    other => other.clone(),
                });
                Some((real, norm_edge))
            })
            .collect()
    }

    pub(crate) fn check_post_simulation_warnings(&self) {
        // Collect clock signal IDs from Sequential processes
        let clock_sigs: HashSet<SignalId> = self
            .design
            .top
            .processes
            .iter()
            .filter_map(|p| {
                if let Process::Sequential { clock, .. } = p {
                    match clock {
                        ClockEdge::PosEdge(id) | ClockEdge::NegEdge(id) => Some(*id),
                        // F27: clock lewat port interface — resolve hier path.
                        ClockEdge::PosEdgeHier(s) | ClockEdge::NegEdgeHier(s) => {
                            self.design.hier_signal_map.get(s).copied()
                        }
                    }
                } else {
                    None
                }
            })
            .collect();

        // Collect reset signal IDs
        let reset_sigs: HashSet<SignalId> = self
            .design
            .top
            .processes
            .iter()
            .filter_map(|p| {
                if let Process::Sequential { reset: Some(r), .. } = p {
                    Some(r.signal)
                } else {
                    None
                }
            })
            .collect();

        for (sig_id, sig) in self.design.top.signals.iter().enumerate() {
            let sig_name = sig.name.as_str();
            let last_change = self.signal_last_change.get(&sig_id);
            let never_changed = last_change.is_none();

            // Skip input-only signals (driven by testbench, not by design)
            if sig.kind == SignalKind::Input || sig.kind == SignalKind::Inout {
                continue;
            }

            // ── WR0014: Uninitialized Register ──
            // Signal is all-X at init and was never written to.
            // Queue SDN dikecualikan: `logic[7:0] q[$]` kosong by-design dan
            // diisi via push_back/pop_front (bukan assign langsung) →
            // "never assigned" = false positive (F40 queue, fuzzer mv).
            // Dynamic & associative array: storage-nya HashMap/queue di
            // engine (bukan bit-vector sinyal) sehingga `init_val` tak pernah
            // berubah walau elemen ditulis → false positive yang sama.
            if never_changed
                && !sig.is_queue
                && !sig.is_dynamic
                && !sig.is_associative
                && (sig.kind == SignalKind::Reg || sig.kind == SignalKind::Logic)
                && sig.init_val.all_x()
            {
                self.emit_warning(
                    DiagCode::UninitializedRegister,
                    format!("uninitialized register '{}' was never assigned", sig_name),
                );
            }

            // ── WR0104: Unused Signal ──
            // Signal has a defined init value but never changed during simulation
            if never_changed && !sig.init_val.all_x() && !sig.init_val.all_z() {
                self.emit_warning(
                    DiagCode::UnusedSignal,
                    format!(
                        "signal '{}' never changed during simulation (t=0..{}) — \
                         constant value or unused",
                        sig_name, self.state.time
                    ),
                );
            }

            // ── WR0202: Clock Never Toggles ──
            // Signal is a clock but never toggled (only written at init time or never)
            // We check if the signal was ever written AFTER time 0 (init = time 0)
            if clock_sigs.contains(&sig_id) {
                let last_change_time = self.signal_last_change.get(&sig_id).copied();
                let has_real_change = last_change_time.is_some_and(|t| t > 0);
                if !has_real_change {
                    self.emit_warning(
                        DiagCode::ClockNeverToggles,
                        format!(
                            "clock signal '{}' never toggled during simulation (t=0..{}) — \
                             clock module unreachable, or run ended before the first edge",
                            sig_name, self.state.time
                        ),
                    );
                }
            }

            // ── WR0203: Reset Permanently Asserted ──
            // Reset signal was never de-asserted (only written at init time or never)
            if reset_sigs.contains(&sig_id) {
                let last_change_time = self.signal_last_change.get(&sig_id).copied();
                let has_real_change = last_change_time.is_some_and(|t| t > 0);
                if !has_real_change {
                    let val = self.state.read_signal(sig_id);
                    if !val.all_x() && !val.all_z() {
                        self.emit_warning(
                            DiagCode::ResetPermanentlyAsserted,
                            format!(
                                "reset signal '{}' never changed during simulation (t=0..{}) — \
                                 may be stuck asserted; verify drive and polarity (rst vs rst_n)",
                                sig_name, self.state.time
                            ),
                        );
                    }
                }
            }
        }
    }

    pub fn has_wide_signals(&self) -> bool {
        self.design
            .top
            .signals
            .iter()
            .any(|s| s.width >= mivon_core::LogicVec::LAZY_ZERO_THRESHOLD)
    }
}
