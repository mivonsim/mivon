//! Engine RTL: recreate_engine, drive_reset, poke, schedule_write, bit/val,
//! step_once, tick, serve, capture_console.

use super::super::CpuFault;
use super::RtlLinkedCpu;
use crate::mem::MemoryPort;
use mivon_ir::{LogicVec, SignalId};
use mivon_simulator::debugger::Debugger;
use mivon_simulator::simulator::{
    DebugMode, EventKind, EventRegion, RegionEvent, SimulationEngine, SimulationLimit, StepMode,
};

impl RtlLinkedCpu {
    /// Engine baru + zero-kan SEMUA sinyal (hindari X di input bus / regfile).
    pub(crate) fn engine_recreate_engine(&mut self) {
        let mut engine =
            SimulationEngine::new_with_limit(self.design.clone(), SimulationLimit::Unlimited);
        engine.debug_mode = DebugMode::Debug;
        engine.step_mode = StepMode::StepCycle;
        for id in 0..engine.state.signals.len() {
            let width = self.design.top.signals[id].width;
            engine.state.write_signal(id, LogicVec::from_u64(0, width));
        }
        self.dbg = Debugger { engine };
        self.cycle = 0;
        self.served = false;
        self.served_mmio = false;
        self.last_pc = 0;
        self.console_out.clear();
        self.pending_rx.clear();
        self.rx_wr_high = false;
    }

    /// Reset: engine baru, resetn aktif-rendah beberapa cycle, lalu lepas.
    pub(crate) fn engine_drive_reset(&mut self) {
        for _ in 0..4 {
            let _ = self.engine_tick(None);
        }
        self.engine_poke(self.ports.resetn, 1);
    }

    /// Tulis sinyal 1-bit (level input: resetn/mem_ready — nilai dibaca saat
    /// posedge berikutnya; tidak perlu event karena tidak mendeteksi edge).
    pub(crate) fn engine_poke(&mut self, id: SignalId, val: u64) {
        self.dbg
            .engine
            .state
            .write_signal(id, LogicVec::from_u64(val, 1));
    }

    /// Tulis sinyal DI DALAM time step via event terjadwal (`SdfDelayedWrite`
    /// — jalur commit write tertunda engine). PENTING untuk clock: tulis
    /// langsung (`state.write_signal`) SEBELUM `step_cycle()` tidak pernah
    /// terdeteksi sebagai edge — engine mengambil snapshot Preponed di AWAL
    /// time step (nilai sudah berubah) sehingga `@(posedge clk)` tidak pernah
    /// membangunkan proses Sequential. Event yang diproses di region Active
    /// menulis nilai saat delta berjalan; snapshot awal delta masih nilai lama
    /// → transisi 0→1/1→0 terdeteksi benar (pola sama dengan `#1 clk = ~clk`).
    pub(crate) fn engine_schedule_write(&mut self, id: SignalId, val: LogicVec) {
        let t = self.dbg.engine.state.time as usize;
        self.dbg.engine.push_event(
            t,
            RegionEvent {
                region: EventRegion::Active,
                event: EventKind::SdfDelayedWrite {
                    sig_id: id,
                    value: val,
                },
            },
        );
    }

    pub(crate) fn engine_poke_val(&mut self, id: SignalId, val: u64) {
        let width = self.dbg.engine.design.top.signals[id].width;
        self.dbg
            .engine
            .state
            .write_signal(id, LogicVec::from_u64(val, width));
    }

    /// Baca sinyal 1-bit sebagai bool (X → false).
    pub(crate) fn engine_bit(&self, id: SignalId) -> bool {
        self.dbg
            .engine
            .state
            .read_signal(id)
            .to_bool()
            .unwrap_or(false)
    }

    /// Baca sinyal sebagai u64 (X → 0).
    pub(crate) fn engine_val(&self, id: SignalId) -> u64 {
        self.dbg.engine.state.read_signal(id).to_u64()
    }

    /// Satu langkah engine RTL (1 time unit; posedge/negedge dipicu oleh poke).
    pub(crate) fn engine_step_once(&mut self) -> Result<(), CpuFault> {
        self.cycle += 1;
        self.dbg.step_cycle().map_err(|e| CpuFault {
            pc: self.pc(),
            reason: format!("rtl step: {}", e),
        })
    }

    /// Satu cycle clock penuh (high + low). Bila `mem` diberikan, layani
    /// transaksi bus yang sedang di-assert CPU.
    ///
    /// Mengembalikan Ok(true) bila SATU fetch instruksi selesai pada tick ini
    /// (= satu instruksi dieksekusi RTL).
    ///
    /// Protokol: picorv32 memakai stream valid/ready — `mem_valid` TETAP
    /// tinggi untuk transaksi back-to-back (tidak selalu turun antar txn).
    /// Karena itu penyelesaian transaksi non-MMIO dideteksi dari posedge
    /// berikutnya setelah serve (ready yang kita poke di-sample CPU), bukan
    /// dari mem_valid turun. MMIO (decoder RTL yang ack) tetap memakai
    /// deteksi mem_valid turun.
    pub(crate) fn engine_tick(
        &mut self,
        mem: Option<&mut dyn MemoryPort>,
    ) -> Result<bool, CpuFault> {
        // ── High phase (posedge): CPU men-sampling mem_ready/mem_rdata ──
        self.engine_schedule_write(self.ports.clk, LogicVec::from_u64(1, 1));
        self.engine_step_once()?;
        let mut fetch_done = false;

        // Transaksi non-MMIO yang dilayani tick sebelumnya: posedge barusan
        // men-sample ready/rdata → transaksi SELESAI. Tutup sebelum melayani
        // transaksi baru agar back-to-back tetap berjalan.
        if self.served && !self.served_mmio {
            let was_fetch = self.served_instr;
            let addr = self.served_addr;
            self.served = false;
            self.served_mmio = false;
            self.engine_poke(self.ports.mem_ready, 0);
            self.engine_poke_val(self.ports.mem_rdata, 0);
            if was_fetch {
                // Fetch instruksi selesai = satu instruksi dieksekusi RTL.
                self.last_pc = addr;
                fetch_done = true;
            }
        }
        // Transaksi baru di-assert CPU (termasuk back-to-back setelah
        // penyelesaian di atas) → layani sekarang; selesai di posedge
        // berikutnya.
        if let Some(mem) = mem {
            if !self.served && self.engine_bit(self.ports.mem_valid) {
                self.engine_serve(mem)?;
            }
        }
        // ── Low phase ──
        self.engine_schedule_write(self.ports.clk, LogicVec::from_u64(0, 1));
        self.engine_step_once()?;
        Ok(fetch_done)
    }

    /// Layani transaksi bus CPU: baca → mem_rdata; tulis → mem.write per strobe.
    /// Transaksi MMIO (decode di RTL, `mmio_sel`) TIDAK dijawab host — decoder
    /// RTL memberi ack (`mem_ready` OR internal); host hanya menandai txn agar
    /// completion logic tahu kapan selesai.
    pub(crate) fn engine_serve(&mut self, mem: &mut dyn MemoryPort) -> Result<(), CpuFault> {
        let addr = self.engine_val(self.ports.mem_addr);
        let wstrb = self.engine_val(self.ports.mem_wstrb) as u32;
        self.served_instr = self.engine_bit(self.ports.mem_instr);
        self.served_addr = addr;
        self.served = true;
        let is_mmio = self
            .ports
            .mmio_sel
            .map(|id| self.engine_bit(id))
            .unwrap_or(false);
        self.served_mmio = is_mmio;
        if is_mmio {
            // Direct RTL Device: RTL decoder yang ack. Host tidak men-drive
            // mem_ready/mem_rdata (hindari multi-driver). Byte UART ditangkap
            // di step() via uart_tx_done/uart_tx_byte.
            return Ok(());
        }
        if wstrb == 0 {
            // Read (fetch / load): 4 byte word-aligned.
            let data = mem.read(addr, 4).unwrap_or(0);
            self.engine_poke_val(self.ports.mem_rdata, data);
        } else {
            // Write (store): strobe byte-enable.
            let wdata = self.engine_val(self.ports.mem_wdata);
            for i in 0..4u32 {
                if (wstrb >> i) & 1 != 0 {
                    let _ = mem.write(addr + i as u64, 1, (wdata >> (8 * i)) & 0xff);
                }
            }
        }
        self.engine_poke(self.ports.mem_ready, 1);
        Ok(())
    }

    /// Tangkap byte UART RTL (tx_done pulse) → console host.
    pub(crate) fn engine_capture_console(&mut self) {
        let done = self
            .ports
            .uart_tx_done
            .map(|id| self.engine_bit(id))
            .unwrap_or(false);
        if done {
            if let Some(byte_id) = self.ports.uart_tx_byte {
                let b = self.engine_val(byte_id) as u8;
                self.console_out.push(b);
            }
        }
    }
}
