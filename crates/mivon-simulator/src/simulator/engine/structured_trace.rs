//! Trace terstruktur native — `doc/emulator/10-observability.md`.
//!
//! Format trace terstruktur, versioned, deterministik, dapat di-stream dan
//! di-window. Setiap event adalah entri terstruktur dengan cycle, sim_time,
//! jenis, payload, dan back-pointer ke source RTL.
//!
//! Replay menggunakan urutan event yang tersimpan + snapshot checkpoint,
//! sehingga bisa melompat ke checkpoint terdekat lalu replay deterministik
//! step-by-step.

use std::collections::HashMap;
use std::time::Instant;

/// Versi format trace.
pub const TRACE_FORMAT_VERSION: u32 = 1;

/// Jenis event dalam trace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TraceEventKind {
    /// Perubahan nilai sinyal (rtl signal assignment).
    Signal,
    /// Transaksi bus (read/write memori/MMIO).
    Bus,
    /// Event CPU (fetch, decode, execute, commit).
    Cpu,
    /// Event device (interrupt, DMA, peripheral).
    Device,
    /// Event interrupt (raise, lower, acknowledge).
    Interrupt,
    /// Checkpoint snapshot (untuk replay jump).
    Checkpoint,
    /// Input host (keyboard, disk, network).
    Input,
}

/// Satu event trace terstruktur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceEvent {
    pub cycle: u64,
    pub sim_time: u64,
    pub kind: TraceEventKind,
    pub name: String,
    pub value_before: Option<u64>,
    pub value_after: Option<u64>,
    pub addr: Option<u64>,
    pub size: Option<u8>,
    /// Back-pointer ke source RTL: "file.sv:line:col".
    pub backptr: Option<String>,
    /// Metadata tambahan (key=value).
    pub metadata: HashMap<String, String>,
}

/// Escape string untuk JSON string literal.
fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

impl TraceEvent {
    pub fn signal(cycle: u64, sim_time: u64, name: &str, before: Option<u64>, after: Option<u64>) -> Self {
        Self {
            cycle,
            sim_time,
            kind: TraceEventKind::Signal,
            name: name.to_string(),
            value_before: before,
            value_after: after,
            addr: None,
            size: None,
            backptr: None,
            metadata: HashMap::new(),
        }
    }

    pub fn bus(cycle: u64, sim_time: u64, kind: &str, addr: u64, size: u8, value: u64) -> Self {
        Self {
            cycle,
            sim_time,
            kind: TraceEventKind::Bus,
            name: kind.to_string(),
            value_before: None,
            value_after: Some(value),
            addr: Some(addr),
            size: Some(size),
            backptr: None,
            metadata: HashMap::new(),
        }
    }

    pub fn cpu(cycle: u64, sim_time: u64, kind: &str, value: u64) -> Self {
        Self {
            cycle,
            sim_time,
            kind: TraceEventKind::Cpu,
            name: kind.to_string(),
            value_before: None,
            value_after: Some(value),
            addr: None,
            size: None,
            backptr: None,
            metadata: HashMap::new(),
        }
    }

    pub fn checkpoint(cycle: u64, sim_time: u64, name: &str) -> Self {
        Self {
            cycle,
            sim_time,
            kind: TraceEventKind::Checkpoint,
            name: name.to_string(),
            value_before: None,
            value_after: None,
            addr: None,
            size: None,
            backptr: None,
            metadata: HashMap::new(),
        }
    }
}

/// Header trace: metadata untuk validasi dan replay.
#[derive(Debug, Clone)]
pub struct TraceHeader {
    pub version: u32,
    pub machine: String,
    pub architecture: String,
    pub exec_mode: String,
    pub seed: Option<u64>,
    pub start_time: u64,
    pub created_at: u64,
}

/// Trace terstruktur: header + daftar event.
#[derive(Debug, Clone)]
pub struct StructuredTrace {
    pub header: TraceHeader,
    pub events: Vec<TraceEvent>,
    pub start: Instant,
}

impl StructuredTrace {
    pub fn new(machine: &str, architecture: &str, exec_mode: &str, seed: Option<u64>) -> Self {
        Self {
            header: TraceHeader {
                version: TRACE_FORMAT_VERSION,
                machine: machine.to_string(),
                architecture: architecture.to_string(),
                exec_mode: exec_mode.to_string(),
                seed,
                start_time: 0,
                created_at: 0, // Deterministik: 0 = belum diketahui/diisi oleh caller
            },
            events: Vec::new(),
            start: Instant::now(),
        }
    }

    /// Aktifkan pencatatan trace (selalu aktif setelah konstruksi; method ini
    /// disediakan untuk konsistensi API dengan SystemProfiler).
    pub fn enable(&mut self) {}

    pub fn record(&mut self, event: TraceEvent) {
        self.events.push(event);
    }

    /// Jumlah event yang tercatat.
    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// Export ke JSON string.
    pub fn to_json(&self) -> String {
        let mut s = String::from("{\n");
        s.push_str(&format!(
            "  \"version\": {},\n",
            self.header.version
        ));
        s.push_str(&format!(
            "  \"machine\": \"{}\",\n",
            json_escape(&self.header.machine)
        ));
        s.push_str(&format!(
            "  \"architecture\": \"{}\",\n",
            json_escape(&self.header.architecture)
        ));
        s.push_str(&format!(
            "  \"exec_mode\": \"{}\",\n",
            json_escape(&self.header.exec_mode)
        ));
        if let Some(seed) = self.header.seed {
            s.push_str(&format!("  \"seed\": {},\n", seed));
        }
        s.push_str(&format!(
            "  \"start_time\": {},\n",
            self.header.start_time
        ));
        s.push_str(&format!(
            "  \"created_at\": {},\n",
            self.header.created_at
        ));
        s.push_str("  \"events\": [\n");
        for (i, ev) in self.events.iter().enumerate() {
            if i > 0 {
                s.push_str(",\n");
            }
            s.push_str("    {\n");
            s.push_str(&format!("      \"cycle\": {},\n", ev.cycle));
            s.push_str(&format!("      \"sim_time\": {},\n", ev.sim_time));
            s.push_str(&format!(
                "      \"kind\": \"{}\",\n",
                match ev.kind {
                    TraceEventKind::Signal => "signal",
                    TraceEventKind::Bus => "bus",
                    TraceEventKind::Cpu => "cpu",
                    TraceEventKind::Device => "device",
                    TraceEventKind::Interrupt => "interrupt",
                    TraceEventKind::Checkpoint => "checkpoint",
                    TraceEventKind::Input => "input",
                }
            ));
            s.push_str(&format!(
                "      \"name\": \"{}\",\n",
                json_escape(&ev.name)
            ));
            if let Some(vb) = ev.value_before {
                s.push_str(&format!("      \"value_before\": {},\n", vb));
            } else {
                s.push_str("      \"value_before\": null,\n");
            }
            if let Some(va) = ev.value_after {
                s.push_str(&format!("      \"value_after\": {},\n", va));
            } else {
                s.push_str("      \"value_after\": null,\n");
            }
            if let Some(a) = ev.addr {
                s.push_str(&format!("      \"addr\": {},\n", a));
            } else {
                s.push_str("      \"addr\": null,\n");
            }
            if let Some(sz) = ev.size {
                s.push_str(&format!("      \"size\": {},\n", sz));
            } else {
                s.push_str("      \"size\": null,\n");
            }
            if let Some(bp) = &ev.backptr {
                s.push_str(&format!(
                    "      \"backptr\": \"{}\",\n",
                    json_escape(bp)
                ));
            } else {
                s.push_str("      \"backptr\": null,\n");
            }
            // Metadata serialization
            s.push_str("      \"metadata\": {");
            let mut first = true;
            for (k, v) in &ev.metadata {
                if !first {
                    s.push_str(",");
                }
                first = false;
                s.push_str(&format!(
                    "\"{}\": \"{}\"",
                    json_escape(k),
                    json_escape(v)
                ));
            }
            s.push_str("}\n");
            s.push_str("    }");
        }
        s.push_str("\n  ]\n");
        s.push_str("}\n");
        s
    }

    /// Cari checkpoint terdekat pada atau sebelum cycle tertentu.
    pub fn nearest_checkpoint(&self, cycle: u64) -> Option<&TraceEvent> {
        self.events
            .iter()
            .rev()
            .find(|e| e.kind == TraceEventKind::Checkpoint && e.cycle <= cycle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_trace_new() {
        let t = StructuredTrace::new("top", "rv32", "functional", Some(42));
        assert_eq!(t.header.version, TRACE_FORMAT_VERSION);
        assert_eq!(t.header.machine, "top");
        assert_eq!(t.header.architecture, "rv32");
        assert_eq!(t.header.exec_mode, "functional");
        assert_eq!(t.header.seed, Some(42));
        assert!(t.is_empty());
    }

    #[test]
    fn test_trace_record_signal() {
        let mut t = StructuredTrace::new("top", "rv32", "functional", None);
        t.record(TraceEvent::signal(10, 100, "clk", Some(0), Some(1)));
        assert_eq!(t.len(), 1);
        assert!(!t.is_empty());
        assert_eq!(t.events[0].name, "clk");
        assert_eq!(t.events[0].value_before, Some(0));
        assert_eq!(t.events[0].value_after, Some(1));
    }

    #[test]
    fn test_trace_record_bus() {
        let mut t = StructuredTrace::new("top", "rv32", "functional", None);
        t.record(TraceEvent::bus(5, 50, "read", 0x8000, 4, 0x1234));
        assert_eq!(t.len(), 1);
        assert_eq!(t.events[0].kind, TraceEventKind::Bus);
        assert_eq!(t.events[0].addr, Some(0x8000));
        assert_eq!(t.events[0].size, Some(4));
        assert_eq!(t.events[0].value_after, Some(0x1234));
    }

    #[test]
    fn test_trace_record_checkpoint() {
        let mut t = StructuredTrace::new("top", "rv32", "functional", None);
        t.record(TraceEvent::signal(10, 100, "clk", None, Some(1)));
        t.record(TraceEvent::checkpoint(100, 1000, "snap_1"));
        t.record(TraceEvent::signal(101, 1010, "clk", Some(1), Some(0)));

        let cp = t.nearest_checkpoint(150);
        assert!(cp.is_some());
        assert_eq!(cp.unwrap().name, "snap_1");

        let cp = t.nearest_checkpoint(50);
        assert!(cp.is_none());
    }

    #[test]
    fn test_trace_to_json() {
        let mut t = StructuredTrace::new("top", "rv32", "functional", None);
        t.record(TraceEvent::signal(10, 100, "clk", Some(0), Some(1)));
        let json = t.to_json();
        assert!(json.contains("\"version\": 1"));
        assert!(json.contains("\"machine\": \"top\""));
        assert!(json.contains("\"kind\": \"signal\""));
        assert!(json.contains("\"name\": \"clk\""));
        assert!(json.contains("\"value_after\": 1"));
    }
}
