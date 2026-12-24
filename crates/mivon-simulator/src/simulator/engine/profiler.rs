//! System Profiler terpadu — `doc/emulator/10-observability.md`.
//!
//! Profil runtime yang melacak:
//! - Siklus clock per komponen (CPU, memory, MMIO device, bus, interrupt)
//! - Akses memori (baca/tulis, byte, latensi)
//! - Utilisasi device (per-device access count)
//! - Hot path breakdown (fetch, decode, execute, memory, device)
//!
//! Diaktifkan lewat CLI `--system-profiler` dan mencetak laporan setelah
//! simulasi selesai.

use std::collections::HashMap;
use std::time::Instant;

/// Komponen yang dapat di-profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProfileComponent {
    Cpu,
    Memory,
    MmioDevice,
    Bus,
    Interrupt,
    Other,
}

impl std::fmt::Display for ProfileComponent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProfileComponent::Cpu => write!(f, "CPU"),
            ProfileComponent::Memory => write!(f, "Memory"),
            ProfileComponent::MmioDevice => write!(f, "MMIO Device"),
            ProfileComponent::Bus => write!(f, "Bus"),
            ProfileComponent::Interrupt => write!(f, "Interrupt"),
            ProfileComponent::Other => write!(f, "Other"),
        }
    }
}

/// Jenis akses memori.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MemAccessType {
    Read,
    Write,
}

/// Metrik satu komponen.
#[derive(Debug, Clone, Default)]
pub struct ComponentMetric {
    pub cycles: u64,
    pub accesses: u64,
}

/// Metrik akses memori.
#[derive(Debug, Clone, Default)]
pub struct MemAccessMetric {
    pub reads: u64,
    pub writes: u64,
    pub total_bytes: u64,
    pub latency_units: u64,
}

/// Metrik satu device.
#[derive(Debug, Clone, Default)]
pub struct DeviceMetric {
    pub name: String,
    pub accesses: u64,
    pub cycles: u64,
}

/// Hot path breakdown.
#[derive(Debug, Clone, Default)]
pub struct HotPathMetric {
    pub fetch_cycles: u64,
    pub decode_cycles: u64,
    pub execute_cycles: u64,
    pub memory_cycles: u64,
    pub device_cycles: u64,
}

/// Laporan system profiler lengkap.
#[derive(Debug, Clone, Default)]
pub struct SystemProfilerReport {
    pub wall_clock_ms: u64,
    pub simulated_time: u64,
    pub total_cycles: u64,
    pub components: HashMap<ProfileComponent, ComponentMetric>,
    pub memory: MemAccessMetric,
    pub devices: Vec<DeviceMetric>,
    pub hot_path: HotPathMetric,
}

impl SystemProfilerReport {
    pub fn print(&self) {
        println!("═══ System Profiler ═══");
        println!("  Wall-clock:   {:>8} ms", self.wall_clock_ms);
        println!("  Sim time:     {:>8} units", self.simulated_time);
        println!("  Total cycles: {:>8}", self.total_cycles);
        println!();

        println!("  Per-component:");
        println!(
            "  {:<16} {:>10} {:>10} {:>8}",
            "Component", "Cycles", "Accesses", "%"
        );
        println!("  ──────────────────────────────────────────");
        let total_cycles = self.total_cycles.max(1);
        let mut comp_vec: Vec<(&ProfileComponent, &ComponentMetric)> =
            self.components.iter().collect();
        comp_vec.sort_by_key(|(_, m)| std::cmp::Reverse(m.cycles));
        for (comp, metric) in &comp_vec {
            let pct = (metric.cycles as f64 / total_cycles as f64) * 100.0;
            println!(
                "  {:<16} {:>10} {:>10} {:>7.1}%",
                comp, metric.cycles, metric.accesses, pct
            );
        }
        println!();

        println!("  Memory access:");
        println!(
            "  Reads:  {:>10}  Writes: {:>10}  Bytes: {:>10}",
            self.memory.reads, self.memory.writes, self.memory.total_bytes
        );
        if self.memory.latency_units > 0 {
            println!(
                "  Latency: {:>10} units ({:.1} avg/access)",
                self.memory.latency_units,
                self.memory.latency_units as f64
                    / (self.memory.reads + self.memory.writes).max(1) as f64
            );
        }
        println!();

        if !self.devices.is_empty() {
            println!("  Device utilization:");
            println!("  {:<20} {:>10} {:>10}", "Device", "Accesses", "Cycles");
            println!("  ──────────────────────────────────────");
            for d in &self.devices {
                println!("  {:<20} {:>10} {:>10}", d.name, d.accesses, d.cycles);
            }
            println!();
        }

        println!("  Hot path breakdown:");
        println!("  Fetch:    {:>10} cycles", self.hot_path.fetch_cycles);
        println!("  Decode:   {:>10} cycles", self.hot_path.decode_cycles);
        println!("  Execute:  {:>10} cycles", self.hot_path.execute_cycles);
        println!("  Memory:   {:>10} cycles", self.hot_path.memory_cycles);
        println!("  Device:   {:>10} cycles", self.hot_path.device_cycles);
        println!("  ════════════════════════════════════════");
    }

    pub fn to_json(&self) -> String {
        // Manual JSON (tanpa serde dependency)
        let mut s = String::from("{\n");
        s.push_str(&format!("  \"wall_clock_ms\": {},\n", self.wall_clock_ms));
        s.push_str(&format!("  \"simulated_time\": {},\n", self.simulated_time));
        s.push_str(&format!("  \"total_cycles\": {},\n", self.total_cycles));
        s.push_str("  \"components\": {\n");
        let mut first = true;
        for (comp, metric) in &self.components {
            if !first {
                s.push_str(",\n");
            }
            first = false;
            s.push_str(&format!(
                "    \"{}\": {{\"cycles\": {}, \"accesses\": {}}}",
                match comp {
                    ProfileComponent::Cpu => "cpu",
                    ProfileComponent::Memory => "memory",
                    ProfileComponent::MmioDevice => "mmio_device",
                    ProfileComponent::Bus => "bus",
                    ProfileComponent::Interrupt => "interrupt",
                    ProfileComponent::Other => "other",
                },
                metric.cycles,
                metric.accesses
            ));
        }
        s.push_str("\n  },\n");
        s.push_str("  \"memory\": {\n");
        s.push_str(&format!(
            "    \"reads\": {},\n    \"writes\": {},\n    \"total_bytes\": {},\n    \"latency_units\": {}\n",
            self.memory.reads,
            self.memory.writes,
            self.memory.total_bytes,
            self.memory.latency_units
        ));
        s.push_str("  },\n");
        s.push_str("  \"devices\": [\n");
        for (i, d) in self.devices.iter().enumerate() {
            if i > 0 {
                s.push_str(",\n");
            }
            s.push_str(&format!(
                "    {{\"name\": \"{}\", \"accesses\": {}, \"cycles\": {}}}",
                d.name, d.accesses, d.cycles
            ));
        }
        s.push_str("\n  ],\n");
        s.push_str("  \"hot_path\": {\n");
        s.push_str(&format!(
            "    \"fetch_cycles\": {},\n    \"decode_cycles\": {},\n    \"execute_cycles\": {},\n    \"memory_cycles\": {},\n    \"device_cycles\": {}\n",
            self.hot_path.fetch_cycles,
            self.hot_path.decode_cycles,
            self.hot_path.execute_cycles,
            self.hot_path.memory_cycles,
            self.hot_path.device_cycles
        ));
        s.push_str("  }\n");
        s.push_str("}\n");
        s
    }
}

/// System Profiler — dikumpulkan selama simulasi berjalan.
#[derive(Debug, Clone)]
pub struct SystemProfiler {
    enabled: bool,
    start: Instant,
    components: HashMap<ProfileComponent, ComponentMetric>,
    memory: MemAccessMetric,
    devices: HashMap<String, DeviceMetric>,
    hot_path: HotPathMetric,
    total_cycles: u64,
}

impl Default for SystemProfiler {
    fn default() -> Self {
        Self::new()
    }
}

impl SystemProfiler {
    pub fn new() -> Self {
        Self {
            enabled: false,
            start: Instant::now(),
            components: HashMap::new(),
            memory: MemAccessMetric::default(),
            devices: HashMap::new(),
            hot_path: HotPathMetric::default(),
            total_cycles: 0,
        }
    }

    pub fn enable(&mut self) {
        self.enabled = true;
        self.start = Instant::now();
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn add_cycles(&mut self, comp: ProfileComponent, cycles: u64) {
        if !self.enabled {
            return;
        }
        self.total_cycles += cycles;
        let entry = self.components.entry(comp).or_default();
        entry.cycles += cycles;
        entry.accesses += 1;
    }

    pub fn add_mem_access(
        &mut self,
        access_type: MemAccessType,
        _addr: u64,
        size: u8,
        latency_units: u64,
    ) {
        if !self.enabled {
            return;
        }
        match access_type {
            MemAccessType::Read => self.memory.reads += 1,
            MemAccessType::Write => self.memory.writes += 1,
        }
        self.memory.total_bytes += size as u64;
        self.memory.latency_units += latency_units;
    }

    pub fn add_device_access(&mut self, name: &str, cycles: u64) {
        if !self.enabled {
            return;
        }
        let entry = self.devices.entry(name.to_string()).or_default();
        entry.name = name.to_string();
        entry.accesses += 1;
        entry.cycles += cycles;
    }

    pub fn add_hot_path(&mut self, path: HotPathPart, cycles: u64) {
        if !self.enabled {
            return;
        }
        match path {
            HotPathPart::Fetch => self.hot_path.fetch_cycles += cycles,
            HotPathPart::Decode => self.hot_path.decode_cycles += cycles,
            HotPathPart::Execute => self.hot_path.execute_cycles += cycles,
            HotPathPart::Memory => self.hot_path.memory_cycles += cycles,
            HotPathPart::Device => self.hot_path.device_cycles += cycles,
        }
    }

    pub fn build_report(&self, simulated_time: u64) -> SystemProfilerReport {
        SystemProfilerReport {
            wall_clock_ms: self.start.elapsed().as_millis() as u64,
            simulated_time,
            total_cycles: self.total_cycles,
            components: self.components.clone(),
            memory: self.memory.clone(),
            devices: self.devices.values().cloned().collect(),
            hot_path: self.hot_path.clone(),
        }
    }
}

/// Bagian hot path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HotPathPart {
    Fetch,
    Decode,
    Execute,
    Memory,
    Device,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_profiler_default_disabled() {
        let p = SystemProfiler::new();
        assert!(!p.is_enabled());
    }

    #[test]
    fn test_profiler_enable_and_add_cycles() {
        let mut p = SystemProfiler::new();
        p.enable();
        assert!(p.is_enabled());

        p.add_cycles(ProfileComponent::Cpu, 100);
        p.add_cycles(ProfileComponent::Cpu, 50);
        p.add_cycles(ProfileComponent::Memory, 30);

        let report = p.build_report(1000);
        assert_eq!(report.total_cycles, 180);
        assert_eq!(report.components[&ProfileComponent::Cpu].cycles, 150);
        assert_eq!(report.components[&ProfileComponent::Cpu].accesses, 2);
        assert_eq!(report.components[&ProfileComponent::Memory].cycles, 30);
        assert_eq!(report.components[&ProfileComponent::Memory].accesses, 1);
        assert_eq!(report.simulated_time, 1000);
    }

    #[test]
    fn test_profiler_disabled_ignores_calls() {
        let mut p = SystemProfiler::new(); // not enabled
        p.add_cycles(ProfileComponent::Cpu, 100);
        p.add_mem_access(MemAccessType::Read, 0x1000, 4, 10);
        p.add_device_access("uart", 5);
        p.add_hot_path(HotPathPart::Fetch, 20);

        let report = p.build_report(0);
        assert_eq!(report.total_cycles, 0);
        assert!(report.components.is_empty());
        assert_eq!(report.memory.reads, 0);
        assert!(report.devices.is_empty());
        assert_eq!(report.hot_path.fetch_cycles, 0);
    }

    #[test]
    fn test_profiler_mem_access() {
        let mut p = SystemProfiler::new();
        p.enable();
        p.add_mem_access(MemAccessType::Read, 0x8000_0000, 4, 5);
        p.add_mem_access(MemAccessType::Read, 0x8000_0004, 4, 3);
        p.add_mem_access(MemAccessType::Write, 0x8000_0008, 2, 7);

        let report = p.build_report(0);
        assert_eq!(report.memory.reads, 2);
        assert_eq!(report.memory.writes, 1);
        assert_eq!(report.memory.total_bytes, 10);
        assert_eq!(report.memory.latency_units, 15);
    }

    #[test]
    fn test_profiler_device_access() {
        let mut p = SystemProfiler::new();
        p.enable();
        p.add_device_access("uart", 10);
        p.add_device_access("uart", 20);
        p.add_device_access("timer", 5);

        let report = p.build_report(0);
        assert_eq!(report.devices.len(), 2);
        let uart = report.devices.iter().find(|d| d.name == "uart").unwrap();
        assert_eq!(uart.accesses, 2);
        assert_eq!(uart.cycles, 30);
        let timer = report.devices.iter().find(|d| d.name == "timer").unwrap();
        assert_eq!(timer.accesses, 1);
        assert_eq!(timer.cycles, 5);
    }

    #[test]
    fn test_profiler_hot_path() {
        let mut p = SystemProfiler::new();
        p.enable();
        p.add_hot_path(HotPathPart::Fetch, 100);
        p.add_hot_path(HotPathPart::Decode, 50);
        p.add_hot_path(HotPathPart::Execute, 200);

        let report = p.build_report(0);
        assert_eq!(report.hot_path.fetch_cycles, 100);
        assert_eq!(report.hot_path.decode_cycles, 50);
        assert_eq!(report.hot_path.execute_cycles, 200);
        assert_eq!(report.hot_path.memory_cycles, 0);
        assert_eq!(report.hot_path.device_cycles, 0);
    }

    #[test]
    fn test_report_to_json() {
        let mut p = SystemProfiler::new();
        p.enable();
        p.add_cycles(ProfileComponent::Cpu, 100);
        p.add_mem_access(MemAccessType::Read, 0x1000, 4, 5);

        let report = p.build_report(500);
        let json = report.to_json();
        assert!(json.contains("wall_clock_ms"));
        assert!(json.contains("simulated_time"));
        assert!(json.contains("total_cycles"));
        assert!(json.contains("cpu"));
        assert!(json.contains("memory"));
        assert!(json.contains("\"reads\": 1"));
    }
}
