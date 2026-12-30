use super::*;

// Pengatur wave dan konfigurasi engine.

impl SimulationEngine {
    pub fn set_vcd(&mut self, vcd: VcdWriter) {
        self.vcd = Some(vcd);
    }

    pub fn set_fst(&mut self, fst: FstWaveWriter) {
        self.fst = Some(fst);
    }

    pub fn set_fsdb(&mut self, fsdb: FsdbWriter) {
        self.fsdb = Some(fsdb);
    }

    pub fn set_shm(&mut self, shm: ShmWriter) {
        self.shm = Some(shm);
    }

    pub fn set_csv(&mut self, csv: CsvWaveWriter) {
        self.csv = Some(csv);
    }

    pub fn set_signal_stats(&mut self, stats: SignalStats) {
        self.signal_stats = Some(stats);
    }

    pub fn set_parallel_config(&mut self, config: ParallelConfig) {
        self.parallel_config = config;
    }

    pub fn set_parallel_delta(&mut self, enabled: bool) {
        self.parallel_config.parallel_delta = enabled;
        if enabled && self.delta_scheduler.is_none() {
            self.delta_scheduler = Some(Box::new(ParallelRegionScheduler::new()));
        } else if !enabled {
            self.delta_scheduler = None;
        }
    }

    pub fn set_use_signal_cells(&mut self, enabled: bool) {
        self.parallel_config.use_signal_cells = enabled;
    }

    pub fn set_parallel_regions(&mut self, enabled: bool) {
        self.parallel_config.parallel_regions = enabled;
        // Region parallelism requires signal cells for safe concurrent access
        if enabled {
            self.parallel_config.use_signal_cells = true;
        }
    }

    pub fn set_use_packed_eval(&mut self, enabled: bool) {
        self.use_packed_eval = enabled;
    }

    pub fn set_use_jit_expression(&mut self, enabled: bool) {
        self.use_jit_expression = enabled;
    }

    pub fn set_delta_limit(&mut self, limit: u64) {
        self.delta_limit = limit;
    }

    /// Sembunyikan laporan coverage verbose akhir-run (dipakai mivon-fuzz
    /// via `simulate_signals_with_coverage`; coverage keys tetap tersedia).
    pub fn set_coverage_report_silent(&mut self) {
        self.coverage_report_silent = true;
    }

    /// Aktifkan trace sampling per-interval-waktu (0/None = nonaktif).
    /// Snapshot sinyal top di-push ke `trace_snapshots` (opsional; dipakai
    /// mivon-fuzz fingerprint MID-SIMULATION).
    pub fn set_trace_interval(&mut self, interval: u64) {
        self.trace_snapshots.clear();
        self.trace_last_time = u64::MAX;
        self.trace_interval = if interval == 0 { None } else { Some(interval) };
    }

    /// Set glitch detection window (in time units). 0 = disabled.
    pub fn set_glitch_window(&mut self, window: u64) {
        self.glitch_window = window;
    }

    pub fn set_use_dag_parallel(&mut self, enabled: bool) {
        self.use_dag_parallel = enabled;
    }

    pub fn set_use_cycle_fusion(&mut self, enabled: bool) {
        self.use_cycle_fusion = enabled;
    }

    /// SIM-20: aktifkan mode cycle-based (`--cycle`). Desain yang tidak
    /// cocok otomatis fallback ke event-driven (pesan fallback dicetak).
    pub fn set_cycle_based(&mut self, enabled: bool) {
        self.cycle_based = enabled;
    }

    /// SIM-20: set periode clock mode cycle-based (unit waktu desain).
    pub fn set_cycle_period(&mut self, period: u64) {
        self.cycle_period = period.max(2);
    }
}
