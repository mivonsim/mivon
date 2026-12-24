//! Adaptor `mivon vm` — unified VM lifecycle + emulator (`doc/emulator/09-cli.md`, `EMULATOR.md`).
//!
//! Tanpa subcommand → jalankan emulasi langsung (mode `emu` lama).
//! Dengan subcommand → manajemen machine lifecycle (create/list/inspect/start/
//! stop/reset/snapshot/restore/clone/export/import).

use std::path::PathBuf;

use mivon_core::diagnostics::DiagCode;
use mivon_core::error::SimError;

use super::exit_tool;

pub(crate) fn dispatch_vm(a: &crate::cli::VmArgs) -> ! {
    let result: Result<(), SimError> = match &a.cmd {
        None => dispatch_emu_mode(a),
        Some(cmd) => dispatch_machine_cmd(a, cmd),
    };

    exit_tool(result);
}

// ══════════════════════════════════════════════════════════════════════════════
// Emulator mode (tanpa subcommand) — logika dari dispatch/emu.rs lama
// ═════════════════════════════════════════════════════════════════════════════

fn dispatch_emu_mode(a: &crate::cli::VmArgs) -> Result<(), SimError> {
    use mivon_api::vm::config::EmuConfig;
    use mivon_api::vm::cpu::{CpuCore, RtlLinkedCpu, Rv64Cpu};
    use mivon_api::vm::machine::Machine;
    use mivon_api::vm::mem::{MemoryMap, MemoryPort, RamRegion, RegionKind};
    use mivon_api::vm::mhir::types::AddressRegion;
    use mivon_api::vm::pe::load_pe;
    use mivon_api::vm::uefi::EfiSystemTable;
    use mivon_core::intern::Symbol;
    use mivon_elaboration::elaborator::ElaborateMode;

    // ── Konfigurasi emulator dari file TOML terpisah (`--config`, .meu) ──
    let cfg: EmuConfig = match &a.config {
        Some(path) => EmuConfig::load_file(std::path::Path::new(path))
            .map_err(|e| SimError::with_diag(DiagCode::InvalidSyntax, e))?,
        None => EmuConfig::default(),
    };

    // `--serial [stdio|mon:stdio|none]`
    let serial_stdio = match a.serial.as_deref() {
        None | Some("none") => false,
        Some("stdio") | Some("mon:stdio") => true,
        Some(other) => {
            return Err(SimError::with_diag(
                DiagCode::InvalidSyntax,
                format!(
                    "--serial '{}' tidak dikenal — pakai stdio, mon:stdio, atau none",
                    other
                ),
            ))
        }
    };

    // ── Konfigurasi efektif ──
    let resolved = cfg
        .resolve_with_env()
        .map_err(|e| SimError::with_diag(DiagCode::InvalidSyntax, e))?;

    // ── Memory map ──
    let mut memmap = MemoryMap::new();
    if let (Some(base), Some(size)) = (resolved.ram_base, resolved.ram_size) {
        let region = RamRegion::new(Symbol::intern("ram"), base, size, RegionKind::Ram, true)
            .map_err(|e| SimError::with_diag(DiagCode::IoError, e))?;
        memmap
            .add(region)
            .map_err(|e| SimError::with_diag(DiagCode::InvalidSyntax, e))?;
    }

    // ── Deteksi arsitektur ──
    let arch = resolved
        .architecture
        .as_deref()
        .or(resolved.cpu.as_deref())
        .unwrap_or("");

    // ── Boot ISO RISC-V64 (PE32+ EFI stub / vmlinux) ──
    if arch.contains("riscv64") || arch.contains("riscv") {
        if let Some(boot_path) = &a.boot_iso {
            let bytes = std::fs::read(boot_path)
                .map_err(|e| SimError::with_diag(DiagCode::IoError, e.to_string()))?;
            let (entry, _loaded) = load_pe(&bytes, &mut memmap)
                .map_err(|e| SimError::with_diag(DiagCode::InvalidSyntax, e))?;

            let mut cpu = Rv64Cpu::new();
            let ram_base = resolved.ram_base.unwrap_or(0x8000_0000);
            let ram_size = resolved.ram_size.unwrap_or(0x1_0000_0000);
            let efi_st_addr: u64 = 0x9000_0000;
            let dtb_addr: u64 = 0x9000_1000;
            let dtb = build_minimal_dtb_riscv64(ram_base, ram_size);
            for (i, b) in dtb.iter().enumerate() {
                memmap
                    .write(dtb_addr + i as u64, 1, *b as u64)
                    .map_err(|e| SimError::with_diag(DiagCode::InvalidSyntax, e.to_string()))?;
            }
            let mut efi_stub = [0u8; 96];
            efi_stub[0..8].copy_from_slice(&0x5453595320494245u64.to_le_bytes()); // "EFI SYST"
            efi_stub[12..16].copy_from_slice(&96u32.to_le_bytes()); // header size
            for (i, b) in efi_stub.iter().enumerate() {
                memmap
                    .write(efi_st_addr + i as u64, 1, *b as u64)
                    .map_err(|e| SimError::with_diag(DiagCode::InvalidSyntax, e.to_string()))?;
            }
            cpu.reg_write(10, efi_st_addr);
            cpu.reg_write(11, dtb_addr);
            cpu.set_pc(entry);

            let max_steps = a.max_steps.unwrap_or(50_000);
            let mut machine = Machine::new(Box::new(cpu), memmap, max_steps);
            let result = machine
                .run()
                .map_err(|e| SimError::with_diag(DiagCode::InvalidSyntax, e.to_string()))?;
            let summary = if serial_stdio {
                result.summary_without_console()
            } else {
                result.summary()
            };
            print!("{}", summary);
            return Ok(());
        }
    }

    // ── Boot ISO x86 real-mode ──
    if let Some(iso_path) = &a.boot_iso {
        let mut out = String::new();
        if memmap.regions.is_empty() {
            return Err(SimError::with_diag(
                DiagCode::InvalidSyntax,
                "--boot-iso butuh region RAM — definisikan ram = { base, size } di config .meu",
            ));
        }
        let bytes = {
            let mut f = std::fs::File::open(iso_path).map_err(|e| {
                SimError::with_diag(DiagCode::IoError, format!("{}: {}", iso_path, e))
            })?;
            let eltorito = mivon_api::vm::iso::parse_eltorito(&mut f)
                .map_err(|e| SimError::with_diag(DiagCode::InvalidSyntax, e))?;
            if eltorito.entry.media_type != 0 {
                return Err(SimError::with_diag(
                    DiagCode::InvalidSyntax,
                    format!(
                        "boot image ISO media type {} bukan no-emulation (0)",
                        eltorito.entry.media_type
                    ),
                ));
            }
            mivon_api::vm::iso::read_boot_image(&mut f, &eltorito.entry, 0x10000)
                .map_err(|e| SimError::with_diag(DiagCode::IoError, e))?
        };
        if bytes.len() < 512 {
            return Err(SimError::with_diag(
                DiagCode::InvalidSyntax,
                "ISO terlalu kecil (min 512 byte)",
            ));
        }
        let mut cpu = mivon_api::vm::cpu::x86::X86Cpu::new();
        cpu.set_serial_stdio(serial_stdio);
        cpu.disk = Some(Box::new(
            mivon_api::vm::cpu::x86::FileDisk::open(iso_path)
                .map_err(|e| SimError::with_diag(DiagCode::IoError, e))?,
        ));
        cpu.load_boot_image(&mut memmap, &bytes, 0xE0)
            .map_err(|e| SimError::with_diag(DiagCode::InvalidSyntax, e.reason))?;
        let max_steps = a.max_steps.unwrap_or(50_000);
        let mut machine = Machine::new(Box::new(cpu), memmap, max_steps);
        emu_snapshot_preflight(a, &machine)?;
        if let Some(line) = emu_snapshot_load(a, &mut machine)? {
            out_push(&mut out, &line);
        }
        let result = match machine.run() {
            Ok(result) => {
                let summary = if serial_stdio {
                    result.summary_without_console()
                } else {
                    result.summary()
                };
                out_push(&mut out, &format!("\n{}", summary));
                if !serial_stdio {
                    out_push(
                        &mut out,
                        &format!(
                            "\nBIOS console: {}\n",
                            String::from_utf8_lossy(&result.console)
                        ),
                    );
                } else {
                    let vga = machine.cpu.vga_text_output();
                    if !vga.trim().is_empty() {
                        out_push(&mut out, "\n");
                        out_push(&mut out, &vga);
                        out_push(&mut out, "\n");
                    }
                }
                result
            }
            Err(e) => {
                return Err(SimError::with_diag(
                    DiagCode::InvalidSyntax,
                    format!("x86 fault: {:?}", e),
                ))
            }
        };
        if let Some(line) = emu_snapshot_save(a, &machine)? {
            out_push(&mut out, &line);
        }
        if let Some(ref win_arg) = a.window {
            let cfg = mivon_api::vm::display::DisplayConfig::from_wh(win_arg)
                .map_err(|e| SimError::with_diag(DiagCode::InvalidSyntax, e))?;
            let mut disp = mivon_api::vm::display::VgaDisplay::new(cfg);
            disp.open_window()
                .map_err(|e| SimError::with_diag(DiagCode::InvalidSyntax, e))?;
            let console_str = String::from_utf8_lossy(&result.console);
            let mut col = 0;
            let mut row = 0;
            for ch in console_str.bytes() {
                match ch {
                    b'\n' => {
                        col = 0;
                        row += 1;
                        if row >= 25 {
                            disp.scroll_up();
                            row = 24;
                        }
                    }
                    b'\r' => col = 0,
                    b'\t' => col = (col + 8) & !7,
                    _ => {
                        if col < 80 && row < 25 {
                            disp.write_char(col, row, ch, 0x0A);
                            col += 1;
                        }
                    }
                }
            }
            disp.update();
            eprintln!("[Mivon] Window aktif. Tekan ESC atau tutup jendela untuk keluar.");
            loop {
                if let Some(ch) = disp.poll_input() {
                    if ch == '\x1b' {
                        break;
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            print!("{}", out);
            return Ok(());
        }
        print!("{}", out);
        return Ok(());
    }

    // ── Boot ISO RISC-V64 (PE32+ EFI stub / vmlinux) ──
    // Fase awal multi-arch (Phase 2): muat vmlinux PE32+ dari file boot,
    // setup DTB minimal, jalankan Rv64Cpu. Untuk ISO 9660 asli, ekstrak
    // /casper/vmlinux terlebih dahulu (contoh: xorriso -extract /casper/vmlinux).
    let arch = resolved
        .architecture
        .as_deref()
        .or(resolved.cpu.as_deref())
        .unwrap_or("");
    if arch.contains("riscv64") || arch.contains("riscv") {
        if let Some(boot_path) = &a.boot_iso {
            let bytes = std::fs::read(boot_path)
                .map_err(|e| SimError::with_diag(DiagCode::IoError, e.to_string()))?;
            let (entry, _loaded) = load_pe(&bytes, &mut memmap)
                .map_err(|e| SimError::with_diag(DiagCode::InvalidSyntax, e))?;

            let mut cpu = Rv64Cpu::new();
            let ram_base = resolved.ram_base.unwrap_or(0x8000_0000);
            let ram_size = resolved.ram_size.unwrap_or(0x1_0000_0000);
            // DTB untuk RISC-V Linux (memory, chosen, cpus)
            let dtb_addr: u64 = 0x9000_1000;
            let dtb = build_minimal_dtb_riscv64(ram_base, ram_size);
            for (i, b) in dtb.iter().enumerate() {
                memmap
                    .write(dtb_addr + i as u64, 1, *b as u64)
                    .map_err(|e| SimError::with_diag(DiagCode::InvalidSyntax, e.to_string()))?;
            }

            // Install EFI System Table with Boot Services (untuk EFI stub kernel)
            let efi_st_addr: u64 = 0x9000_0000;
            let et = EfiSystemTable::install(&mut memmap, efi_st_addr)?;
            let _st_addr = et.system_table_addr;

            // ── OpenSBI cold boot stub (M-mode) ──
            // OpenSBI sets up S-mode delegation and jumps to kernel entry in S-mode.
            // a0 = hart id (0 for single hart), a1 = device tree pointer.
            cpu.write_csr(0x102, 1 << 7); // sedeleg: delegate timer (bit 7) to S-mode
            cpu.write_csr(0x104, 1 << 7); // sie: enable S-mode timer interrupt
            cpu.write_csr(0x105, entry); // stvec: trap vector = kernel entry
            cpu.set_priv_mode(1); // run in S-mode
            cpu.reg_write(10, efi_st_addr); // a0 = EFI System Table
            cpu.reg_write(11, dtb_addr); // a1 = device tree pointer
            cpu.set_kernel_entry_point(entry); // Kernel entry untuk ExitBootServices
            cpu.set_pc(entry);

            let max_steps = a.max_steps.unwrap_or(50_000);
            let mut machine = Machine::new(Box::new(cpu), memmap, max_steps);
            let result = machine
                .run()
                .map_err(|e| SimError::with_diag(DiagCode::InvalidSyntax, e.to_string()))?;
            let summary = if serial_stdio {
                result.summary_without_console()
            } else {
                result.summary()
            };
            print!("{}", summary);
            return Ok(());
        }
    }

    // Top untuk open_elaborated
    let top = a
        .top
        .as_deref()
        .or(a.config.as_deref().and(None))
        .or(a.rtl_cpu_top.as_deref());

    let mhir = if a.targets.is_empty() {
        if a.dump_mhir || a.dump_memory_map || !a.addr.is_empty() {
            return Err(SimError::with_diag(
                DiagCode::InvalidSyntax,
                "--dump-mhir/--dump-memory-map/--addr butuh target RTL (.sv)",
            ));
        }
        if !a.run && a.load_elf.is_none() && a.dump_memory.is_none() {
            return Err(SimError::with_diag(
                DiagCode::InvalidSyntax,
                "tidak ada yang dijalankan — berikan target RTL (.sv), atau \
                 --run --load-elf <elf>, atau --boot-iso <iso>",
            ));
        }
        None
    } else {
        let (_session, _design, ir) = mivon_api::tools::open_elaborated(
            &a.targets,
            &a.incdirs,
            &a.defines,
            top,
            ElaborateMode::StrictSimulation,
        )?;
        let mut m = mivon_api::vm::mhir::extract(&ir);
        let mut entries: Vec<(Symbol, AddressRegion)> = Vec::new();
        for s in &a.addr {
            let Some((name, rest)) = s.split_once('=') else {
                eprintln!("warning: --addr '{}': format NAME=BASE:SIZE", s);
                continue;
            };
            let Some((base_s, size_s)) = rest.split_once(':') else {
                eprintln!("warning: --addr '{}': format NAME=BASE:SIZE", s);
                continue;
            };
            let parse_hex = |v: &str| u64::from_str_radix(v.trim_start_matches("0x"), 16);
            match (parse_hex(base_s), parse_hex(size_s)) {
                (Ok(base), Ok(size)) => {
                    entries.push((Symbol::intern(name.trim()), AddressRegion { base, size }));
                }
                _ => eprintln!("warning: --addr '{}': base/size harus hex", s),
            }
        }
        for d in &cfg.devices {
            if let (Some(base), Some(size)) = (d.mmio, d.size) {
                let name = d.name.as_deref().unwrap_or("device");
                entries.push((Symbol::intern(name), AddressRegion { base, size }));
            }
        }
        mivon_api::vm::mhir::extract::apply_address_map(&mut m, &entries);
        Some(m)
    };

    let mut out = String::new();
    if let Some(mhir) = &mhir {
        if a.dump_memory_map {
            out_push(&mut out, &mivon_api::vm::dump::dump_memory_map(mhir));
            if !memmap.regions.is_empty() {
                out_push(&mut out, "\nMemory regions (host):\n");
                for r in &memmap.regions {
                    out_push(
                        &mut out,
                        &format!(
                            "  0x{:08x}-0x{:08x}  {:<12} {} ({})\n",
                            r.base,
                            r.base + r.size - 1,
                            r.name.as_str(),
                            match r.kind {
                                RegionKind::Ram => "ram",
                                RegionKind::Rom => "rom",
                                RegionKind::Mmio => "mmio",
                            },
                            r.size
                        ),
                    );
                }
            }
        }
        if a.dump_mhir || !a.dump_memory_map {
            out_push(&mut out, &mivon_api::vm::dump::dump_mhir(mhir));
        }
    }

    // ── ELF loader ──
    let mut elf_entry: Option<u64> = None;
    let mut elf_class: Option<u8> = None;
    if let Some(path) = &a.load_elf {
        if memmap.regions.is_empty() {
            return Err(SimError::with_diag(
                DiagCode::InvalidSyntax,
                "--load-elf butuh region RAM",
            ));
        }
        let bytes = std::fs::read(path)
            .map_err(|e| SimError::with_diag(DiagCode::IoError, format!("{}: {}", path, e)))?;
        let (hdr, _) = mivon_api::vm::elf::parse_elf(&bytes).map_err(|e| {
            SimError::with_diag(DiagCode::InvalidSyntax, format!("ELF '{}': {}", path, e))
        })?;
        let entry = mivon_api::vm::elf::load_elf(&bytes, &mut memmap).map_err(|e| {
            SimError::with_diag(DiagCode::InvalidSyntax, format!("ELF '{}': {}", path, e))
        })?;
        elf_entry = Some(entry);
        elf_class = Some(hdr.class);
        out_push(
            &mut out,
            &format!(
                "\nELF loaded: '{}' entry=0x{:x} ({} region(s))\n",
                path,
                entry,
                memmap.regions.len()
            ),
        );
    }

    // ── Direct RTL CPU ──
    let mem_final: MemoryMap = if !a.rtl_cpu.is_empty() {
        if memmap.regions.is_empty() {
            return Err(SimError::with_diag(
                DiagCode::InvalidSyntax,
                "--rtl-cpu butuh region RAM",
            ));
        }
        let top = a.rtl_cpu_top.as_deref().unwrap_or("rv32_bus_wrapper");
        let mut cpu = RtlLinkedCpu::from_files(&a.rtl_cpu, top)
            .map_err(|e| SimError::with_diag(DiagCode::InvalidSyntax, e))?;
        cpu.reset();
        let max_steps = a.max_steps.unwrap_or(10_000);
        let mut machine = Machine::new(Box::new(cpu), memmap, max_steps);
        emu_snapshot_preflight(a, &machine)?;
        if let Some(line) = emu_snapshot_load(a, &mut machine)? {
            out_push(&mut out, &line);
        }
        match machine.run() {
            Ok(result) => {
                if let Some(ref win_arg) = a.window {
                    let cfg = mivon_api::vm::display::DisplayConfig::from_wh(win_arg)
                        .map_err(|e| SimError::with_diag(DiagCode::InvalidSyntax, e))?;
                    let mut disp = mivon_api::vm::display::VgaDisplay::new(cfg);
                    disp.open_window()
                        .map_err(|e| SimError::with_diag(DiagCode::InvalidSyntax, e))?;
                    let summary = result.summary();
                    let console_str = String::from_utf8_lossy(&result.console);
                    let full = format!("{}\n\n{}", summary, console_str);
                    let mut col = 0;
                    let mut row = 0;
                    for ch in full.bytes() {
                        match ch {
                            b'\n' => {
                                col = 0;
                                row += 1;
                                if row >= 25 {
                                    disp.scroll_up();
                                    row = 24;
                                }
                            }
                            b'\r' => col = 0,
                            b'\t' => col = (col + 8) & !7,
                            _ => {
                                if col < 80 && row < 25 {
                                    disp.write_char(col, row, ch, 0x0A);
                                    col += 1;
                                }
                            }
                        }
                    }
                    disp.update();
                    eprintln!("[Mivon] Window aktif. Tekan ESC atau tutup jendela untuk keluar.");
                    loop {
                        if let Some(ch) = disp.poll_input() {
                            if ch == '\x1b' {
                                break;
                            }
                        }
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                    print!("{}", out);
                    return Ok(());
                }
                let summary = if serial_stdio {
                    result.summary_without_console()
                } else {
                    result.summary()
                };
                out_push(&mut out, &format!("\n{}", summary));
                if serial_stdio {
                    emu_append_serial(&mut out, &result);
                }
            }
            Err(e) => {
                return Err(SimError::with_diag(
                    DiagCode::InvalidSyntax,
                    format!("RTL CPU fault: {:?}", e),
                ))
            }
        }
        if let Some(line) = emu_snapshot_save(a, &machine)? {
            out_push(&mut out, &line);
        }
        machine.mem
    } else if a.run {
        // ── Interpreter RISC-V32 ──
        let Some(entry) = elf_entry else {
            return Err(SimError::with_diag(
                DiagCode::InvalidSyntax,
                "--run tanpa --rtl-cpu butuh --load-elf <PATH>",
            ));
        };
        if elf_class == Some(2) {
            return Err(SimError::with_diag(
                DiagCode::InvalidSyntax,
                "ELF64 (RV64): interpreter RV64 belum tersedia",
            ));
        }
        if memmap.regions.is_empty() {
            return Err(SimError::with_diag(
                DiagCode::InvalidSyntax,
                "--run butuh region RAM",
            ));
        }
        let mut cpu = mivon_api::vm::cpu::Rv32Cpu::new();
        cpu.set_pc(entry);
        let max_steps = a.max_steps.unwrap_or(1_000_000);
        let mut machine = Machine::new(Box::new(cpu), memmap, max_steps);
        emu_snapshot_preflight(a, &machine)?;
        if let Some(line) = emu_snapshot_load(a, &mut machine)? {
            out_push(&mut out, &line);
        }
        match machine.run() {
            Ok(result) => {
                let summary = if serial_stdio {
                    result.summary_without_console()
                } else {
                    result.summary()
                };
                out_push(&mut out, &format!("\n{}", summary));
                if serial_stdio {
                    emu_append_serial(&mut out, &result);
                    if result.console.is_empty() && result.serial.is_empty() {
                        out_push(
                            &mut out,
                            "\n[serial] interpreter RV32 belum punya UART/console — tidak ada output serial\n",
                        );
                    }
                }
            }
            Err(e) => {
                return Err(SimError::with_diag(
                    DiagCode::InvalidSyntax,
                    format!("interpreter fault: {}", e),
                ))
            }
        }
        if let Some(line) = emu_snapshot_save(a, &machine)? {
            out_push(&mut out, &line);
        }
        machine.mem
    } else {
        memmap
    };

    // ── Hex dump memori guest ──
    if let Some(dm) = &a.dump_memory {
        let Some((addr_s, len_s)) = dm.split_once(':') else {
            return Err(SimError::with_diag(
                DiagCode::InvalidSyntax,
                "--dump-memory format ADDR:LEN (hex)",
            ));
        };
        let parse_hex = |v: &str| u64::from_str_radix(v.trim_start_matches("0x"), 16);
        let (Ok(addr), Some(len)) = (
            parse_hex(addr_s),
            parse_hex(len_s).ok().and_then(|l| usize::try_from(l).ok()),
        ) else {
            return Err(SimError::with_diag(
                DiagCode::InvalidSyntax,
                "--dump-memory: ADDR dan LEN harus hex",
            ));
        };
        out_push(
            &mut out,
            &format!("\nMemory @0x{:x} ({} bytes):\n", addr, len),
        );
        let mut cur = addr;
        let mut remain = len;
        while remain > 0 {
            let n = remain.min(16);
            let mut line = format!("0x{:08x}: ", cur);
            let mut hexs: Vec<String> = Vec::new();
            let mut ascii = String::new();
            for i in 0..n {
                match mem_final.read(cur + i as u64, 1) {
                    Ok(b) => {
                        hexs.push(format!("{:02x}", b));
                        ascii.push(if (32..=126).contains(&(b as u8)) {
                            b as u8 as char
                        } else {
                            '.'
                        });
                    }
                    Err(_) => {
                        hexs.push("??".into());
                        ascii.push('?');
                    }
                }
            }
            line.push_str(&hexs.join(" "));
            line.push_str(&format!("  {}", ascii));
            out_push(&mut out, &line);
            out_push(&mut out, "\n");
            cur += n as u64;
            remain -= n;
        }
    }

    print!("{}", out);
    Ok(())
}

fn out_push(out: &mut String, s: &str) {
    out.push_str(s);
}

// ── Snapshot helpers ──

fn emu_snapshot_preflight(
    a: &crate::cli::VmArgs,
    machine: &mivon_api::vm::machine::Machine,
) -> Result<(), SimError> {
    if a.snapshot_save.is_some() {
        machine.cpu.snapshot().map_err(|e| {
            SimError::with_diag(DiagCode::InvalidSyntax, format!("--snapshot-save: {}", e))
        })?;
    }
    Ok(())
}

fn emu_snapshot_load(
    a: &crate::cli::VmArgs,
    machine: &mut mivon_api::vm::machine::Machine,
) -> Result<Option<String>, SimError> {
    let Some(path) = a.snapshot_load.as_deref() else {
        return Ok(None);
    };
    let snap = mivon_api::vm::snapshot::MachineSnapshot::load_file(std::path::Path::new(path))
        .map_err(|e| SimError::with_diag(DiagCode::InvalidSyntax, e))?;
    machine.restore(&snap).map_err(|e| {
        SimError::with_diag(DiagCode::InvalidSyntax, format!("--snapshot-load: {}", e))
    })?;
    Ok(Some(format!(
        "\nsnapshot loaded: '{}' ({} instr / {} cycle kumulatif)\n",
        path, snap.steps, snap.cycles
    )))
}

fn emu_snapshot_save(
    a: &crate::cli::VmArgs,
    machine: &mivon_api::vm::machine::Machine,
) -> Result<Option<String>, SimError> {
    let Some(path) = a.snapshot_save.as_deref() else {
        return Ok(None);
    };
    let snap = machine.snapshot().map_err(|e| {
        SimError::with_diag(DiagCode::InvalidSyntax, format!("--snapshot-save: {}", e))
    })?;
    let nbytes = snap.to_bytes().len();
    snap.save_file(std::path::Path::new(path))
        .map_err(|e| SimError::with_diag(DiagCode::InvalidSyntax, e))?;
    Ok(Some(format!(
        "\nsnapshot saved: '{}' ({} byte sparse, {} instr / {} cycle kumulatif)\n",
        path, nbytes, snap.steps, snap.cycles
    )))
}

fn emu_append_serial(out: &mut String, result: &mivon_api::vm::machine::MachineResult) {
    if result.console.is_empty() && result.serial.is_empty() {
        return;
    }
    out.push('\n');
    out.push_str(&String::from_utf8_lossy(&result.console));
    out.push_str(&String::from_utf8_lossy(&result.serial));
}

// ══════════════════════════════════════════════════════════════════════════════
// Machine lifecycle mode (dengan subcommand) — logika dari dispatch/machine.rs lama
// ═════════════════════════════════════════════════════════════════════════════

fn dispatch_machine_cmd(a: &crate::cli::VmArgs, cmd: &crate::cli::VmCmd) -> Result<(), SimError> {
    use crate::cli::VmCmd;
    // Root: --root > MIVON_MACHINES_DIR > ./machines.
    let root = a
        .root
        .clone()
        .or_else(|| std::env::var("MIVON_MACHINES_DIR").ok())
        .unwrap_or_else(|| "machines".to_string());
    let mgr = mivon_vm::Manager::new(&root);

    match cmd {
        VmCmd::Create(c) => {
            let details = mgr
                .create(
                    &c.name,
                    c.config.as_deref().map(std::path::Path::new),
                    c.arch.as_deref(),
                    c.profile.as_deref(),
                )
                .map_err(|e| SimError::with_diag(DiagCode::IoError, e))?;
            println!(
                "machine '{}' dibuat di {}",
                details.state.name,
                mgr.machine_dir(&details.state.name).display()
            );
            println!("  status: {}", details.state.status.label());
            if let Some(arch) = &details.architecture {
                println!("  architecture: {}", arch);
            }
            if let Some(profile) = &details.profile {
                println!("  profile: {}", profile);
            }
        }
        VmCmd::List(l) => {
            let list = mgr
                .list()
                .map_err(|e| SimError::with_diag(DiagCode::IoError, e))?;
            if l.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&list).map_err(|e| {
                        SimError::with_diag(DiagCode::IoError, format!("JSON: {}", e))
                    })?
                );
            } else if list.is_empty() {
                println!("belum ada machine di {}", mgr.root().display());
            } else {
                println!(
                    "{:<20} {:<10} {:<10} {:<10} RAM",
                    "NAME", "STATUS", "ARCH", "PROFILE"
                );
                for d in list {
                    println!(
                        "{:<20} {:<10} {:<10} {:<10} {}",
                        d.state.name,
                        d.state.status.label(),
                        d.architecture.as_deref().unwrap_or("-"),
                        d.profile.as_deref().unwrap_or("-"),
                        fmt_ram(d.ram_base, d.ram_size),
                    );
                }
            }
        }
        VmCmd::Inspect(i) => {
            let d = mgr
                .details(&i.name)
                .map_err(|e| SimError::with_diag(DiagCode::IoError, e))?;
            if i.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&d).map_err(|e| {
                        SimError::with_diag(DiagCode::IoError, format!("JSON: {}", e))
                    })?
                );
            } else {
                println!("name:         {}", d.state.name);
                println!("status:       {}", d.state.status.label());
                println!("config:       {}", d.state.config);
                println!("created_at:   {}", d.state.created_at);
                println!("updated_at:   {}", d.state.updated_at);
                println!("architecture: {}", d.architecture.as_deref().unwrap_or("-"));
                println!("profile:      {}", d.profile.as_deref().unwrap_or("-"));
                println!("ram:          {}", fmt_ram(d.ram_base, d.ram_size));
            }
        }
        VmCmd::Start(s) => {
            let opts = mivon_vm::RunOptions {
                load_elf: s.load_elf.as_deref().map(PathBuf::from),
                boot_iso: s.boot_iso.as_deref().map(PathBuf::from),
                max_steps: s.max_steps,
                serial: s.serial,
                snapshot_load: s.snapshot_load.as_deref().map(PathBuf::from),
                snapshot_save: s.snapshot_save.as_deref().map(PathBuf::from),
                record_transactions: s.record_transactions.as_deref().map(PathBuf::from),
            };
            let outcome = run_machine(&mgr, &s.name, opts)?;
            print_outcome(&s.name, &outcome, s.serial);
            if let Some(path) = &outcome.transactions_exported {
                println!("  transaksi bus diekspor: {}", path.display());
            }
        }
        VmCmd::Stop(s) => {
            let state = mgr
                .set_status(&s.name, mivon_vm::MachineStatus::Stopped)
                .map_err(|e| SimError::with_diag(DiagCode::IoError, e))?;
            println!(
                "machine '{}' dihentikan (status: {})",
                state.name,
                state.status.label()
            );
        }
        VmCmd::Reset(s) => {
            let state = mgr
                .set_status(&s.name, mivon_vm::MachineStatus::Stopped)
                .map_err(|e| SimError::with_diag(DiagCode::IoError, e))?;
            println!(
                "machine '{}' di-reset (status: {})",
                state.name,
                state.status.label()
            );
        }
        VmCmd::Snapshot(s) => {
            let dir = mgr.machine_dir(&s.name);
            mgr.details(&s.name)
                .map_err(|e| SimError::with_diag(DiagCode::IoError, e))?;
            let output = s
                .output
                .clone()
                .map(PathBuf::from)
                .unwrap_or_else(|| dir.join("snapshots").join("snapshot.mivsnap"));
            let opts = mivon_vm::RunOptions {
                load_elf: s.load_elf.as_deref().map(PathBuf::from),
                boot_iso: s.boot_iso.as_deref().map(PathBuf::from),
                max_steps: Some(s.at_steps),
                snapshot_save: Some(output.clone()),
                ..Default::default()
            };
            let outcome = mivon_vm::runner::run(&dir, &opts)
                .map_err(|e| SimError::with_diag(DiagCode::SimulationError, e))?;
            println!("snapshot '{}' disimpan: {}", s.name, output.display());
            println!("  step: {} / cycle: {}", outcome.steps, outcome.cycles);
        }
        VmCmd::Restore(s) => {
            let opts = mivon_vm::RunOptions {
                load_elf: s.load_elf.as_deref().map(PathBuf::from),
                boot_iso: s.boot_iso.as_deref().map(PathBuf::from),
                max_steps: s.max_steps,
                serial: s.serial,
                snapshot_load: Some(PathBuf::from(&s.input)),
                ..Default::default()
            };
            let outcome = run_machine(&mgr, &s.name, opts)?;
            print_outcome(&s.name, &outcome, s.serial);
        }
        VmCmd::Clone(c) => {
            let d = mgr
                .clone_machine(&c.source, &c.destination)
                .map_err(|e| SimError::with_diag(DiagCode::IoError, e))?;
            println!(
                "machine '{}' di-clone dari '{}' (status: {})",
                d.state.name,
                c.source,
                d.state.status.label()
            );
        }
        VmCmd::Export(e) => {
            mgr.export_machine(&e.name, std::path::Path::new(&e.output))
                .map_err(|err| SimError::with_diag(DiagCode::IoError, err))?;
            println!("machine '{}' diekspor ke {}", e.name, e.output);
        }
        VmCmd::Import(i) => {
            let d = mgr
                .import_machine(std::path::Path::new(&i.path), &i.name)
                .map_err(|e| SimError::with_diag(DiagCode::IoError, e))?;
            println!(
                "machine '{}' diimpor dari {} (status: {})",
                d.state.name,
                i.path,
                d.state.status.label()
            );
        }
    }
    Ok(())
}

fn run_machine(
    mgr: &mivon_vm::Manager,
    name: &str,
    opts: mivon_vm::RunOptions,
) -> Result<mivon_vm::RunOutcome, SimError> {
    let dir = mgr.machine_dir(name);
    mgr.set_status(name, mivon_vm::MachineStatus::Running)
        .map_err(|e| SimError::with_diag(DiagCode::IoError, e))?;
    let outcome = mivon_vm::runner::run(&dir, &opts);
    let _ = mgr.set_status(name, mivon_vm::MachineStatus::Stopped);
    outcome.map_err(|e| SimError::with_diag(DiagCode::SimulationError, e))
}

fn print_outcome(name: &str, outcome: &mivon_vm::RunOutcome, serial: bool) {
    println!("\n{}", outcome.summary);
    if serial {
        let mut text = String::new();
        text.push_str(&String::from_utf8_lossy(&outcome.console));
        text.push_str(&String::from_utf8_lossy(&outcome.serial));
        if !text.is_empty() {
            println!("\n{}", text);
        }
    }
    if let Some(snap) = &outcome.snapshot_saved {
        println!("\nsnapshot disimpan: {}", snap.display());
    }
    println!(
        "\nmachine '{}' selesai: {} instr / {} cycle, halted={}",
        name, outcome.steps, outcome.cycles, outcome.halted
    );
}

fn fmt_ram(base: Option<u64>, size: Option<u64>) -> String {
    match (base, size) {
        (Some(b), Some(s)) => format!("0x{:x} ({} byte)", b, s),
        _ => "-".to_string(),
    }
}

/// DTB minimal untuk RISC-V64 Linux (header + node /memory).
/// Hanya cukup untuk mencoba boot; boot lengkap butuh OpenSBI + DTB penuh.
fn build_minimal_dtb_riscv64(ram_base: u64, ram_size: u64) -> Vec<u8> {
    // DTB for RISC-V Linux: /memory, /chosen, /cpus/cpu@0, /aliases
    let mut struct_section: Vec<u8> = Vec::new();
    let mut strings_section: Vec<u8> = Vec::new();
    let mut str_offsets: Vec<u32> = Vec::new();

    macro_rules! add_str {
        ($s:expr) => {{
            let s = $s;
            let off = strings_section.len() as u32;
            strings_section.extend_from_slice(s.as_bytes());
            strings_section.push(0);
            str_offsets.push(off);
            off
        }};
    }

    // ── /memory node ──
    struct_section.extend_from_slice(&0x82000001u32.to_be_bytes()); // FDT_BEGIN_NODE
    struct_section.extend_from_slice(b"memory\0");
    struct_section.extend_from_slice(&[0u8; 3]); // align to 4
                                                 // device_type = "memory"
    struct_section.extend_from_slice(&0x83000003u32.to_be_bytes()); // FDT_PROP
    struct_section.extend_from_slice(&4u32.to_be_bytes()); // len = 4
    struct_section.extend_from_slice(&add_str!("device_type").to_be_bytes()); // nameoff
    struct_section.extend_from_slice(b"reg\0");
    struct_section.extend_from_slice(&[0u8; 2]); // align
                                                 // reg = [base, size] (each 8 bytes, big-endian)
    struct_section.extend_from_slice(&0x83000003u32.to_be_bytes()); // FDT_PROP
    struct_section.extend_from_slice(&16u32.to_be_bytes()); // len = 16
    struct_section.extend_from_slice(&add_str!("reg").to_be_bytes()); // nameoff
    struct_section.extend_from_slice(&ram_base.to_be_bytes()); // base (8 bytes)
    struct_section.extend_from_slice(&ram_size.to_be_bytes()); // size (8 bytes)
                                                               // FDT_END_NODE
    struct_section.extend_from_slice(&0x84000000u32.to_be_bytes());

    // ── /chosen node ──
    struct_section.extend_from_slice(&0x82000001u32.to_be_bytes()); // FDT_BEGIN_NODE
    struct_section.extend_from_slice(b"chosen\0");
    struct_section.extend_from_slice(&[0u8; 3]); // align to 4
                                                 // bootargs = "console=hvc0 earlycon=sbi"
    struct_section.extend_from_slice(&0x83000003u32.to_be_bytes()); // FDT_PROP
    let bootargs = b"console=hvc0 earlycon=sbi\0";
    struct_section.extend_from_slice(&(bootargs.len() as u32).to_be_bytes()); // len
    struct_section.extend_from_slice(&add_str!("bootargs").to_be_bytes()); // nameoff
    struct_section.extend_from_slice(bootargs);
    struct_section.extend_from_slice(&[0u8; 3]); // align to 4
                                                 // FDT_END_NODE
    struct_section.extend_from_slice(&0x84000000u32.to_be_bytes());

    // ── /cpus node ──
    struct_section.extend_from_slice(&0x82000001u32.to_be_bytes()); // FDT_BEGIN_NODE
    struct_section.extend_from_slice(b"cpus\0");
    struct_section.extend_from_slice(&[0u8; 3]); // align to 4
                                                 // #address-cells = 1
    struct_section.extend_from_slice(&0x83000003u32.to_be_bytes()); // FDT_PROP
    struct_section.extend_from_slice(&4u32.to_be_bytes()); // len
    struct_section.extend_from_slice(&add_str!("#address-cells").to_be_bytes());
    struct_section.extend_from_slice(&1u32.to_be_bytes());
    // #size-cells = 0
    struct_section.extend_from_slice(&0x83000003u32.to_be_bytes()); // FDT_PROP
    struct_section.extend_from_slice(&4u32.to_be_bytes()); // len
    struct_section.extend_from_slice(&add_str!("#size-cells").to_be_bytes());
    struct_section.extend_from_slice(&0u32.to_be_bytes());
    // FDT_END_NODE
    struct_section.extend_from_slice(&0x84000000u32.to_be_bytes());

    // ── /cpus/cpu@0 node ──
    struct_section.extend_from_slice(&0x82000001u32.to_be_bytes()); // FDT_BEGIN_NODE
    struct_section.extend_from_slice(b"cpu@0\0");
    struct_section.extend_from_slice(&[0u8; 2]); // align to 4
                                                 // device_type = "cpu"
    struct_section.extend_from_slice(&0x83000003u32.to_be_bytes()); // FDT_PROP
    struct_section.extend_from_slice(&4u32.to_be_bytes()); // len
    struct_section.extend_from_slice(&add_str!("device_type").to_be_bytes());
    struct_section.extend_from_slice(b"cpu\0");
    struct_section.extend_from_slice(&[0u8; 3]); // align
                                                 // compatible = "riscv"
    struct_section.extend_from_slice(&0x83000003u32.to_be_bytes()); // FDT_PROP
    struct_section.extend_from_slice(&6u32.to_be_bytes()); // len
    struct_section.extend_from_slice(&add_str!("compatible").to_be_bytes());
    struct_section.extend_from_slice(b"riscv\0");
    struct_section.extend_from_slice(&[0u8; 2]); // align
                                                 // reg = <0>
    struct_section.extend_from_slice(&0x83000003u32.to_be_bytes()); // FDT_PROP
    struct_section.extend_from_slice(&4u32.to_be_bytes()); // len
    struct_section.extend_from_slice(&add_str!("reg").to_be_bytes());
    struct_section.extend_from_slice(&0u32.to_be_bytes());
    // FDT_END_NODE
    struct_section.extend_from_slice(&0x84000000u32.to_be_bytes());

    // ── FDT_END ──
    struct_section.extend_from_slice(&0x9d000021u32.to_be_bytes()); // FDT_END

    // ── strings section ──
    // FDT string table starts right after struct section

    let struct_size = struct_section.len();
    let strings_size = strings_section.len();

    let mut header: Vec<u8> = Vec::new();
    header.extend_from_slice(&0xd00dfeedu32.to_be_bytes()); // magic
    header.extend_from_slice(&17u32.to_be_bytes()); // version
    header.extend_from_slice(&(32 + struct_size + strings_size).to_be_bytes()); // totalsize
    header.extend_from_slice(&((32 + struct_size).to_be_bytes())); // off_dt_struct
    header.extend_from_slice(&((32 + struct_size).to_be_bytes())); // off_dt_strings
    header.extend_from_slice(&0u32.to_be_bytes()); // off_mem_rsvmap (none)
    header.extend_from_slice(&((32 + struct_size + strings_size).to_be_bytes())); // off_end
    header.extend_from_slice(&0u32.to_be_bytes()); // version
    header.extend_from_slice(&32u32.to_be_bytes()); // last_comp_version
    header.extend_from_slice(&32u32.to_be_bytes()); // boot_cpuid_phys
    header.extend_from_slice(&0u32.to_be_bytes()); // size_dt_strings
    header.extend_from_slice(&(struct_size as u32).to_be_bytes()); // size_dt_struct

    let mut d = header;
    d.extend_from_slice(&struct_section);
    d.extend_from_slice(&strings_section);
    d
}
