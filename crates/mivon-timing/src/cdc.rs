//! CDC (Clock Domain Crossing) analysis (SYNTHESIS.md, phase tambahan).
//!
//! Mendeteksi lintasan data yang lintas antar clock domain tanpa sinkronisasi
//! yang tepat, yang merupakan salah satu celah terbesar dalam desain multi-clock
//! standar industri.
//!
//! Alur:
//!   1. Identifikasi clock domain per register (berdasarkan clock net pada pin "c")
//!   2. Kelompokkan register per domain
//!   3. Deteksi lintasan lintas domain (register domain A → kombinasi → register domain B)
//!   4. Deteksi synchronizer (2+ FF berurutan di domain tujuan terima input dari domain lain)
//!   5. Report pelanggaran CDC (data async, tidak ada synchronizer, dll.)

use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use mivon_netlist::cell::CellInstance;
use mivon_netlist::net::{Netlist, PortDir};

/// Hasil analisis CDC.
#[derive(Debug, Clone)]
pub struct CdcReport {
    /// Jumlah clock domain yang terdeteksi.
    pub domain_count: usize,
    /// Jumlah lintasan lintas domain yang terdeteksi.
    pub crossing_count: usize,
    /// Jumlah pelanggaran (tidak ada synchronizer yang terdeteksi).
    pub violation_count: usize,
    /// Detail setiap lintasan lintas domain.
    pub crossings: Vec<CdcCrossing>,
    /// Detail setiap domain.
    pub domains: Vec<ClockDomainInfo>,
}

/// Informasi satu clock domain.
#[derive(Debug, Clone)]
pub struct ClockDomainInfo {
    /// Nama clock (mis. "clk", "clk_100").
    pub clock: String,
    /// Jumlah register di domain ini.
    pub register_count: usize,
    /// Nama register di domain ini.
    pub registers: Vec<String>,
}

/// Detail satu lintasan lintas domain.
#[derive(Debug, Clone)]
pub struct CdcCrossing {
    /// Domain asal.
    pub from_domain: String,
    /// Domain tujuan.
    pub to_domain: String,
    /// Nama register tujuan (FF-D yang menerima data lintas domain).
    pub target_register: String,
    /// Nama net yang melintasi domain (output kombinasi sebelum FF).
    pub crossing_net: String,
    /// Apakah synchronizer terdeteksi (2+ FF di domain tujuan).
    pub has_synchronizer: bool,
    /// Tingkat risiko: "high" (tidak ada sync), "medium" (1 FF sync), "low" (2+ FF sync).
    pub risk_level: String,
}

/// Bangun CDC report dari netlist.
pub fn analyze_cdc(nl: &Netlist) -> CdcReport {
    // ── 1. Identifikasi clock domain per register ──
    // Clock net = net yang terhubung ke pin "c" pada cell Dff/DffE/DffR/DffRE.
    let mut reg_clock: HashMap<String, String> = HashMap::new(); // reg_name -> clock_net_name
    let mut clock_regs: HashMap<String, Vec<String>> = HashMap::new(); // clock_net -> [reg_name]

    for cell in &nl.cells {
        if !cell.kind.is_sequential() {
            continue;
        }
        // Cari pin "c" (clock) dan pin "d" (data) dan pin "q" (output).
        let mut clock_net_name: Option<String> = None;
        let reg_name = cell.name.as_str().to_string();

        for pin in &cell.inputs {
            let net_name = nl.nets[pin.net].name.as_str().to_string();
            if pin.pin == "c" || pin.pin == "clk" {
                clock_net_name = Some(net_name.clone());
            }
        }

        let Some(clk) = clock_net_name else {
            continue; // register tanpa clock — skip
        };

        reg_clock.insert(reg_name.clone(), clk.clone());
        clock_regs.entry(clk).or_default().push(reg_name);
    }

    // ── 2. Bangun domain info ──
    let mut domains: Vec<ClockDomainInfo> = Vec::new();
    for (clock, regs) in &clock_regs {
        domains.push(ClockDomainInfo {
            clock: clock.clone(),
            register_count: regs.len(),
            registers: regs.clone(),
        });
    }
    domains.sort_by(|a, b| a.clock.cmp(&b.clock));

    // ── 3. Deteksi lintasan lintas domain ──
    // Untuk tiap FF di domain B, cari input data-nya. Jika input berasal dari
    // output logika kombinasi yang drive-nya berasal dari FF di domain A (A != B),
    // maka itu lintasan lintas domain.
    let mut crossings: Vec<CdcCrossing> = Vec::new();
    let mut seen: HashSet<(String, String)> = HashSet::new(); // (target_reg, crossing_net)

    // Helper: dapatkan domain dari register berdasarkan output net (q).
    // Q net dari FF di domain X adalah output dari register tersebut.
    let mut net_to_reg: HashMap<String, String> = HashMap::new(); // net_name -> reg_name (driver FF)
    for cell in &nl.cells {
        if !cell.kind.is_sequential() {
            continue;
        }
        for pin in &cell.outputs {
            if pin.pin == "q" || pin.pin == "q_out" {
                net_to_reg.insert(
                    nl.nets[pin.net].name.as_str().to_string(),
                    cell.name.as_str().to_string(),
                );
            }
        }
    }

    // Untuk tiap FF (domain tujuan), cari input data net.
    for cell in &nl.cells {
        if !cell.kind.is_sequential() {
            continue;
        }
        let reg_name = cell.name.as_str().to_string();
        let to_domain = match reg_clock.get(&reg_name) {
            Some(d) => d.clone(),
            None => continue,
        };

        // Cari input data (pin "d").
        let mut data_input_net: Option<String> = None;
        for pin in &cell.inputs {
            if pin.pin == "d" || pin.pin == "data" {
                data_input_net = Some(nl.nets[pin.net].name.as_str().to_string());
                break;
            }
        }
        let Some(data_net) = data_input_net else {
            continue;
        };

        // Data input berasal dari output logika kombinasi atau langsung dari port/input.
        // Cari driver cell dari data_net.
        let driver_cell = nl
            .nets
            .iter()
            .find(|n| n.name == data_net)
            .and_then(|net| net.driver.as_ref().map(|d| d.cell));

        let Some(drv_cell_idx) = driver_cell else {
            // Data input dari port langsung (primary input) — tidak dianggap CDC
            // karena bukan lintas domain register-to-register.
            continue;
        };
        let drv_cell = &nl.cells[drv_cell_idx];

        // Jika driver adalah kombinasi (bukan FF), cari sumber kombinasi tersebut.
        // Jika driver adalah FF, maka itu langsung register-to-register (bisa lintas domain).
        let from_domain = if drv_cell.kind.is_sequential() {
            // Driver langsung FF — register-to-register.
            let drv_reg = drv_cell.name.as_str().to_string();
            reg_clock.get(&drv_reg).cloned()
        } else {
            // Driver kombinasi — cari sumber akhir (FF atau port) dari input kombinasi.
            find_origin_domain(drv_cell, nl, &net_to_reg, &reg_clock)
        };

        let Some(from_dom) = from_domain else {
            // Tidak dapat menentukan domain asal — skip.
            continue;
        };

        if from_dom == to_domain {
            continue; // sama domain — bukan CDC.
        }

        // Deteksi synchronizer: apakah FF tujuan adalah bagian dari rantai 2+ FF
        // di domain tujuan yang menerima input dari domain lain?
        let has_sync = is_synchronizer_target(cell, nl, &reg_clock, &to_domain);

        let risk_level = if has_sync { "low" } else { "high" };

        let key = (reg_name.clone(), data_net.clone());
        if seen.insert(key) {
            crossings.push(CdcCrossing {
                from_domain: from_dom,
                to_domain,
                target_register: reg_name,
                crossing_net: data_net,
                has_synchronizer: has_sync,
                risk_level: risk_level.to_string(),
            });
        }
    }

    crossings.sort_by(|a, b| {
        a.from_domain
            .cmp(&b.from_domain)
            .then_with(|| a.to_domain.cmp(&b.to_domain))
            .then_with(|| a.target_register.cmp(&b.target_register))
    });

    let violation_count = crossings.iter().filter(|c| c.risk_level == "high").count();

    CdcReport {
        domain_count: domains.len(),
        crossing_count: crossings.len(),
        violation_count,
        crossings,
        domains,
    }
}

/// Cari domain asal dari output cell kombinasi dengan menelusuri inputnya
/// hingga menemukan register (FF) atau port.
fn find_origin_domain(
    cell: &CellInstance,
    nl: &Netlist,
    net_to_reg: &HashMap<String, String>,
    reg_clock: &HashMap<String, String>,
) -> Option<String> {
    // Kumpulkan semua input net dari cell kombinasi.
    let mut input_nets: Vec<String> = Vec::new();
    for pin in &cell.inputs {
        input_nets.push(nl.nets[pin.net].name.as_str().to_string());
    }

    // Untuk tiap input net, coba temukan domain asalnya.
    let mut domains: HashSet<String> = HashSet::new();
    for net_name in &input_nets {
        // Cek apakah net ini driven oleh FF (register output).
        if let Some(reg_name) = net_to_reg.get(net_name) {
            if let Some(dom) = reg_clock.get(reg_name) {
                domains.insert(dom.clone());
            }
            continue;
        }

        // Cek apakah net ini adalah port input.
        if nl
            .ports
            .iter()
            .any(|p| p.name.as_str() == *net_name && matches!(p.dir, PortDir::Input))
        {
            // Primary input — tidak punya domain clock spesifik.
            domains.insert("primary_input".to_string());
            continue;
        }

        // Cari driver cell dari net ini dan telusuri lebih dalam.
        let driver_cell = nl
            .nets
            .iter()
            .find(|n| n.name == *net_name)
            .and_then(|net| net.driver.as_ref().map(|d| d.cell));
        if let Some(drv_idx) = driver_cell {
            let drv_cell = &nl.cells[drv_idx];
            if drv_cell.kind.is_sequential() {
                let reg_name = drv_cell.name.as_str().to_string();
                if let Some(dom) = reg_clock.get(&reg_name) {
                    domains.insert(dom.clone());
                }
            } else if let Some(dom) = find_origin_domain(drv_cell, nl, net_to_reg, reg_clock) {
                domains.insert(dom);
            }
        }
    }

    // Jika semua input dari domain yang sama, kembalikan domain tersebut.
    // Jika bercampur, ini adalah gabungan domain — pilih yang pertama (atau tandai).
    let domains: Vec<String> = domains.into_iter().collect();
    if domains.len() == 1 {
        Some(domains[0].clone())
    } else if !domains.is_empty() {
        // Multiple domains converging — gunakan domain pertama sebagai representasi.
        Some(domains[0].clone())
    } else {
        None
    }
}

/// Deteksi apakah FF tujuan adalah bagian dari synchronizer (2+ FF di domain tujuan
/// yang menerima input lintas domain).
///
/// Heuristik: FF adalah synchronizer target jika output-nya (Q) drive input (D)
/// dari FF lain di domain yang sama, dan FF tersebut sendiri menerima input
/// dari domain lain.
fn is_synchronizer_target(
    cell: &CellInstance,
    nl: &Netlist,
    reg_clock: &HashMap<String, String>,
    to_domain: &String,
) -> bool {
    let q_net_name = cell
        .outputs
        .iter()
        .find(|p| p.pin == "q" || p.pin == "q_out")
        .map(|p| nl.nets[p.net].name.as_str().to_string());

    let Some(q_net) = q_net_name else {
        return false;
    };

    // Cari FF lain yang D-nya di-drive oleh Q net ini.
    for other in &nl.cells {
        if !other.kind.is_sequential() {
            continue;
        }
        if other.name == cell.name {
            continue;
        }
        // Cek apakah D dari other di-drive oleh q_net.
        let d_driven_by_q = other
            .inputs
            .iter()
            .any(|pin| (pin.pin == "d" || pin.pin == "data") && nl.nets[pin.net].name == q_net);
        if !d_driven_by_q {
            continue;
        }

        // Other FF harus di domain yang sama.
        let other_reg_name = other.name.as_str().to_string();
        let other_domain = reg_clock.get(&other_reg_name);
        if other_domain != Some(to_domain) {
            continue;
        }

        // Ditemukan FF berikutnya di domain yang sama — ini synchronizer (2+ FF).
        return true;
    }

    false
}

/// Render laporan CDC ke string teks.
pub fn render_cdc_report(report: &CdcReport) -> String {
    let mut s = String::new();
    writeln!(s, "── CDC (Clock Domain Crossing) Report ──").unwrap();
    writeln!(s).unwrap();
    writeln!(s, "Clock domain:     {}", report.domain_count).unwrap();
    writeln!(s, "Lintasan lintas domain: {}", report.crossing_count).unwrap();
    writeln!(
        s,
        "Pelanggaran (tidak ada sync): {}",
        report.violation_count
    )
    .unwrap();
    writeln!(s).unwrap();

    if !report.domains.is_empty() {
        writeln!(s, "Domain clock:").unwrap();
        for d in &report.domains {
            writeln!(s, "  {:<20} {} register", d.clock, d.register_count).unwrap();
        }
        writeln!(s).unwrap();
    }

    if !report.crossings.is_empty() {
        writeln!(s, "Lintasan lintas domain:").unwrap();
        for c in &report.crossings {
            writeln!(
                s,
                "  {:<12} → {:<12}  reg={:<20} net={:<20} sync={:<5} risk={}",
                c.from_domain,
                c.to_domain,
                c.target_register,
                c.crossing_net,
                c.has_synchronizer,
                c.risk_level
            )
            .unwrap();
        }
        writeln!(s).unwrap();
    }

    if report.violation_count > 0 {
        writeln!(
            s,
            "PERINGATAN: {} pelanggaran CDC terdeteksi (tidak ada synchronizer).",
            report.violation_count
        )
        .unwrap();
        writeln!(
            s,
            "Tambahkan synchronizer (2-FF) di domain tujuan untuk setiap lintasan lintas domain."
        )
        .unwrap();
    } else if report.crossing_count > 0 {
        writeln!(s, "Semua lintasan lintas domain dilindungi synchronizer.").unwrap();
    } else {
        writeln!(s, "Tidak ada lintasan lintas domain yang terdeteksi.").unwrap();
    }

    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use mivon_core::intern::Symbol;
    use mivon_netlist::{CellInstance, CellKind, Netlist, PinConn, Port, PortDir};

    /// Helper: bangun netlist 2 domain:
    ///   clk_a → reg_a (domain A) → LUT → reg_b (domain B) → clk_b
    /// Tanpa synchronizer → violation.
    fn cdc_netlist_violation() -> Netlist {
        let mut nl = Netlist::new(Symbol::intern("top"));

        // Ports.
        let in_a = nl.add_net(Symbol::intern("in_a"), 1);
        let clk_a = nl.add_net(Symbol::intern("clk_a"), 1);
        let clk_b = nl.add_net(Symbol::intern("clk_b"), 1);
        nl.ports.push(Port {
            name: Symbol::intern("in_a"),
            dir: PortDir::Input,
            width: 1,
        });
        nl.ports.push(Port {
            name: Symbol::intern("clk_a"),
            dir: PortDir::Input,
            width: 1,
        });
        nl.ports.push(Port {
            name: Symbol::intern("clk_b"),
            dir: PortDir::Input,
            width: 1,
        });

        // Register A: clk_a -> c, in_a -> d, qa -> q.
        let qa = nl.add_net(Symbol::intern("qa"), 1);
        let mut reg_a = CellInstance::new(Symbol::intern("reg_a"), CellKind::Dff, 1);
        reg_a.inputs = vec![PinConn::whole(clk_a, "c"), PinConn::whole(in_a, "d")];
        reg_a.outputs = vec![PinConn::whole(qa, "q")];

        // LUT: qa -> mid.
        let mid = nl.add_net(Symbol::intern("mid"), 1);
        let mut lut = CellInstance::new(Symbol::intern("lut0"), CellKind::Lut { init: 0x1 }, 1);
        lut.inputs = vec![PinConn::whole(qa, "i0")];
        lut.outputs = vec![PinConn::whole(mid, "o")];

        // Register B: clk_b -> c, mid -> d, qb -> q.
        let qb = nl.add_net(Symbol::intern("qb"), 1);
        let mut reg_b = CellInstance::new(Symbol::intern("reg_b"), CellKind::Dff, 1);
        reg_b.inputs = vec![PinConn::whole(clk_b, "c"), PinConn::whole(mid, "d")];
        reg_b.outputs = vec![PinConn::whole(qb, "q")];

        nl.add_cell(reg_a);
        nl.add_cell(lut);
        nl.add_cell(reg_b);
        nl
    }

    /// Helper: bangun netlist dengan synchronizer (2-FF di domain B).
    fn cdc_netlist_sync() -> Netlist {
        let mut nl = Netlist::new(Symbol::intern("top"));

        let clk_a = nl.add_net(Symbol::intern("clk_a"), 1);
        let clk_b = nl.add_net(Symbol::intern("clk_b"), 1);
        nl.ports.push(Port {
            name: Symbol::intern("clk_a"),
            dir: PortDir::Input,
            width: 1,
        });
        nl.ports.push(Port {
            name: Symbol::intern("clk_b"),
            dir: PortDir::Input,
            width: 1,
        });

        // Register A: clk_a, data dari port.
        let in_port = nl.add_net(Symbol::intern("data_in"), 1);
        let qa = nl.add_net(Symbol::intern("qa"), 1);
        nl.ports.push(Port {
            name: Symbol::intern("data_in"),
            dir: PortDir::Input,
            width: 1,
        });
        let mut reg_a = CellInstance::new(Symbol::intern("reg_a"), CellKind::Dff, 1);
        reg_a.inputs = vec![PinConn::whole(clk_a, "c"), PinConn::whole(in_port, "d")];
        reg_a.outputs = vec![PinConn::whole(qa, "q")];

        // LUT: qa -> mid.
        let mid = nl.add_net(Symbol::intern("mid"), 1);
        let mut lut = CellInstance::new(Symbol::intern("lut0"), CellKind::Lut { init: 0x1 }, 1);
        lut.inputs = vec![PinConn::whole(qa, "i0")];
        lut.outputs = vec![PinConn::whole(mid, "o")];

        // Synchronizer FF1: clk_b, mid -> d, qff1 -> q.
        let qff1 = nl.add_net(Symbol::intern("qff1"), 1);
        let mut ff1 = CellInstance::new(Symbol::intern("sync_ff1"), CellKind::Dff, 1);
        ff1.inputs = vec![PinConn::whole(clk_b, "c"), PinConn::whole(mid, "d")];
        ff1.outputs = vec![PinConn::whole(qff1, "q")];

        // Synchronizer FF2: clk_b, qff1 -> d, qff2 -> q.
        let qff2 = nl.add_net(Symbol::intern("qff2"), 1);
        let mut ff2 = CellInstance::new(Symbol::intern("sync_ff2"), CellKind::Dff, 1);
        ff2.inputs = vec![PinConn::whole(clk_b, "c"), PinConn::whole(qff1, "d")];
        ff2.outputs = vec![PinConn::whole(qff2, "q")];

        nl.add_cell(reg_a);
        nl.add_cell(lut);
        nl.add_cell(ff1);
        nl.add_cell(ff2);
        nl
    }

    #[test]
    fn cdc_detects_violation() {
        let nl = cdc_netlist_violation();
        let report = analyze_cdc(&nl);
        assert_eq!(report.domain_count, 2, "harus ada 2 domain");
        assert_eq!(
            report.crossing_count, 1,
            "harus ada 1 lintasan lintas domain"
        );
        assert_eq!(
            report.violation_count, 1,
            "harus ada 1 pelanggaran (tidak ada sync)"
        );
        assert_eq!(report.crossings[0].risk_level, "high");
        assert!(!report.crossings[0].has_synchronizer);
    }

    #[test]
    fn cdc_detects_synchronizer() {
        let nl = cdc_netlist_sync();
        let report = analyze_cdc(&nl);
        assert_eq!(report.domain_count, 2, "harus ada 2 domain");
        assert_eq!(
            report.crossing_count, 1,
            "harus ada 1 lintasan lintas domain"
        );
        assert_eq!(
            report.violation_count, 0,
            "tidak boleh ada pelanggaran (ada sync)"
        );
        assert!(report.crossings[0].has_synchronizer);
        assert_eq!(report.crossings[0].risk_level, "low");
    }

    #[test]
    fn cdc_no_crossing_same_domain() {
        // Satu domain saja — tidak ada lintasan lintas domain.
        let mut nl = Netlist::new(Symbol::intern("top"));
        let clk = nl.add_net(Symbol::intern("clk"), 1);
        nl.ports.push(Port {
            name: Symbol::intern("clk"),
            dir: PortDir::Input,
            width: 1,
        });
        let q = nl.add_net(Symbol::intern("q"), 1);
        let mut ff = CellInstance::new(Symbol::intern("ff"), CellKind::Dff, 1);
        ff.inputs = vec![PinConn::whole(clk, "c"), PinConn::whole(clk, "d")]; // clk ke d juga (sama domain)
        ff.outputs = vec![PinConn::whole(q, "q")];
        nl.add_cell(ff);

        let report = analyze_cdc(&nl);
        assert_eq!(report.domain_count, 1);
        assert_eq!(report.crossing_count, 0);
        assert_eq!(report.violation_count, 0);
    }

    #[test]
    fn cdc_render_report() {
        let nl = cdc_netlist_violation();
        let report = analyze_cdc(&nl);
        let txt = render_cdc_report(&report);
        assert!(txt.contains("CDC"));
        assert!(txt.contains("Pelanggaran"));
        assert!(txt.contains("clk_a"));
        assert!(txt.contains("clk_b"));
    }
}
