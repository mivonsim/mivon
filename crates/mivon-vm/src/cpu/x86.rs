//! X86Cpu — interpreter x86 real-mode (16-bit + prefix `66`/`67` + segment
//! override) untuk boot chain BIOS: MBR / ISOLINUX hybrid / GRUB boot.img —
//! EMULATOR.md §21 R6 (mesin x86-64; tahap awal = real-mode boot).
//!
//! Target konkret: `ubuntu-26.04.1-desktop-amd64.iso`.
//! Rantai boot (dianalisis dari ISO, 2026-08-16):
//!   MBR LBA 0 (ISOLINUX hybrid, `eb 63`, INT 13h AH=02) →
//!   El Torito boot catalog LBA 666 → boot image LBA 667 (GRUB boot.img,
//!   `call next`, INT 13h AH=42 extended read, INT 10h AH=0E, `ea` far jump
//!   ke protected mode) → GRUB stage 2 → kernel.
//!
//! Subset instruksi: core 8086 (mov/push/pop/jcc/call/ret/int/lodsb/stosb/
//! movs/test/cmp/add/or/and/sub/xor/shift/lea/cbw/cwd/in/out/hlt) + prefix
//! operand-size 66 (reg 32-bit) + segment override + rep. INT di-dispatch ke
//! BIOS stub (INT 13h disk, INT 10h teletype, INT 16h keyboard, INT 1Ah time).

use super::{CpuCore, CpuFault, CpuStep, Isa};
use crate::mem::MemoryPort;
use crate::pic::{Pic8259, PIC1_CMD, PIC1_DATA, PIC2_CMD, PIC2_DATA};
use crate::pit::{Pit8254, PIT_CH0, PIT_CH1, PIT_CH2, PIT_CMD};
use crate::serial::{Serial16550, COM1_BASE, UART_REGS};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::io::Write;
use std::sync::OnceLock;

/// Window write-trace memori (debug): `MIVON_X86_WTRACE=addr:len` —
/// print setiap tulis CPU ke rentang itu (step/pc/addr/val). Berguna utk
/// menemukan instruksi yang merusak stack frame (mis. epilogue biosdisk).
static WTRACE: OnceLock<Option<(u64, u64)>> = OnceLock::new();
fn w_trace_window() -> Option<(u64, u64)> {
    *WTRACE.get_or_init(|| {
        std::env::var("MIVON_X86_WTRACE").ok().and_then(|s| {
            // Dukung bentuk hex "0x..." maupun desimal.
            let parse = |x: &str| u64::from_str_radix(x.trim_start_matches("0x"), 16).ok();
            let mut it = s.split(':');
            let a = parse(it.next()?)?;
            let l = parse(it.next()?).unwrap_or(16);
            Some((a, l))
        })
    })
}

/// Flag FLAGS (bit positions real mode).
pub const FLAG_CF: u16 = 1 << 0;
pub const FLAG_PF: u16 = 1 << 2;
pub const FLAG_AF: u16 = 1 << 4;
pub const FLAG_ZF: u16 = 1 << 6;
pub const FLAG_SF: u16 = 1 << 7;
pub const FLAG_TF: u16 = 1 << 8;
pub const FLAG_IF: u16 = 1 << 9;
pub const FLAG_DF: u16 = 1 << 10;
pub const FLAG_OF: u16 = 1 << 11;

/// Backend disk untuk INT 13h (ISO mentah / image).
pub trait X86Disk {
    /// Baca `count` sektor (512-byte unit, HDD) mulai `lba`.
    fn read(&mut self, lba: u64, count: u16, buf: &mut [u8]) -> Result<(), String>;
    fn total_sectors(&self) -> u64;
    /// Baca byte mentah mulai offset byte file (dipakai CD 2048-byte sector:
    /// INT 13h AH=42/AH=4B dengan drive CD → LBA dalam blok 2048).
    fn read_bytes(&mut self, offset: u64, buf: &mut [u8]) -> Result<(), String>;
}

/// Alamat VGA text mode buffer (real mode linear / low memory).
pub const VGA_TEXT_ADDR: u64 = 0xB8000;
/// Ukuran buffer VGA text mode yang di-mirror (16 KB, text mode 4 KB + slack).
pub const VGA_TEXT_SIZE: usize = 0x4000;

/// Versi blob snapshot CPU x86 (`CpuCore::snapshot`) — bump bila layout
/// field berubah.
const X86_SNAPSHOT_VER: u8 = 6;

/// Interpreter x86 real-mode. Register internal 64-bit (16/32-bit view sesuai
/// prefix 66). Memori dipinjam dari pemanggil via `MemoryPort`.
pub struct X86Cpu {
    /// 16 register umum 64-bit: RAX..R15. x86 klasik lihat low 32/16/8 bit
    /// (AL..BL = gpr[0..3], AH..BH = high byte gpr[0..3]). REX.B membuka
    /// indeks 8..15 (R8..R15) dalam long mode.
    pub gpr: [u64; 16],
    /// Segmen (16-bit).
    pub cs: u16,
    pub ds: u16,
    pub es: u16,
    pub ss: u16,
    pub fs: u16,
    pub gs: u16,
    /// IP/EIP (offset dalam CS; 32-bit di protected mode).
    pub ip: u32,
    /// FLAGS (bit real mode).
    pub flags: u16,
    /// Disk backend (INT 13h). None → INT 13h gagal (CF set).
    pub disk: Option<Box<dyn X86Disk>>,
    /// Console output (INT 10h AH=0E teletype).
    pub out: Vec<u8>,
    /// UART 16550 COM1 (I/O port 0x3F8..=0x3FF) — console serial host.
    pub uart: Serial16550,
    /// Output console (UART + BIOS INT 10h/21h) langsung ke stdout.
    pub serial_stdio: bool,
    /// Sudah pernah gagal menulis console ke stdout (hindari spam).
    console_write_failed: bool,
    /// CPU berhenti (hlt / INT tak dikenal) → Machine berhenti.
    pub halted: bool,
    pub halt_reason: String,
    /// Jumlah instruksi dieksekusi.
    pub steps: u64,
    /// Geometri CHS dari INT 13h AH=08 (dipakai konversi CHS→LBA AH=02).
    pub drive_spt: u16,
    pub drive_heads: u16,
    /// GDT (lgdt) — base/limit untuk transisi real → protected.
    pub gdt_base: u32,
    pub gdt_limit: u16,
    /// IDT (lidt) — base/limit tabel interrupt protected mode.
    pub idt_base: u32,
    pub idt_limit: u16,
    /// PIC 8259 master+slave (port 0x20/0x21, 0xA0/0xA1).
    pub pic: Pic8259,
    /// PIT 8254 (port 0x40..=0x43) — sumber IRQ0.
    pub pit: Pit8254,
    /// Alamat linear page fault terakhir (CR2), transien (tidak di-snapshot).
    pf_addr: Cell<Option<u64>>,
    /// Error code #PF terakhir (bit0 P, bit1 W/R), transien.
    pf_err: Cell<u32>,
    /// MSR yang ditulis guest (EFER/STAR/LSTAR/…). Nilai 64-bit.
    pub msr: BTreeMap<u32, u64>,
    /// Byte GDT di-cache saat lgdt (dipakai gdt_seg_base).
    pub gdt_cache: Vec<u8>,
    /// CR0..CR7 (bit 0 CR0 = PE). 64-bit agar CR3/CR2 long mode tidak
    /// terpotong di 4 GB.
    pub cr: [u64; 8],
    /// True setelah far jump protected-mode (mode 32-bit aktif).
    pub pmode: bool,
    /// CS adalah code segment 64-bit (long mode). Di-set setelah far jump
    /// bila long mode aktif (EFER.LME + CR4.PAE + CR0.PG). Saat cs64, default
    /// operand-size = 64 dan register R8..R15 terbuka lewat REX.
    pub cs64: bool,
    /// Prefix REX terakhir yang ditangkap (bit: W=8,R=4,X=2,B=1). Direset tiap
    /// instruksi di exec_loop; hanya berlaku untuk instruksi yang langsung
    /// mengikuti prefix REX.
    pub rex: u8,
    /// Mirror VGA text buffer (0xB8000+) — setiap sel 2 byte (char+attr).
    /// Diisi oleh write8/16/32 saat alamat masuk region VGA. Dipakai console
    /// pasca-pmode (GRUB/kernel menulis langsung ke VRAM, bukan via INT 10h).
    pub vga: [u8; VGA_TEXT_SIZE],
    /// Nomor drive CD (El Torito no-emul, biasanya 0xE0). INT 13h AH=42 yang
    /// memakai drive ini dibaca dalam blok 2048-byte (CD), bukan 512 (HDD).
    /// None → tidak ada CD; AH=4B AL=01 melaporkan "drive tak ada".
    pub cd_drive: Option<u8>,
    /// Prefetch cache instruksi: 16 byte sejak `pf_base`/`pf_cs`. Mengurangi
    /// access memory-per-byte saat fetch (hot path profil gdb). Di-invalidasi
    /// tiap lompatan.
    pf_valid: bool,
    pf_cs: u16,
    pf_base: u32,
    pf_len: usize,
    pf_data: [u8; 16],
}

impl X86Cpu {
    pub fn new() -> Self {
        Self {
            gpr: [0; 16],
            cs: 0,
            ds: 0,
            es: 0,
            ss: 0,
            fs: 0,
            gs: 0,
            ip: 0,
            flags: FLAG_IF, // IF aktif default
            disk: None,
            out: Vec::new(),
            uart: Serial16550::new(),
            serial_stdio: false,
            console_write_failed: false,
            halted: false,
            halt_reason: String::new(),
            steps: 0,
            drive_spt: 18,
            drive_heads: 2,
            gdt_base: 0,
            gdt_limit: 0,
            idt_base: 0,
            idt_limit: 0,
            pic: Pic8259::new(),
            pit: Pit8254::new(),
            pf_addr: Cell::new(None),
            pf_err: Cell::new(0),
            msr: BTreeMap::new(),
            gdt_cache: Vec::new(),
            cr: [0; 8],
            pmode: false,
            cs64: false,
            rex: 0,
            vga: [0; VGA_TEXT_SIZE],
            cd_drive: None,
            pf_valid: false,
            pf_cs: 0,
            pf_base: 0,
            pf_len: 0,
            pf_data: [0; 16],
        }
    }

    /// Aktifkan output serial live ke stdout (`mivon emu --serial stdio`).
    pub fn set_serial_stdio(&mut self, on: bool) {
        self.serial_stdio = on;
        self.uart.set_stdio(on);
    }

    /// Tulis satu byte console BIOS ke buffer + (opsional) stdout live.
    fn console_emit(&mut self, byte: u8) {
        self.out.push(byte);
        if self.serial_stdio {
            let mut stdout = std::io::stdout().lock();
            if let Err(e) = stdout.write_all(&[byte]).and_then(|()| stdout.flush()) {
                if !self.console_write_failed {
                    self.console_write_failed = true;
                    eprintln!("[serial] gagal menulis console stdout: {}", e);
                }
            }
        }
    }

    /// Baca I/O port: UART COM1, PIC 8259, PIT 8254; port lain → 0.
    fn port_in(&mut self, port: u16, width: u8) -> u64 {
        let _ = width;
        if (COM1_BASE..COM1_BASE + UART_REGS).contains(&port) {
            return self.uart.read(port - COM1_BASE, width);
        }
        match port {
            PIC1_CMD => self.pic.read_cmd(true) as u64,
            PIC1_DATA => self.pic.read_data(true) as u64,
            PIC2_CMD => self.pic.read_cmd(false) as u64,
            PIC2_DATA => self.pic.read_data(false) as u64,
            PIT_CH0 => self.pit.read_data(0) as u64,
            PIT_CH1 => self.pit.read_data(1) as u64,
            PIT_CH2 => self.pit.read_data(2) as u64,
            _ => 0,
        }
    }

    /// Tulis I/O port: UART COM1, PIC 8259, PIT 8254; port lain diabaikan.
    fn port_out(&mut self, port: u16, width: u8, value: u64) {
        if (COM1_BASE..COM1_BASE + UART_REGS).contains(&port) {
            self.uart.write(port - COM1_BASE, width, value);
            return;
        }
        let b = value as u8;
        match port {
            PIC1_CMD => self.pic.write_cmd(true, b),
            PIC1_DATA => self.pic.write_data(true, b),
            PIC2_CMD => self.pic.write_cmd(false, b),
            PIC2_DATA => self.pic.write_data(false, b),
            PIT_CH0..=PIT_CH2 => self.pit.write_data((port - PIT_CH0) as u8, b),
            PIT_CMD => self.pit.write_cmd(b),
            _ => {}
        }
    }

    /// Ambil teks VGA (80x25) dari buffer mirror — cell = char@off, attr@off+1.
    /// Baris 80 kolom; atribut dibuang; baris kosong di-skip.
    pub fn vga_text(&self) -> String {
        let mut s = String::new();
        for row in 0..25 {
            let base = row * 80 * 2;
            let mut line = String::new();
            for col in 0..80 {
                let ch = self.vga[base + col * 2];
                line.push(if (32..=126).contains(&ch) {
                    ch as char
                } else {
                    ' '
                });
            }
            let trimmed = line.trim_end();
            if !trimmed.is_empty() {
                s.push_str(trimmed);
                s.push('\n');
            }
        }
        s
    }

    // ── Akses register 8-bit.
    // Indeks 0-3: AL,CL,DL,BL = low byte gpr[0..3].
    // Indeks 4-7: AH,CH,DH,BH = high byte gpr[0..3].
    // Indeks 8-15: R8B..R15B = low byte gpr[8..15] (REX.B).
    #[inline]
    pub fn r8(&self, i: usize) -> u8 {
        if i < 4 {
            (self.gpr[i] & 0xff) as u8
        } else if i < 8 {
            ((self.gpr[i - 4] >> 8) & 0xff) as u8
        } else {
            (self.gpr[i] & 0xff) as u8
        }
    }
    #[inline]
    pub fn r8h(&self, i: usize) -> u8 {
        self.r8(i + 4)
    }
    #[inline]
    pub fn r8_set(&mut self, i: usize, v: u8) {
        if i < 4 {
            self.gpr[i] = (self.gpr[i] & !0xff) | v as u64;
        } else if i < 8 {
            self.gpr[i - 4] = (self.gpr[i - 4] & !0xff00) | ((v as u64) << 8);
        } else {
            self.gpr[i] = (self.gpr[i] & !0xff) | v as u64;
        }
    }
    #[inline]
    pub fn r8h_set(&mut self, i: usize, v: u8) {
        self.r8_set(i + 4, v);
    }
    #[inline]
    pub fn r16(&self, i: usize) -> u16 {
        (self.gpr[i] & 0xffff) as u16
    }
    #[inline]
    pub fn r16_set(&mut self, i: usize, v: u16) {
        self.gpr[i] = (self.gpr[i] & !0xffff) | v as u64;
    }
    #[inline]
    pub fn r32(&self, i: usize) -> u32 {
        self.gpr[i] as u32
    }
    #[inline]
    pub fn r32_set(&mut self, i: usize, v: u32) {
        self.gpr[i] = (self.gpr[i] & !0xffff_ffff) | v as u64;
    }
    /// Akses register 64-bit penuh (REX.W + indeks 0-15).
    #[inline]
    pub fn r64(&self, i: usize) -> u64 {
        self.gpr[i]
    }
    #[inline]
    pub fn r64_set(&mut self, i: usize, v: u64) {
        self.gpr[i] = v;
    }

    /// Register indeks dengan koreksi REX.R (reg field, bit 2 → +8).
    #[inline]
    fn rex_reg(&self, r: usize) -> usize {
        r + if self.rex & 0x4 != 0 { 8 } else { 0 }
    }
    /// Register indeks dengan koreksi REX.B (rm field / base, bit 0 → +8).
    #[inline]
    fn rex_rm(&self, rm: usize) -> usize {
        rm + if self.rex & 0x1 != 0 { 8 } else { 0 }
    }

    // ── Akses register khusus (SP=4, CX=1, SI=6, DI=7) ──
    #[inline]
    pub fn sp(&self) -> u16 {
        self.r16(4)
    }
    #[inline]
    pub fn sp_set(&mut self, v: u16) {
        self.r16_set(4, v);
    }
    #[inline]
    pub fn cx(&self) -> u16 {
        self.r16(1)
    }
    #[inline]
    pub fn cx_set(&mut self, v: u16) {
        self.r16_set(1, v);
    }
    #[inline]
    pub fn si(&self) -> u16 {
        self.r16(6)
    }
    #[inline]
    pub fn si_set(&mut self, v: u16) {
        self.r16_set(6, v);
    }
    #[inline]
    pub fn di(&self) -> u16 {
        self.r16(7)
    }
    #[inline]
    pub fn di_set(&mut self, v: u16) {
        self.r16_set(7, v);
    }
    /// DL (low byte DX) — nomor drive BIOS.
    #[inline]
    pub fn dl(&self) -> u8 {
        self.r8(2)
    }
    #[inline]
    pub fn dl_set(&mut self, v: u8) {
        self.r8_set(2, v);
    }

    // ── FLAGS ──
    #[inline]
    fn set_flag(&mut self, bit: u16, v: bool) {
        if v {
            self.flags |= bit;
        } else {
            self.flags &= !bit;
        }
    }
    #[inline]
    fn flag(&self, bit: u16) -> bool {
        self.flags & bit != 0
    }
    #[inline]
    pub fn cf(&self) -> bool {
        self.flag(FLAG_CF)
    }

    /// Set flag aritmatika/logika untuk hasil 16-bit.
    #[allow(dead_code)]
    fn set_arith16(&mut self, result: u16, carry: bool, overflow: bool, input: u16, operand: u16) {
        self.r16_set(0, result); // GPR[0]=AX dipakai sementara oleh pemanggil
        let _ = (input, operand);
        self.set_flag(FLAG_CF, carry);
        self.set_flag(FLAG_OF, overflow);
        self.set_flag(FLAG_ZF, result == 0);
        self.set_flag(FLAG_SF, result & 0x8000 != 0);
        self.set_flag(FLAG_PF, (result as u8).count_ones().is_multiple_of(2));
    }

    /// Set flag hasil logika (CF/OF di-clear) 16-bit.
    #[allow(dead_code)]
    fn set_logic16(&mut self, result: u16) {
        self.set_flag(FLAG_CF, false);
        self.set_flag(FLAG_OF, false);
        self.set_flag(FLAG_ZF, result == 0);
        self.set_flag(FLAG_SF, result & 0x8000 != 0);
        self.set_flag(FLAG_PF, (result as u8).count_ones().is_multiple_of(2));
    }

    /// Set flag aritmatika 32-bit (prefix 66).
    #[allow(dead_code)]
    fn set_arith32(&mut self, result: u32, carry: bool, overflow: bool) {
        self.set_flag(FLAG_CF, carry);
        self.set_flag(FLAG_OF, overflow);
        self.set_flag(FLAG_ZF, result == 0);
        self.set_flag(FLAG_SF, result & 0x8000_0000 != 0);
        self.set_flag(FLAG_PF, (result as u8).count_ones().is_multiple_of(2));
    }

    // ── Memori real-mode ──
    /// Alamat linear: real mode = seg<<4 + offset (wrap 1MB, tanpa A20);
    /// protected mode = base GDT[selector] + offset (wrap 4GB).
    #[inline]
    fn lin(&self, seg: u16, off: u32) -> u64 {
        if self.pmode {
            let base = self.gdt_seg_base(seg);
            (base as u64 + off as u64) & 0xffff_ffff
        } else {
            (((seg as u64) << 4) + (off as u64)) & 0xf_ffff
        }
    }

    /// Base segmen dari GDT untuk sebuah selector (protected mode).
    /// Hanya dukungan GDT (TI=0, RPL dibuang). Di luar limit → 0.
    fn gdt_seg_base(&self, sel: u16) -> u32 {
        let idx = (sel >> 3) as usize;
        let off = idx * 8;
        if off + 7 >= self.gdt_cache.len() {
            return 0;
        }
        let g = &self.gdt_cache[off..off + 8];
        // base: byte 2-3 (bit 0-15), byte 4 (bit 16-23), byte 7 (bit 24-31)
        (g[2] as u32) | ((g[3] as u32) << 8) | ((g[4] as u32) << 16) | ((g[7] as u32) << 24)
    }

    /// Paging aktif? (protected mode + CR0.PG)
    #[inline]
    fn paging_enabled(&self) -> bool {
        self.pmode && self.cr[0] & 0x8000_0000 != 0
    }

    /// Long mode aktif? CR0.PG + CR4.PAE + EFER.LME.
    #[inline]
    fn long_mode_active(&self) -> bool {
        self.paging_enabled()
            && self.cr[4] & 0x20 != 0
            && self
                .msr
                .get(&0xC000_0080)
                .is_some_and(|v| v & (1 << 8) != 0)
    }

    fn page_fault(&self, la: u64, write: bool, present: bool) -> CpuFault {
        self.pf_addr.set(Some(la));
        // Error code #PF: bit0 P (1=protection, 0=not-present), bit1 W/R.
        self.pf_err.set((present as u32) | ((write as u32) << 1));
        self.fault(format!(
            "page fault @0x{:x}{}",
            la,
            if write { " (write)" } else { "" }
        ))
    }

    /// Translasi linear → fisik. Pilih PAE (CR4.PAE) atau 32-bit klasik.
    /// Page table dibaca dari memori fisik langsung (tidak ditranslasi).
    #[inline]
    fn translate(&self, la: u64, write: bool, mem: &dyn MemoryPort) -> Result<u64, CpuFault> {
        if !self.paging_enabled() {
            return Ok(la);
        }
        if self.long_mode_active() {
            return self.translate_long(la, write, mem);
        }
        if self.cr[4] & 0x20 != 0 {
            return self.translate_pae(la, write, mem);
        }
        let la32 = la as u32;
        let pd = self.cr[3] & 0xFFFF_F000;
        let pde_a = pd + (((la32 >> 22) & 0x3FF) as u64) * 4;
        let pde = mem
            .read(pde_a, 4)
            .map_err(|e| self.fault(format!("paging PDE 0x{pde_a:x}: {e}")))?
            as u32;
        if pde & 1 == 0 {
            return Err(self.page_fault(la, write, false));
        }
        if pde & 0x80 != 0 {
            // 4 MB page (PDE.PS=1) — WP juga berlaku di sini.
            if write && self.cr[0] & 0x1_0000 != 0 && pde & 0x02 == 0 {
                return Err(self.page_fault(la, write, true));
            }
            return Ok((pde & 0xFFC0_0000) as u64 + (la32 & 0x003F_FFFF) as u64);
        }
        let pt = (pde & 0xFFFF_F000) as u64;
        let pte_a = pt + (((la32 >> 12) & 0x3FF) as u64) * 4;
        let pte = mem
            .read(pte_a, 4)
            .map_err(|e| self.fault(format!("paging PTE 0x{pte_a:x}: {e}")))?
            as u32;
        if pte & 1 == 0 {
            return Err(self.page_fault(la, write, false));
        }
        if write && self.cr[0] & 0x1_0000 != 0 && (pde & 0x02 == 0 || pte & 0x02 == 0) {
            return Err(self.page_fault(la, write, true));
        }
        Ok((pte & 0xFFFF_F000) as u64 + (la32 & 0xFFF) as u64)
    }

    fn read_phys64(&self, mem: &dyn MemoryPort, addr: u64) -> Result<u64, CpuFault> {
        mem.read(addr, 8)
            .map_err(|e| self.fault(format!("paging read 0x{addr:x}: {e}")))
    }

    /// PAE 32-bit: PDPT (4 entri) → PD (512) → PT (512); 4 KB/2 MB/1 GB page.
    fn translate_pae(&self, la: u64, write: bool, mem: &dyn MemoryPort) -> Result<u64, CpuFault> {
        let la32 = la as u32 as u64;
        let pdpt = self.cr[3] & 0xFFFF_FFE0;
        let e0 = self.read_phys64(mem, pdpt + ((la32 >> 30) & 3) * 8)?;
        if e0 & 1 == 0 {
            return Err(self.page_fault(la, write, false));
        }
        if e0 & 0x80 != 0 {
            // PDPTE.PS reserved di PAE 32-bit (1 GB page hanya IA-32e).
            return Err(self.page_fault(la, write, true));
        }
        let pd = e0 & 0x000F_FFFF_FFFF_F000;
        let e1 = self.read_phys64(mem, pd + ((la32 >> 21) & 0x1FF) * 8)?;
        if e1 & 1 == 0 {
            return Err(self.page_fault(la, write, false));
        }
        if e1 & 0x80 != 0 {
            // 2 MB page.
            if write && self.cr[0] & 0x1_0000 != 0 && (e0 & 0x02 == 0 || e1 & 0x02 == 0) {
                return Err(self.page_fault(la, write, true));
            }
            return Ok((e1 & 0x000F_FFFF_FFE0_0000) + (la32 & 0x1F_FFFF));
        }
        let pt = e1 & 0x000F_FFFF_FFFF_F000;
        let e2 = self.read_phys64(mem, pt + ((la32 >> 12) & 0x1FF) * 8)?;
        if e2 & 1 == 0 {
            return Err(self.page_fault(la, write, false));
        }
        if write
            && self.cr[0] & 0x1_0000 != 0
            && e2 & 0x02 == 0
        {
            // PAE 4-KB page: write-protect ditentukan oleh leaf PTE (e2) saja.
            // PDPT (e0) / PD (e1) hanya pointer present — RW-nya tidak dipakai
            // untuk WP (bukan sebagaimana 32-bit klasik yang memeriksa PDE+PTE).
            return Err(self.page_fault(la, write, true));
        }
        Ok((e2 & 0x000F_FFFF_FFFF_F000) + (la32 & 0xFFF))
    }

    /// Long mode: PML4 → PDPT → PD → PT (4 level), 4 KB/2 MB/1 GB page.
    fn translate_long(&self, la: u64, write: bool, mem: &dyn MemoryPort) -> Result<u64, CpuFault> {
        // Canonical 48-bit: bit 63:48 harus sama dengan bit 47.
        let sign = (la >> 47) & 1;
        let upper = la >> 48;
        if (sign == 0 && upper != 0) || (sign == 1 && upper != 0xFFFF) {
            return Err(self.fault(format!("non-canonical 0x{la:x}")));
        }
        let pml4 = self.cr[3] & 0x000F_FFFF_FFFF_F000;
        let e0 = self.read_phys64(mem, pml4 + ((la >> 39) & 0x1FF) * 8)?;
        if e0 & 1 == 0 {
            return Err(self.page_fault(la, write, false));
        }
        if e0 & 0x80 != 0 {
            // PS reserved di PML4.
            return Err(self.page_fault(la, write, true));
        }
        let pdpt = e0 & 0x000F_FFFF_FFFF_F000;
        let e1 = self.read_phys64(mem, pdpt + ((la >> 30) & 0x1FF) * 8)?;
        if e1 & 1 == 0 {
            return Err(self.page_fault(la, write, false));
        }
        if e1 & 0x80 != 0 {
            // 1 GB page.
            if write && self.cr[0] & 0x1_0000 != 0 && (e0 & 0x02 == 0 || e1 & 0x02 == 0) {
                return Err(self.page_fault(la, write, true));
            }
            return Ok((e1 & 0x000F_FFFF_C000_0000) + (la & 0x3FFF_FFFF));
        }
        let pd = e1 & 0x000F_FFFF_FFFF_F000;
        let e2 = self.read_phys64(mem, pd + ((la >> 21) & 0x1FF) * 8)?;
        if e2 & 1 == 0 {
            return Err(self.page_fault(la, write, false));
        }
        if e2 & 0x80 != 0 {
            // 2 MB page.
            if write
                && self.cr[0] & 0x1_0000 != 0
                && (e0 & 0x02 == 0 || e1 & 0x02 == 0 || e2 & 0x02 == 0)
            {
                return Err(self.page_fault(la, write, true));
            }
            return Ok((e2 & 0x000F_FFFF_FFE0_0000) + (la & 0x1F_FFFF));
        }
        let pt = e2 & 0x000F_FFFF_FFFF_F000;
        let e3 = self.read_phys64(mem, pt + ((la >> 12) & 0x1FF) * 8)?;
        if e3 & 1 == 0 {
            return Err(self.page_fault(la, write, false));
        }
        if write
            && self.cr[0] & 0x1_0000 != 0
            && (e0 & 0x02 == 0 || e1 & 0x02 == 0 || e2 & 0x02 == 0 || e3 & 0x02 == 0)
        {
            return Err(self.page_fault(la, write, true));
        }
        Ok((e3 & 0x000F_FFFF_FFFF_F000) + (la & 0xFFF))
    }

    fn read8(&self, mem: &mut dyn MemoryPort, seg: u16, off: u32) -> Result<u8, CpuFault> {
        let la = self.lin(seg, off);
        let a = self.translate(la, false, mem)?;
        mem.read(a, 1)
            .map(|v| v as u8)
            .map_err(|e| self.fault(format!("read8 0x{:x}: {}", a, e)))
    }
    fn read16(&self, mem: &mut dyn MemoryPort, seg: u16, off: u32) -> Result<u16, CpuFault> {
        let la = self.lin(seg, off);
        if self.paging_enabled() && (la & 0xFFF) + 2 > 0x1000 {
            let lo = self.read8(mem, seg, off)? as u16;
            let hi = self.read8(mem, seg, off.wrapping_add(1))? as u16;
            return Ok(lo | (hi << 8));
        }
        let a = self.translate(la, false, mem)?;
        let mut b = [0u8; 2];
        mem.read_exact(a, &mut b)
            .map_err(|e| self.fault(format!("read16 0x{:x}: {}", a, e)))?;
        Ok(u16::from_le_bytes(b))
    }
    fn read32(&self, mem: &mut dyn MemoryPort, seg: u16, off: u32) -> Result<u32, CpuFault> {
        let la = self.lin(seg, off);
        if self.paging_enabled() && (la & 0xFFF) + 4 > 0x1000 {
            let mut v = 0u32;
            for i in 0..4 {
                v |= (self.read8(mem, seg, off.wrapping_add(i))? as u32) << (8 * i);
            }
            return Ok(v);
        }
        let a = self.translate(la, false, mem)?;
        let mut b = [0u8; 4];
        mem.read_exact(a, &mut b)
            .map_err(|e| self.fault(format!("read32 0x{:x}: {}", a, e)))?;
        Ok(u32::from_le_bytes(b))
    }
    fn write8(
        &mut self,
        mem: &mut dyn MemoryPort,
        seg: u16,
        off: u32,
        v: u8,
    ) -> Result<(), CpuFault> {
        let la = self.lin(seg, off);
        if let Some((wa, wl)) = w_trace_window() {
            if la >= wa && la < wa + wl {
                eprintln!(
                    "WTRACE8 step={} pc=0x{:x} addr=0x{:x} val=0x{:02x}",
                    self.steps,
                    self.pc(),
                    la,
                    v
                );
            }
        }
        let a = self.translate(la, true, mem)?;
        if (VGA_TEXT_ADDR..VGA_TEXT_ADDR + VGA_TEXT_SIZE as u64).contains(&a) {
            self.vga[(a - VGA_TEXT_ADDR) as usize] = v;
        }
        mem.write(a, 1, v as u64)
            .map_err(|e| self.fault(format!("write8 0x{:x}: {}", a, e)))
    }
    fn write16(
        &mut self,
        mem: &mut dyn MemoryPort,
        seg: u16,
        off: u32,
        v: u16,
    ) -> Result<(), CpuFault> {
        let la = self.lin(seg, off);
        if self.paging_enabled() && (la & 0xFFF) + 2 > 0x1000 {
            self.write8(mem, seg, off, (v & 0xff) as u8)?;
            self.write8(mem, seg, off.wrapping_add(1), (v >> 8) as u8)?;
            return Ok(());
        }
        if let Some((wa, wl)) = w_trace_window() {
            if la >= wa && la < wa + wl {
                eprintln!(
                    "WTRACE16 step={} pc=0x{:x} addr=0x{:x} val=0x{:04x}",
                    self.steps,
                    self.pc(),
                    la,
                    v
                );
            }
        }
        let a = self.translate(la, true, mem)?;
        if (VGA_TEXT_ADDR..VGA_TEXT_ADDR + VGA_TEXT_SIZE as u64).contains(&a) {
            let o = (a - VGA_TEXT_ADDR) as usize;
            if o + 1 < VGA_TEXT_SIZE {
                self.vga[o] = (v & 0xff) as u8;
                self.vga[o + 1] = (v >> 8) as u8;
            }
        }
        mem.write_exact(a, &v.to_le_bytes())
            .map_err(|e| self.fault(format!("write16 0x{:x}: {}", a, e)))
    }
    fn write32(
        &mut self,
        mem: &mut dyn MemoryPort,
        seg: u16,
        off: u32,
        v: u32,
    ) -> Result<(), CpuFault> {
        let la = self.lin(seg, off);
        if self.paging_enabled() && (la & 0xFFF) + 4 > 0x1000 {
            for i in 0..4 {
                self.write8(mem, seg, off.wrapping_add(i), ((v >> (8 * i)) & 0xff) as u8)?;
            }
            return Ok(());
        }
        if let Some((wa, wl)) = w_trace_window() {
            if la >= wa && la < wa + wl {
                eprintln!(
                    "WTRACE32 step={} pc=0x{:x} addr=0x{:x} val=0x{:08x}",
                    self.steps,
                    self.pc(),
                    la,
                    v
                );
            }
        }
        let a = self.translate(la, true, mem)?;
        if (VGA_TEXT_ADDR..VGA_TEXT_ADDR + VGA_TEXT_SIZE as u64).contains(&a) {
            let o = (a - VGA_TEXT_ADDR) as usize;
            for i in 0..4 {
                let idx = o + i;
                if idx < VGA_TEXT_SIZE {
                    self.vga[idx] = ((v >> (8 * i)) & 0xff) as u8;
                }
            }
        }
        mem.write_exact(a, &v.to_le_bytes())
            .map_err(|e| self.fault(format!("write32 0x{:x}: {}", a, e)))
    }

    fn fetch8(&mut self, mem: &mut dyn MemoryPort) -> Result<u8, CpuFault> {
        // Paging: prefetch 16 byte bisa melewati batas page / mapping berbeda.
        // Baca per byte lewat translasi (lebih lambat, tapi benar).
        if self.paging_enabled() {
            let b = self.read8(mem, self.cs, self.ip)?;
            self.ip = self.ip.wrapping_add(1);
            return Ok(b);
        }
        // Prefetch cache: reload 16 byte bila lompatan / di luar buffer.
        if !self.pf_valid
            || self.pf_cs != self.cs
            || !(self.ip >= self.pf_base && self.ip < self.pf_base + self.pf_len as u32)
        {
            let a = self.lin(self.cs, self.ip);
            if (0xbdc0..=0xbe30).contains(&a) && std::env::var("MIVON_X86_TRACE").is_ok() {
                eprintln!(
                    "FETCH @0x{a:x} ip={} cs=0x{:x} pmode={}",
                    self.ip, self.cs, self.pmode
                );
            }
            // Jangan baca melewati batas offset 16-bit (real mode).
            let cap = if self.pmode {
                16
            } else {
                (0x10000 - (self.ip as usize & 0xffff)).min(16)
            };
            let got = match mem.read_exact(a, &mut self.pf_data[..cap]) {
                Ok(()) => cap,
                Err(_) => {
                    // Region terpotong / keluar peta: baca 1 byte saja.
                    let b = mem
                        .read(a, 1)
                        .map_err(|e| self.fault(format!("fetch @0x{a:x}: {}", e)))?
                        as u8;
                    self.pf_valid = true;
                    self.pf_cs = self.cs;
                    self.pf_base = self.ip;
                    self.pf_len = 1;
                    self.pf_data[0] = b;
                    let r = b;
                    self.ip = self.ip.wrapping_add(1);
                    return Ok(r);
                }
            };
            self.pf_valid = true;
            self.pf_cs = self.cs;
            self.pf_base = self.ip;
            self.pf_len = got;
        }
        let idx = (self.ip - self.pf_base) as usize;
        let b = self.pf_data[idx];
        self.ip = self.ip.wrapping_add(1);
        Ok(b)
    }
    fn fetch16(&mut self, mem: &mut dyn MemoryPort) -> Result<u16, CpuFault> {
        let lo = self.fetch8(mem)? as u16;
        let hi = self.fetch8(mem)? as u16;
        Ok(lo | (hi << 8))
    }
    fn fetch32(&mut self, mem: &mut dyn MemoryPort) -> Result<u32, CpuFault> {
        let b0 = self.fetch8(mem)? as u32;
        let b1 = self.fetch8(mem)? as u32;
        let b2 = self.fetch8(mem)? as u32;
        let b3 = self.fetch8(mem)? as u32;
        Ok(b0 | (b1 << 8) | (b2 << 16) | (b3 << 24))
    }
    fn fetch64(&mut self, mem: &mut dyn MemoryPort) -> Result<u64, CpuFault> {
        let lo = self.fetch32(mem)? as u64;
        let hi = self.fetch32(mem)? as u64;
        Ok(lo | (hi << 32))
    }

    fn fault(&self, reason: String) -> CpuFault {
        CpuFault {
            pc: self.pc(),
            reason,
        }
    }

    /// Baca 8 byte dari alamat linier (seg:off) — untuk operand memori 64-bit
    /// (REX.W) di long mode.
    fn read64(&self, mem: &mut dyn MemoryPort, seg: u16, off: u32) -> Result<u64, CpuFault> {
        let a = self.translate(self.lin(seg, off), false, mem)?;
        mem.read(a, 8)
            .map(|v| v)
            .map_err(|e| self.fault(format!("read64 0x{:x}: {}", a, e)))
    }
    /// Tulis 8 byte ke alamat linier (seg:off).
    fn write64(
        &mut self,
        mem: &mut dyn MemoryPort,
        seg: u16,
        off: u32,
        val: u64,
    ) -> Result<(), CpuFault> {
        let a = self.translate(self.lin(seg, off), true, mem)?;
        mem.write(a, 8, val)
            .map_err(|e| self.fault(format!("write64 0x{:x}: {}", a, e)))
    }

    /// Push/pop stack. Real mode: SP 16-bit (wrap 64K); protected mode:
    /// ESP 32-bit penuh. BUG FIX: sebelumnya push32/pop32 memakai sp() (view
    /// 16-bit) → di pmode dgn ESP > 64K (mis. 0x7fff0 GRUB) ret/stack salah.
    fn push16(&mut self, mem: &mut dyn MemoryPort, v: u16) -> Result<(), CpuFault> {
        if self.pmode {
            self.gpr[4] = self.gpr[4].wrapping_sub(2);
            self.write16(mem, self.ss, self.gpr[4] as u32, v)
        } else {
            let sp = (self.gpr[4] as u16).wrapping_sub(2);
            self.gpr[4] = sp as u64;
            self.write16(mem, self.ss, sp as u32, v)
        }
    }
    fn pop16(&mut self, mem: &mut dyn MemoryPort) -> Result<u16, CpuFault> {
        if self.pmode {
            let v = self.read16(mem, self.ss, self.gpr[4] as u32)?;
            self.gpr[4] = self.gpr[4].wrapping_add(2);
            Ok(v)
        } else {
            let sp = self.gpr[4] as u16;
            let v = self.read16(mem, self.ss, sp as u32)?;
            self.gpr[4] = sp.wrapping_add(2) as u64;
            Ok(v)
        }
    }
    fn push32(&mut self, mem: &mut dyn MemoryPort, v: u32) -> Result<(), CpuFault> {
        if self.pmode {
            self.gpr[4] = self.gpr[4].wrapping_sub(4);
            self.write32(mem, self.ss, self.gpr[4] as u32, v)
        } else {
            let sp = (self.gpr[4] as u16).wrapping_sub(4);
            self.gpr[4] = sp as u64;
            self.write32(mem, self.ss, sp as u32, v)
        }
    }
    fn pop32(&mut self, mem: &mut dyn MemoryPort) -> Result<u32, CpuFault> {
        if self.pmode {
            let v = self.read32(mem, self.ss, self.gpr[4] as u32)?;
            self.gpr[4] = self.gpr[4].wrapping_add(4);
            Ok(v)
        } else {
            let sp = self.gpr[4] as u16;
            let v = self.read32(mem, self.ss, sp as u32)?;
            self.gpr[4] = sp.wrapping_add(4) as u64;
            Ok(v)
        }
    }

    /// Push/pop 64-bit (long mode). RSP 64-bit (tidak wrap 64K).
    fn push64(&mut self, mem: &mut dyn MemoryPort, v: u64) -> Result<(), CpuFault> {
        self.gpr[4] = self.gpr[4].wrapping_sub(8);
        self.write64(mem, self.ss, self.gpr[4] as u32, v)
    }
    fn pop64(&mut self, mem: &mut dyn MemoryPort) -> Result<u64, CpuFault> {
        let v = self.read64(mem, self.ss, self.gpr[4] as u32)?;
        self.gpr[4] = self.gpr[4].wrapping_add(8);
        Ok(v)
    }

    /// Hentikan CPU (hlt / INT tak dikenal / jmp ke protected mode).
    fn halt(&mut self, reason: &str) {
        self.halted = true;
        self.halt_reason = reason.to_string();
    }
}

impl Default for X86Cpu {
    fn default() -> Self {
        Self::new()
    }
}

/// ModRM: mod(2) reg(3) rm(3).
#[derive(Debug, Clone, Copy)]
struct ModRm {
    m: u8,
    r: u8,
    rm: u8,
}

/// Alamat efektif 16-bit (real mode).
struct Ea {
    /// Alamat linear 20-bit.
    #[allow(dead_code)]
    lin: u64,
    /// Segment yang dipakai.
    seg: u16,
    /// Offset 16-bit (untuk lodsb/stosb dll yang pakai SI/DI).
    off: u32,
    /// mod==3 (register operand).
    is_reg: bool,
    reg: u8,
}

fn sign8(v: u8) -> i32 {
    (v as i8) as i32
}
fn sign16(v: u16) -> i32 {
    (v as i16) as i32
}
fn sign32(v: u32) -> i64 {
    (v as i32) as i64
}

impl X86Cpu {
    /// Decode ModRM + hitung alamat efektif. Real mode → 16-bit; protected
    /// mode → 32-bit (SIB + disp32).
    fn ea16(
        &mut self,
        mem: &mut dyn MemoryPort,
        modrm: ModRm,
        seg_ov: Option<u16>,
    ) -> Result<Ea, CpuFault> {
        if self.pmode {
            return self.ea32(mem, modrm, seg_ov);
        }
        if modrm.m == 3 {
            return Ok(Ea {
                lin: 0,
                seg: 0,
                off: 0,
                is_reg: true,
                reg: modrm.rm,
            });
        }
        // Segmen default: BP-based → SS; sisanya DS. PENTING: mod=0, rm=6
        // (`[disp16]` absolut) BUKAN berbasis BP → harus DS, bukan SS.
        let base_ss = match modrm.rm {
            2 | 3 => true,     // bp+si / bp+di → SS
            6 => modrm.m != 0, // [bp+d8/d16] → SS; mod=0 = disp16 absolut → DS
            _ => false,
        };
        let default_seg = if base_ss { self.ss } else { self.ds };
        let seg = seg_ov.unwrap_or(default_seg);
        let mut off: u32;
        // GPR index: 0=ax 1=cx 2=dx 3=bx 4=sp 5=bp 6=si 7=di
        match modrm.rm {
            0 => off = self.r16(3) as u32 + self.r16(6) as u32, // bx+si
            1 => off = self.r16(3) as u32 + self.r16(7) as u32, // bx+di
            2 => off = self.r16(5) as u32 + self.r16(6) as u32, // bp+si
            3 => off = self.r16(5) as u32 + self.r16(7) as u32, // bp+di
            4 => off = self.r16(6) as u32,                      // si
            5 => off = self.r16(7) as u32,                      // di
            6 => {
                // [bp] — mod 0 berarti disp16 langsung, mod 1/2 = bp + disp
                if modrm.m == 0 {
                    off = self.fetch16(mem)? as u32;
                } else {
                    off = self.r16(5) as u32;
                }
            }
            7 => off = self.r16(3) as u32, // bx
            _ => unreachable!(),
        }
        if modrm.m == 1 {
            off = off.wrapping_add(sign8(self.fetch8(mem)?) as u32);
        } else if modrm.m == 2 {
            off = off.wrapping_add(sign16(self.fetch16(mem)?) as u32);
        }
        let lin = self.lin(seg, off & 0xffff);
        Ok(Ea {
            lin,
            seg,
            off: off & 0xffff,
            is_reg: false,
            reg: modrm.rm,
        })
    }

    /// Alamat efektif 32-bit (protected mode): modrm + SIB + disp8/32.
    fn ea32(
        &mut self,
        mem: &mut dyn MemoryPort,
        modrm: ModRm,
        seg_ov: Option<u16>,
    ) -> Result<Ea, CpuFault> {
        if modrm.m == 3 {
            return Ok(Ea {
                lin: 0,
                seg: 0,
                off: 0,
                is_reg: true,
                reg: modrm.rm,
            });
        }
        let rm = modrm.rm;
        let mut off: u32;
        let mut base_ss = false;
        let mut no_base = false;
        if rm == 4 {
            // SIB: scale(2) index(3) base(3)
            let sib = self.fetch8(mem)?;
            let scale = sib >> 6;
            let index = (sib >> 3) & 7;
            let base = sib & 7;
            let mut addr: u64 = 0;
            if index != 4 {
                addr += (self.r32(index as usize) as u64) << scale;
            }
            if base == 5 && modrm.m == 0 {
                no_base = true; // disp32 saja
            } else {
                addr += self.r32(base as usize) as u64;
                if base == 4 || base == 5 {
                    base_ss = true; // esp/ebp → SS
                }
            }
            off = addr as u32;
        } else {
            if modrm.m == 0 && rm == 5 {
                // mod=0, rm=5 non-SIB: alamat = disp32 SAJA, tanpa base register
                // (kasus klasik `mov ecx, [0x820c]` — jangan tambah EBP!).
                off = 0;
            } else {
                off = self.r32(rm as usize);
                if rm == 4 || rm == 5 {
                    base_ss = true; // esp/ebp → SS
                }
            }
        }
        let mut disp: u32 = 0;
        if modrm.m == 1 {
            disp = sign8(self.fetch8(mem)?) as u32;
        } else if modrm.m == 2 {
            disp = sign32(self.fetch32(mem)?) as u32;
        } else if modrm.m == 0 && (rm == 5 || (rm == 4 && no_base)) {
            disp = self.fetch32(mem)?;
        }
        off = off.wrapping_add(disp);
        let default_seg = if base_ss { self.ss } else { self.ds };
        let seg = seg_ov.unwrap_or(default_seg);
        let lin = self.lin(seg, off);
        Ok(Ea {
            lin,
            seg,
            off,
            is_reg: false,
            reg: rm,
        })
    }

    /// Baca operand ModRM (register bila mod=3, memori sebaliknya).
    /// PENTING: `wide=false` = operasi 8-bit SELALU, terlepas dari opsz —
    /// cek `!wide` dulu sebelum opsz (bug klasik: `mov [mem], al` di mode
    /// 32-bit ikut baca 32-bit).
    fn read_op(
        &self,
        mem: &mut dyn MemoryPort,
        ea: &Ea,
        opsz: u8,
        wide: bool,
    ) -> Result<u64, CpuFault> {
        if ea.is_reg {
            let i = self.rex_rm(ea.reg as usize);
            return Ok(if !wide {
                self.r8(i) as u64
            } else if opsz == 32 {
                self.r32(i) as u64
            } else if opsz == 64 {
                self.r64(i)
            } else {
                self.r16(i) as u64
            });
        }
        Ok(if !wide {
            self.read8(mem, ea.seg, ea.off)? as u64
        } else if opsz == 32 {
            self.read32(mem, ea.seg, ea.off)? as u64
        } else if opsz == 64 {
            self.read64(mem, ea.seg, ea.off)?
        } else {
            self.read16(mem, ea.seg, ea.off)? as u64
        })
    }

    /// Tulis operand ModRM.
    fn write_op(
        &mut self,
        mem: &mut dyn MemoryPort,
        ea: &Ea,
        val: u64,
        opsz: u8,
        wide: bool,
    ) -> Result<(), CpuFault> {
        if ea.is_reg {
            let i = self.rex_rm(ea.reg as usize);
            if !wide {
                self.r8_set(i, val as u8);
            } else if opsz == 32 {
                self.r32_set(i, val as u32);
            } else if opsz == 64 {
                self.r64_set(i, val);
            } else {
                self.r16_set(i, val as u16);
            }
            return Ok(());
        }
        if !wide {
            self.write8(mem, ea.seg, ea.off, val as u8)
        } else if opsz == 32 {
            self.write32(mem, ea.seg, ea.off, val as u32)
        } else if opsz == 64 {
            self.write64(mem, ea.seg, ea.off, val)
        } else {
            self.write16(mem, ea.seg, ea.off, val as u16)
        }
    }
}

impl X86Cpu {
    /// Eksekusi satu instruksi (prefix dikonsumsi di loop).
    /// Default operand-size: 16 di real mode, 32 di protected mode (prefix 66
    /// membaliknya).
    pub fn exec_one(&mut self, mem: &mut dyn MemoryPort) -> Result<(), CpuFault> {
        // Long mode (cs64): default operand size = 64-bit. Protected mode
        // 32-bit: 32. Real mode: 16.
        let mut opsz = if self.cs64 {
            64u8
        } else if self.pmode {
            32u8
        } else {
            16u8
        };
        let mut seg_ov: Option<u16> = None;
        let mut rep = false;
        self.rex = 0;
        loop {
            let op = self.fetch8(mem)?;
            match op {
                0x66 => {
                    opsz = if opsz == 16 { 32 } else { 16 };
                    continue;
                }
                0x67 => continue, // addr-size 16 di pmode: abaikan (offset 32 cukup)
                0x2e => {
                    seg_ov = Some(self.cs);
                    continue;
                }
                0x36 => {
                    seg_ov = Some(self.ss);
                    continue;
                }
                0x3e => {
                    seg_ov = Some(self.ds);
                    continue;
                }
                0x26 => {
                    seg_ov = Some(self.es);
                    continue;
                }
                0x64 => {
                    seg_ov = Some(self.fs);
                    continue;
                }
                0x65 => {
                    seg_ov = Some(self.gs);
                    continue;
                }
                0xf3 | 0xf2 => {
                    rep = true;
                    continue;
                }
                0xf0 => continue, // lock: abaikan
                0x40..=0x4f if self.long_mode_active() => {
                    // REX prefix (hanya valid di long mode). Simpan bit W/R/X/B
                    // untuk instruksi berikutnya; direset tiap instruksi.
                    self.rex = op;
                    continue;
                }
                _ => {
                    let a = self.lin(self.cs, self.ip);
                    if (0xc7e0..=0xc7f8).contains(&a) && std::env::var("MIVON_X86_TRACE").is_ok() {
                        eprintln!(
                            "OP @0x{a:x} op=0x{op:02x} opsz={opsz} rep={rep} ip={} cs=0x{:x}",
                            self.ip, self.cs
                        );
                    }
                    self.exec_op(op, opsz, seg_ov, rep, mem)?;
                    return Ok(());
                }
            }
        }
    }

    fn exec_op(
        &mut self,
        op: u8,
        opsz: u8,
        seg_ov: Option<u16>,
        rep: bool,
        mem: &mut dyn MemoryPort,
    ) -> Result<(), CpuFault> {
        let _wide = opsz == 32 || (op & 1) == 1; // default lebar dari bit LSB opcode
        match op {
            // ── mov r/m, r8/16/32/64 (88/89) ──
            0x88 | 0x89 => {
                let wide = op == 0x89;
                let opsz = if wide && (self.rex & 0x8) != 0 {
                    64
                } else {
                    opsz
                };
                let mr = self.fetch8(mem)?;
                let m = ModRm {
                    m: mr >> 6,
                    r: (mr >> 3) & 7,
                    rm: mr & 7,
                };
                let ea = self.ea16(mem, m, seg_ov)?;
                let reg_idx = self.rex_reg(m.r as usize);
                let src = if op == 0x88 {
                    self.r8(reg_idx) as u64
                } else if opsz == 64 {
                    self.r64(reg_idx)
                } else if opsz == 32 {
                    self.r32(reg_idx) as u64
                } else {
                    self.r16(reg_idx) as u64
                };
                self.write_op(mem, &ea, src, opsz, wide)?;
            }
            // ── mov r8/16/32/64, r/m (8a/8b) ──
            0x8a | 0x8b => {
                let wide = op == 0x8b;
                let opsz = if wide && (self.rex & 0x8) != 0 {
                    64
                } else {
                    opsz
                };
                let mr = self.fetch8(mem)?;
                let m = ModRm {
                    m: mr >> 6,
                    r: (mr >> 3) & 7,
                    rm: mr & 7,
                };
                let ea = self.ea16(mem, m, seg_ov)?;
                let v = self.read_op(mem, &ea, opsz, wide)?;
                let r = self.rex_reg(m.r as usize);
                if op == 0x8a {
                    self.r8_set(r, v as u8);
                } else if opsz == 64 {
                    self.r64_set(r, v);
                } else if opsz == 32 {
                    self.r32_set(r, v as u32);
                } else {
                    self.r16_set(r, v as u16);
                }
            }
            // ── mov r/m, imm (c6 /0, c7 /0) ──
            0xc6 | 0xc7 => {
                let mr = self.fetch8(mem)?;
                let m = ModRm {
                    m: mr >> 6,
                    r: (mr >> 3) & 7,
                    rm: mr & 7,
                };
                if m.r != 0 {
                    return Err(self.fault(format!("mov imm grup /{} tak didukung", m.r)));
                }
                let ea = self.ea16(mem, m, seg_ov)?;
                // c6 = mov r/m8,imm8 (selalu 8-bit); c7 = mov r/m16/32, imm (ikuti opsz).
                let v = if op == 0xc6 {
                    self.fetch8(mem)? as u64
                } else if opsz == 32 {
                    self.fetch32(mem)? as u64
                } else {
                    self.fetch16(mem)? as u64
                };
                self.write_op(mem, &ea, v, opsz, op == 0xc7)?;
            }
            // ── mov reg, imm (b0-bf) ──
            0xb0..=0xbf => {
                let r = (op & 7) as usize;
                if op >= 0xb8 {
                    // mov r16/32/64, imm. REX.W (long mode) → imm64 + reg 64-bit.
                    let wide64 = (self.rex & 0x8) != 0;
                    if wide64 {
                        let v = self.fetch64(mem)?;
                        self.r64_set(r, v);
                    } else if opsz == 32 {
                        let v = self.fetch32(mem)?;
                        self.r32_set(r, v);
                    } else {
                        let v = self.fetch16(mem)?;
                        self.r16_set(r, v);
                    }
                } else if op >= 0xb0 {
                    let v = self.fetch8(mem)?;
                    self.r8_set(r, v);
                }
            }
            // ── mov sreg, r/m (8e) ──
            0x8e => {
                let mr = self.fetch8(mem)?;
                let m = ModRm {
                    m: mr >> 6,
                    r: (mr >> 3) & 7,
                    rm: mr & 7,
                };
                let ea = self.ea16(mem, m, seg_ov)?;
                let v = self.read_op(mem, &ea, 16, true)? as u16;
                match m.r {
                    0 => self.es = v,
                    1 => self.cs = v,
                    2 => self.ss = v,
                    3 => self.ds = v,
                    4 => self.fs = v,
                    5 => self.gs = v,
                    _ => return Err(self.fault("mov sreg invalid".into())),
                }
            }
            // ── mov r/m16, sreg (8c) ──
            0x8c => {
                let mr = self.fetch8(mem)?;
                let m = ModRm {
                    m: mr >> 6,
                    r: (mr >> 3) & 7,
                    rm: mr & 7,
                };
                let v = match m.r {
                    0 => self.es,
                    1 => self.cs,
                    2 => self.ss,
                    3 => self.ds,
                    4 => self.fs,
                    5 => self.gs,
                    _ => return Err(self.fault("mov sreg invalid".into())),
                } as u64;
                let ea = self.ea16(mem, m, seg_ov)?;
                self.write_op(mem, &ea, v, 16, true)?;
            }
            _ => self.exec_op2(op, opsz, seg_ov, rep, mem)?,
        }
        Ok(())
    }

    fn exec_op2(
        &mut self,
        op: u8,
        opsz: u8,
        seg_ov: Option<u16>,
        rep: bool,
        mem: &mut dyn MemoryPort,
    ) -> Result<(), CpuFault> {
        let _wide = opsz == 32 || (op & 1) == 1;
        match op {
            // ── prefix 0f (jcc rel32, movzx/movsx) — HARUS sebelum 0x00..=0x3f ──
            0x0f => self.exec_0f_group(opsz, mem)?,
            // ── push/pop seg (06/0e/16/1e push, 07/17/1f pop) — JANGAN sampai
            // tertangkap grup aritmatika 00-3f ──
            0x06 => self.push16(mem, self.es)?,
            0x0e => self.push16(mem, self.cs)?,
            0x16 => self.push16(mem, self.ss)?,
            0x1e => self.push16(mem, self.ds)?,
            0x07 => self.es = self.pop16(mem)?,
            0x17 => self.ss = self.pop16(mem)?,
            0x1f => self.ds = self.pop16(mem)?,
            // ── accumulator-immediate 8-bit (04/0c/14/1c/24/2c/34/3c) ──
            // SELALU AL, imm8 — ukuran operand 8-bit tidak berubah oleh opsz.
            0x04 | 0x0c | 0x14 | 0x1c | 0x24 | 0x2c | 0x34 | 0x3c => {
                let opc = (op >> 3) & 7;
                let imm = self.fetch8(mem)? as u64;
                let a = self.r8(0) as u64;
                let r = self.arith_apply(opc, a, imm, 8, false);
                if opc != 7 {
                    self.r8_set(0, r as u8);
                }
            }
            // ── accumulator-immediate 16/32-bit (05/0d/15/1d/25/2d/35/3d) ──
            0x05 | 0x0d | 0x15 | 0x1d | 0x25 | 0x2d | 0x35 | 0x3d => {
                let opc = (op >> 3) & 7;
                let imm = if opsz == 32 {
                    self.fetch32(mem)? as u64
                } else {
                    self.fetch16(mem)? as u64
                };
                let a = if opsz == 32 {
                    self.r32(0) as u64
                } else {
                    self.r16(0) as u64
                };
                let r = self.arith_apply(opc, a, imm, opsz, true);
                if opc != 7 {
                    if opsz == 32 {
                        self.r32_set(0, r as u32);
                    } else {
                        self.r16_set(0, r as u16);
                    }
                }
            }
            // ── aritmatika/logika grup ModRM (00-3f) ──
            0x00..=0x3f => self.exec_arith_group(op, opsz, seg_ov, mem)?,
            // ── inc/dec reg (40-4f) ──
            0x40..=0x47 => {
                let r = (op & 7) as usize;
                if opsz == 32 {
                    let v = self.r32(r).wrapping_add(1);
                    self.r32_set(r, v);
                    self.set_logic_flags(v as u64, 32);
                    self.set_flag(FLAG_OF, v == 0x8000_0000);
                } else {
                    let v = self.r16(r).wrapping_add(1);
                    self.r16_set(r, v);
                    self.set_logic_flags(v as u64, 16);
                    self.set_flag(FLAG_OF, v == 0x8000);
                }
            }
            0x48..=0x4f => {
                let r = (op & 7) as usize;
                if opsz == 32 {
                    let v = self.r32(r).wrapping_sub(1);
                    self.r32_set(r, v);
                    self.set_logic_flags(v as u64, 32);
                    self.set_flag(FLAG_OF, v == 0x7fff_ffff);
                } else {
                    let v = self.r16(r).wrapping_sub(1);
                    self.r16_set(r, v);
                    self.set_logic_flags(v as u64, 16);
                    self.set_flag(FLAG_OF, v == 0x7fff);
                }
            }
            // ── push/pop reg (50-5f) ──
            0x50..=0x57 => {
                let r = self.rex_rm((op & 7) as usize);
                let wide64 = (self.rex & 0x8) != 0;
                if wide64 {
                    self.push64(mem, self.r64(r))?;
                } else if opsz == 32 {
                    self.push32(mem, self.r32(r))?;
                } else {
                    self.push16(mem, self.r16(r))?;
                }
            }
            0x58..=0x5f => {
                let r = self.rex_rm((op & 7) as usize);
                let wide64 = (self.rex & 0x8) != 0;
                if wide64 {
                    let v = self.pop64(mem)?;
                    self.r64_set(r, v);
                } else if opsz == 32 {
                    let v = self.pop32(mem)?;
                    self.r32_set(r, v);
                } else {
                    let v = self.pop16(mem)?;
                    self.r16_set(r, v);
                }
            }
            0x68 => {
                // push imm16 (real mode) / imm32 (pmode opsz 32) / imm64 (REX.W long mode)
                let wide64 = (self.rex & 0x8) != 0;
                if wide64 {
                    let v = self.fetch32(mem)? as i32 as i64 as u64;
                    self.push64(mem, v)?;
                } else if opsz == 32 {
                    let v = self.fetch32(mem)?;
                    self.push32(mem, v)?;
                } else {
                    let v = self.fetch16(mem)?;
                    self.push16(mem, v)?;
                }
            }
            0x6a => {
                // push imm8 sign-extended; lebar push mengikuti opsz
                let v = sign8(self.fetch8(mem)?);
                let wide64 = (self.rex & 0x8) != 0;
                if wide64 {
                    self.push64(mem, v as u64)?;
                } else if opsz == 32 {
                    self.push32(mem, v as u32)?;
                } else {
                    self.push16(mem, v as u16)?;
                }
            }
            // ── imul r, r/m, imm (69/6b) ──
            0x69 | 0x6b => {
                let mr = self.fetch8(mem)?;
                let m = ModRm {
                    m: mr >> 6,
                    r: (mr >> 3) & 7,
                    rm: mr & 7,
                };
                let ea = self.ea16(mem, m, seg_ov)?;
                let b = self.read_op(mem, &ea, opsz, true)?;
                let r = m.r as usize;
                if opsz == 32 {
                    let imm = if op == 0x69 {
                        self.fetch32(mem)? as i32 as i64
                    } else {
                        sign8(self.fetch8(mem)?) as i64
                    };
                    let rv = (b as i32 as i64).wrapping_mul(imm);
                    self.r32_set(r, rv as u32);
                    let cf = (rv as u32) & 0x8000_0000 != 0 && rv != (rv as i32 as i64);
                    self.set_flag(FLAG_CF, cf);
                    self.set_flag(FLAG_OF, cf);
                } else {
                    let imm = if op == 0x69 {
                        self.fetch16(mem)? as i16 as i64
                    } else {
                        sign8(self.fetch8(mem)?) as i64
                    };
                    let rv = (b as i16 as i64).wrapping_mul(imm);
                    self.r16_set(r, rv as u16);
                    let cf = (rv as u16) & 0x8000 != 0 && rv != (rv as i16 as i64);
                    self.set_flag(FLAG_CF, cf);
                    self.set_flag(FLAG_OF, cf);
                }
            }
            // ── pusha/popad (60/61) ──
            0x60 => {
                // pusha 16-bit / pushad 32-bit. SP di tengah (slot 5) sesuai
                // spec — bukan terakhir.
                if opsz == 32 {
                    let esp_save = self.gpr[4];
                    for r in [0, 1, 2, 3] {
                        self.push32(mem, self.gpr[r] as u32)?;
                    }
                    self.push32(mem, esp_save as u32)?;
                    for r in [5, 6, 7] {
                        self.push32(mem, self.gpr[r] as u32)?;
                    }
                } else {
                    let sp_save = self.sp();
                    for r in [0, 1, 2, 3] {
                        self.push16(mem, self.r16(r))?;
                    }
                    self.push16(mem, sp_save)?;
                    for r in [5, 6, 7] {
                        self.push16(mem, self.r16(r))?;
                    }
                }
            }
            0x61 => {
                // popa 16-bit / popad 32-bit
                if opsz == 32 {
                    let edi = self.pop32(mem)?;
                    let esi = self.pop32(mem)?;
                    let ebp = self.pop32(mem)?;
                    let _ = self.pop32(mem)?; // esp
                    let ebx = self.pop32(mem)?;
                    let edx = self.pop32(mem)?;
                    let ecx = self.pop32(mem)?;
                    let eax = self.pop32(mem)?;
                    self.r32_set(7, edi);
                    self.r32_set(6, esi);
                    self.r32_set(5, ebp);
                    self.r32_set(3, ebx);
                    self.r32_set(2, edx);
                    self.r32_set(1, ecx);
                    self.r32_set(0, eax);
                } else {
                    let di = self.pop16(mem)?;
                    let si = self.pop16(mem)?;
                    let bp = self.pop16(mem)?;
                    let _ = self.pop16(mem)?; // sp
                    let bx = self.pop16(mem)?;
                    let dx = self.pop16(mem)?;
                    let cx = self.pop16(mem)?;
                    let ax = self.pop16(mem)?;
                    self.r16_set(7, di);
                    self.r16_set(6, si);
                    self.r16_set(5, bp);
                    self.r16_set(3, bx);
                    self.r16_set(2, dx);
                    self.r16_set(1, cx);
                    self.r16_set(0, ax);
                }
            }
            // ── jcc pendek (70-7f) ──
            0x70..=0x7f => {
                let disp = sign8(self.fetch8(mem)?);
                if self.jcc_taken(op & 0x0f) {
                    self.ip = (self.ip as i64 + disp as i64) as u32;
                }
            }
            // ── alu r/m, r grup (80-83) ──
            0x80..=0x83 => self.exec_alu_imm_group(op, opsz, seg_ov, mem)?,
            // ── test al/ax/eax, imm (a8/a9) ──
            0xa8 | 0xa9 => {
                let v = if op == 0xa8 {
                    self.r8(0) as u64
                } else if opsz == 32 {
                    self.r32(0) as u64
                } else {
                    self.r16(0) as u64
                };
                let imm = if op == 0xa8 {
                    self.fetch8(mem)? as u64
                } else if opsz == 32 {
                    self.fetch32(mem)? as u64
                } else {
                    self.fetch16(mem)? as u64
                };
                let r = v & imm;
                let bits = if op == 0xa8 {
                    8
                } else if opsz == 32 {
                    32
                } else {
                    16
                };
                self.set_logic_flags(r, bits);
                self.set_flag(FLAG_CF, false);
                self.set_flag(FLAG_OF, false);
            }
            // ── test r/m, r (84/85) ──
            0x84 | 0x85 => {
                let mr = self.fetch8(mem)?;
                let m = ModRm {
                    m: mr >> 6,
                    r: (mr >> 3) & 7,
                    rm: mr & 7,
                };
                let ea = self.ea16(mem, m, seg_ov)?;
                let a = self.read_op(mem, &ea, opsz, op == 0x85)?;
                let b = if op == 0x84 {
                    self.r8(m.r as usize) as u64
                } else if opsz == 32 {
                    self.r32(m.r as usize) as u64
                } else {
                    self.r16(m.r as usize) as u64
                };
                let r = a & b;
                let bits = if op == 0x84 {
                    8
                } else if opsz == 32 {
                    32
                } else {
                    16
                };
                self.set_logic_flags(r, bits);
            }
            // ── xchg (86/87) ──
            0x86 | 0x87 => {
                let mr = self.fetch8(mem)?;
                let m = ModRm {
                    m: mr >> 6,
                    r: (mr >> 3) & 7,
                    rm: mr & 7,
                };
                let ea = self.ea16(mem, m, seg_ov)?;
                let a = self.read_op(mem, &ea, opsz, op == 0x87)?;
                let b = if op == 0x86 {
                    self.r8(m.r as usize) as u64
                } else if opsz == 32 {
                    self.r32(m.r as usize) as u64
                } else {
                    self.r16(m.r as usize) as u64
                };
                self.write_op(mem, &ea, b, opsz, op == 0x87)?;
                if op == 0x86 {
                    self.r8_set(m.r as usize, a as u8);
                } else if opsz == 32 {
                    self.r32_set(m.r as usize, a as u32);
                } else {
                    self.r16_set(m.r as usize, a as u16);
                }
            }
            // ── nop (90) / xchg ax,reg (90-97) ──
            0x90 => {}
            0x91..=0x97 => {
                let r = (op & 7) as usize;
                let a = self.r16(0);
                self.r16_set(0, self.r16(r));
                self.r16_set(r, a);
            }
            // ── cbw/cwde (98), cwd/cdq (99) ──
            0x98 => {
                if opsz == 32 {
                    self.r32_set(0, (self.r16(0) as i16) as i32 as u32);
                } else {
                    self.r8h_set(0, if self.r8(0) & 0x80 != 0 { 0xff } else { 0 });
                }
            }
            0x99 => {
                if opsz == 32 {
                    // cdq: edx = sign(eax)
                    self.r32_set(
                        2,
                        if self.r32(0) & 0x8000_0000 != 0 {
                            0xffff_ffff
                        } else {
                            0
                        },
                    );
                } else {
                    self.r16_set(2, if self.r16(0) & 0x8000 != 0 { 0xffff } else { 0 });
                }
            }
            // ── mov moffs (a0-a3) — ukuran moffs mengikuti ADDRESS size,
            //    bukan operand size: real mode = moffs16 SELALU (prefix 66 hanya
            //    mengubah operand), protected mode = moffs32. ──
            0xa0 => {
                let off = if self.pmode {
                    self.fetch32(mem)?
                } else {
                    self.fetch16(mem)? as u32
                };
                let v = self.read8(mem, self.ds, off)?;
                self.r8_set(0, v);
            }
            0xa1 => {
                let off = if self.pmode {
                    self.fetch32(mem)?
                } else {
                    self.fetch16(mem)? as u32
                };
                if opsz == 32 {
                    let v = self.read32(mem, self.ds, off)?;
                    self.r32_set(0, v);
                } else {
                    let v = self.read16(mem, self.ds, off)?;
                    self.r16_set(0, v);
                }
            }
            0xa2 => {
                let off = if self.pmode {
                    self.fetch32(mem)?
                } else {
                    self.fetch16(mem)? as u32
                };
                self.write8(mem, self.ds, off, self.r8(0))?;
            }
            0xa3 => {
                let off = if self.pmode {
                    self.fetch32(mem)?
                } else {
                    self.fetch16(mem)? as u32
                };
                if opsz == 32 {
                    self.write32(mem, self.ds, off, self.r32(0))?;
                } else {
                    self.write16(mem, self.ds, off, self.r16(0))?;
                }
            }
            // ── pushf/pushfd (9c), popf/popfd (9d) ──
            0x9c => {
                if opsz == 32 {
                    self.push32(mem, self.flags as u32)?;
                } else {
                    self.push16(mem, self.flags)?;
                }
            }
            0x9d => {
                if opsz == 32 {
                    self.flags = self.pop32(mem)? as u16;
                } else {
                    self.flags = self.pop16(mem)?;
                }
            }
            // ── sahf (9e) / lahf (9f): transfer FLAGS ↔ AH ──
            0x9e => {
                // sahf: load SF/ZF/AF/PF/CF dari AH (bit 7/6/4/2/0).
                let ah = self.r8h(0);
                let keep = self.flags & !(FLAG_CF | FLAG_PF | FLAG_AF | FLAG_ZF | FLAG_SF);
                self.flags = keep
                    | if ah & 0x80 != 0 { FLAG_SF } else { 0 }
                    | if ah & 0x40 != 0 { FLAG_ZF } else { 0 }
                    | if ah & 0x10 != 0 { FLAG_AF } else { 0 }
                    | if ah & 0x04 != 0 { FLAG_PF } else { 0 }
                    | if ah & 0x01 != 0 { FLAG_CF } else { 0 };
            }
            0x9f => {
                // lahf: AH = SF ZF x AF x x PF x CF (bit1 selalu 1).
                let f = self.flags;
                let ah = (if f & FLAG_SF != 0 { 0x80 } else { 0 })
                    | (if f & FLAG_ZF != 0 { 0x40 } else { 0 })
                    | (if f & FLAG_AF != 0 { 0x10 } else { 0 })
                    | (if f & FLAG_PF != 0 { 0x04 } else { 0 })
                    | (if f & FLAG_CF != 0 { 0x01 } else { 0 })
                    | 0x02;
                self.r8h_set(0, ah as u8);
            }
            // ── mov string (a4-a7) ──
            0xa4 => self.movs(mem, 1, rep, seg_ov)?,
            0xa5 => self.movs(mem, if opsz == 32 { 4 } else { 2 }, rep, seg_ov)?,
            0xa6 => self.cmps(mem, 1, rep, seg_ov)?,
            0xa7 => self.cmps(mem, if opsz == 32 { 4 } else { 2 }, rep, seg_ov)?,
            // ── stos (aa/ab) ──
            0xaa => self.stos(mem, 1, rep, seg_ov)?,
            0xab => self.stos(mem, if opsz == 32 { 4 } else { 2 }, rep, seg_ov)?,
            // ── lods (ac/ad) ──
            0xac => self.lods(mem, 1)?,
            0xad => self.lods(mem, if opsz == 32 { 4 } else { 2 })?,
            // ── ret (c3), retf (cb), ret imm (c2/ca) — pop 16-bit real / 32-bit pmode ──
            0xc9 => {
                // leave: mov esp, ebp; pop ebp
                let new_esp = self.r32(5);
                self.r32_set(4, new_esp);
                let saved = self.pop32(mem)?;
                self.r32_set(5, saved);
            }
            0xc3 => {
                let popped = if opsz == 32 {
                    self.pop32(mem)?
                } else {
                    self.pop16(mem)? as u32
                };
                if (8_548_000..=8_626_000).contains(&self.steps)
                    && std::env::var("MIVON_X86_CALLS").is_ok()
                {
                    eprintln!(
                        "RET  step={} @0x{:08x} pop=0x{:08x} sp_after=0x{:08x} cs=0x{:x}",
                        self.steps,
                        self.pc(),
                        popped,
                        self.sp(),
                        self.cs
                    );
                }
                self.ip = popped;
            }
            0xc2 => {
                let n = if opsz == 32 {
                    self.fetch32(mem)?
                } else {
                    self.fetch16(mem)? as u32
                };
                self.ip = if opsz == 32 {
                    self.pop32(mem)?
                } else {
                    self.pop16(mem)? as u32
                };
                self.sp_set(self.sp().wrapping_add(n as u16));
            }
            0xcb => {
                if opsz == 32 {
                    self.ip = self.pop32(mem)?;
                } else {
                    self.ip = self.pop16(mem)? as u32;
                }
                self.cs = self.pop16(mem)?;
            }
            0xca => {
                let n = if opsz == 32 {
                    self.fetch32(mem)?
                } else {
                    self.fetch16(mem)? as u32
                };
                if opsz == 32 {
                    self.ip = self.pop32(mem)?;
                } else {
                    self.ip = self.pop16(mem)? as u32;
                }
                self.cs = self.pop16(mem)?;
                self.sp_set(self.sp().wrapping_add(n as u16));
            }
            // ── shifts grup (c0/c1 imm8, d0/d1 by 1, d2/d3 by cl) ──
            0xc0..=0xc1 | 0xd0..=0xd3 => self.exec_shift_group(op, opsz, seg_ov, mem)?,
            // ── in/out imm (e4-e7) ──
            // ── loop/loope/loopne (e0-e2) ──
            0xe0..=0xe2 => {
                let disp = sign8(self.fetch8(mem)?);
                let dec = if opsz == 32 {
                    let v = self.gpr[1].wrapping_sub(1);
                    self.gpr[1] = v;
                    v != 0
                } else {
                    let v = self.r16(1).wrapping_sub(1);
                    self.r16_set(1, v);
                    v != 0
                };
                let zf = self.flag(FLAG_ZF);
                let take = match op {
                    0xe0 => dec && !zf, // loopne
                    0xe1 => dec && zf,  // loope
                    _ => dec,           // loop
                };
                if take {
                    self.ip = (self.ip as i64 + disp as i64) as u32;
                }
            }
            0xe4 => {
                // in al, imm8
                let port = self.fetch8(mem)? as u16;
                let v = self.port_in(port, 1) as u8;
                self.r8_set(0, v);
            }
            0xe5 => {
                // in ax/eax, imm8
                let port = self.fetch8(mem)? as u16;
                if opsz == 32 {
                    let v = self.port_in(port, 4) as u32;
                    self.r32_set(0, v);
                } else {
                    let v = self.port_in(port, 2) as u16;
                    self.r16_set(0, v);
                }
            }
            0xe6 => {
                // out imm8, al
                let port = self.fetch8(mem)? as u16;
                let v = self.r8(0) as u64;
                self.port_out(port, 1, v);
            }
            0xe7 => {
                // out imm8, ax/eax
                let port = self.fetch8(mem)? as u16;
                let v = if opsz == 32 {
                    self.r32(0) as u64
                } else {
                    self.r16(0) as u64
                };
                self.port_out(port, if opsz == 32 { 4 } else { 2 }, v);
            }
            // ── call near (e8) / jmp near (e9) / jmp far (ea) / jmp short (eb) ──
            0xe8 => {
                // call rel: rel16 real mode, rel32 dengan opsz 32 (prefix 66 / pmode)
                let disp = if opsz == 32 {
                    sign32(self.fetch32(mem)?)
                } else {
                    sign16(self.fetch16(mem)?) as i64
                };
                let ret = self.ip;
                if opsz == 32 {
                    self.push32(mem, self.ip)?;
                } else {
                    self.push16(mem, self.ip as u16)?;
                }
                if (8_548_000..=8_626_000).contains(&self.steps)
                    && std::env::var("MIVON_X86_CALLS").is_ok()
                {
                    eprintln!(
                        "CALL step={} @0x{:08x} ret=0x{:08x} target=0x{:08x} sp=0x{:08x}",
                        self.steps,
                        self.pc(),
                        ret,
                        (ret as i64 + disp) as u32,
                        self.sp()
                    );
                }
                self.ip = (self.ip as i64 + disp) as u32;
            }
            0xe9 => {
                let disp = if opsz == 32 {
                    sign32(self.fetch32(mem)?)
                } else {
                    sign16(self.fetch16(mem)?) as i64
                };
                self.ip = (self.ip as i64 + disp) as u32;
            }
            0xea => {
                // Far jump. 66 ea → off32 + sel16; ea → off16 + sel16.
                // Bila PE (CR0 bit 0) aktif: transisi ke protected mode 32-bit.
                if opsz == 32 {
                    let off = self.fetch32(mem)?;
                    let seg = self.fetch16(mem)?;
                    self.ip = off;
                    self.cs = seg;
                    // Mode operan di-flush oleh far jump: PE (CR0 bit 0) aktif →
                    // protected mode 32-bit; PE clear → real mode 16-bit
                    // (transisi prot→real via `mov cr0` + `jmp 0:off`, GRUB prot_to_real).
                    self.pmode = self.cr[0] & 1 != 0;
                    if self.long_mode_active() {
                        self.cs64 = true;
                    }
                } else {
                    let off = self.fetch16(mem)? as u32;
                    let seg = self.fetch16(mem)?;
                    // Far jump real mode (normalisasi CS, umum di boot code).
                    self.ip = off;
                    self.cs = seg;
                    self.pmode = self.cr[0] & 1 != 0;
                    if self.long_mode_active() {
                        self.cs64 = true;
                    }
                }
            }
            0xeb => {
                let disp = sign8(self.fetch8(mem)?);
                self.ip = (self.ip as i64 + disp as i64) as u32;
            }
            // ── in/out dx (ec-ef) ──
            0xec => {
                // in al, dx
                let port = self.r16(2);
                let v = self.port_in(port, 1) as u8;
                self.r8_set(0, v);
            }
            0xed => {
                // in ax/eax, dx
                let port = self.r16(2);
                if opsz == 32 {
                    let v = self.port_in(port, 4) as u32;
                    self.r32_set(0, v);
                } else {
                    let v = self.port_in(port, 2) as u16;
                    self.r16_set(0, v);
                }
            }
            0xee => {
                // out dx, al
                let port = self.r16(2);
                let v = self.r8(0) as u64;
                self.port_out(port, 1, v);
            }
            0xef => {
                // out dx, ax/eax
                let port = self.r16(2);
                let v = if opsz == 32 {
                    self.r32(0) as u64
                } else {
                    self.r16(0) as u64
                };
                self.port_out(port, if opsz == 32 { 4 } else { 2 }, v);
            }
            // ── cld/fd, cli/fb, sti, hlt, int ──
            0xfc => self.set_flag(FLAG_DF, false),
            0xfd => self.set_flag(FLAG_DF, true),
            0xfa => self.set_flag(FLAG_IF, false),
            0xfb => self.set_flag(FLAG_IF, true),
            0xf5 => self.set_flag(FLAG_CF, !self.flag(FLAG_CF)), // cmc
            0xf8 => self.set_flag(FLAG_CF, false),               // clc
            0xf9 => self.set_flag(FLAG_CF, true),                // stc
            0xf4 => self.halt("hlt"),
            0xf6 | 0xf7 => self.exec_f6_group(op, opsz, seg_ov, mem)?,
            // ── grup fe: inc/dec r/m8 ──
            0xfe => {
                let mr = self.fetch8(mem)?;
                let m = ModRm {
                    m: mr >> 6,
                    r: (mr >> 3) & 7,
                    rm: mr & 7,
                };
                if m.r > 1 {
                    self.halt(&format!("fe /{} belum didukung", m.r));
                    return Ok(());
                }
                let ea = self.ea16(mem, m, seg_ov)?;
                let v = self.read_op(mem, &ea, 8, false)?;
                let r = if m.r == 0 {
                    v.wrapping_add(1)
                } else {
                    v.wrapping_sub(1)
                };
                self.write_op(mem, &ea, r, 8, false)?;
                self.set_logic_flags(r, 8);
                // 8-bit INC/DEC OF: hasil == INT_MIN (INC) / INT_MAX (DEC).
                self.set_flag(FLAG_OF, if m.r == 0 { r == 0x80 } else { r == 0x7f });
            }
            // ── grup ff: inc/dec/call/jmp/push r/m ──
            0xff => self.exec_ff_group(op, opsz, seg_ov, mem)?,
            0xcd => {
                let n = self.fetch8(mem)?;
                self.exec_int(n, mem)?;
            }
            0xcc => self.exec_int(3, mem)?,
            // ── lea (8d) ──
            0x8d => {
                let mr = self.fetch8(mem)?;
                let m = ModRm {
                    m: mr >> 6,
                    r: (mr >> 3) & 7,
                    rm: mr & 7,
                };
                let ea = self.ea16(mem, m, seg_ov)?;
                let r = m.r as usize;
                if opsz == 32 {
                    self.r32_set(r, ea.off);
                } else {
                    self.r16_set(r, ea.off as u16);
                }
            }
            // ── pop r/m (8f /0) ──
            0x8f => {
                let mr = self.fetch8(mem)?;
                let m = ModRm {
                    m: mr >> 6,
                    r: (mr >> 3) & 7,
                    rm: mr & 7,
                };
                if m.r != 0 {
                    self.halt(&format!("8f /{} belum didukung", m.r));
                    return Ok(());
                }
                let ea = self.ea16(mem, m, seg_ov)?;
                let v = if opsz == 32 {
                    self.pop32(mem)?
                } else {
                    self.pop16(mem)? as u32
                };
                self.write_op(mem, &ea, v as u64, opsz, true)?;
            }
            // ── iret (cf) ──
            0xcf => {
                if self.pmode {
                    // Frame interrupt 32-bit (pasangan deliver_idt).
                    self.ip = self.pop32(mem)?;
                    let cs = self.pop32(mem)?;
                    self.cs = cs as u16;
                    let fl = self.pop32(mem)?;
                    self.flags = fl as u16;
                } else {
                    self.ip = self.pop16(mem)? as u32;
                    self.cs = self.pop16(mem)?;
                    self.flags = self.pop16(mem)?;
                }
            }
            _ => {
                self.halt(&format!("opcode 0x{:02x} belum didukung", op));
            }
        }
        Ok(())
    }

    /// Aritmatika/logika grup 00-3f: ADD/OR/ADC/SBB/AND/SUB/XOR/CMP.
    /// Bit1 = direction (0 → dest r/m, 1 → dest reg), bit0 = width.
    fn exec_arith_group(
        &mut self,
        op: u8,
        opsz: u8,
        seg_ov: Option<u16>,
        mem: &mut dyn MemoryPort,
    ) -> Result<(), CpuFault> {
        // Bit0 opcode menentukan lebar: 0 = 8-bit SELALU, 1 = 16/32-bit
        // mengikuti opsz. REX.W (long mode) naikkan ke 64-bit untuk instruksi
        // wide; instruksi 8-bit dengan REX.W diabaikan (tetap 8-bit).
        let wide = (op & 1) == 1;
        let opsz = if wide && (self.rex & 0x8) != 0 { 64 } else { opsz };
        let mr = self.fetch8(mem)?;
        let m = ModRm {
            m: mr >> 6,
            r: (mr >> 3) & 7,
            rm: mr & 7,
        };
        let opc = (op >> 3) & 7; // 0=add 1=or 2=adc 3=sbb 4=and 5=sub 6=xor 7=cmp
        let dst_reg = ((op >> 1) & 1) == 1; // bit1: 1 → dest = reg
        let ea = self.ea16(mem, m, seg_ov)?;
        let ea_val = self.read_op(mem, &ea, opsz, wide)?;
        let reg_val = if !wide {
            self.r8(self.rex_reg(m.r as usize)) as u64
        } else if opsz == 64 {
            self.r64(self.rex_reg(m.r as usize))
        } else if opsz == 32 {
            self.r32(self.rex_reg(m.r as usize)) as u64
        } else {
            self.r16(self.rex_reg(m.r as usize)) as u64
        };
        // a = operand sisi dest, b = sumber
        let (a, b) = if dst_reg {
            (reg_val, ea_val)
        } else {
            (ea_val, reg_val)
        };
        let dst = if dst_reg { self.rex_reg(m.r as usize) } else { self.rex_rm(m.rm as usize) };
        let r = self.arith_apply(opc, a, b, opsz, wide);
        if opc != 7 {
            if dst_reg {
                if !wide {
                    self.r8_set(dst, r as u8);
                } else if opsz == 64 {
                    self.r64_set(dst, r);
                } else if opsz == 32 {
                    self.r32_set(dst, r as u32);
                } else {
                    self.r16_set(dst, r as u16);
                }
            } else {
                self.write_op(mem, &ea, r, opsz, wide)?;
            }
        }
        Ok(())
    }

    /// Terapkan operasi aritmatika + set flag. Kembalikan hasil.
    fn arith_apply(&mut self, opc: u8, a: u64, b: u64, opsz: u8, wide: bool) -> u64 {
        let bits = if !wide {
            8
        } else if opsz == 64 {
            64
        } else if opsz == 32 {
            32
        } else {
            16
        };
        let mask = if bits == 64 {
            u64::MAX
        } else if bits == 32 {
            0xffff_ffffu64
        } else if bits == 16 {
            0xffff
        } else {
            0xff
        };
        let sign_bit = if bits == 64 {
            0x8000_0000_0000_0000u64
        } else if bits == 32 {
            0x8000_0000u64
        } else if bits == 16 {
            0x8000
        } else {
            0x80
        };
        // Mask operand ke lebar efektif SEBELUM aritmetika. Immediate 0x83
        // di-sign-extend ke u64 (mis. -1 = 0xffff_ffff_ffff_ffff); tanpa
        // mask, `a + b` bisa overflow u64 (panic di debug build).
        let a = a & mask;
        let b = b & mask;
        match opc {
            0 => {
                // add
                let r = (a + b) & mask;
                self.set_flag(FLAG_CF, (a + b) > mask);
                self.set_flag(
                    FLAG_OF,
                    (a & sign_bit) == (b & sign_bit) && (r & sign_bit) != (a & sign_bit),
                );
                self.set_logic_flags(r, bits as u8);
                r
            }
            1 => {
                let r = (a | b) & mask;
                self.set_logic_flags(r, bits as u8);
                self.set_flag(FLAG_CF, false);
                self.set_flag(FLAG_OF, false);
                r
            }
            4 => {
                let r = (a & b) & mask;
                self.set_logic_flags(r, bits as u8);
                self.set_flag(FLAG_CF, false);
                self.set_flag(FLAG_OF, false);
                r
            }
            5 => {
                // sub
                let r = (a.wrapping_sub(b)) & mask;
                self.set_flag(FLAG_CF, a < b);
                self.set_flag(
                    FLAG_OF,
                    (a & sign_bit) != (b & sign_bit) && (r & sign_bit) != (a & sign_bit),
                );
                self.set_logic_flags(r, bits as u8);
                r
            }
            6 => {
                let r = (a ^ b) & mask;
                self.set_logic_flags(r, bits as u8);
                self.set_flag(FLAG_CF, false);
                self.set_flag(FLAG_OF, false);
                r
            }
            7 => {
                // cmp
                let r = (a.wrapping_sub(b)) & mask;
                self.set_flag(FLAG_CF, a < b);
                self.set_flag(
                    FLAG_OF,
                    (a & sign_bit) != (b & sign_bit) && (r & sign_bit) != (a & sign_bit),
                );
                self.set_logic_flags(r, bits as u8);
                r
            }
            2 => {
                // adc: a + b + CF
                let cin = self.cf() as u64;
                let full = a + b + cin;
                let r = full & mask;
                self.set_flag(FLAG_CF, full > mask);
                self.set_flag(
                    FLAG_OF,
                    (a & sign_bit) == (b & sign_bit) && (r & sign_bit) != (a & sign_bit),
                );
                self.set_logic_flags(r, bits as u8);
                r
            }
            3 => {
                // sbb: a - b - CF
                let cin = self.cf() as u64;
                let r = a.wrapping_sub(b).wrapping_sub(cin) & mask;
                self.set_flag(FLAG_CF, a < b + cin);
                self.set_flag(
                    FLAG_OF,
                    (a & sign_bit) != (b & sign_bit) && (r & sign_bit) != (a & sign_bit),
                );
                self.set_logic_flags(r, bits as u8);
                r
            }
            _ => 0,
        }
    }

    /// Set ZF/SF/PF untuk hasil (CF/OF tidak disentuh — pemanggil atur).
    fn set_logic_flags(&mut self, r: u64, bits: u8) {
        let mask = if bits == 32 {
            0xffff_ffffu64
        } else if bits == 16 {
            0xffff
        } else {
            0xff
        };
        let sign_bit = if bits == 32 {
            0x8000_0000u64
        } else if bits == 16 {
            0x8000
        } else {
            0x80
        };
        self.set_flag(FLAG_ZF, (r & mask) == 0);
        self.set_flag(FLAG_SF, r & sign_bit != 0);
        self.set_flag(FLAG_PF, (r as u8).count_ones().is_multiple_of(2));
    }

    /// ALU r/m, imm grup 80-83: /0 add /1 or /4 and /5 sub /7 cmp (+/6 xor)
    fn exec_alu_imm_group(
        &mut self,
        op: u8,
        opsz: u8,
        seg_ov: Option<u16>,
        mem: &mut dyn MemoryPort,
    ) -> Result<(), CpuFault> {
        // 0x80 = ALWAYS 8-bit (imm8), 0x81 = 16/32-bit (ikuti opsz),
        // 0x83 = 16/32-bit dengan imm8 sign-extended.
        let wide = op != 0x80;
        let mr = self.fetch8(mem)?;
        let m = ModRm {
            m: mr >> 6,
            r: (mr >> 3) & 7,
            rm: mr & 7,
        };
        let ea = self.ea16(mem, m, seg_ov)?;
        let a = self.read_op(mem, &ea, opsz, wide)?;
        let imm = if op == 0x80 {
            self.fetch8(mem)? as u64
        } else if op == 0x83 {
            sign8(self.fetch8(mem)?) as u64
        } else if opsz == 32 {
            self.fetch32(mem)? as u64
        } else {
            self.fetch16(mem)? as u64
        };
        let r = self.arith_apply(m.r, a, imm, opsz, wide);
        if m.r != 7 {
            self.write_op(mem, &ea, r, opsz, wide)?;
        }
        Ok(())
    }

    /// Shifts/rotates grup d0-d3: /4 shl /5 shr /6 sal /7 sar (+ /0 rol dll).
    /// Bit0 opcode: d0/d2 = 8-bit SELALU, d1/d3 = 16/32-bit (ikuti opsz).
    fn exec_shift_group(
        &mut self,
        op: u8,
        opsz: u8,
        seg_ov: Option<u16>,
        mem: &mut dyn MemoryPort,
    ) -> Result<(), CpuFault> {
        let wide = (op & 1) == 1;
        let mr = self.fetch8(mem)?;
        let m = ModRm {
            m: mr >> 6,
            r: (mr >> 3) & 7,
            rm: mr & 7,
        };
        let ea = self.ea16(mem, m, seg_ov)?;
        let a = self.read_op(mem, &ea, opsz, wide)?;
        let cnt = if op >= 0xd2 {
            self.r8(1) as u32 // shift by cl
        } else if op >= 0xd0 {
            1 // shift by 1
        } else {
            (self.fetch8(mem)? & 0x1f) as u32 // c0/c1: shift by imm8
        };
        let bits = if !wide {
            8u32
        } else if opsz == 32 {
            32
        } else {
            16
        };
        let mask = if bits == 32 {
            0xffff_ffffu64
        } else if bits == 16 {
            0xffff
        } else {
            0xff
        };
        let sign_bit = if bits == 32 {
            0x8000_0000u64
        } else if bits == 16 {
            0x8000
        } else {
            0x80
        };
        let r = match m.r {
            4 | 6 => {
                let r = (a << cnt) & mask;
                if cnt > 0 {
                    self.set_flag(FLAG_CF, (a >> (bits - cnt.min(bits))) & 1 != 0);
                }
                r
            }
            5 => {
                let r = (a >> cnt) & mask;
                if cnt > 0 {
                    self.set_flag(FLAG_CF, (a >> (cnt - 1)) & 1 != 0);
                }
                r
            }
            7 => {
                // sar: shift kanan aritmatika
                let sign = if a & sign_bit != 0 { mask } else { 0 };
                let r = ((a >> cnt) | (sign & !(mask >> cnt))) & mask;
                if cnt > 0 {
                    self.set_flag(FLAG_CF, (a >> (cnt - 1)) & 1 != 0);
                }
                r
            }
            0 => {
                // rol: putar kiri (bit yang keluar masuk dari kanan).
                if cnt == 0 {
                    a
                } else {
                    let c = cnt % bits;
                    let out = (a >> (bits - c)) & 1;
                    let r = ((a << c) | (a >> (bits - c))) & mask;
                    self.set_flag(FLAG_CF, out != 0);
                    r
                }
            }
            1 => {
                // ror: putar kanan (bit yang keluar masuk dari kiri).
                if cnt == 0 {
                    a
                } else {
                    let c = cnt % bits;
                    let out = (a >> (c - 1)) & 1;
                    let r = ((a >> c) | (a << (bits - c))) & mask;
                    self.set_flag(FLAG_CF, out != 0);
                    r
                }
            }
            2 => {
                // rcl: putar kiri melalui carry.
                if cnt == 0 {
                    a
                } else {
                    let c = cnt % (bits + 1);
                    let mut v = a;
                    for _ in 0..c {
                        let new_cf = (v >> (bits - 1)) & 1;
                        v = ((v << 1) | self.flag(FLAG_CF) as u64) & mask;
                        self.set_flag(FLAG_CF, new_cf != 0);
                    }
                    v
                }
            }
            3 => {
                // rcr: putar kanan melalui carry.
                if cnt == 0 {
                    a
                } else {
                    let c = cnt % (bits + 1);
                    let mut v = a;
                    for _ in 0..c {
                        let new_cf = v & 1;
                        v = ((v >> 1) | ((self.flag(FLAG_CF) as u64) << (bits - 1))) & mask;
                        self.set_flag(FLAG_CF, new_cf != 0);
                    }
                    v
                }
            }
            _ => a,
        };
        self.set_logic_flags(r, bits as u8);
        self.write_op(mem, &ea, r, opsz, wide)?;
        Ok(())
    }

    /// Grup f6/f7: /0 test /2 not /3 neg /4 mul /6 div (substet).
    /// f6 = SELALU 8-bit, f7 = 16/32-bit (ikuti opsz).
    fn exec_f6_group(
        &mut self,
        op: u8,
        opsz: u8,
        seg_ov: Option<u16>,
        mem: &mut dyn MemoryPort,
    ) -> Result<(), CpuFault> {
        let wide = op == 0xf7;
        let mr = self.fetch8(mem)?;
        let m = ModRm {
            m: mr >> 6,
            r: (mr >> 3) & 7,
            rm: mr & 7,
        };
        let ea = self.ea16(mem, m, seg_ov)?;
        let a = self.read_op(mem, &ea, opsz, wide)?;
        match m.r {
            0 => {
                let imm = if op == 0xf7 {
                    if opsz == 32 {
                        self.fetch32(mem)? as u64
                    } else {
                        self.fetch16(mem)? as u64
                    }
                } else {
                    self.fetch8(mem)? as u64
                };
                let r = a & imm;
                self.set_logic_flags(
                    r,
                    if !wide {
                        8
                    } else if opsz == 32 {
                        32
                    } else {
                        16
                    },
                );
                self.set_flag(FLAG_CF, false);
                self.set_flag(FLAG_OF, false);
            }
            2 => {
                let r = !a;
                self.write_op(mem, &ea, r, opsz, wide)?;
            }
            3 => {
                // neg r/m: 0 - a (CF = a != 0)
                let bits = if !wide {
                    8u64
                } else if opsz == 32 {
                    32
                } else {
                    16
                };
                let mask = if bits == 32 {
                    0xffff_ffffu64
                } else if bits == 16 {
                    0xffff
                } else {
                    0xff
                };
                let r = (mask.wrapping_sub(a) + 1) & mask;
                self.write_op(mem, &ea, r, opsz, wide)?;
                self.set_logic_flags(r, bits as u8);
                self.set_flag(FLAG_CF, a != 0);
                self.set_flag(FLAG_OF, a == (1u64 << (bits - 1)));
            }
            4 => {
                // mul r/m: tanpa tanda. 8-bit: AX = AL*r8; 16-bit: DX:AX; 32-bit: EDX:EAX
                if !wide {
                    let prod = self.r8(0) as u16 * a as u16;
                    self.r8_set(0, prod as u8);
                    self.r8h_set(0, (prod >> 8) as u8);
                    self.set_flag(FLAG_CF, prod >> 8 != 0);
                    self.set_flag(FLAG_OF, self.flag(FLAG_CF));
                } else if opsz == 32 {
                    let prod = self.r32(0) as u64 * a;
                    self.r32_set(0, prod as u32);
                    self.r32_set(2, (prod >> 32) as u32);
                    self.set_flag(FLAG_CF, prod >> 32 != 0);
                    self.set_flag(FLAG_OF, self.flag(FLAG_CF));
                } else {
                    let prod = self.r16(0) as u32 * a as u32;
                    self.r16_set(0, prod as u16);
                    self.r16_set(2, (prod >> 16) as u16);
                    self.set_flag(FLAG_CF, prod >> 16 != 0);
                    self.set_flag(FLAG_OF, self.flag(FLAG_CF));
                }
            }
            5 => {
                // imul r/m: bertanda. 8-bit: AX = AL*r8; 16-bit: DX:AX; 32-bit: EDX:EAX
                if !wide {
                    let prod = (self.r8(0) as i8 as i64) * (a as i8 as i64);
                    self.r8_set(0, prod as u8);
                    self.r8h_set(0, (prod >> 8) as u8);
                    self.set_flag(FLAG_CF, prod != (prod as i8 as i64));
                    self.set_flag(FLAG_OF, self.flag(FLAG_CF));
                } else if opsz == 32 {
                    let prod = (self.r32(0) as i32 as i64) * (a as i32 as i64);
                    self.r32_set(0, prod as u32);
                    self.r32_set(2, (prod >> 32) as u32);
                    self.set_flag(FLAG_CF, prod != (prod as i32 as i64));
                    self.set_flag(FLAG_OF, self.flag(FLAG_CF));
                } else {
                    let prod = (self.r16(0) as i16 as i64) * (a as i16 as i64);
                    self.r16_set(0, prod as u16);
                    self.r16_set(2, (prod >> 16) as u16);
                    self.set_flag(FLAG_CF, prod != (prod as i16 as i64));
                    self.set_flag(FLAG_OF, self.flag(FLAG_CF));
                }
            }
            6 => {
                // div r/m: tanpa tanda. 8-bit: AX/r8; 16-bit: DX:AX/r16; 32-bit: EDX:EAX/r32
                if a == 0 {
                    self.halt("div by zero");
                    return Ok(());
                }
                if !wide {
                    let dividend = self.r16(0) as u64;
                    let q = dividend / a;
                    let rem = dividend % a;
                    if q > 0xff {
                        self.halt("div overflow");
                    } else {
                        self.r8_set(0, q as u8);
                        self.r8h_set(0, rem as u8);
                    }
                } else if opsz == 32 {
                    let dividend = ((self.r32(2) as u64) << 32) | self.r32(0) as u64;
                    let q = dividend / a;
                    let rem = dividend % a;
                    if q > 0xffff_ffff {
                        self.halt("div overflow");
                    } else {
                        self.r32_set(0, q as u32);
                        self.r32_set(2, rem as u32);
                    }
                } else {
                    let dividend = ((self.r16(2) as u64) << 16) | self.r16(0) as u64;
                    let q = dividend / a;
                    let rem = dividend % a;
                    if q > 0xffff {
                        self.halt("div overflow");
                    } else {
                        self.r16_set(0, q as u16);
                        self.r16_set(2, rem as u16);
                    }
                }
            }
            7 => {
                // idiv r/m: bertanda. 8-bit: AX/a; 16-bit: DX:AX/a; 32-bit: EDX:EAX/a.
                // Quotient → AX/EAX, sisa → AH/EDX (tanda mengikuti dividend).
                if a == 0 {
                    self.halt("idiv by zero");
                    return Ok(());
                }
                if !wide {
                    let divd = self.r16(0) as i16 as i32;
                    let d = a as i8 as i32;
                    let q = divd / d;
                    let rem = divd % d;
                    if !(-128..=127).contains(&q) {
                        self.halt("idiv overflow");
                    } else {
                        self.r8_set(0, q as u8);
                        self.r8h_set(0, rem as u8);
                    }
                } else if opsz == 32 {
                    // EDX:EAX 64-bit signed dividend.
                    let hi = self.r32(2);
                    let lo = self.r32(0);
                    let divd = (((hi as i64) << 32) | lo as i64) as i128;
                    let d = a as u32 as i32 as i128;
                    let q = divd / d;
                    let rem = divd % d;
                    if divd != 0 && (q > i64::MAX as i128 || q < i64::MIN as i128) {
                        self.halt("idiv overflow");
                    } else {
                        self.r32_set(0, q as u32);
                        self.r32_set(2, rem as u32);
                    }
                } else {
                    // DX:AX 32-bit signed dividend.
                    let hi = self.r16(2);
                    let lo = self.r16(0);
                    let divd = (((hi as i32) << 16) | lo as i32) as i64;
                    let d = a as u16 as i16 as i64;
                    let q = divd / d;
                    let rem = divd % d;
                    if !(-32768..=32767).contains(&q) {
                        self.halt("idiv overflow");
                    } else {
                        self.r16_set(0, q as u16);
                        self.r16_set(2, rem as u16);
                    }
                }
            }
            _ => self.halt(&format!("f6/f7 /{} belum didukung", m.r)),
        }
        Ok(())
    }

    /// Grup ff: /0 inc r/m, /1 dec r/m, /2 call near, /4 jmp near,
    /// /5 jmp far [mem], /6 push r/m.
    fn exec_ff_group(
        &mut self,
        op: u8,
        opsz: u8,
        seg_ov: Option<u16>,
        mem: &mut dyn MemoryPort,
    ) -> Result<(), CpuFault> {
        let _wide = opsz == 32;
        let mr = self.fetch8(mem)?;
        let m = ModRm {
            m: mr >> 6,
            r: (mr >> 3) & 7,
            rm: mr & 7,
        };
        let ea = self.ea16(mem, m, seg_ov)?;
        match m.r {
            0 | 1 => {
                let v = self.read_op(mem, &ea, opsz, true)?;
                let bits = if opsz == 32 { 32u32 } else { 16 };
                let r = if m.r == 0 {
                    v.wrapping_add(1)
                } else {
                    v.wrapping_sub(1)
                };
                self.write_op(mem, &ea, r, opsz, true)?;
                self.set_logic_flags(r, bits as u8);
                let sign_bit = if opsz == 32 { 0x8000_0000u64 } else { 0x8000 };
                // OF konsisten dgn grup inc/dec reg (40-4f):
                //   INC OF = hasil == INT_MIN (0x8000..) — operand +max → −min
                //   DEC OF = hasil == INT_MAX (0x7fff..) — operand −min → +max
                let ov = if m.r == 0 {
                    r == sign_bit
                } else {
                    r == sign_bit.wrapping_sub(1)
                };
                self.set_flag(FLAG_OF, ov);
            }
            2 => {
                let t = self.read_op(mem, &ea, opsz, true)?;
                if opsz == 32 {
                    self.push32(mem, self.ip)?;
                } else {
                    self.push16(mem, self.ip as u16)?;
                }
                self.ip = t as u32;
            }
            4 => {
                let t = self.read_op(mem, &ea, opsz, true)?;
                self.ip = t as u32;
            }
            3 => {
                // ff /3 CALL FAR m16:16 / m16:32 — push frame CS:IP/EIP, lompat.
                // Real mode (opsz 16): [ea] = IP 16-bit, [ea+2] = CS 16-bit.
                // Protected mode (opsz 32): [ea] = EIP 32-bit, [ea+4] = CS 16-bit.
                // Frame stack (atas→bawah): IP/EIP, lalu CS — sama dengan frame
                // `int` (exec_int) agar `retf`/`iret` pop dengan urutan benar.
                let (off, seg) = if opsz == 32 {
                    let eip = self.read32(mem, ea.seg, ea.off)?;
                    let seg = self.read16(mem, ea.seg, ea.off + 4)?;
                    (eip, seg)
                } else {
                    let off = self.read16(mem, ea.seg, ea.off)?;
                    let seg = self.read16(mem, ea.seg, ea.off + 2)?;
                    (off as u32, seg)
                };
                let ret_ip = self.ip;
                let ret_cs = self.cs;
                if opsz == 32 {
                    self.push32(mem, ret_cs as u32)?;
                    self.push32(mem, ret_ip)?;
                } else {
                    self.push16(mem, ret_cs)?;
                    self.push16(mem, ret_ip as u16)?;
                }
                self.ip = off;
                self.cs = seg;
                self.pmode = self.cr[0] & 1 != 0;
            }
            5 => {
                let off = self.read16(mem, ea.seg, ea.off)?;
                let seg = self.read16(mem, ea.seg, ea.off + 2)?;
                self.ip = off as u32;
                self.cs = seg;
                self.pmode = self.cr[0] & 1 != 0;
            }
            6 => {
                // push r/m — ukuran mengikuti opsz (16-bit real, 32-bit pmode).
                let v = self.read_op(mem, &ea, opsz, true)?;
                if opsz == 32 {
                    self.push32(mem, v as u32)?;
                } else {
                    self.push16(mem, v as u16)?;
                }
            }
            _ => self.halt(&format!("ff /{} belum didukung", m.r)),
        }
        let _ = op;
        Ok(())
    }

    /// Prefix 0f: jcc rel16/32 (80-8f), movzx (b6/b7), movsx (be/bf).
    /// Displacement jcc mengikuti operand-size: rel16 di mode 16-bit,
    /// rel32 dengan prefix 66 — PENTING untuk boot code GRUB/ISOLINUX.
    /// SHLD/SHRD (double-precision shift): 0F A4/A5 shld, 0F AC/AD shrd.
    /// dest = hasil geser dest, dengan bit yang "masuk" berasal dari src.
    fn exec_double_shift(
        &mut self,
        op: u8,
        opsz: u8,
        mem: &mut dyn MemoryPort,
    ) -> Result<(), CpuFault> {
        let mr = self.fetch8(mem)?;
        let m = ModRm {
            m: mr >> 6,
            r: (mr >> 3) & 7,
            rm: mr & 7,
        };
        let is_imm = op == 0xa4 || op == 0xac;
        let is_shrd = op == 0xac || op == 0xad;
        let count = if is_imm {
            self.fetch8(mem)? as u32
        } else {
            self.r8(1) as u32 // CL
        };
        let (bits, mask): (u32, u32) = if opsz == 32 { (32, 31) } else { (16, 15) };
        let x = count & mask;
        let ea = self.ea16(mem, m, None)?;
        let d = self.read_op(mem, &ea, opsz, true)? & ((1u64 << bits) - 1);
        let s = if opsz == 32 {
            self.r32(m.r as usize) as u64
        } else {
            self.r16(m.r as usize) as u64
        };
        let r: u64 = if x == 0 {
            // count&mask == 0 → tidak ada pergeseran; CF/OF dibiarkan.
            d
        } else if is_shrd {
            (d >> x) | ((s << (bits - x)) & ((1u64 << bits) - 1))
        } else {
            ((d << x) & ((1u64 << bits) - 1)) | (s >> (bits - x))
        };
        if x > 0 {
            // CF = bit terakhir yang keluar.
            let out = if is_shrd { x - 1 } else { bits - x };
            self.set_flag(FLAG_CF, (d >> out) & 1 != 0);
            // OF terdefinisi hanya saat x==1 (Intel): MSB hasil XOR MSB dest.
            if x == 1 {
                let msb = bits - 1;
                self.set_flag(FLAG_OF, ((r >> msb) & 1) != ((d >> msb) & 1));
            }
        }
        self.set_logic_flags(r, bits as u8);
        self.write_op(mem, &ea, r, opsz, true)?;
        Ok(())
    }

    fn exec_0f_group(&mut self, opsz: u8, mem: &mut dyn MemoryPort) -> Result<(), CpuFault> {
        let op = self.fetch8(mem)?;
        match op {
            0x05 => {
                // SYSCALL (long mode): RCX = next RIP, R11 = RFLAGS.IF,
                // RIP = LSTAR (MSR 0xC0000080), CS = sel from MSR (demo: 0).
                if !self.long_mode_active() {
                    return Err(self.fault("syscall di luar long mode".into()));
                }
                self.r64_set(9, self.ip as u64); // RCX = return RIP
                let mut rflags = 0u64;
                if self.flag(FLAG_IF) { rflags |= 1 << 9; }
                self.r64_set(11, rflags);
                let lstar = *self.msr.get(&0xC000_0081).unwrap_or(&0) as u32;
                self.ip = lstar;
                self.cs = 0; // demo: segment selector dari GDT, bukan MSR
                self.cs64 = true;
            }
            0x07 => {
                // SYSRET: RIP = RCX, RFLAGS = R11 (bit IF), CS64 dipertahankan.
                if !self.long_mode_active() {
                    return Err(self.fault("sysret di luar long mode".into()));
                }
                self.ip = self.r64(9) as u32; // RCX
                let rflags = self.r64(11);
                self.set_flag(FLAG_IF, rflags & (1 << 9) != 0);
            }
            0x80..=0x8f => {
                let disp = if opsz == 32 {
                    sign32(self.fetch32(mem)?)
                } else {
                    sign16(self.fetch16(mem)?) as i64
                };
                if self.jcc_taken(op & 0x0f) {
                    self.ip = (self.ip as i64 + disp) as u32;
                }
            }
            0x90..=0x9f => {
                // setcc r/m8
                let mr = self.fetch8(mem)?;
                let m = ModRm {
                    m: mr >> 6,
                    r: (mr >> 3) & 7,
                    rm: mr & 7,
                };
                let v = self.jcc_taken(op & 0x0f) as u8;
                if m.m == 3 {
                    self.r8_set(m.rm as usize, v);
                } else {
                    let ea = self.ea16(mem, m, None)?;
                    self.write8(mem, ea.seg, ea.off, v)?;
                }
            }
            0xaf => {
                // imul r16/32, r/m16/32
                let mr = self.fetch8(mem)?;
                let m = ModRm {
                    m: mr >> 6,
                    r: (mr >> 3) & 7,
                    rm: mr & 7,
                };
                let ea = self.ea16(mem, m, None)?;
                let b = self.read_op(mem, &ea, opsz, true)?;
                let r = m.r as usize;
                if opsz == 32 {
                    let a = self.r32(r) as i32 as i64;
                    let prod = a.wrapping_mul(b as i32 as i64);
                    self.r32_set(r, prod as u32);
                    let sign = (prod as u32) & 0x8000_0000 != 0;
                    self.set_flag(FLAG_CF, sign && prod != (prod as i32 as i64));
                    self.set_flag(FLAG_OF, self.flag(FLAG_CF));
                } else {
                    let a = self.r16(r) as i16 as i64;
                    let prod = a.wrapping_mul(b as i16 as i64);
                    self.r16_set(r, prod as u16);
                    let sign = (prod as u16) & 0x8000 != 0;
                    self.set_flag(FLAG_CF, sign && prod != (prod as i16 as i64));
                    self.set_flag(FLAG_OF, self.flag(FLAG_CF));
                }
            }
            0xb6 | 0xb7 => {
                // movzx r16/32, r/m8/16
                let mr = self.fetch8(mem)?;
                let m = ModRm {
                    m: mr >> 6,
                    r: (mr >> 3) & 7,
                    rm: mr & 7,
                };
                let ea = self.ea16(mem, m, None)?;
                let v = self.read_op(mem, &ea, 16, op == 0xb7)?;
                let r = m.r as usize;
                if opsz == 32 {
                    self.r32_set(r, v as u32);
                } else {
                    self.r16_set(r, v as u16);
                }
            }
            0xbe | 0xbf => {
                // movsx r16/32, r/m8/16
                let mr = self.fetch8(mem)?;
                let m = ModRm {
                    m: mr >> 6,
                    r: (mr >> 3) & 7,
                    rm: mr & 7,
                };
                let ea = self.ea16(mem, m, None)?;
                let v = self.read_op(mem, &ea, 16, op == 0xbf)?;
                let r = m.r as usize;
                let signed: i64 = if op == 0xbf {
                    sign16(v as u16) as i64
                } else {
                    sign8(v as u8) as i64
                };
                if opsz == 32 {
                    self.r32_set(r, signed as u32);
                } else {
                    self.r16_set(r, signed as u16);
                }
            }
            // ── bsf r16/32/64, r/m16/32/64 (0f bc) / bsr (0f bd) ──
            0xbc | 0xbd => {
                let wide64 = (self.rex & 0x8) != 0;
                let mr = self.fetch8(mem)?;
                let m = ModRm {
                    m: mr >> 6,
                    r: (mr >> 3) & 7,
                    rm: mr & 7,
                };
                let ea = self.ea16(mem, m, None)?;
                let src = self.read_op(mem, &ea, opsz, true)?;
                let r = self.rex_reg(m.r as usize);
                if src == 0 {
                    self.set_flag(FLAG_ZF, true);
                } else {
                    self.set_flag(FLAG_ZF, false);
                    let mask = if wide64 { u64::MAX } else if opsz == 32 { 0xffff_ffff } else { 0xffff };
                    let v = src & mask;
                    let bit = if op == 0xbc {
                        v.trailing_zeros() as u64
                    } else {
                        (63 - v.leading_zeros()) as u64
                    };
                    if wide64 {
                        self.r64_set(r, bit);
                    } else if opsz == 32 {
                        self.r32_set(r, bit as u32);
                    } else {
                        self.r16_set(r, bit as u16);
                    }
                }
            }
            // ── cmpxchg r/m8, r8 (0f b0) / r/m16/32/64, r16/32/64 (0f b1) ──
            0xb0 | 0xb1 => {
                let wide = op == 0xb1;
                let opsz = if wide && (self.rex & 0x8) != 0 { 64 } else { opsz };
                let mr = self.fetch8(mem)?;
                let m = ModRm {
                    m: mr >> 6,
                    r: (mr >> 3) & 7,
                    rm: mr & 7,
                };
                let ea = self.ea16(mem, m, None)?;
                let dest = self.read_op(mem, &ea, opsz, wide)?;
                let r = self.rex_reg(m.r as usize);
                let comp = if !wide { self.r8(r) as u64 } else if opsz == 64 { self.r64(r) } else if opsz == 32 { self.r32(r) as u64 } else { self.r16(r) as u64 };
                if dest == comp {
                    self.set_flag(FLAG_ZF, true);
                    self.write_op(mem, &ea, comp, opsz, wide)?;
                } else {
                    self.set_flag(FLAG_ZF, false);
                    if !wide { self.r8_set(r, dest as u8); }
                    else if opsz == 64 { self.r64_set(r, dest); }
                    else if opsz == 32 { self.r32_set(r, dest as u32); }
                    else { self.r16_set(r, dest as u16); }
                }
                self.set_logic_flags(dest.wrapping_sub(comp), if wide && opsz == 64 { 64 } else if opsz == 32 { 32 } else if opsz == 16 { 16 } else { 8 });
            }
            // ── xadd r/m8, r8 (0f c0) / r/m16/32/64, r16/32/64 (0f c1) ──
            0xc0 | 0xc1 => {
                let wide = op == 0xc1;
                let opsz = if wide && (self.rex & 0x8) != 0 { 64 } else { opsz };
                let mr = self.fetch8(mem)?;
                let m = ModRm {
                    m: mr >> 6,
                    r: (mr >> 3) & 7,
                    rm: mr & 7,
                };
                let ea = self.ea16(mem, m, None)?;
                let dest = self.read_op(mem, &ea, opsz, true)?;
                let r = self.rex_reg(m.r as usize);
                let src = if !wide { self.r8(r) as u64 } else if opsz == 64 { self.r64(r) } else if opsz == 32 { self.r32(r) as u64 } else { self.r16(r) as u64 };
                let sum = dest.wrapping_add(src);
                let bits = if !wide { 8 } else if opsz == 64 { 64 } else if opsz == 32 { 32 } else { 16 };
                self.set_logic_flags(sum, bits as u8);
                self.set_flag(FLAG_CF, (dest as u128).wrapping_add(src as u128) > (1u128 << bits));
                self.set_flag(FLAG_OF, (dest ^ src) & (1u64 << (bits - 1)) == 0 && (dest ^ sum) & (1u64 << (bits - 1)) != 0);
                self.write_op(mem, &ea, src, opsz, true)?; // xadd: tulis src awal ke memori
                if !wide { self.r8_set(r, dest as u8); }
                else if opsz == 64 { self.r64_set(r, dest); }
                else if opsz == 32 { self.r32_set(r, dest as u32); }
                else { self.r16_set(r, dest as u16); }
            }
            // ── bt/bts/btr/btc (0f a3/ab/b3/bb) + grup 0f ba /4-7 ──
            0xa3 | 0xab | 0xb3 | 0xbb => {
                // bt r/m16/32, r16/32: CF = bit (idx & width-1) dari dest;
                // bts/btr/btc: CF = bit lama lalu set/clear/toggle.
                let mr = self.fetch8(mem)?;
                let m = ModRm {
                    m: mr >> 6,
                    r: (mr >> 3) & 7,
                    rm: mr & 7,
                };
                let ea = self.ea16(mem, m, None)?;
                let bits = if opsz == 32 { 32u32 } else { 16 };
                let bit = (if opsz == 32 {
                    self.r32(m.r as usize)
                } else {
                    self.r16(m.r as usize) as u32
                }) & (bits - 1);
                let d = self.read_op(mem, &ea, opsz, true)?;
                self.set_flag(FLAG_CF, (d >> bit) & 1 != 0);
                let nd = match op {
                    0xa3 => d,                  // BT
                    0xab => d | (1u64 << bit),  // BTS
                    0xb3 => d & !(1u64 << bit), // BTR
                    _ => d ^ (1u64 << bit),     // BTC
                };
                self.write_op(mem, &ea, nd, opsz, true)?;
            }
            0xba => {
                // 0f ba /4 bt imm8, /5 bts, /6 btr, /7 btc — r/m, imm8.
                let mr = self.fetch8(mem)?;
                let m = ModRm {
                    m: mr >> 6,
                    r: (mr >> 3) & 7,
                    rm: mr & 7,
                };
                if !(4..=7).contains(&m.r) {
                    return Err(self.fault(format!("0f ba /{} belum didukung", m.r)));
                }
                let ea = self.ea16(mem, m, None)?;
                let bits = if opsz == 32 { 32u32 } else { 16 };
                let bit = (self.fetch8(mem)? as u32) & (bits - 1);
                let d = self.read_op(mem, &ea, opsz, true)?;
                self.set_flag(FLAG_CF, (d >> bit) & 1 != 0);
                let nd = match m.r {
                    4 => d,                  // bt imm
                    5 => d | (1u64 << bit),  // bts imm
                    6 => d & !(1u64 << bit), // btr imm
                    _ => d ^ (1u64 << bit),  // btc imm
                };
                self.write_op(mem, &ea, nd, opsz, true)?;
            }
            // ── grup sistem 0f 01: sgdt/sidt/lgdt/lidt/smsw/lmsw/invlpg ──
            0x01 => {
                let mr = self.fetch8(mem)?;
                let m = ModRm {
                    m: mr >> 6,
                    r: (mr >> 3) & 7,
                    rm: mr & 7,
                };
                if m.m == 3 {
                    // mod=11: smsw r/m16 (reg 4), lmsw r/m16 (reg 6)
                    match m.r {
                        4 => {
                            // smsw r/m16
                            let v = self.cr[0] as u16;
                            if m.rm == 0 {
                                self.r16_set(0, v);
                            } else {
                                let ea = Ea {
                                    lin: 0,
                                    seg: 0,
                                    off: 0,
                                    is_reg: true,
                                    reg: m.rm,
                                };
                                self.write_op(mem, &ea, v as u64, 16, true)?;
                            }
                        }
                        6 => {
                            // lmsw r/m16: muat CR0 bit 0-15
                            let v = if m.rm == 0 {
                                self.r16(0)
                            } else {
                                let ea = Ea {
                                    lin: 0,
                                    seg: 0,
                                    off: 0,
                                    is_reg: true,
                                    reg: m.rm,
                                };
                                self.read_op(mem, &ea, 16, true)? as u16
                            };
                            self.cr[0] = v as u64;
                        }
                        7 => {
                            // SWAPGS: tukar GS dengan MSR 0xC0000101 (kernel↔user GS).
                            let msr_gs = *self.msr.get(&0xC000_0101).unwrap_or(&0);
                            let gs_lama = self.gs as u64;
                            self.gs = msr_gs as u16;
                            self.msr.insert(0xC000_0101, gs_lama);
                        }
                        _ => return Err(self.fault(format!("0f 01 /{} mod11 tak didukung", m.r))),
                    }
                } else {
                    // mod != 11: sgdt/sidt (store), lgdt/lidt (load), invlpg (ignore)
                    let ea = self.ea16(mem, m, None)?;
                    match m.r {
                        0 => {
                            // sgdt m: limit16 + base32
                            self.write16(mem, ea.seg, ea.off, self.gdt_limit)?;
                            self.write32(mem, ea.seg, ea.off + 2, self.gdt_base)?;
                        }
                        1 => {
                            // sidt m: limit16 + base32 (IDTR nyata).
                            self.write16(mem, ea.seg, ea.off, self.idt_limit)?;
                            self.write32(mem, ea.seg, ea.off + 2, self.idt_base)?;
                        }
                        2 => {
                            // lgdt m: baca limit16 + base32, cache byte GDT DARI BASE
                            // (deskriptor memberi base; GDT berada DI base, bukan di
                            // lokasi deskriptor — bug lama: cache salah → base segmen
                            // garbage → stack salah di protected mode).
                            let limit = self.read16(mem, ea.seg, ea.off)?;
                            let base = self.read32(mem, ea.seg, ea.off + 2)?;
                            self.gdt_limit = limit;
                            self.gdt_base = base;
                            let mut cache = Vec::new();
                            for i in 0..=(limit as usize).min(8191) {
                                // GDTR.base = alamat linear → translasi bila paging.
                                let la = base as u64 + i as u64;
                                let pa = self.translate(la, false, mem)?;
                                let b = mem.read(pa, 1).unwrap_or(0) as u8;
                                cache.push(b);
                            }
                            self.gdt_cache = cache;
                        }
                        3 => {
                            // lidt m: simpan IDTR (limit16 + base32).
                            let limit = self.read16(mem, ea.seg, ea.off)?;
                            let base = self.read32(mem, ea.seg, ea.off + 2)?;
                            self.idt_limit = limit;
                            self.idt_base = base;
                        }
                        7 => {
                            // invlpg m: no-op (cache tak disimulasikan)
                            let _ = ea;
                        }
                        _ => {
                            return Err(
                                self.fault(format!("0f 01 /{} mod{} tak didukung", m.r, m.m))
                            )
                        }
                    }
                }
            }
            // ── mov r32, crN (0f 20) / mov crN, r32 (0f 22) ──
            0x20 | 0x22 => {
                let mr = self.fetch8(mem)?;
                let m = ModRm {
                    m: mr >> 6,
                    r: (mr >> 3) & 7,
                    rm: mr & 7,
                };
                if m.r > 7 {
                    return Err(self.fault(format!("mov cr reg invalid {}", m.r)));
                }
                if op == 0x20 {
                    // mov r32, crN (operand 32-bit → potong ke 32 bit)
                    let v = self.cr[m.r as usize] as u32;
                    self.r32_set(m.rm as usize, v);
                } else {
                    // mov crN, r32 (zero-extend ke 64 bit)
                    let v = self.r32(m.rm as usize);
                    self.cr[m.r as usize] = v as u64;
                }
            }
            // ── clts (0f 06): clear CR0.TS ──
            0x06 => {
                self.cr[0] &= !(1 << 3);
            }
            // ── wrmsr (0f 30): ECX selector, EDX:EAX nilai ──
            0x30 => {
                let sel = self.r32(1);
                let v = ((self.r32(2) as u64) << 32) | self.r32(0) as u64;
                // Batas sama dengan restore snapshot (4096) agar snapshot yang
                // dihasilkan selalu bisa di-restore; selector baru saat penuh
                // diabaikan (model ini tidak punya #GP).
                if self.msr.contains_key(&sel) || self.msr.len() < 4096 {
                    // EFER.LMA (bit10) read-only: nilainya diturunkan dari
                    // CR0.PG + CR4.PAE + EFER.LME, tidak boleh ditulis software.
                    let v = if sel == 0xC000_0080 {
                        v & !(1 << 10)
                    } else {
                        v
                    };
                    self.msr.insert(sel, v);
                }
            }
            // ── rdmsr (0f 32): ECX selector → EDX:EAX ──
            0x32 => {
                let sel = self.r32(1);
                let mut v = self.msr.get(&sel).copied().unwrap_or(0);
                // EFER.LMA (bit10) diturunkan dari mode aktif, bukan disimpan:
                // set saat long mode menyala, clear bila tidak.
                if sel == 0xC000_0080 {
                    if self.long_mode_active() {
                        v |= 1 << 10;
                    } else {
                        v &= !(1 << 10);
                    }
                }
                self.r32_set(0, v as u32);
                self.r32_set(2, (v >> 32) as u32);
            }
            // ── cpuid (0f a2): CPU identification — GRUB/Linux membutuhkan ──
            // EAX = leaf: 0 → vendor string, 1 → features/stepping, 0x80000001 → extended.
            0xa2 => {
                let leaf = self.r32(0);
                match leaf {
                    0 => {
                        // Vendor: "GenuineIntel" (EBX 'uneG', EDX 'ineI', ECX 'ntel')
                        self.r32_set(1, 0x756e6547); // EBX: 'uneG'
                        self.r32_set(3, 0x49656e69); // EDX: 'ineI'
                        self.r32_set(2, 0x6c65746e); // ECX: 'ntel'
                    }
                    1 => {
                        // Family 6, Model 0x1A (Nehalem), Stepping 0
                        // EAX: [31:28] ext_family=0, [27:20]=0, [19:16] family=6,
                        //       [15:12] ext_model=0, [11:8] model=0x1A, [7:0] stepping=0
                        self.r32_set(0, 0x0006_1A00);
                        // EBX: brand index=0, cache line=0, max apic=0, logical proc=0
                        self.r32_set(3, 0);
                        // ECX: feature bits (SSE3=0, SSSE3=0, CX16=0, POPCNT=0)
                        // GRUB/Linux hanya cek少量 feature — semua 0 cukup untuk boot
                        self.r32_set(2, 0);
                        // EDX: FPU(0), TSC(4), MSR(5), PAE(6), CX8(8), SSE(25),
                        // SSE2(26) agar GRUB/LINUX tidak reject CPU.
                        self.r32_set(
                            3,
                            (1 << 0)
                                | (1 << 4)
                                | (1 << 5)
                                | (1 << 6)
                                | (1 << 8)
                                | (1 << 25)
                                | (1 << 26),
                        );
                    }
                    0x8000_0001 => {
                        // Extended: set Long Mode bit (29) untuk 64-bit support
                        // EDX: LM(29), NX(20) — Linux perlu LM untuk 64-bit
                        self.r32_set(3, (1 << 20) | (1 << 29));
                        self.r32_set(2, 0); // ECX extended features = 0
                    }
                    0x8000_0002..=0x8000_0004 => {
                        // Processor name string (48 bytes dari 3 leaf)
                        // "Mivon Virtual CPU    " (32 chars per 4 regs = 16 bytes)
                        let name_parts: [[u32; 4]; 3] = [
                            // leaf 2: "Mivon Virtu"
                            [0x7261694D, 0x20616C65, 0x75726956, 0x00206C61],
                            // leaf 3: "al CPU     "
                            [0x20204C50, 0x20202055, 0x20202020, 0x20202020],
                            // leaf 4: (padding)
                            [0x20202020, 0x20202020, 0x20202020, 0x00202020],
                        ];
                        let idx = (leaf - 0x8000_0002) as usize;
                        if idx < 3 {
                            for (i, &v) in name_parts[idx].iter().enumerate() {
                                self.r32_set(i, v);
                            }
                        }
                    }
                    _ => {
                        // Unknown CPUID leaf: return zeros (BIOS/Linux toleransi)
                        self.r32_set(0, 0);
                        self.r32_set(1, 0);
                        self.r32_set(2, 0);
                        self.r32_set(3, 0);
                    }
                }
            }
            // ── rdtsc (0f 31): read timestamp counter → EDX:EAX ──
            // Return cycle count monotonik — GRUB/Linux pakai untuk timing.
            0x31 => {
                // Timestamp berdasarkan instruction count (estimasi)
                let ts = self.steps.wrapping_mul(1);
                self.r32_set(0, ts as u32); // EAX low
                self.r32_set(2, (ts >> 32) as u32); // EDX high
            }
            // ── bswap r32 (0f c8-cf): byte swap endian ──
            // Berguna untuk GRUB little-endian ↔ big-endian conversion.
            0xc8..=0xcf => {
                let r = (op - 0xc8) as usize;
                let v = self.r32(r);
                let swapped = v.swap_bytes();
                self.r32_set(r, swapped);
            }
            // ── shld/shrd (0f a4/a5 = shld imm/cl, 0f ac/ad = shrd imm/cl) ──
            0xa4 | 0xa5 | 0xac | 0xad => {
                self.exec_double_shift(op, opsz, mem)?;
            }
            _ => self.halt(&format!("opcode 0f 0x{:02x} belum didukung", op)),
        }
        Ok(())
    }

    /// Kondisi jcc (op & 0x0f): 0=o 1=no 2=b/c 3=ae/nb 4=e/z 5=ne/nz 6=be 7=a
    /// 8=s 9=ns a=p b=np c=l d=ge e=le f=g.
    fn jcc_taken(&self, cond: u8) -> bool {
        let cf = self.cf();
        let zf = self.flag(FLAG_ZF);
        let sf = self.flag(FLAG_SF);
        let of = self.flag(FLAG_OF);
        let pf = self.flag(FLAG_PF);
        match cond {
            0 => of,
            1 => !of,
            2 => cf,
            3 => !cf,
            4 => zf,
            5 => !zf,
            6 => cf || zf,
            7 => !cf && !zf,
            8 => sf,
            9 => !sf,
            10 => pf,
            11 => !pf,
            12 => sf != of,
            13 => sf == of,
            14 => zf || sf != of,
            15 => !zf && sf == of,
            _ => false,
        }
    }

    // ── string ops ──
    fn dir_step(&self, n: u32) -> i32 {
        if self.flag(FLAG_DF) {
            -(n as i32)
        } else {
            n as i32
        }
    }

    /// SI 32-bit penuh (protected mode; di real mode = 16-bit, high bits 0).
    fn si32(&self) -> u32 {
        if self.pmode {
            self.r32(6)
        } else {
            self.si() as u32
        }
    }
    /// DI 32-bit penuh (protected mode; di real mode = 16-bit, high bits 0).
    fn di32(&self) -> u32 {
        if self.pmode {
            self.r32(7)
        } else {
            self.di() as u32
        }
    }
    fn si32_set(&mut self, v: u32) {
        if self.pmode {
            self.r32_set(6, v);
        } else {
            self.si_set(v as u16);
        }
    }
    fn di32_set(&mut self, v: u32) {
        if self.pmode {
            self.r32_set(7, v);
        } else {
            self.di_set(v as u16);
        }
    }
    /// Counter REP: ECX di pmode (address-size 32), CX di real mode.
    fn rep_cnt(&self) -> u32 {
        if self.pmode {
            self.r32(1)
        } else {
            self.cx() as u32
        }
    }
    fn rep_cnt_set(&mut self, v: u32) {
        if self.pmode {
            self.r32_set(1, v);
        } else {
            self.cx_set(v as u16);
        }
    }

    /// Cek apakah range [addr, addr+n) menyentuh buffer VGA text (0xB8000+).
    /// Write ke VGA harus lewat write8/16/32 per-byte agar mirror terisi.
    #[inline]
    fn vga_hits(&self, addr: u64, n: usize) -> bool {
        let va = VGA_TEXT_ADDR;
        let vr = VGA_TEXT_ADDR + VGA_TEXT_SIZE as u64;
        addr < vr && addr + n as u64 > va
    }

    fn movs(
        &mut self,
        mem: &mut dyn MemoryPort,
        n: u32,
        rep: bool,
        seg_ov: Option<u16>,
    ) -> Result<(), CpuFault> {
        let src_seg = seg_ov.unwrap_or(self.ds);
        // Fast path bulk (rep + n>1 + count besar + tidak menyentuh VGA):
        // salin seluruh rentang sekali per chunk 4KB via read/write_exact
        // (MemoryMap: slice-copy) — hemat per-iterasi perbyte.
        if rep && n > 1 {
            let cnt = self.rep_cnt();
            if cnt == 0 {
                // RE (count 0): tidak ada operasi — si/di/counter tetap.
                return Ok(());
            }
            if cnt >= 32 {
                let dir = self.dir_step(n) as i64;
                let total = cnt as u64 * n as u64;
                let (si, di) = (self.si32(), self.di32());
                let src_lin = self.lin(src_seg, si);
                let dst_lin = self.lin(self.es, di);
                // Skip bila overlap sumber-dest (aman fallback per item).
                let no_overlap = src_lin.wrapping_add(total) <= dst_lin
                    || dst_lin.wrapping_add(total) <= src_lin;
                // Paging aktif → fallback per item (translasi per alamat).
                if !self.paging_enabled() && no_overlap && !self.vga_hits(dst_lin, total as usize) {
                    let mut buf = [0u8; 4096];
                    let mut off = 0i64;
                    let mut left = total as i64;
                    while left > 0 {
                        let chunk = left.min(4096) as usize;
                        let chunk_signed = if dir < 0 {
                            -(chunk as i64)
                        } else {
                            chunk as i64
                        };
                        let dst_a = dst_lin.wrapping_add(off as u64);
                        if w_trace_window()
                            .is_some_and(|(wa, wl)| dst_a < wa + wl && dst_a + chunk as u64 > wa)
                        {
                            eprintln!(
                                "WTRACEM step={} pc=0x{:x} movs dst=0x{:x} n={}",
                                self.steps,
                                self.pc(),
                                dst_a,
                                chunk
                            );
                        }
                        mem.read_exact(src_lin.wrapping_add(off as u64), &mut buf[..chunk])
                            .map_err(|e| self.fault(format!("movs read: {}", e)))?;
                        mem.write_exact(dst_a, &buf[..chunk])
                            .map_err(|e| self.fault(format!("movs write: {}", e)))?;
                        off += chunk_signed;
                        left -= chunk as i64;
                    }
                    self.si32_set((si as i64 + off) as u32);
                    self.di32_set((di as i64 + off) as u32);
                    self.rep_cnt_set(0);
                    return Ok(());
                }
            }
        }
        loop {
            let (si, di) = (self.si32(), self.di32());
            if std::env::var("MIVON_X86_TRACE").is_ok() && !rep {
                eprintln!(
                    "MOVS n={n} si=0x{si:x} di=0x{di:x} es=0x{:x} ds=0x{:x} pmode={}",
                    self.es, src_seg, self.pmode
                );
            }
            // Fast path: copy bulk (n ∈ {1,2,4}). Dest VGA / paging → per-byte
            // (mirror VGA & translasi alamat per byte).
            let dst_lin = self.lin(self.es, di);
            if self.paging_enabled() || self.vga_hits(dst_lin, n as usize) {
                for i in 0..n {
                    let b = self.read8(mem, src_seg, si.wrapping_add(i))?;
                    self.write8(mem, self.es, di.wrapping_add(i), b)?;
                }
            } else {
                let mut buf = [0u8; 4];
                let src_lin = self.lin(src_seg, si);
                mem.read_exact(src_lin, &mut buf[..n as usize])
                    .map_err(|e| self.fault(format!("movs read 0x{:x}: {}", src_lin, e)))?;
                mem.write_exact(dst_lin, &buf[..n as usize])
                    .map_err(|e| self.fault(format!("movs write 0x{:x}: {}", dst_lin, e)))?;
            }
            let step = self.dir_step(n);
            self.si32_set((si as i64 + step as i64) as u32);
            self.di32_set((di as i64 + step as i64) as u32);
            if false {
                eprintln!("MOVS after: si=0x{:x} di=0x{:x}", self.si32(), self.di32());
            }
            if !rep {
                break;
            }
            self.rep_cnt_set(self.rep_cnt().wrapping_sub(1));
            if self.rep_cnt() == 0 {
                break;
            }
        }
        Ok(())
    }

    fn cmps(
        &mut self,
        mem: &mut dyn MemoryPort,
        n: u32,
        rep: bool,
        seg_ov: Option<u16>,
    ) -> Result<(), CpuFault> {
        let src_seg = seg_ov.unwrap_or(self.ds);
        loop {
            let (si, di) = (self.si32(), self.di32());
            let mut a = [0u8; 4];
            let mut b = [0u8; 4];
            let src_lin = self.lin(src_seg, si);
            let dst_lin = self.lin(self.es, di);
            if self.paging_enabled() {
                for i in 0..n as usize {
                    a[i] = self.read8(mem, src_seg, si.wrapping_add(i as u32))?;
                    b[i] = self.read8(mem, self.es, di.wrapping_add(i as u32))?;
                }
            } else {
                mem.read_exact(src_lin, &mut a[..n as usize])
                    .map_err(|e| self.fault(format!("cmps read 0x{:x}: {}", src_lin, e)))?;
                mem.read_exact(dst_lin, &mut b[..n as usize])
                    .map_err(|e| self.fault(format!("cmps read 0x{:x}: {}", dst_lin, e)))?;
            }
            let mut neq = false;
            for i in 0..n as usize {
                if a[i] != b[i] {
                    neq = true;
                }
            }
            self.set_flag(FLAG_ZF, !neq);
            let step = self.dir_step(n);
            self.si32_set((si as i64 + step as i64) as u32);
            self.di32_set((di as i64 + step as i64) as u32);
            if !rep {
                break;
            }
            self.rep_cnt_set(self.rep_cnt().wrapping_sub(1));
            if self.rep_cnt() == 0 || (rep && !neq) {
                break;
            }
        }
        Ok(())
    }

    fn stos(
        &mut self,
        mem: &mut dyn MemoryPort,
        n: u32,
        rep: bool,
        seg_ov: Option<u16>,
    ) -> Result<(), CpuFault> {
        let _ = seg_ov;
        // Pola byte dari register A (dilebarkan ke 4 byte).
        let mut pat = [0u8; 4];
        for i in 0..n {
            pat[i as usize] = if n == 1 {
                self.r8(0)
            } else if n == 2 {
                (self.r16(0) >> (8 * i)) as u8
            } else {
                (self.r32(0) >> (8 * i)) as u8
            };
        }
        // Fast path bulk (rep + n>1 + count besar): isi rentang per chunk
        // 4KB pola berulang via write_exact — hemat per-iterasi perbyte.
        if rep && n > 1 {
            let cnt = self.rep_cnt();
            if cnt == 0 {
                // RE (count 0): tidak ada operasi — di/counter tetap.
                return Ok(());
            }
            if cnt >= 32 {
                let dir = self.dir_step(n) as i64;
                let total = cnt as u64 * n as u64;
                let di = self.di32();
                let dst_lin = self.lin(self.es, di);
                if !self.paging_enabled() && !self.vga_hits(dst_lin, total as usize) {
                    let mut buf = [0u8; 4096];
                    let mut off = 0i64;
                    let mut left = total as i64;
                    while left > 0 {
                        let chunk = left.min(4096) as usize;
                        let dst_a = dst_lin.wrapping_add(off as u64);
                        if w_trace_window()
                            .is_some_and(|(wa, wl)| dst_a < wa + wl && dst_a + chunk as u64 > wa)
                        {
                            eprintln!(
                                "WTRACES step={} pc=0x{:x} stos dst=0x{:x} n={}",
                                self.steps,
                                self.pc(),
                                dst_a,
                                chunk
                            );
                        }
                        for (i, b) in buf[..chunk].iter_mut().enumerate() {
                            *b = pat[i % n as usize];
                        }
                        mem.write_exact(dst_a, &buf[..chunk])
                            .map_err(|e| self.fault(format!("stos write: {}", e)))?;
                        let chunk_signed = if dir < 0 {
                            -(chunk as i64)
                        } else {
                            chunk as i64
                        };
                        off += chunk_signed;
                        left -= chunk as i64;
                    }
                    self.di32_set((di as i64 + off) as u32);
                    self.rep_cnt_set(0);
                    return Ok(());
                }
            }
        }
        loop {
            let di = self.di32();
            let dst_lin = self.lin(self.es, di);
            if self.paging_enabled() || self.vga_hits(dst_lin, n as usize) {
                // Dest VGA / paging → per-byte (mirror VGA & translasi).
                #[allow(clippy::needless_range_loop)]
                for i in 0..n as usize {
                    self.write8(mem, self.es, di.wrapping_add(i as u32), pat[i])?;
                }
            } else {
                mem.write_exact(dst_lin, &pat[..n as usize])
                    .map_err(|e| self.fault(format!("stos write 0x{:x}: {}", dst_lin, e)))?;
            }
            self.di32_set((di as i64 + self.dir_step(n) as i64) as u32);
            if !rep {
                break;
            }
            self.rep_cnt_set(self.rep_cnt().wrapping_sub(1));
            if self.rep_cnt() == 0 {
                break;
            }
        }
        Ok(())
    }

    fn lods(&mut self, mem: &mut dyn MemoryPort, n: u32) -> Result<(), CpuFault> {
        let step = self.dir_step(n);
        let si = self.si32();
        let mut buf = [0u8; 4];
        if self.paging_enabled() {
            for (i, slot) in buf.iter_mut().take(n as usize).enumerate() {
                *slot = self.read8(mem, self.ds, si.wrapping_add(i as u32))?;
            }
        } else {
            let src_lin = self.lin(self.ds, si);
            mem.read_exact(src_lin, &mut buf[..n as usize])
                .map_err(|e| self.fault(format!("lods read 0x{:x}: {}", src_lin, e)))?;
        }
        if n == 1 {
            self.r8_set(0, buf[0]);
        } else if n == 2 {
            self.r16_set(0, u16::from_le_bytes([buf[0], buf[1]]));
        } else {
            self.r32_set(0, u32::from_le_bytes(buf));
        }
        self.si32_set((si as i64 + step as i64) as u32);
        Ok(())
    }

    // ── INT dispatch → BIOS stub ──
    /// Eksekusi `int n` real-time dengan semantik CPU:
    /// - Protected mode: bila IDT (`lidt`) berisi gate present → frame
    ///   interrupt 32-bit + lompat ke handler guest. Bila tidak → host stub
    ///   (perilaku lama; BIOS default).
    /// - Real mode: bila IVT (0:n*4) TERISI → push frame (FLAGS, CS, IP) LALU
    ///   lompat ke handler guest (GRUB install IVT sendiri untuk trampolin
    ///   prot_to_real; handler-nya nanti iret). Bila IVT KOSONG (boot awal,
    ///   belum ada BIOS vector) → host stub.
    ///
    /// BUG FIX: sebelumnya `int` langsung memanggil stub tanpa frame & tanpa
    ///   melihat IVT — bookkeeping stack GRUB (frame push + handler iret + jalur
    ///   real_to_prot) tidak pernah terjadi → stack korup di epilogue trampolin
    ///   biosdisk (ret pop alamat sampah 0x313b44 → eksekusi region nol).
    fn exec_int(&mut self, n: u8, mem: &mut dyn MemoryPort) -> Result<(), CpuFault> {
        if self.pmode {
            if self.deliver_idt(n, mem)? {
                return Ok(());
            }
            return self.int_dispatch(n, mem);
        }
        let base = (n as u64) * 4;
        let ip = mem
            .read(base, 2)
            .map_err(|e| self.fault(format!("IVT read ip 0x{:x}: {}", base, e)))?
            as u16;
        let cs = mem
            .read(base + 2, 2)
            .map_err(|e| self.fault(format!("IVT read cs 0x{:x}: {}", base + 2, e)))?
            as u16;
        if ip == 0 && cs == 0 {
            // IVT kosong (BIOS default belum di-set) → host stub.
            return self.int_dispatch(n, mem);
        }
        // Frame interrupt (real mode): push FLAGS (IF tetap di-frame), CS, IP.
        // IF/TF dibersihkan untuk handler; iret mengembalikannya.
        let ret_ip = self.ip as u16;
        let ret_cs = self.cs;
        let fl = self.flags;
        self.push16(mem, fl)?;
        self.push16(mem, ret_cs)?;
        self.push16(mem, ret_ip)?;
        self.set_flag(FLAG_IF, false);
        self.cs = cs;
        self.ip = ip as u32;
        Ok(())
    }

    /// Baca gate IDT untuk vektor `n` (8 byte). `None` bila IDTR kosong,
    /// di luar limit, atau gate tidak present / bukan 32-bit gate.
    fn idt_gate(&self, n: u8, mem: &dyn MemoryPort) -> Option<(u32, u16, u8)> {
        if self.idt_base == 0 && self.idt_limit == 0 {
            return None;
        }
        let off = (n as u32).checked_mul(8)?;
        if off + 7 > self.idt_limit as u32 {
            return None;
        }
        let base_la = self.idt_base as u64 + off as u64;
        let mut b = [0u8; 8];
        for (i, slot) in b.iter_mut().enumerate() {
            // IDTR.base = alamat linear; translasi PER BYTE agar descriptor
            // yang melintasi batas page tetap benar.
            let la = base_la + i as u64;
            let pa = match self.translate(la, false, mem) {
                Ok(pa) => pa,
                Err(_) => {
                    // Gate tak terbaca → bukan #PF yang harus dikirim oleh
                    // instruksi ini; bersihkan status fault sementara.
                    self.pf_addr.set(None);
                    self.pf_err.set(0);
                    return None;
                }
            };
            *slot = mem.read(pa, 1).ok()? as u8;
        }
        let type_attr = b[5];
        if type_attr & 0x80 == 0 {
            return None;
        }
        let kind = type_attr & 0x0F;
        if kind != 0x0E && kind != 0x0F {
            return None;
        }
        let offset = u16::from_le_bytes([b[0], b[1]]) as u32
            | ((u16::from_le_bytes([b[6], b[7]]) as u32) << 16);
        let selector = u16::from_le_bytes([b[2], b[3]]);
        Some((offset, selector, kind))
    }

    /// Kirim interrupt lewat IDT (protected mode). `false` bila tidak ada gate
    /// present → pemanggil memakai host stub.
    fn deliver_idt(&mut self, n: u8, mem: &mut dyn MemoryPort) -> Result<bool, CpuFault> {
        self.deliver_idt_frame(n, None, mem)
    }

    /// Kirim exception dengan error code (mis. #PF) — error code didorong
    /// SETELAH EIP sehingga berada di puncak stack saat handler masuk.
    fn deliver_idt_error(
        &mut self,
        n: u8,
        error: u32,
        mem: &mut dyn MemoryPort,
    ) -> Result<bool, CpuFault> {
        self.deliver_idt_frame(n, Some(error), mem)
    }

    fn deliver_idt_frame(
        &mut self,
        n: u8,
        error: Option<u32>,
        mem: &mut dyn MemoryPort,
    ) -> Result<bool, CpuFault> {
        let Some((offset, selector, kind)) = self.idt_gate(n, mem) else {
            return Ok(false);
        };
        // Frame interrupt 32-bit: EFLAGS, CS, EIP (+ error code bila ada).
        let eflags = self.flags as u32;
        let cs = self.cs as u32;
        let eip = self.ip;
        self.push32(mem, eflags)?;
        self.push32(mem, cs)?;
        self.push32(mem, eip)?;
        if let Some(e) = error {
            self.push32(mem, e)?;
        }
        // Interrupt gate (0xE) clear IF; trap gate (0xF) tidak. Keduanya clear TF.
        if kind == 0x0E {
            self.set_flag(FLAG_IF, false);
        }
        self.set_flag(FLAG_TF, false);
        self.cs = selector;
        self.ip = offset;
        Ok(true)
    }

    /// Kirim IRQ hardware yang tertunda (PIC → IDT). Hanya di protected mode
    /// dan bila IF aktif serta gate tujuan present.
    fn try_deliver_irq(&mut self, mem: &mut dyn MemoryPort) -> Result<bool, CpuFault> {
        if !self.pmode || !self.flag(FLAG_IF) {
            return Ok(false);
        }
        let Some(vector) = self.pic.pending_vector() else {
            return Ok(false);
        };
        if self.idt_gate(vector, mem).is_none() {
            // Gate belum dipasang: biarkan pending, jangan ack (IRQ hilang).
            return Ok(false);
        }
        let Some(vector) = self.pic.acknowledge() else {
            return Ok(false);
        };
        self.deliver_idt(vector, mem)?;
        Ok(true)
    }

    fn int_dispatch(&mut self, n: u8, mem: &mut dyn MemoryPort) -> Result<(), CpuFault> {
        match n {
            0x10 => self.int10(mem),
            0x12 => self.int12(mem),
            0x13 => self.int13(mem),
            0x15 => self.int15(mem),
            0x16 => self.int16(mem),
            0x1a => self.int1a(mem),
            0x21 => self.int21(mem),
            _ => {
                // INT tak dikenal: hentikan (agar Machine berhenti, tidak loop).
                self.halt(&format!("INT 0x{:02x} belum didukung", n));
                Ok(())
            }
        }
    }

    /// INT 10h — video. AH=0E teletype (output ke console). Lain → no-op.
    fn int10(&mut self, mem: &mut dyn MemoryPort) -> Result<(), CpuFault> {
        let _ = mem;
        match self.r8h(0) {
            0x0e => self.console_emit(self.r8(0)),
            0x00 => {
                // set video mode: no-op
            }
            _ => {}
        }
        Ok(())
    }

    /// INT 12h — memory size (conventional). Return AX = KB di bawah 1MB.
    fn int12(&mut self, mem: &mut dyn MemoryPort) -> Result<(), CpuFault> {
        let _ = mem;
        // 640 KB conventional (standard IBM PC).
        self.r16_set(0, 640);
        Ok(())
    }

    /// INT 13h — disk BIOS.
    /// AH=00 reset, AH=02 read CHS, AH=41 check ext, AH=42 extended read (DAP).
    fn int13(&mut self, mem: &mut dyn MemoryPort) -> Result<(), CpuFault> {
        let ah = self.r8h(0);
        match ah {
            0x00 => {
                self.r8h_set(0, 0); // sukses
            }
            0x02 => {
                // read CHS: ch=cyl, cl=sect(+cyl bit 7-6), dh=head, dl=drive; es:bx = buffer
                let cyl = (self.r8h(1) as u64) | (((self.r8(1) >> 6) & 3) as u64) << 8;
                let sect = (self.r8(1) & 0x3f) as u64;
                let dh = self.r8h(2) as u64;
                let al = self.r8(0) as u64;
                let spt = self.drive_spt as u64;
                let heads = self.drive_heads as u64;
                let lba = ((cyl * heads + dh) * spt) + (sect - 1); // CHS→LBA
                let buf_seg = self.es;
                let buf_off = self.r16(3);
                let mut data = vec![0u8; (al * 512) as usize];
                match self.read_disk(lba, al as u16, &mut data) {
                    Ok(()) => {
                        #[allow(clippy::needless_range_loop)]
                        for i in 0..data.len() {
                            self.write8(mem, buf_seg, buf_off as u32 + i as u32, data[i])?;
                        }
                        self.r8h_set(0, 0);
                    }
                    Err(_) => {
                        self.set_flag(FLAG_CF, true);
                    }
                }
            }
            0x41 => {
                // check extensions: request BX=55AAh → sukses BX=AA55h (spec INT 13h),
                // AH=0, CX = API subset (bit0 = fixed disk)
                self.r16_set(3, 0xaa55);
                self.r8h_set(0, 0);
                self.r16_set(1, 0x0007); // dukung fixed disk + lock + enhanced
                self.set_flag(FLAG_CF, false);
            }
            0x08 => {
                // get drive parameters: DH = max head - 1, CL = sector | cyl bits
                // 7-6, CH = cyl low, DL = jumlah drive. Geometri konsisten dengan
                // konversi CHS→LBA di AH=02 (18 sector/track, 2 heads).
                self.r8h_set(2, (self.drive_heads - 1) as u8); // DH
                self.r8_set(1, (self.drive_spt & 0x3f) as u8); // CL (sector)
                self.r8h_set(1, 0); // CH (cyl low)
                self.r8_set(2, 0x80); // DL = drive 0x80
                self.set_flag(FLAG_CF, false);
            }
            0x42 => {
                // extended read: DAP 16-byte di DS:SI (size@0, count@2,
                // offset@4, seg@6, lba@8) — layout yang dipakai boot loader
                // real (isohdpfx/GRUB), BUKAN 24-byte (seg@12). LBA = 64-bit
                // (dword rendah + dword tinggi), bukan 32-bit — DAP spec.
                let si = self.si() as u32;
                let count = self.read16(mem, self.ds, si + 2)?;
                let off = self.read16(mem, self.ds, si + 4)?;
                let seg = self.read16(mem, self.ds, si + 6)?;
                let lba = self.read32(mem, self.ds, si + 8)? as u64
                    | ((self.read32(mem, self.ds, si + 12)? as u64) << 32);
                if w_trace_window().is_some() {
                    eprintln!(
                        "INT13 step={} pc=0x{:x} AH=42 ds=0x{:x} si=0x{:x} count={} seg=0x{:x} off=0x{:x} lba=0x{:x} dl=0x{:x}",
                        self.steps, self.pc(), self.ds, si, count, seg, off, lba, self.dl()
                    );
                }
                // Drive CD (El Torito no-emul): LBA & count dalam blok 2048-byte
                // (CD logical sector), bukan 512 (HDD). GRUB CD (biosdisk)
                // membuka CD dengan log_sector_size=11 → semua AH=42 via DL CD.
                let is_cd = self.is_cd_drive(self.dl());
                let unit: u64 = if is_cd { 2048 } else { 512 };
                let mut data = vec![0u8; (count as usize) * unit as usize];
                match if is_cd {
                    self.read_cd_blocks(lba, count, &mut data)
                } else {
                    self.read_disk(lba, count, &mut data)
                } {
                    Ok(()) => {
                        // Tulis bulk ke buffer seg:off — real-mode addressing 16-bit:
                        // offset me-wrap per segmen 64KB (byte ke-65537 kembali ke
                        // awal segmen, BUKAN lanjut linear). Tanpa wrap, read CD besar
                        // (mis. 47 x 2048 = 96KB dari seg 0x6800) menimpa stack pmode
                        // di 0x7f800-an → epilogue biosdisk pop data (crash lama).
                        let mut o = off as u32;
                        let mut idx = 0usize;
                        while idx < data.len() {
                            let win = (0x10000u32 - o) as usize; // sisa offset dalam segmen
                            let n = win.min(data.len() - idx);
                            let dst_lin = self.lin(seg, o);
                            if w_trace_window().is_some_and(|(wa, wl)| {
                                dst_lin < wa + wl && dst_lin + n as u64 > wa
                            }) {
                                eprintln!(
                                    "WTRACEB step={} pc=0x{:x} bulk dst=0x{:x} n={} first=0x{:02x}",
                                    self.steps,
                                    self.pc(),
                                    dst_lin,
                                    n,
                                    data[idx]
                                );
                            }
                            if self.paging_enabled() || self.vga_hits(dst_lin, n) {
                                for (i, &b) in data[idx..idx + n].iter().enumerate() {
                                    self.write8(mem, seg, o + i as u32, b)?;
                                }
                            } else {
                                mem.write_exact(dst_lin, &data[idx..idx + n]).map_err(|e| {
                                    self.fault(format!("int13 AH=42 buf 0x{:x}: {}", dst_lin, e))
                                })?;
                            }
                            idx += n;
                            o = 0; // wrap: offset kembali ke awal segmen
                        }
                        self.r8h_set(0, 0);
                        self.set_flag(FLAG_CF, false);
                    }
                    Err(_) => {
                        self.r8h_set(0, 0x0c);
                        self.set_flag(FLAG_CF, true);
                    }
                }
            }
            0x4b => {
                // El Torito/BIOS CD extensions.
                // AL=01: Get CD-ROM Information — isi CD drive parameters (CDRP)
                // di DS:SI; GRUB biosdisk membaca media_type@1 dan drive_no@2.
                // AL=00: read dengan callback (grub cdrom.S lama) — belum didukung.
                let al = self.r8(0);
                let Some(dn) = self.cd_drive else {
                    // Tidak ada CD → gagal (GRUB: "no CD").
                    self.r8h_set(0, 0x31);
                    self.set_flag(FLAG_CF, true);
                    return Ok(());
                };
                match al {
                    0x01 => {
                        // DS:SI bisa protected-mode + paging → pakai write8
                        // (translasi & segment base ditangani seragam).
                        let off = self.si() as u32;
                        let ds = self.ds;
                        self.write8(mem, ds, off.wrapping_add(1), 0)?;
                        self.write8(mem, ds, off.wrapping_add(2), dn)?;
                        self.r8h_set(0, 0); // sukses
                        self.set_flag(FLAG_CF, false);
                    }
                    _ => {
                        // AL=00 read-with-callback: belum didukung → CF error.
                        self.r8h_set(0, 0x05);
                        self.set_flag(FLAG_CF, true);
                    }
                }
            }
            _ => {
                self.halt(&format!("INT 13h AH=0x{:02x} belum didukung", ah));
            }
        }
        Ok(())
    }

    /// Baca sektor dari disk backend.
    fn read_disk(&mut self, lba: u64, count: u16, buf: &mut [u8]) -> Result<(), String> {
        let Some(disk) = self.disk.as_mut() else {
            return Err("tidak ada disk".into());
        };
        disk.read(lba, count, buf)
    }

    /// Drive `dl` adalah drive CD (El Torito no-emul) yang dikonfigurasi?
    #[inline]
    fn is_cd_drive(&self, dl: u8) -> bool {
        self.cd_drive == Some(dl)
    }

    /// Baca `count` blok 2048-byte dari CD ISO: byte offset = lba * 2048.
    /// Tiap blok dibaca terpisah agar EOF parsial di-zero-fill benar.
    fn read_cd_blocks(&mut self, lba: u64, count: u16, buf: &mut [u8]) -> Result<(), String> {
        let Some(disk) = self.disk.as_mut() else {
            return Err("tidak ada disk".into());
        };
        let mut pos = 0usize;
        for i in 0..count as u64 {
            let off = lba.saturating_mul(2048) + i * 2048;
            let end = (pos + 2048).min(buf.len());
            if end <= pos {
                break;
            }
            disk.read_bytes(off, &mut buf[pos..end])?;
            pos = end;
        }
        Ok(())
    }

    /// INT 15h — system: AX=E820 memory map, AH=88 extended mem size.
    fn int15(&mut self, mem: &mut dyn MemoryPort) -> Result<(), CpuFault> {
        let eax = self.r32(0);
        if eax == 0xe820 {
            // Get System Memory Map: ES:DI = buffer, EBX = continuation,
            // ECX = buffer size (24), EDX = 'SMAP'. Satu entry: base(8),
            // length(8), type(4), acpi(4).
            let di = self.r16(7) as u32;
            let buf_seg = self.es;
            let ram = 0x400_0000u64; // 64MB (probe)
                                     // base 0, length 64MB, type 1 (usable)
            for (i, v) in [0u64, ram, 1u64, 1u64].iter().enumerate() {
                let off = di + (i as u32) * 8;
                self.write32(mem, buf_seg, off, *v as u32)?;
                self.write32(mem, buf_seg, off + 4, (v >> 32) as u32)?;
            }
            self.r32_set(1, 0); // ebx = done (1 entry)
            self.r32_set(2, 24); // ecx = ukuran entry
            self.r32_set(3, 0x534d4150); // edx = 'SMAP'
            self.set_flag(FLAG_CF, false);
            return Ok(());
        }
        match self.r8h(0) {
            0x88 => {
                // extended mem (KB di atas 1MB) → AX
                self.r16_set(0, ((0x400_0000 - 0x100000) / 1024) as u16);
                self.set_flag(FLAG_CF, false);
            }
            0xc0 => {
                // get system parameters: ES:BX → descriptor
                self.r16_set(3, 0);
                self.r8h_set(0, 0);
                self.set_flag(FLAG_CF, false);
            }
            _ => {
                self.set_flag(FLAG_CF, true); // tak didukung
            }
        }
        Ok(())
    }

    /// INT 16h — keyboard: AH=00 baca key (kosong → AX=0), AH=01 status.
    fn int16(&mut self, _mem: &mut dyn MemoryPort) -> Result<(), CpuFault> {
        match self.r8h(0) {
            0x00 => {
                self.r16_set(0, 0); // tidak ada key
            }
            0x01 => {
                self.set_flag(FLAG_ZF, true); // buffer kosong
            }
            _ => {}
        }
        Ok(())
    }

    /// INT 1Ah — time: AH=00/02 → CX:DX = 0 (jam tengah malam).
    fn int1a(&mut self, _mem: &mut dyn MemoryPort) -> Result<(), CpuFault> {
        match self.r8h(0) {
            0x00 | 0x02 => {
                self.r16_set(1, 0);
                self.r16_set(2, 0);
            }
            _ => {}
        }
        Ok(())
    }

    /// INT 21h — DOS: AH=0x02/0x06 tulis char, AH=0x09 string. Console.
    fn int21(&mut self, mem: &mut dyn MemoryPort) -> Result<(), CpuFault> {
        match self.r8h(0) {
            0x02 | 0x06 => self.console_emit(self.r8(2)),
            0x09 => {
                // string di DS:DX sampai '$'
                let mut off = self.r16(2) as u32;
                loop {
                    let b = self.read8(mem, self.ds, off)?;
                    if b == b'$' {
                        break;
                    }
                    self.console_emit(b);
                    off += 1;
                }
            }
            _ => {}
        }
        Ok(())
    }

    // ── boot helper ──
    /// Muat boot sector ke 0x0000:0x7C00 (BIOS boot convention).
    pub fn load_boot_sector(
        &mut self,
        mem: &mut dyn MemoryPort,
        data: &[u8],
    ) -> Result<(), CpuFault> {
        self.write8(mem, 0x0000, 0x7c00, 0)?; // pastikan region ada
        for (i, b) in data.iter().take(512).enumerate() {
            self.write8(mem, 0x0000, 0x7c00 + i as u32, *b)?;
        }
        self.cs = 0x0000;
        self.ip = 0x7c00;
        self.ds = 0x0000;
        self.es = 0x0000;
        self.ss = 0x0000;
        self.sp_set(0x7c00);
        Ok(())
    }

    // ── boot helper CD (El Torito no-emul) ──
    /// Muat boot image ISO (cdboot/GRUB) ke 0x0000:0x7C00 seperti BIOS CD:
    /// DL = nomor drive CD (`drive`, biasanya 0xE0) + `cd_drive` dikonfigurasi
    /// agar INT 13h dibaca sebagai drive CD (blok 2048).
    pub fn load_boot_image(
        &mut self,
        mem: &mut dyn MemoryPort,
        data: &[u8],
        drive: u8,
    ) -> Result<(), CpuFault> {
        // Muat maksimal sampai 0x9FC00 (bawah EBDA), sisanya tidak relevan
        // boot image no-emul (cdboot 512 byte; BIOS umumnya muat 1 sektor).
        let cap = (0x9FC00 - 0x7C00).min(data.len());
        self.write8(mem, 0x0000, 0x7c00, 0)?; // pastikan region ada
        #[allow(clippy::needless_range_loop)]
        for i in 0..cap {
            self.write8(mem, 0x0000, 0x7c00 + i as u32, data[i])?;
        }
        self.cs = 0x0000;
        self.ip = 0x7c00;
        self.ds = 0x0000;
        self.es = 0x0000;
        self.ss = 0x0000;
        self.sp_set(0x7c00);
        self.dl_set(drive);
        self.cd_drive = Some(drive);
        Ok(())
    }
}

/// Disk backend dari file mentah (ISO / image). `lba` = sektor 512-byte.
pub struct FileDisk {
    file: std::fs::File,
    len: u64,
}

impl FileDisk {
    pub fn open(path: &str) -> Result<Self, String> {
        let file = std::fs::File::open(path).map_err(|e| format!("{}: {}", path, e))?;
        let len = file.metadata().map_err(|e| e.to_string())?.len();
        Ok(Self { file, len })
    }
}

impl X86Disk for FileDisk {
    fn read(&mut self, lba: u64, count: u16, buf: &mut [u8]) -> Result<(), String> {
        use std::io::{Read, Seek, SeekFrom};
        let need = lba
            .checked_mul(512)
            .and_then(|o| o.checked_add((count as u64) * 512));
        let Some(need) = need else {
            return Err("overflow".into());
        };
        if need > self.len {
            // baca parsial: zero-fill sisanya (CD media sering baca melewati EOF)
            buf.fill(0);
            let avail = self.len.saturating_sub(lba * 512);
            let n = (avail / 512) as u16 * 512;
            if n == 0 {
                return Ok(());
            }
            self.file
                .seek(SeekFrom::Start(lba * 512))
                .map_err(|e| e.to_string())?;
            self.file
                .read_exact(&mut buf[..n as usize])
                .map_err(|e| e.to_string())?;
            return Ok(());
        }
        self.file
            .seek(SeekFrom::Start(lba * 512))
            .map_err(|e| e.to_string())?;
        self.file.read_exact(buf).map_err(|e| e.to_string())?;
        Ok(())
    }

    fn total_sectors(&self) -> u64 {
        self.len / 512
    }

    fn read_bytes(&mut self, offset: u64, buf: &mut [u8]) -> Result<(), String> {
        use std::io::{Read, Seek, SeekFrom};
        if offset >= self.len {
            // baca lewat EOF: zero-fill (CD media sering baca melewati akhir).
            buf.fill(0);
            return Ok(());
        }
        let avail = self.len.saturating_sub(offset) as usize;
        let n = avail.min(buf.len());
        self.file
            .seek(SeekFrom::Start(offset))
            .map_err(|e| e.to_string())?;
        self.file
            .read_exact(&mut buf[..n])
            .map_err(|e| e.to_string())?;
        buf[n..].fill(0);
        Ok(())
    }
}

impl CpuCore for X86Cpu {
    fn reset(&mut self) {
        *self = X86Cpu::new();
    }

    fn step(&mut self, mem: &mut dyn MemoryPort) -> Result<CpuStep, CpuFault> {
        if self.halted {
            return Ok(CpuStep::Trap {
                cause: 0,
                tval: self.pc(),
            });
        }
        self.steps += 1;
        // Progress sampling utk boot panjang (MIVON_X86_PROGRESS=1): print
        // state tiap 25M step — deteksi loop copy/relokasi (walk kecil per
        // instruksi) & tahapan boot tanpa gdb.
        if self.steps.is_multiple_of(25_000_000) && std::env::var("MIVON_X86_PROGRESS").is_ok() {
            eprintln!(
                "PROG step={} pc=0x{:08x} cs=0x{:x} ip=0x{:08x} pmode={} cr0={:#x} sp=0x{:08x} eax={:#x} ebx={:#x} ecx={:#x} edx={:#x} esi={:#x} edi={:#x} ebp={:#x}",
                self.steps,
                self.pc(),
                self.cs,
                self.ip,
                self.pmode,
                self.cr[0],
                self.gpr[4],
                self.gpr[0],
                self.gpr[3],
                self.gpr[1],
                self.gpr[2],
                self.gpr[6],
                self.gpr[7],
                self.gpr[5],
            );
        }
        let dbg_step = if let Ok(range) = std::env::var("MIVON_X86_DBG_WIN") {
            let mut it = range.split(':');
            let f = it.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
            let t = it
                .next()
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(u64::MAX);
            f <= self.steps && self.steps <= t
        } else {
            (8_623_590..=8_623_680).contains(&self.steps)
        };
        if dbg_step && std::env::var("MIVON_X86_DBG").is_ok() {
            // State sebelum instruksi (dipecahkan per-byte, tanpa akses memori
            // tambahan yang bisa salah saat mode campuran).
            let pc = self.pc();
            let mut bs = [0u8; 8];
            for (i, b) in bs.iter_mut().enumerate() {
                *b = self.read8(mem, self.cs, self.ip.wrapping_add(i as u32))?;
            }
            eprintln!(
                "DBG step={} pc=0x{:08x} cs=0x{:x} ip=0x{:08x} pmode={} cr0={:#x} sp=0x{:08x} ax={:#x} bx={:#x} cx={:#x} dx={:#x} si={:#x} di={:#x} bp={:#x} [{}]",
                self.steps, pc, self.cs, self.ip, self.pmode, self.cr[0],
                self.gpr[4], self.gpr[0], self.gpr[3], self.gpr[1], self.gpr[2],
                self.gpr[6], self.gpr[7], self.gpr[5],
                bs.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")
            );
        }
        self.pf_addr.set(None);
        self.pf_err.set(0);
        let instr_ip = self.ip;
        let instr_cs = self.cs;
        if let Err(f) = self.exec_one(mem) {
            // Page fault: kirim #PF (vektor 14) bila IDT menyediakan gate.
            if let Some(la) = self.pf_addr.take() {
                let err = self.pf_err.replace(0);
                self.cr[2] = la;
                // Restart instruksi fault: handler iret kembali ke awal
                // instruksi, bukan ke instruksi berikutnya.
                self.ip = instr_ip;
                self.cs = instr_cs;
                if self.deliver_idt_error(14, err, mem)? {
                    return Ok(CpuStep::InstructionExecuted { cycles: 1 });
                }
                self.halt(&format!("#PF 0x{la:x} tanpa handler IDT"));
                return Ok(CpuStep::Trap {
                    cause: 14,
                    tval: la,
                });
            }
            return Err(f);
        }
        if self.halted {
            return Ok(CpuStep::Trap {
                cause: 0,
                tval: self.pc(),
            });
        }
        // PIT 8254: 1 cycle = 1 instruksi (deterministik). Wrap channel 0
        // menaikkan IRQ0 ke PIC; PIC lalu dikirim lewat IDT bila IF aktif.
        self.pit.tick(1);
        if self.pit.take_irq0() {
            self.pic.raise(0);
        }
        self.try_deliver_irq(mem)?;
        Ok(CpuStep::InstructionExecuted { cycles: 1 })
    }

    fn pc(&self) -> u64 {
        if self.pmode {
            self.gdt_seg_base(self.cs) as u64 + self.ip as u64
        } else {
            ((self.cs as u64) << 4) + self.ip as u64
        }
    }

    fn set_pc(&mut self, addr: u64) {
        self.cs = ((addr >> 4) & 0xffff) as u16;
        self.ip = (addr & 0xf) as u32;
    }

    fn raise_interrupt(&mut self, irq: u32, level: bool) {
        // Device eksternal → PIC 8259. IRQ > 15 diabaikan (di luar cascade).
        if irq < 16 {
            if level {
                self.pic.raise(irq as u8);
            } else {
                self.pic.lower(irq as u8);
            }
        }
    }

    fn read_reg(&self, idx: usize) -> u64 {
        if idx < 8 {
            self.gpr[idx] as u64
        } else {
            0
        }
    }

    fn isa(&self) -> Isa {
        Isa::X86_64
    }

    /// Console output BIOS (INT 10h AH=0E teletype / INT 21h DOS output).
    /// Di-wire ke `MachineResult.console` agar CLI `--boot-iso` menampilkan
    /// output BIOS nyata (sebelumnya selalu kosong — `out` tidak pernah
    /// diekspos).
    fn console_output(&self) -> &[u8] {
        &self.out
    }

    fn serial_output(&self) -> &[u8] {
        &self.uart.out
    }

    fn vga_text_output(&self) -> String {
        self.vga_text()
    }

    // ── Snapshot (EMULATOR.md §14, R5) ──
    // State CPU penuh (register/segmen/CR/GDT/VGA/halt/console). Host-side
    // TIDAK ikut: `disk` (backend ISO/IMG dipasang ulang oleh CLI) dan
    // prefetch cache instruksi (di-invalidate saat restore — murni cache).

    fn snapshot(&self) -> Result<Vec<u8>, String> {
        let mut w = crate::snapshot::Writer::new();
        w.u8(X86_SNAPSHOT_VER);
        for g in &self.gpr {
            w.u32(*g as u32);
        }
        for s in [self.cs, self.ds, self.es, self.ss, self.fs, self.gs] {
            w.u16(s);
        }
        w.u32(self.ip);
        w.u16(self.flags);
        w.u64(self.steps);
        w.u16(self.drive_spt);
        w.u16(self.drive_heads);
        w.u32(self.gdt_base);
        w.u16(self.gdt_limit);
        w.u32(self.idt_base);
        w.u16(self.idt_limit);
        w.blob(&self.gdt_cache);
        w.blob(&self.pic.snapshot_state());
        w.blob(&self.pit.snapshot_state());
        w.u32(self.msr.len() as u32);
        for (sel, val) in &self.msr {
            w.u32(*sel);
            w.u64(*val);
        }
        for c in &self.cr {
            w.u64(*c);
        }
        w.u8(self.pmode as u8);
        w.u8(self.halted as u8);
        w.string(&self.halt_reason);
        w.blob(&self.out);
        match self.cd_drive {
            Some(d) => {
                w.u8(1);
                w.u8(d);
            }
            None => w.u8(0),
        }
        w.bytes(&self.vga);
        w.blob(&self.uart.snapshot_state());
        Ok(w.buf)
    }

    fn restore(&mut self, blob: &[u8]) -> Result<(), String> {
        use crate::snapshot::Reader;
        let mut r = Reader::new(blob);
        let ver = r.u8()?;
        if ver != X86_SNAPSHOT_VER {
            return Err(format!(
                "x86 snapshot: versi {} (didukung {})",
                ver, X86_SNAPSHOT_VER
            ));
        }
        // Baca SEMUA dulu → state hanya berubah bila blob lengkap.
        let mut gpr = [0u64; 16];
        for slot in gpr.iter_mut() {
            *slot = r.u32()? as u64;
        }
        let cs = r.u16()?;
        let ds = r.u16()?;
        let es = r.u16()?;
        let ss = r.u16()?;
        let fs = r.u16()?;
        let gs = r.u16()?;
        let ip = r.u32()?;
        let flags = r.u16()?;
        let steps = r.u64()?;
        let drive_spt = r.u16()?;
        let drive_heads = r.u16()?;
        let gdt_base = r.u32()?;
        let gdt_limit = r.u16()?;
        let idt_base = r.u32()?;
        let idt_limit = r.u16()?;
        let gdt_cache = r.blob()?.to_vec();
        let pic_blob = r.blob()?.to_vec();
        let pit_blob = r.blob()?.to_vec();
        let msr_count = r.u32()? as usize;
        if msr_count > 4096 {
            return Err(format!("x86 snapshot: msr count {msr_count} tidak wajar"));
        }
        let mut msr = BTreeMap::new();
        for _ in 0..msr_count {
            let sel = r.u32()?;
            let val = r.u64()?;
            msr.insert(sel, val);
        }
        let mut cr = [0u64; 8];
        for slot in cr.iter_mut() {
            *slot = r.u64()?;
        }
        let pmode = r.u8()? != 0;
        let halted = r.u8()? != 0;
        let halt_reason = r.string()?;
        let out = r.blob()?.to_vec();
        let cd_drive = match r.u8()? {
            0 => None,
            _ => Some(r.u8()?),
        };
        let vga_bytes = r.bytes(VGA_TEXT_SIZE)?;
        let mut vga = [0u8; VGA_TEXT_SIZE];
        vga.copy_from_slice(vga_bytes);
        let uart_blob = r.blob()?.to_vec();
        // Validasi UART/PIC/PIT pada salinan dulu — state CPU tidak berubah
        // bila blob perangkat rusak/versi beda.
        let mut uart = self.uart.clone();
        uart.restore_state(&uart_blob)?;
        let mut pic = self.pic.clone();
        pic.restore_state(&pic_blob)?;
        let mut pit = self.pit.clone();
        pit.restore_state(&pit_blob)?;
        self.gpr = gpr;
        self.cs = cs;
        self.ds = ds;
        self.es = es;
        self.ss = ss;
        self.fs = fs;
        self.gs = gs;
        self.ip = ip;
        self.flags = flags;
        self.steps = steps;
        self.drive_spt = drive_spt;
        self.drive_heads = drive_heads;
        self.gdt_base = gdt_base;
        self.gdt_limit = gdt_limit;
        self.idt_base = idt_base;
        self.idt_limit = idt_limit;
        self.gdt_cache = gdt_cache;
        self.pic = pic;
        self.pit = pit;
        self.msr = msr;
        self.cr = cr;
        self.pmode = pmode;
        self.halted = halted;
        self.halt_reason = halt_reason;
        self.out = out;
        self.cd_drive = cd_drive;
        self.vga = vga;
        self.uart = uart;
        // Prefetch cache instruksi = cache murni → invalidate (cs/base/len
        // di blob tidak ikut; isi fetch berikutnya dibaca ulang dari memori).
        self.pf_valid = false;
        self.pf_len = 0;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::{MemoryMap, RamRegion, RegionKind};
    use mivon_core::intern::Symbol;

    fn mem() -> MemoryMap {
        mem_sized(0x10_0000)
    }

    fn mem_sized(size: u64) -> MemoryMap {
        let mut m = MemoryMap::new();
        m.add(RamRegion::new(Symbol::intern("ram"), 0x0, size, RegionKind::Ram, false).unwrap())
            .unwrap();
        m
    }

    fn root_of(rel: &str) -> String {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(|p| p.parent())
            .unwrap()
            .to_path_buf();
        root.join(rel).to_string_lossy().to_string()
    }

    /// Path ISO Ubuntu utk test boot — env `MIVON_UBUNTU_ISO` dulu, fallback
    /// repo-root `ubuntu-26.04.1-desktop-amd64.iso`. Test ini butuh ISO NYATA
    /// (~6 GB, boot sector + El Torito boot.img); bila tidak tersedia → skip
    /// (non-fatal), opsional unduh di CI via env `BOOT_ISO_URL` (ci.yml).
    fn boot_iso_path() -> Option<String> {
        if let Ok(p) = std::env::var("MIVON_UBUNTU_ISO") {
            if std::path::Path::new(&p).is_file() {
                return Some(p);
            }
            eprintln!("skip: MIVON_UBUNTU_ISO={p} tidak ada");
        }
        let pb = root_of("ubuntu-26.04.1-desktop-amd64.iso");
        if std::path::Path::new(&pb).is_file() {
            return Some(pb);
        }
        eprintln!(
            "skip: ubuntu ISO tidak ada di repo root (set MIVON_UBUNTU_ISO / unduh via BOOT_ISO_URL)"
        );
        None
    }

    /// Muat opcode mentah ke 0x7c00, CS:IP = 0:0x7c00.
    fn load(m: &mut MemoryMap, code: &[u8]) -> X86Cpu {
        let mut cpu = X86Cpu::new();
        cpu.load_boot_sector(m, code).unwrap();
        cpu
    }

    fn run(cpu: &mut X86Cpu, m: &mut MemoryMap, n: usize) {
        for _ in 0..n {
            let _ = cpu.step(m).unwrap();
            if cpu.halted {
                break;
            }
        }
    }

    #[test]
    fn test_add_imm8_sign_extended_no_overflow() {
        // 66 b8 01 00 00 00 = mov eax, 1; 66 83 c0 ff = add eax, -1.
        // `1 + 0xffff_ffff_ffff_ffff` benar-benar overflow u64 pada kode lama.
        let code = [
            0x66, 0xb8, 0x01, 0x00, 0x00, 0x00, 0x66, 0x83, 0xc0, 0xff, 0xf4,
        ];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 3);
        assert_eq!(cpu.r32(0), 0, "1 + (-1) = 0");
        assert!(cpu.flag(FLAG_CF), "carry keluar dari 32-bit add");
    }

    #[test]
    fn test_uart_out_dx_captures_serial() {
        // mov dx, 0x3f8; mov al, 'A'; out dx, al; hlt
        let code = [0xba, 0xf8, 0x03, 0xb0, b'A', 0xee, 0xf4];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 4);
        assert_eq!(cpu.uart.out, b"A");
        assert_eq!(cpu.serial_output(), b"A");
    }

    #[test]
    fn test_uart_in_lsr_reports_ready() {
        // mov dx, 0x3fd; in al, dx; hlt
        let code = [0xba, 0xfd, 0x03, 0xec, 0xf4];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 3);
        assert_eq!(cpu.r8(0) & 0x60, 0x60, "THRE + TEMT");
    }

    #[test]
    fn test_uart_out_dx_ax_writes_low_byte() {
        // mov dx, 0x3f8; mov ax, 0x41; out dx, ax; hlt
        let code = [0xba, 0xf8, 0x03, 0xb8, 0x41, 0x00, 0xef, 0xf4];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 4);
        assert_eq!(cpu.uart.out, b"A", "out dx, ax menulis byte rendah");
    }

    #[test]
    fn test_uart_dlab_via_out_instruction() {
        // mov dx,0x3fb; mov al,0x80; out dx,al; mov dx,0x3f8;
        // mov al,1; out dx,al; hlt  → tulis DLL, bukan THR.
        let code = [
            0xba, 0xfb, 0x03, 0xb0, 0x80, 0xee, 0xba, 0xf8, 0x03, 0xb0, 0x01, 0xee, 0xf4,
        ];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 7);
        assert!(cpu.uart.out.is_empty(), "DLAB: offset 0 = DLL, bukan THR");
        assert_eq!(cpu.uart.read(0, 1), 0x01, "DLL tersimpan");
    }

    #[test]
    fn test_non_uart_port_does_not_emit() {
        // mov dx, 0x300; mov al, 'X'; out dx, al; hlt
        let code = [0xba, 0x00, 0x03, 0xb0, b'X', 0xee, 0xf4];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 4);
        assert!(cpu.uart.out.is_empty(), "port non-COM1 diabaikan");
    }

    #[test]
    fn test_snapshot_restores_uart_state() {
        let mut cpu = X86Cpu::new();
        cpu.uart.write(3, 1, 0x80); // DLAB
        cpu.uart.write(0, 1, 0x01); // DLL
        cpu.uart.write(3, 1, 0x03); // 8N1
        cpu.uart.write(0, 1, b'Z' as u64);

        let blob = cpu.snapshot().expect("snapshot x86");
        let mut restored = X86Cpu::new();
        restored.restore(&blob).expect("restore x86");

        assert_eq!(restored.uart.out, b"Z");
        assert_eq!(restored.uart.read(3, 1), 0x03, "LCR ikut snapshot");
        // DLL tetap tersimpan: DLAB + baca offset 0.
        restored.uart.write(3, 1, 0x80);
        assert_eq!(restored.uart.read(0, 1), 0x01, "DLL ikut snapshot");
    }

    #[test]
    fn test_mov_imm_and_jcc() {
        // b8 34 12 (mov ax, 0x1234); 3c 34 (cmp al, 0x34 → ZF); 75 02 (jnz +2, TIDAK diambil →
        // fall-through ke mov); b8 99 00 (mov ax, 0x99)
        let code = [0xb8, 0x34, 0x12, 0x3c, 0x34, 0x75, 0x02, 0xb8, 0x99, 0x00];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 4); // mov, cmp, (jnz tidak diambil), mov ax=0x99
        assert_eq!(cpu.r16(0), 0x99, "ax harus 0x99 (jcc tidak diambil)");
    }

    #[test]
    fn test_push_pop_call_ret() {
        // b8 99 00 (mov ax, 0x99); e8 06 00 (call sub di 0x7c0c); eb fe (jmp -2, "setelah call");
        // 00 00 00 00 (padding); b8 2a 00 (mov ax, 0x2a); c3 (ret → kembali ke 0x7c06)
        let code = [
            0xb8, 0x99, 0x00, // 0x7c00: mov ax, 0x99
            0xe8, 0x06, 0x00, // 0x7c03: call +6 → 0x7c0c
            0xeb, 0xfe, // 0x7c06: jmp -2 (return address dari call)
            0x00, 0x00, 0x00, 0x00, // padding
            0xb8, 0x2a, 0x00, // 0x7c0c: mov ax, 0x2a
            0xc3, // 0x7c0f: ret
        ];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 4); // mov, call, mov ax=0x2a, ret
        assert_eq!(cpu.r16(0), 0x2a, "call/ret harus kembali ke mov ax,0x2a");
    }

    #[test]
    fn test_opsize_prefix_32bit() {
        // 66 b8 78 56 34 12 (mov eax, 0x12345678); 66 50 (push eax); 66 58 (pop eax)
        let code = [0x66, 0xb8, 0x78, 0x56, 0x34, 0x12, 0x66, 0x50, 0x66, 0x58];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 3);
        assert_eq!(cpu.r32(0), 0x1234_5678, "push/pop 32-bit harus bulat");
    }

    #[test]
    fn test_mem_mov_and_segment_override() {
        // be 00 80 (mov si, 0x8000); 2e 8a 04 (mov al, [cs:si]); 8a 04 (mov al, [ds:si])
        let code = [0xbe, 0x00, 0x80, 0x2e, 0x8a, 0x04, 0x8a, 0x04];
        let mut m = mem();
        m.write(0x8000, 1, 0x42).unwrap(); // [cs:si] dengan cs=0 → 0x8000
        m.write(0x8080, 1, 0x24).unwrap(); // [ds:si] dengan ds=8 → 0x8080
        let mut cpu = load(&mut m, &code);
        cpu.ds = 0x0008;
        run(&mut cpu, &mut m, 3);
        assert_eq!(cpu.r8(0), 0x24, "al = [ds:si] (0x8080) = 0x24");
    }

    #[test]
    fn test_lodsb_int10_output() {
        // be 0c 7c (mov si, 0x7c0c → data); ac (lodsb); b4 0e (mov ah, 0x0e); cd 10 (int 10h);
        // 3c 00 (cmp al,0); 75 f7 (jnz -9) — data 'A' di 0x7c0c, 0x00 di 0x7c0d
        let code = [
            0xbe, 0x0c, 0x7c, 0xac, 0xb4, 0x0e, 0xcd, 0x10, 0x3c, 0x00, 0x75, 0xf7, b'A', 0x00,
        ];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 6); // loop sekali: tulis 'A', al=0 → stop
        assert_eq!(cpu.out, vec![b'A'], "INT 10h AH=0E harus output 'A'");
    }
    #[ignore]
    #[test]
    fn test_int13_extended_read_iso_mbr() {
        // INT 13h AH=42 dengan DAP di DS:SI — baca sektor 0 dari ISO
        let Some(iso) = boot_iso_path() else { return };
        let mut cpu = X86Cpu::new();
        cpu.disk = Some(Box::new(FileDisk::open(&iso).expect("open iso")));
        let mut m = mem();
        cpu.es = 0x1000;
        // DAP 16-byte: size=16@0, count=1@2, off=0@4, seg=0x1000@6, lba=0@8
        m.write(0x0, 1, 16).unwrap();
        m.write(0x1, 1, 0).unwrap();
        m.write(0x2, 1, 1).unwrap();
        m.write(0x4, 1, 0x00).unwrap();
        m.write(0x5, 1, 0x00).unwrap();
        m.write(0x6, 1, 0x00).unwrap();
        m.write(0x7, 1, 0x10).unwrap(); // seg = 0x1000
        m.write(0x8, 1, 0).unwrap();
        m.write(0x9, 1, 0).unwrap();
        m.write(0xa, 1, 0).unwrap();
        m.write(0xb, 1, 0).unwrap();
        let code = [0xcd, 0x13];
        let mut cpu2 = load(&mut m, &code);
        cpu2.disk = cpu.disk.take();
        cpu2.ds = 0;
        cpu2.si_set(0);
        cpu2.r8h_set(0, 0x42); // AH=0x42 di CPU yang benar (cpu2), bukan cpu
        run(&mut cpu2, &mut m, 1);
        assert!(!cpu2.cf(), "INT 13h AH=42 harus sukses");
        // sektor 0 (MBR) terbaca di 0x1000:0
        let b = m.read(0x10000, 1).unwrap();
        assert_eq!(b, 0xeb, "MBR byte pertama = 0xeb (jmp short)");
        // signature 55 aa — read(510,2) little-endian = 0xaa55
        let sig = m.read(0x10000 + 510, 2).unwrap();
        assert_eq!(sig, 0xaa55, "MBR signature (little-endian)");
    }

    /// E2E: eksekusi MBR asli ISO (ISOLINUX hybrid) — beberapa instruksi pertama.
    #[ignore]
    #[test]
    fn test_boot_iso_mbr_executes() {
        let Some(iso) = boot_iso_path() else { return };
        let mut file = std::fs::File::open(&iso).expect("open");
        let mut mbr = [0u8; 512];
        use std::io::Read;
        file.read_exact(&mut mbr).expect("read mbr");
        assert_eq!(mbr[510], 0x55);
        assert_eq!(mbr[511], 0xaa);
        let mut m = mem();
        let mut cpu = load(&mut m, &mbr);
        cpu.disk = Some(Box::new(FileDisk::open(&iso).expect("disk")));
        // jmp 0x65; nop...; boot sector ISOLINUX — harus jalan tanpa fault
        let mut ok = 0;
        for _ in 0..40 {
            match cpu.step(&mut m) {
                Ok(_) => ok += 1,
                Err(e) => panic!("fault @0x{:x}: {}", cpu.pc(), e.reason),
            }
            if cpu.halted {
                break;
            }
        }
        assert!(
            ok >= 10,
            "MBR harus mengeksekusi >= 10 instruksi, dapat {}",
            ok
        );
        // IP harus maju melewati header (jmp 0x65) dan memanggil INT 13h
        assert!(
            cpu.ip > 0x65,
            "IP harus melewati jmp awal, ip=0x{:x}",
            cpu.ip
        );
    }

    /// E2E: GRUB boot.img (El Torito LBA 667) — eksekusi dengan INT 13h AH=42.
    #[ignore]
    #[test]
    fn test_boot_grub_bootimg_executes() {
        let Some(iso) = boot_iso_path() else { return };
        use std::io::{Read, Seek, SeekFrom};
        let mut file = std::fs::File::open(&iso).expect("open");
        file.seek(SeekFrom::Start(667 * 2048)).expect("seek");
        let mut img = [0u8; 4096];
        file.read_exact(&mut img).expect("read boot img");
        let mut m = mem();
        let mut cpu = load(&mut m, &img);
        cpu.disk = Some(Box::new(FileDisk::open(&iso).expect("disk")));
        // boot.img: call next / jmp; ...; xor ax,ax; mov ss,ax; mov sp,0x6000; ...
        let mut ok = 0;
        for _ in 0..80 {
            match cpu.step(&mut m) {
                Ok(_) => ok += 1,
                Err(e) => panic!("fault @0x{:x}: {}", cpu.pc(), e.reason),
            }
            if cpu.halted {
                break;
            }
        }
        assert!(
            ok >= 20,
            "GRUB boot.img harus mengeksekusi >= 20 instruksi, dapat {}",
            ok
        );
    }

    #[test]
    fn test_cpuid_leaf0_vendor() {
        // CPUID leaf 0 → vendor string "GenuineIntel"
        let code = [
            0x31, 0xc0, // xor eax, eax  (eax = 0)
            0x0f, 0xa2, // cpuid
            0x90, // nop (placeholder)
        ];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 3);
        // EBX=0x756e6547 ('uneG'), EDX=0x49656e69 ('ineI'), ECX=0x6c65746e ('ntel')
        assert_eq!(cpu.r32(1), 0x756e_6547, "EBX vendor 'uneG'");
        assert_eq!(cpu.r32(3), 0x4965_6e69, "EDX vendor 'ineI'");
        assert_eq!(cpu.r32(2), 0x6c65_746e, "ECX vendor 'ntel'");
        // Vendor string utuh "GenuineIntel" (little-endian per 4-byte reg).
        let mut v: Vec<u8> = Vec::new();
        v.extend_from_slice(&cpu.r32(1).to_le_bytes());
        v.extend_from_slice(&cpu.r32(3).to_le_bytes());
        v.extend_from_slice(&cpu.r32(2).to_le_bytes());
        assert_eq!(String::from_utf8_lossy(&v), "GenuineIntel");
    }

    #[test]
    fn test_cpuid_leaf1_features() {
        // CPUID leaf 1 → features + stepping
        // Real mode: xor eax, eax + mov al, 1 (set low byte saja, 0 extend ke 32-bit)
        let code = [
            0x31, 0xc0, // xor eax, eax
            0xb0, 0x01, // mov al, 1 → eax = 1
            0x0f, 0xa2, // cpuid
            0x90, // nop
        ];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 4);
        // EDX harus punya FPU(0), TSC(4), CX8(8), SSE(25), SSE2(26)
        let edx = cpu.r32(3);
        assert!(edx & (1 << 0) != 0, "FPU bit harus set");
        assert!(edx & (1 << 4) != 0, "TSC bit harus set");
        assert!(edx & (1 << 25) != 0, "SSE bit harus set");
        assert!(edx & (1 << 26) != 0, "SSE2 bit harus set");
    }

    #[test]
    fn test_bswap_ecx() {
        // BSWAP ECX (0f c9): 0x12345678 → 0x78563412
        // Real mode: prefix 66 untuk 32-bit operand
        let code = [
            0x66, 0xb9, 0x78, 0x56, 0x34, 0x12, // mov ecx, 0x12345678
            0x0f, 0xc9, // bswap ecx
            0x90, // nop
        ];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 3);
        assert_eq!(cpu.r32(1), 0x7856_3412, "bswap ecx harus balik byte");
    }

    #[test]
    fn test_bswap_eax() {
        // BSWAP EAX (0f c8): 0xAABBCCDD → 0xDDCCBBAA
        let code = [
            0x66, 0xb8, 0xDD, 0xCC, 0xBB, 0xAA, // mov eax, 0xAABBCCDD
            0x0f, 0xc8, // bswap eax
            0x90, // nop
        ];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 3);
        assert_eq!(cpu.r32(0), 0xDDCC_BBAA, "bswap eax harus balik byte");
    }

    #[test]
    fn test_shrd_shld() {
        // 16-bit SHRD imm8 (0f ac /2, imm): shrd ax, cx, 4
        // ax = 0x1234, cx = 0xABCD → (0x1234>>4) | (0xABCD<<12) = 0x0123 | 0xD000 = 0xD123
        // Bahaya endian: shrd dest, src, x: dest.right(x) | src.left(16-x)
        let code = [
            0xb8, 0x34, 0x12, // mov ax, 0x1234
            0xb9, 0xcd, 0xab, // mov cx, 0xABCD
            0x0f, 0xac, 0xc8, 0x04, // shrd ax, cx, 4
            0x90,
        ];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 4);
        assert_eq!(cpu.r16(0), 0xD123, "shrd ax, cx, 4 = 0xD123");
        // CF = bit terakhir keluar = bit (x-1=3) dari dest 0x1234 = 0
        assert!(!cpu.flag(FLAG_CF), "CF = bit 3 dest = 0");

        // 32-bit SHRD imm (prefix 66): shrd eax, ecx, 8
        // eax = 0x12345678, ecx = 0xAAAAAAAA → (eax>>8)|(ecx<<24) = 0x00123456 | 0xAA000000 = 0xAA123456
        let code = [
            0x66, 0xb8, 0x78, 0x56, 0x34, 0x12, // mov eax, 0x12345678
            0x66, 0xb9, 0xaa, 0xaa, 0xaa, 0xaa, // mov ecx, 0xAAAAAAAA
            0x66, 0x0f, 0xac, 0xc8, 0x08, // shrd eax, ecx, 8
            0x90,
        ];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 4);
        assert_eq!(cpu.r32(0), 0xAA12_3456, "shrd eax, ecx, 8");

        // SHLD 16-bit: shld ax, cx, 4 → (0x1234<<4)|(0xABCD>>12) = 0x2340|0x000A = 0x234A
        let code = [
            0xb8, 0x34, 0x12, // mov ax, 0x1234
            0xb9, 0xcd, 0xab, // mov cx, 0xABCD
            0x0f, 0xa4, 0xc8, 0x04, // shld ax, cx, 4
            0x90,
        ];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 4);
        assert_eq!(cpu.r16(0), 0x234A, "shld ax, cx, 4 = 0x234A");

        // SHRD by CL (0f ad): cl = 3 → shrd ax, dx, 3
        // ax = 0x1234, dx = 0xABCD → (0x1234>>3)|(0xABCD<<13) = 0x0246 | 0xA000 = 0xA246
        let code = [
            0xb8, 0x34, 0x12, // mov ax, 0x1234
            0xba, 0xcd, 0xab, // mov dx, 0xABCD (bukan CX — CL dipakai count)
            0xb1, 0x03, // mov cl, 3
            0x0f, 0xad, 0xd0, // shrd ax, dx, cl  (modrm D0: rm=AX dest, reg=DX src)
            0x90,
        ];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 5);
        assert_eq!(cpu.r16(0), 0xA246, "shrd ax, dx, cl(3) = 0xA246");
    }

    #[test]
    fn test_rdtsc_returns_nonzero() {
        // RDTSC (0f 31): harus return timestamp > 0 setelah beberapa instruksi
        let code = [
            0x0f, 0x31, // rdtsc → EDX:EAX
            0x90, // nop
        ];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 2);
        let ts = cpu.r32(0) as u64 | ((cpu.r32(2) as u64) << 32);
        assert!(ts > 0, "RDTSC harus return timestamp > 0");
    }

    #[test]
    fn test_cpuid_leaf_extended() {
        // CPUID leaf 0x80000001 → extended features (LM bit)
        let code = [
            0x66, 0xb8, 0x01, 0x00, 0x00, 0x80, // mov eax, 0x80000001
            0x0f, 0xa2, // cpuid
            0x90, // nop
        ];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 3);
        let edx = cpu.r32(3);
        assert!(edx & (1 << 29) != 0, "Long Mode bit harus set");
        assert!(edx & (1 << 20) != 0, "NX bit harus set");
    }

    #[test]
    fn test_inc_dec_of_flag() {
        // OF INC/DEC harus set hanya saat signed overflow:
        //   INC: hasil == INT_MIN (0x8000)  → operand +max
        //   DEC: hasil == INT_MAX (0x7fff)  → operand −min
        // Grup ff (r/m16): ff c0 (inc ax), ff c8 (dec ax).
        let mut m = mem();
        // mov ax, 0x7fff; inc ax; dec ax
        let code = [
            0xb8, 0xff, 0x7f, // mov ax, 0x7fff
            0xff, 0xc0, // inc ax → 0x8000 (overflow!)
            0xff, 0xc8, // dec ax → 0x7fff (back, overflow!)
        ];
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 3);
        assert!(cpu.flag(FLAG_OF), "inc ax 0x7fff→0x8000 harus OF");

        // Dari 0x8000: inc → 0x8001 (TIDAK overflow), dec dari 0x8001 → 0x8000 (tidak)
        let code = [
            0xb8, 0x00, 0x80, // mov ax, 0x8000
            0xff, 0xc0, // inc ax → 0x8001 (tidak overflow)
            0xff, 0xc8, // dec ax → 0x8000 (tidak overflow)
        ];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 3);
        assert!(
            !cpu.flag(FLAG_OF),
            "inc/dec di sekitar 0x8000 (negatif) tak OF"
        );

        // 8-bit (fe): inc al 0x7f→0x80 overflow; dec al dari 0x00 → 0xff TIDAK overflow
        let code = [
            0xb0, 0x7f, // mov al, 0x7f
            0xfe, 0xc0, // inc al → 0x80 (overflow)
        ];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 2);
        assert!(cpu.flag(FLAG_OF), "inc al 0x7f→0x80 harus OF");

        let code = [
            0xb0, 0x00, // mov al, 0x00
            0xfe, 0xc8, // dec al → 0xff (tidak overflow)
        ];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 2);
        assert!(!cpu.flag(FLAG_OF), "dec al 0x00→0xff tak OF");
    }

    #[test]
    fn test_ff3_call_far_real_mode() {
        // ff 1e 00 90 = ff /3 mod=00 rm=110 → [disp16] 0x9000 (DS).
        // Real mode (opsz 16): [0x9000] = off 16-bit, [0x9002] = cs 16-bit.
        // Sebelum lompat: push CS lalu push IP (return address).
        let code = [0xff, 0x1e, 0x00, 0x90, 0x90];
        let mut m = mem();
        m.write(0x9000, 2, 0x2000).unwrap();
        m.write(0x9002, 2, 0x1234).unwrap();
        let mut cpu = load(&mut m, &code); // cs=0, ip=0x7c00, ss=0, sp=0x7c00
        run(&mut cpu, &mut m, 1);
        assert_eq!(cpu.cs, 0x1234, "cs = 0x1234 (segmen target)");
        assert_eq!(cpu.ip, 0x2000, "ip = 0x2000 (offset target)");
        assert_eq!(cpu.pc(), 0x1234 * 16 + 0x2000);
        // Return frame di stack (atas→bawah): IP 0x7c04, CS 0x0000.
        let sp = cpu.sp();
        assert_eq!(sp, 0x7c00 - 4, "sp turun 4 (2 push 16-bit)");
        let b = m.read(sp as u64, 2).unwrap();
        assert_eq!(b, 0x7c04, "ret IP = instruksi setelah ff /3");
        let b = m.read((sp as u64) + 2, 2).unwrap();
        assert_eq!(b, 0x0000, "ret CS = 0 (asli)");
    }

    #[test]
    fn test_ff3_call_far_pmode_cs_eip() {
        // Protected mode: ff /3 dengan opsz 32 — [ea] = EIP 32-bit, [ea+4] = CS.
        // Setup: masuk pmode manual (cr0 bit0). modrm 00_011_101 = mod=00 rm=101
        // → [disp32] (32-bit addressing, bukan SIB).
        // Arahkan CS ke segmen 8 (flat, seperti GRUB pmode), EIP = 0x100000.
        let mut m = mem();
        // Buat regs: mem[0x2000] = EIP(4B), mem[0x2004] = CS(2B)
        m.write(0x2000, 4, 0x100_000).unwrap();
        m.write(0x2004, 2, 0x0008).unwrap();
        // code: ff 1d <disp32=0x2000> → call far [ds:0x2000]
        let code = [0xff, 0x1d, 0x00, 0x20, 0x00, 0x00, 0x90];
        let mut cpu = load(&mut m, &code);
        cpu.cr[0] = 1; // PE bit → pmode
        cpu.pmode = true;
        cpu.sp_set(0x7ff0); // ESP di bawah 1MB (stack pmode)
        run(&mut cpu, &mut m, 1);
        assert_eq!(cpu.cs, 0x0008, "cs = 0x8 (selector flat)");
        assert_eq!(cpu.ip, 0x100_000, "eip = 0x100000");
        // Frame: [esp] = EIP ret (0x7c06), [esp+4] = CS (0).
        let esp = cpu.sp();
        assert_eq!(esp, 0x7ff0 - 8, "esp turun 8 (push32 x2)");
        assert_eq!(
            m.read(esp as u64, 4).unwrap(),
            0x7c06,
            "ret EIP = instruksi setelah ff /3"
        );
        assert_eq!(
            m.read((esp as u64) + 4, 4).unwrap(),
            0x0000,
            "ret CS (32-bit slot) = 0"
        );
    }

    #[test]
    fn test_bt_group() {
        // BT/BTS/BTR/BTC register dest (0f a3/ab/b3/bb).
        // eax=0x2000 (bit13); ecx=13; lalu ecx=14 utk bts/btr/btc bit14.
        let code = [
            0xb8, 0x00, 0x20, 0x00, 0x00, // mov eax, 0x2000
            0xb9, 0x0d, 0x00, 0x00, 0x00, // mov ecx, 13
            0x0f, 0xa3, 0xc8, // bt eax, ecx
            0x0f, 0xab, 0xc8, // bts eax, ecx (bit13 tetap 1)
            0xb9, 0x0e, 0x00, 0x00, 0x00, // mov ecx, 14
            0x0f, 0xab, 0xc8, // bts eax, ecx (bit14 0->1, CF=0)
            0x0f, 0xb3, 0xc8, // btr eax, ecx (bit14 hapus, CF=1)
            0x0f, 0xbb, 0xc8, // btc eax, ecx (bit14 0->1, CF=0)
            0x90,
        ];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        cpu.pmode = true; // opsz 32
        cpu.cr[0] = 1;
        run(&mut cpu, &mut m, 3); // mov, mov, bt
        assert!(cpu.flag(FLAG_CF), "bt bit13 (0x2000) → CF=1");
        assert_eq!(cpu.r32(0), 0x2000, "bt tidak mengubah dest");
        run(&mut cpu, &mut m, 1); // bts bit13
        assert!(cpu.flag(FLAG_CF), "bts ke bit yang sudah set → CF=1");
        run(&mut cpu, &mut m, 2); // mov ecx,14 + bts bit14
        assert!(!cpu.flag(FLAG_CF), "bts ke bit kosong → CF=0");
        assert_eq!(cpu.r32(0) & (1 << 14), 1 << 14, "bts set bit14");
        run(&mut cpu, &mut m, 1); // btr bit14
        assert!(cpu.flag(FLAG_CF), "btr bit ter-set → CF=1");
        assert_eq!(cpu.r32(0) & (1 << 14), 0, "btr hapus bit14");
        run(&mut cpu, &mut m, 1); // btc bit14
        assert!(!cpu.flag(FLAG_CF), "btc bit kosong → CF=0");
        assert_eq!(cpu.r32(0) & (1 << 14), 1 << 14, "btc toggle bit14");
    }

    #[test]
    fn test_bt_group_imm() {
        // 0f ba /4 (bt imm8) dan /7 (btc imm8) pada register.
        let code = [
            0xb8, 0x00, 0x10, 0x00, 0x00, // mov eax, 0x1000 (bit 12)
            0x0f, 0xba, 0xe0,
            0x0c, // bt eax, 12 -> CF=1 (modrm e0: mod11 reg100=bt rm000=eax)
            0x0f, 0xba, 0xf8, 0x0c, // btc eax, 12 -> CF=1, hapus bit (modrm f8: reg111=btc)
            0xb8, 0x00, 0x00, 0x00, 0x00, // mov eax, 0
            0x0f, 0xba, 0xe8, 0x01, // bt eax, 1 -> CF=0 (modrm e8: reg100)
            0x90,
        ];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        cpu.pmode = true;
        cpu.cr[0] = 1;
        run(&mut cpu, &mut m, 2);
        assert!(cpu.flag(FLAG_CF), "bt imm12 (0x1000) CF=1");
        assert_eq!(cpu.r32(0), 0x1000);
        run(&mut cpu, &mut m, 1);
        assert!(cpu.flag(FLAG_CF), "btc imm12 CF=1 (bit lama set)");
        assert_eq!(cpu.r32(0), 0, "btc hapus bit12");
        run(&mut cpu, &mut m, 2);
        assert!(!cpu.flag(FLAG_CF), "bt imm1 dari 0 CF=0");
    }

    #[test]
    fn test_rep_movs_bulk_fast_path() {
        // Fast path bulk: rep movsw (f3 a5) — copy 100 byte per chunk,
        // si/di maju, cx = 0, isi dst = source.
        let mut m = mem();
        for (i, b) in (0u8..100).enumerate() {
            m.write(0x8000 + i as u64, 1, b as u64).unwrap();
        }
        let code = [
            0xbe, 0x00, 0x80, // mov si, 0x8000
            0xbf, 0x00, 0x90, // mov di, 0x9000
            0xb9, 0x32, 0x00, // mov cx, 50 (word → 100 byte)
            0xf3, 0xa5, // rep movsw
            0x90,
        ];
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 4);
        assert_eq!(cpu.cx(), 0, "cx habis setelah rep");
        assert_eq!(cpu.si(), 0x8064_u16, "si maju 100");
        assert_eq!(cpu.di(), 0x9064_u16, "di maju 100");
        for i in 0..100u64 {
            assert_eq!(m.read(0x9000 + i, 1).unwrap(), i, "copy byte {i}");
        }
    }

    #[test]
    fn test_rep_stos_bulk_fast_path() {
        // Fast path bulk: rep stosw (f3 ab) — isi 100 byte pola 0x3432
        // (ax = 0x3234: n=2 → byte 0 = 0x34, byte 1 = 0x32).
        let mut m = mem();
        let code = [
            0xb8, 0x34, 0x32, // mov ax, 0x3234
            0xbf, 0x00, 0x90, // mov di, 0x9000
            0xb9, 0x32, 0x00, // mov cx, 50
            0xf3, 0xab, // rep stosw
            0x90,
        ];
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 4);
        assert_eq!(cpu.cx(), 0, "cx habis setelah rep");
        assert_eq!(cpu.di(), 0x9064_u16, "di maju 100");
        for i in 0..50u64 {
            assert_eq!(m.read(0x9000 + i * 2, 2).unwrap(), 0x3234, "pola dword {i}");
        }
    }

    #[test]
    fn test_rep_movs_zero_count_noop() {
        // RE dengan cx=0: tidak ada operasi (semantik x86) — si/di tetap.
        let mut m = mem();
        m.write(0x8000, 2, 0xaaaa).unwrap();
        let code = [
            0xbe, 0x00, 0x80, // mov si, 0x8000
            0xbf, 0x00, 0x90, // mov di, 0x9000
            0xb9, 0x00, 0x00, // mov cx, 0
            0xf3, 0xa5, // rep movsw
            0x90,
        ];
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 4);
        assert_eq!(cpu.si(), 0x8000, "si tetap saat count 0");
        assert_eq!(cpu.di(), 0x9000, "di tetap saat count 0");
        assert_eq!(m.read(0x9000, 2).unwrap(), 0, "tidak ada copy");
    }

    #[test]
    fn test_idiv_signed_16bit() {
        // DX:AX = -21 (0xFFFFFFEB); idiv cx (cx=7) → AX = -3 (0xFFFD), DX = 0
        let code = [
            0xba, 0xff, 0xff, // mov dx, 0xffff
            0xb8, 0xeb, 0xff, // mov ax, 0xffeb
            0xb9, 0x07, 0x00, // mov cx, 7
            0xf7, 0xf9, // idiv cx
            0x90, // nop
        ];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 4);
        assert_eq!(cpu.r16(0) as i16, -3, "kuosien idiv -21/7 = -3");
        assert_eq!(cpu.r16(2), 0, "sisa idiv -21/7 = 0");
    }

    #[test]
    fn test_idiv_remainder_and_byzero() {
        // DX:AX = 7; idiv cx (cx=2) → AX=3, DX=1
        let code = [
            0xba, 0x00, 0x00, // mov dx, 0
            0xb8, 0x07, 0x00, // mov ax, 7
            0xb9, 0x02, 0x00, // mov cx, 2
            0xf7, 0xf9, // idiv cx
            0x90,
        ];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 4);
        assert_eq!(cpu.r16(0), 3, "7/2 = 3");
        assert_eq!(cpu.r16(2), 1, "7%2 = 1");

        // idiv by zero → halted
        let code = [
            0xb9, 0x00, 0x00, // mov cx, 0
            0xf7, 0xf9, // idiv cx → by zero
        ];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 2);
        assert!(cpu.halted, "idiv by zero harus halt");
    }

    #[test]
    fn test_lahf_sahf() {
        // lahf: 'lahf' opcode 0x9f — set flags lalu AH = FLAGS yg relevan.
        let code = [
            0xf9, // stc → CF=1
            0x9f, // lahf → AH = 0x03 (CF + bit1)
            0xb4, 0x00, // mov ah, 0
        ];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 2);
        assert_eq!(cpu.r8h(0), 0x03, "lahf dgn CF set → AH = 0x03");

        // sahf: muat AH ke flags → SF/ZF/CF (0xC1: SF+ZF+CF).
        let code = [
            0xb4, 0xc1, // mov ah, 0xc1 (SF+ZF+CF)
            0x9e, // sahf
        ];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 2);
        assert!(cpu.flag(FLAG_SF), "sahf SF");
        assert!(cpu.flag(FLAG_ZF), "sahf ZF");
        assert!(cpu.flag(FLAG_CF), "sahf CF");
        assert!(!cpu.flag(FLAG_AF), "sahf AF harus bersih");
        assert!(!cpu.flag(FLAG_PF), "sahf PF harus bersih");
    }

    /// E2E boot CD (El Torito): load_boot_image (DL=0xE0) + AH=42 drive CD
    /// membaca dalam blok 2048 (byte offset = lba*2048). Disk rekaman mencatat
    /// read_bytes — cdboot harus membacanya di offset bi_file*2048
    /// (ubuntu-26.04: 667; 26.04.1: 673 — tidak di-hardcode).
    #[test]
    fn test_cd_boot_eltorito_ah42_reads_2048_block() {
        use crate::iso::{parse_eltorito, read_boot_image};
        struct RecDisk {
            reads: Vec<u64>,
        }
        impl X86Disk for RecDisk {
            fn read(&mut self, _lba: u64, _count: u16, buf: &mut [u8]) -> Result<(), String> {
                buf.fill(0);
                Ok(())
            }
            fn read_bytes(&mut self, offset: u64, buf: &mut [u8]) -> Result<(), String> {
                self.reads.push(offset);
                buf.fill(0xEE);
                Ok(())
            }
            fn total_sectors(&self) -> u64 {
                0
            }
        }
        let iso = root_of("ubuntu-26.04.1-desktop-amd64.iso");
        if !std::path::Path::new(&iso).exists() {
            eprintln!("skipped: ISO tidak ada");
            return;
        }
        let mut f = std::fs::File::open(&iso).unwrap();
        let boot = parse_eltorito(&mut f).unwrap();
        // Boot image LBA spesifik versi ISO (26.04: 667, 26.04.1: 673) —
        // validasi umum, bukan hardcode per-ISO.
        assert!(boot.entry.image_lba > 0, "boot image LBA harus ada");
        let image = read_boot_image(&mut f, &boot.entry, 0x10000).unwrap();
        let mut m = mem();
        let mut cpu = X86Cpu::new();
        cpu.disk = Some(Box::new(RecDisk { reads: Vec::new() }));
        cpu.load_boot_image(&mut m, &image, 0xE0).unwrap();
        assert_eq!(cpu.cd_drive, Some(0xE0));
        assert_eq!(cpu.dl(), 0xE0);
        // cdboot step 1-32: inisialisasi + baca bi_file (LBA 667, blok 2048).
        run(&mut cpu, &mut m, 40);
        // Target baca cdboot: esc:bx = (DATA_ADDR-0x200)>>4 : 0 → 0x800:0 = linear 0x8000.
        // Sebaris data 0xEE dari read_bytes → menandakan read_cd_blocks dipakai.
        let b = m.read(0x8000, 1).unwrap();
        assert_eq!(
            b, 0xEE,
            "cdboot AH=42 (CD) harus membaca via read_bytes (blok 2048)"
        );
        // Belum halt.
        assert!(!cpu.halted, "cdboot 40 step tanpa fault");
    }

    /// E2E Machine: output INT 10h AH=0E (BIOS teletype) harus muncul di
    /// `MachineResult.console` — sebelumnya X86Cpu.`out` tidak pernah
    /// diekspos lewat `console_output()` → CLI `--boot-iso` selalu
    /// "BIOS console:" kosong walau BIOS sudah mencetak "GRUB ".
    #[test]
    fn test_console_output_machine_propagates() {
        use crate::machine::Machine;
        // loop @0x7c00: lodsb; cmp al,0; je done(0x7c0e); mov ah,0x0e; int 10h; jmp loop
        // done @0x7c0e: hlt. data "Hi!\0" @0x7c11.
        let code = [
            0xbe, 0x11, 0x7c, // 0x7c00: mov si, 0x7c11
            0xac, // 0x7c03: lodsb
            0x3c, 0x00, // 0x7c04: cmp al, 0
            0x74, 0x06, // 0x7c06: je +6 → 0x7c0e
            0xb4, 0x0e, // 0x7c08: mov ah, 0x0e
            0xcd, 0x10, // 0x7c0a: int 10h
            0xeb, 0xf1, // 0x7c0c: jmp -15 → 0x7c00
            0xf4, // 0x7c0e: hlt (done)
            0x90, 0x90, // 0x7c0f-0x7c10: pad
            b'H', b'i', b'!', 0x00, // 0x7c11
        ];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        cpu.disk = None;
        let mut machine = Machine::new(Box::new(cpu), m, 20);
        let r = machine.run().unwrap();
        assert_eq!(r.console, b"Hi!", "console harus berisi output INT 10h");
        assert!(r.summary().contains("console: [Hi!] (3 bytes)"));
    }

    /// VGA text buffer mirror: write16 ke 0xB8000 ter-capture di `cpu.vga`
    /// dan `vga_text()` mengembalikan baris teks 80x25.
    #[test]
    fn test_vga_text_mirror() {
        let mut m = mem();
        // mov word [ds:0x0000], 0x0748 ('H'); mov word [ds:0x0002], 0x0769 ('i')
        // dengan ds=0xB800 → alamat linear 0xB8000 (region VGA text).
        let code = [
            0xc7, 0x06, 0x00, 0x00, 0x48, 0x07, // mov word [0x0000], 0x0748
            0xc7, 0x06, 0x02, 0x00, 0x69, 0x07, // mov word [0x0002], 0x0769
        ];
        let mut cpu = load(&mut m, &code);
        cpu.ds = 0xB800;
        run(&mut cpu, &mut m, 2);
        assert_eq!(cpu.vga[0], b'H');
        assert_eq!(cpu.vga[1], 0x07);
        assert_eq!(cpu.vga[2], b'i');
        let t = cpu.vga_text();
        assert!(
            t.starts_with("Hi"),
            "vga_text harus 'Hi...', dapat: {:?}",
            t
        );
        // Memori guest juga menerima tulis (region RAM menutupi 0xB8000).
        assert_eq!(m.read(0xB8000, 2).unwrap(), 0x0748);
    }

    /// INT 13h AH=42 DAP 64-bit LBA: dword tinggi (+12) harus ikut dibaca.
    /// Disk rekaman mencatat LBA yang diminta.
    #[test]
    fn test_int13_dap_segment_wrap_16bit() {
        // Real-mode addressing: offset me-wrap per segmen 64KB. INT 13h AH=42
        // dgn count besar (> 64KB dari seg 0x6800) harus menulis ulang awal
        // segmen, BUKAN lanjut linear menimpa stack (0x78000-an).
        struct RecDisk;
        impl X86Disk for RecDisk {
            fn read(&mut self, lba: u64, _count: u16, buf: &mut [u8]) -> Result<(), String> {
                // Pola: byte = (lba + i*7) mod 251 — deterministik, mudah dicek.
                for (i, b) in buf.iter_mut().enumerate() {
                    *b = ((lba.wrapping_add((i * 7) as u64) & 0xfb) as u8) ^ 0xa5;
                }
                Ok(())
            }
            fn total_sectors(&self) -> u64 {
                0x1000
            }
            fn read_bytes(&mut self, _offset: u64, buf: &mut [u8]) -> Result<(), String> {
                buf.fill(0);
                Ok(())
            }
        }
        let mut m = mem();
        // DAP @ 0:0x600: count=192 (192*512=98304 > 64KB), off=0, seg=0x6800.
        m.write(0x602, 2, 192).unwrap();
        m.write(0x604, 2, 0x0000).unwrap();
        m.write(0x606, 2, 0x6800).unwrap();
        m.write(0x608, 4, 0).unwrap();
        m.write(0x60c, 4, 0).unwrap();
        let mut cpu = load(&mut m, &[0xcd, 0x13]);
        cpu.disk = Some(Box::new(RecDisk));
        cpu.ds = 0;
        cpu.si_set(0x600);
        cpu.r8h_set(0, 0x42);
        run(&mut cpu, &mut m, 1);
        assert!(!cpu.cf(), "INT 13h AH=42 harus sukses");
        // Byte ke-65537 (idx 0x10000) harus kembali ke awal segmen 0x68000,
        // bukan ke 0x78000 (wrap 16-bit).
        let w0 = m.read(0x68000, 1).unwrap();
        assert_eq!(
            w0,
            (((0u64.wrapping_add(0x10000u64.wrapping_mul(7)) & 0xfb) as u8) ^ 0xa5) as u64,
            "wrap: byte idx 0x10000 menulis ulang 0x68000"
        );
        // Byte terakhir segmen (off 0xFFFF) = data idx 0xFFFF — area stack
        // di atas 0x78000 tidak boleh tersentuh.
        assert_eq!(
            m.read(0x68000 + 0xffff, 1).unwrap(),
            ((((0xffffu64 * 7) & 0xfb) as u8) ^ 0xa5) as u64
        );
        assert_eq!(
            m.read(0x78000, 1).unwrap(),
            0,
            "0x78000 (luar segmen) tak tersentuh"
        );
    }

    #[test]
    fn test_int13_dap_64bit_lba() {
        struct RecDisk {
            lba: u64,
            count: u16,
        }
        impl X86Disk for RecDisk {
            fn read(&mut self, lba: u64, count: u16, buf: &mut [u8]) -> Result<(), String> {
                self.lba = lba;
                self.count = count;
                // Tulis LBA yang diminta ke awal buffer agar bisa diverifikasi
                // oleh test (Box<dyn> tak bisa dibaca balik).
                for (i, b) in lba.to_le_bytes().iter().enumerate() {
                    if i < buf.len() {
                        buf[i] = *b;
                    }
                }
                Ok(())
            }
            fn total_sectors(&self) -> u64 {
                0x1_0000_0002
            }
            fn read_bytes(&mut self, _offset: u64, buf: &mut [u8]) -> Result<(), String> {
                buf.fill(0xBB);
                Ok(())
            }
        }
        let mut m = mem();
        // DAP di DS:SI = 0:0x600: lba_lo=2 lba_hi=0x42 → lba = 0x42_0000_0002
        m.write(0x602, 1, 1).unwrap(); // count
        m.write(0x604, 1, 0x00).unwrap(); // offset low = 0
        m.write(0x605, 1, 0x00).unwrap(); // offset high = 0
        m.write(0x606, 1, 0x00).unwrap(); // seg low
        m.write(0x607, 1, 0x10).unwrap(); // seg = 0x1000 (buffer @ 0x10000)
        m.write(0x608, 1, 2).unwrap(); // lba lo (dword 1)
        m.write(0x60c, 1, 0x42).unwrap(); // lba hi (dword 2)
        let mut cpu = load(&mut m, &[0xcd, 0x13]); // int 13h
        cpu.disk = Some(Box::new(RecDisk { lba: 0, count: 0 }));
        cpu.ds = 0;
        cpu.si_set(0x600);
        cpu.r8h_set(0, 0x42);
        run(&mut cpu, &mut m, 1);
        assert!(!cpu.cf(), "INT 13h AH=42 harus sukses");
        // Buffer 0x1000:0 berisi LBA 64-bit yang diminta disk (0x42_0000_0002).
        let lba = m.read(0x10000, 8).unwrap();
        assert_eq!(
            lba, 0x42_0000_0002,
            "DAP LBA 64-bit harus ikut dword tinggi"
        );
        let _ = cpu.disk.as_ref().unwrap().total_sectors();
    }

    #[test]
    fn test_x86_snapshot_roundtrip() {
        let mut cpu = X86Cpu::new();
        cpu.gpr[0] = 0x1122_3344;
        cpu.gpr[7] = 0xabcd_ef01;
        cpu.cs = 0x1000;
        cpu.ds = 0x2000;
        cpu.ip = 0x7c00;
        cpu.flags = 0x0246;
        cpu.pmode = true;
        cpu.cr[0] = 1;
        cpu.gdt_base = 0x1_0000;
        cpu.gdt_limit = 0x1f;
        cpu.gdt_cache = vec![1, 2, 3, 4];
        cpu.out = b"GRUB ".to_vec();
        cpu.halted = true;
        cpu.halt_reason = "hlt".into();
        cpu.steps = 123_456;
        cpu.vga[10] = 0x41;
        cpu.vga[VGA_TEXT_SIZE - 1] = 0x7f;
        cpu.cd_drive = Some(0xe0);
        cpu.drive_spt = 63;
        cpu.drive_heads = 255;

        let blob = cpu.snapshot().unwrap();
        let mut b = X86Cpu::new();
        b.restore(&blob).unwrap();
        assert_eq!(b.gpr[0], 0x1122_3344);
        assert_eq!(b.gpr[7], 0xabcd_ef01);
        assert_eq!(b.cs, 0x1000);
        assert_eq!(b.ds, 0x2000);
        assert_eq!(b.ip, 0x7c00);
        assert_eq!(b.flags, 0x0246);
        assert!(b.pmode);
        assert_eq!(b.cr[0], 1);
        assert_eq!(b.gdt_base, 0x1_0000);
        assert_eq!(b.gdt_limit, 0x1f);
        assert_eq!(b.gdt_cache, vec![1, 2, 3, 4]);
        assert_eq!(b.console_output(), b"GRUB ", "console ikut ter-restore");
        assert!(b.halted);
        assert_eq!(b.halt_reason, "hlt");
        assert_eq!(b.steps, 123_456);
        assert_eq!(b.vga[10], 0x41, "mirror VGA text ikut");
        assert_eq!(b.vga[VGA_TEXT_SIZE - 1], 0x7f);
        assert_eq!(b.cd_drive, Some(0xe0));
        assert_eq!(b.drive_spt, 63);
        assert_eq!(b.drive_heads, 255);
    }

    #[test]
    fn test_x86_snapshot_bad_input_keeps_state() {
        let mut cpu = X86Cpu::new();
        cpu.gpr[3] = 7;
        let good = cpu.snapshot().unwrap();

        // Versi salah → error DAN state tidak berubah.
        let mut bad = good.clone();
        bad[0] = 42;
        assert!(cpu.restore(&bad).is_err());
        assert_eq!(cpu.gpr[3], 7, "gagal restore = state utuh");

        // Blob terpotong → error (bukan panic), state utuh.
        assert!(cpu.restore(&good[..good.len() - 8]).is_err());
        assert_eq!(cpu.gpr[3], 7);

        // Blob kecil/tak dikenal → error.
        assert!(cpu.restore(&[9, 9, 9]).is_err());
        assert_eq!(cpu.gpr[3], 7);
    }

    // ── IDT / PIC / PIT ──

    /// CPU protected mode 32-bit datar: GDT base 0 (0x08 code, 0x10 data),
    /// stack SS:ESP = 0x10:0x8000, IDT di 0x1000 dengan gate vektor 0x20 →
    /// 0x2000 (handler `mov al,0x42; iret`).
    fn pmode_cpu(m: &mut MemoryMap) -> X86Cpu {
        let mut cpu = X86Cpu::new();
        cpu.pmode = true;
        cpu.cr[0] = 1;
        cpu.cs = 0x08;
        cpu.ds = 0x10;
        cpu.es = 0x10;
        cpu.ss = 0x10;
        cpu.gdt_base = 0;
        cpu.gdt_limit = 0xFFFF;
        cpu.gdt_cache = vec![0u8; 32];
        cpu.gpr[4] = 0x8000; // ESP
        cpu.idt_base = 0x1000;
        cpu.idt_limit = 0x7FF;
        cpu.set_flag(FLAG_IF, true);
        let gate = [0x00u8, 0x20, 0x08, 0x00, 0x00, 0x8E, 0x00, 0x00];
        for (i, b) in gate.iter().enumerate() {
            m.write(0x1000 + 0x20 * 8 + i as u64, 1, *b as u64).unwrap();
        }
        for (i, b) in [0xb0u8, 0x42, 0xcf].iter().enumerate() {
            m.write(0x2000 + i as u64, 1, *b as u64).unwrap();
        }
        cpu
    }

    #[test]
    fn test_idt_software_int_delivers_and_iret_returns() {
        let mut m = mem();
        let mut cpu = pmode_cpu(&mut m);
        m.write(0x3000, 1, 0xcd).unwrap(); // int 0x20
        m.write(0x3001, 1, 0x20).unwrap();
        cpu.ip = 0x3000;
        let esp0 = cpu.gpr[4];

        cpu.step(&mut m).unwrap();
        assert_eq!(cpu.ip, 0x2000, "lompat ke handler IDT");
        assert_eq!(cpu.cs, 0x08, "selector gate dipakai");
        assert!(!cpu.flag(FLAG_IF), "interrupt gate clear IF");
        assert_eq!(cpu.gpr[4], esp0 - 12, "frame 3 dword (EFLAGS/CS/EIP)");

        cpu.step(&mut m).unwrap(); // mov al, 0x42
        assert_eq!(cpu.r8(0), 0x42);
        cpu.step(&mut m).unwrap(); // iret
        assert_eq!(cpu.ip, 0x3002, "kembali setelah int");
        assert_eq!(cpu.gpr[4], esp0, "stack seimbang");
        assert!(cpu.flag(FLAG_IF), "iret restore IF");
    }

    #[test]
    fn test_empty_idtr_falls_back_to_host_stub() {
        // Tanpa IDT, int 0x13 di pmode tetap memakai BIOS stub (AH=00 reset).
        let mut m = mem();
        let mut cpu = pmode_cpu(&mut m);
        cpu.idt_base = 0;
        cpu.idt_limit = 0;
        cpu.r8h_set(0, 0x00); // AH=0
        cpu.ip = 0x3000;
        m.write(0x3000, 1, 0xcd).unwrap();
        m.write(0x3001, 1, 0x13).unwrap();
        cpu.step(&mut m).unwrap();
        assert_eq!(cpu.ip, 0x3002, "stub kembali ke instruksi berikutnya");
        assert!(!cpu.halted);
    }

    #[test]
    fn test_idt_gate_not_present_falls_back_to_host_stub() {
        // IDTR valid, gate vektor 0x13 ada tapi P=0 → bukan interrupt valid.
        let mut m = mem();
        let mut cpu = pmode_cpu(&mut m);
        let gate = [0x00u8, 0x20, 0x08, 0x00, 0x00, 0x0E, 0x00, 0x00];
        for (i, b) in gate.iter().enumerate() {
            m.write(0x1000 + 0x13 * 8 + i as u64, 1, *b as u64).unwrap();
        }
        cpu.r8h_set(0, 0x00); // AH=0 (INT 13h reset)
        m.write(0x3000, 1, 0xcd).unwrap();
        m.write(0x3001, 1, 0x13).unwrap();
        cpu.ip = 0x3000;
        cpu.step(&mut m).unwrap();
        assert_eq!(cpu.ip, 0x3002, "gate P=0 → host stub");
        assert!(!cpu.halted);
    }

    #[test]
    fn test_pit_irq0_delivered_through_pic_and_idt() {
        let mut m = mem();
        let mut cpu = pmode_cpu(&mut m);
        // PIC master: ICW1..ICW4, lalu unmask semua.
        cpu.port_out(PIC1_CMD, 1, 0x11);
        cpu.port_out(PIC1_DATA, 1, 0x20);
        cpu.port_out(PIC1_DATA, 1, 0x04);
        cpu.port_out(PIC1_DATA, 1, 0x01);
        cpu.port_out(PIC1_DATA, 1, 0x00); // IMR = 0
                                          // PIT ch0 mode 2, reload = 4 cycle.
        cpu.port_out(PIT_CMD, 1, 0x34);
        cpu.port_out(PIT_CH0, 1, 0x04);
        cpu.port_out(PIT_CH0, 1, 0x00);
        // Loop `jmp $` di 0x3000.
        m.write(0x3000, 1, 0xeb).unwrap();
        m.write(0x3001, 1, 0xfe).unwrap();
        cpu.ip = 0x3000;

        for _ in 0..4 {
            cpu.step(&mut m).unwrap();
        }
        assert_eq!(cpu.ip, 0x2000, "IRQ0 → vektor 0x20 via PIC + IDT");
        assert!(!cpu.flag(FLAG_IF));

        cpu.step(&mut m).unwrap(); // mov al, 0x42
        assert_eq!(cpu.r8(0), 0x42);
        cpu.step(&mut m).unwrap(); // iret
        assert_eq!(cpu.ip, 0x3000, "kembali ke loop");
        assert!(cpu.flag(FLAG_IF));
    }

    #[test]
    fn test_pic_ports_icw_imr_irr() {
        let mut cpu = X86Cpu::new();
        cpu.port_out(PIC1_CMD, 1, 0x11);
        cpu.port_out(PIC1_DATA, 1, 0x20);
        cpu.port_out(PIC1_DATA, 1, 0x04);
        cpu.port_out(PIC1_DATA, 1, 0x01);
        assert_eq!(cpu.port_in(PIC1_DATA, 1), 0xFF, "IMR awal semua tertutup");
        cpu.port_out(PIC1_DATA, 1, 0x00);
        assert_eq!(cpu.port_in(PIC1_DATA, 1), 0x00);
        cpu.pic.raise(2);
        cpu.port_out(PIC1_CMD, 1, 0x0A); // OCW3: baca IRR
        assert_eq!(cpu.port_in(PIC1_CMD, 1), 0x04);
    }

    #[test]
    fn test_pit_ports_reload_and_latch() {
        let mut cpu = X86Cpu::new();
        cpu.port_out(PIT_CMD, 1, 0x34); // ch0 lo/hi mode 2
        cpu.port_out(PIT_CH0, 1, 0x10);
        cpu.port_out(PIT_CH0, 1, 0x00);
        cpu.pit.tick(4);
        cpu.port_out(PIT_CMD, 1, 0x00); // latch
        let lo = cpu.port_in(PIT_CH0, 1) as u8;
        let hi = cpu.port_in(PIT_CH0, 1) as u8;
        assert_eq!(u16::from_le_bytes([lo, hi]), 12);
    }

    #[test]
    fn test_lidt_sidt_roundtrip() {
        let mut m = mem();
        // [0x1000] = limit 0x07ff, base 0x00002000
        m.write(0x1000, 2, 0x07FF).unwrap();
        m.write(0x1002, 4, 0x2000).unwrap();
        // lidt [0x1000]; sidt [0x1100]; hlt
        let code = [
            0x0f, 0x01, 0x1e, 0x00, 0x10, // lidt [0x1000]
            0x0f, 0x01, 0x0e, 0x00, 0x11, // sidt [0x1100]
            0xf4,
        ];
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 3);
        assert_eq!(cpu.idt_limit, 0x07FF);
        assert_eq!(cpu.idt_base, 0x2000);
        assert_eq!(m.read(0x1100, 2).unwrap(), 0x07FF);
        assert_eq!(m.read(0x1102, 4).unwrap(), 0x2000);
    }

    #[test]
    fn test_snapshot_restores_idt_pic_pit() {
        let mut cpu = X86Cpu::new();
        cpu.idt_base = 0x1234;
        cpu.idt_limit = 0x7FF;
        cpu.pic.write_cmd(true, 0x11);
        cpu.pic.write_data(true, 0x20);
        cpu.pic.write_data(true, 0x04);
        cpu.pic.write_data(true, 0x01);
        cpu.pic.write_data(true, 0x00);
        cpu.pic.raise(0);
        cpu.pit.write_cmd(0x34);
        cpu.pit.write_data(0, 0x08);
        cpu.pit.write_data(0, 0x00);
        cpu.pit.tick(3);

        let blob = cpu.snapshot().unwrap();
        let mut restored = X86Cpu::new();
        restored.restore(&blob).unwrap();
        assert_eq!(restored.idt_base, 0x1234);
        assert_eq!(restored.idt_limit, 0x7FF);
        assert_eq!(restored.pic.pending_vector(), Some(0x20));
        // Counter PIT harus sama persis: latch lalu bandingkan lo/hi.
        cpu.pit.write_cmd(0x00);
        restored.pit.write_cmd(0x00);
        let a = [cpu.pit.read_data(0), cpu.pit.read_data(0)];
        let b = [restored.pit.read_data(0), restored.pit.read_data(0)];
        assert_eq!(a, b, "counter PIT ikut restore");
        assert_eq!(u16::from_le_bytes(a), 5, "0x08 - 3");
    }

    // ── Paging 32-bit ──

    /// Isi page directory/table agar 0..4MB identity (4KB page).
    fn identity_pt(m: &mut MemoryMap, pd: u64, pt: u64) {
        m.write(pd, 4, pt | 0x07).unwrap(); // PDE[0]
        for i in 0..1024u64 {
            m.write(pt + i * 4, 4, (i * 0x1000) | 0x07).unwrap();
        }
    }

    /// Pasang gate #PF (vektor 14) + handler `pop eax; iret`.
    fn pf_gate(m: &mut MemoryMap, idt_base: u32) {
        pf_gate_handler(m, idt_base, 0x2000);
    }

    fn pf_gate_handler(m: &mut MemoryMap, idt_base: u32, handler: u32) {
        let gate = [
            (handler & 0xff) as u8,
            ((handler >> 8) & 0xff) as u8,
            0x08,
            0x00,
            0x00,
            0x8E,
            ((handler >> 16) & 0xff) as u8,
            ((handler >> 24) & 0xff) as u8,
        ];
        for (i, b) in gate.iter().enumerate() {
            m.write(idt_base as u64 + 14 * 8 + i as u64, 1, *b as u64)
                .unwrap();
        }
        m.write(handler as u64, 1, 0x58).unwrap();
        m.write(handler as u64 + 1, 1, 0xcf).unwrap();
    }

    #[test]
    fn test_paging_4kb_translation() {
        let mut m = mem();
        let mut cpu = pmode_cpu(&mut m);
        // PD 0x1000: PDE[0] → PT 0x2000 (identity), PDE[1] → PT 0x5000.
        identity_pt(&mut m, 0x1000, 0x2000);
        m.write(0x1004, 4, 0x5000 | 0x07).unwrap();
        m.write(0x5000, 4, 0x6000 | 0x07).unwrap(); // 0x400000 → 0x6000
        m.write(0x6000, 4, 0x1234_5678).unwrap();
        cpu.cr[3] = 0x1000;
        cpu.cr[0] |= 0x8000_0000; // PG
        cpu.ip = 0x3000;
        // a1 00 00 40 00 = mov eax, [0x400000]; f4 = hlt
        for (i, b) in [0xa1u8, 0x00, 0x00, 0x40, 0x00, 0xf4].iter().enumerate() {
            m.write(0x3000 + i as u64, 1, *b as u64).unwrap();
        }
        cpu.step(&mut m).unwrap();
        assert_eq!(cpu.r32(0), 0x1234_5678, "virtual 0x400000 → fisik 0x6000");
    }

    #[test]
    fn test_paging_4mb_page() {
        let mut m = mem();
        let mut cpu = pmode_cpu(&mut m);
        // PDE[0] = 0x87: present|rw|user|PS → 4MB page fisik 0.
        m.write(0x1000, 4, 0x87).unwrap();
        m.write(0x4000, 4, 0xCAFE_BABE).unwrap();
        cpu.cr[3] = 0x1000;
        cpu.cr[0] |= 0x8000_0000;
        cpu.ip = 0x3000;
        for (i, b) in [0xa1u8, 0x00, 0x40, 0x00, 0x00, 0xf4].iter().enumerate() {
            m.write(0x3000 + i as u64, 1, *b as u64).unwrap();
        }
        cpu.step(&mut m).unwrap();
        assert_eq!(cpu.r32(0), 0xCAFE_BABE, "4MB page identity");
    }

    #[test]
    fn test_page_fault_delivers_vector14() {
        let mut m = mem();
        let mut cpu = pmode_cpu(&mut m);
        pf_gate(&mut m, 0x1000);
        // PD 0x10000 identity 0..4MB; 0x400000 TIDAK dipetakan.
        identity_pt(&mut m, 0x10000, 0x20000);
        cpu.cr[3] = 0x10000;
        cpu.cr[0] |= 0x8000_0000;
        cpu.ip = 0x3000;
        for (i, b) in [0xa1u8, 0x00, 0x00, 0x40, 0x00, 0xf4].iter().enumerate() {
            m.write(0x3000 + i as u64, 1, *b as u64).unwrap();
        }
        cpu.step(&mut m).unwrap();
        assert_eq!(cpu.ip, 0x2000, "lompat ke handler #PF");
        assert_eq!(cpu.cr[2], 0x40_0000, "CR2 = alamat fault");
        assert!(!cpu.halted);

        // Frame: [esp]=error code, lalu EIP (awal instruksi fault), CS, EFLAGS.
        let esp = cpu.gpr[4];
        assert_eq!(m.read(esp as u64, 4).unwrap(), 0, "P=0, read");
        assert_eq!(
            m.read(esp as u64 + 4, 4).unwrap(),
            0x3000,
            "EIP = instruksi fault (retry)"
        );
        assert_eq!(m.read(esp as u64 + 8, 4).unwrap(), 0x08);
        assert_ne!(
            m.read(esp as u64 + 12, 4).unwrap() & 0x200,
            0,
            "EFLAGS.IF ikut di frame"
        );
        cpu.step(&mut m).unwrap(); // pop eax (error code)
        assert_eq!(cpu.r32(0), 0);
        cpu.step(&mut m).unwrap(); // iret
        assert_eq!(cpu.ip, 0x3000, "kembali ke awal instruksi fault");
    }

    #[test]
    fn test_page_fault_pte_not_present() {
        let mut m = mem();
        let mut cpu = pmode_cpu(&mut m);
        pf_gate(&mut m, 0x300);
        cpu.idt_base = 0x300;
        identity_pt(&mut m, 0x1000, 0x2000);
        m.write(0x1004, 4, 0x5000 | 0x07).unwrap(); // PDE[1] present
                                                    // PTE[0] untuk 0x400000 sengaja 0 (not present).
        cpu.cr[3] = 0x1000;
        cpu.cr[0] |= 0x8000_0000;
        cpu.ip = 0x3000;
        for (i, b) in [0xa1u8, 0x00, 0x00, 0x40, 0x00, 0xf4].iter().enumerate() {
            m.write(0x3000 + i as u64, 1, *b as u64).unwrap();
        }
        cpu.step(&mut m).unwrap();
        assert_eq!(cpu.cr[2], 0x40_0000);
        assert_eq!(cpu.ip, 0x2000, "PTE not-present → #PF");
        assert!(!cpu.halted);
    }

    #[test]
    fn test_page_fault_write_protect_4kb() {
        let mut m = mem();
        let mut cpu = pmode_cpu(&mut m);
        pf_gate(&mut m, 0x300);
        cpu.idt_base = 0x300;
        identity_pt(&mut m, 0x1000, 0x2000);
        m.write(0x1004, 4, 0x5000 | 0x07).unwrap();
        m.write(0x5000, 4, 0x6000 | 0x05).unwrap(); // present,user, RW=0
        cpu.cr[3] = 0x1000;
        cpu.cr[0] |= 0x8000_0000 | 0x1_0000; // PG | WP
        cpu.ip = 0x3000;
        // c7 05 00 00 40 00 01 00 00 00 = mov dword [0x400000], 1
        let code = [
            0xc7, 0x05, 0x00, 0x00, 0x40, 0x00, 0x01, 0x00, 0x00, 0x00, 0xf4,
        ];
        for (i, b) in code.iter().enumerate() {
            m.write(0x3000 + i as u64, 1, *b as u64).unwrap();
        }
        cpu.step(&mut m).unwrap();
        assert_eq!(cpu.ip, 0x2000, "write-protect → #PF");
        assert_eq!(cpu.cr[2], 0x40_0000);
        let esp = cpu.gpr[4];
        assert_eq!(m.read(esp as u64, 4).unwrap(), 3, "error code P=1, W/R=1");
    }

    #[test]
    fn test_page_fault_write_protect_4mb() {
        let mut m = mem();
        let mut cpu = pmode_cpu(&mut m);
        pf_gate(&mut m, 0x300);
        cpu.idt_base = 0x300;
        m.write(0x1000, 4, 0x87).unwrap(); // PDE[0] RW 4MB
        m.write(0x1004, 4, 0x40_0085).unwrap(); // PDE[1] read-only 4MB
        cpu.cr[3] = 0x1000;
        cpu.cr[0] |= 0x8000_0000 | 0x1_0000;
        cpu.ip = 0x3000;
        let code = [
            0xc7, 0x05, 0x00, 0x00, 0x40, 0x00, 0x01, 0x00, 0x00, 0x00, 0xf4,
        ];
        for (i, b) in code.iter().enumerate() {
            m.write(0x3000 + i as u64, 1, *b as u64).unwrap();
        }
        cpu.step(&mut m).unwrap();
        assert_eq!(cpu.ip, 0x2000);
        let esp = cpu.gpr[4];
        assert_eq!(m.read(esp as u64, 4).unwrap(), 3, "P=1, W/R=1");
    }

    #[test]
    fn test_paging_movsb_translates() {
        let mut m = mem();
        let mut cpu = pmode_cpu(&mut m);
        identity_pt(&mut m, 0x1000, 0x2000);
        m.write(0x1004, 4, 0x5000 | 0x07).unwrap(); // PDE[1] → PT 0x5000
        m.write(0x5000, 4, 0x6000 | 0x07).unwrap(); // 0x400000 → 0x6000
        m.write(0x5000 + 0x100 * 4, 4, 0x7000 | 0x07).unwrap(); // 0x500000 → 0x7000
        m.write(0x6000, 1, 0x5a).unwrap();
        cpu.cr[3] = 0x1000;
        cpu.cr[0] |= 0x8000_0000;
        cpu.gpr[6] = 0x40_0000; // SI
        cpu.gpr[7] = 0x50_0000; // DI
        cpu.ip = 0x3000;
        m.write(0x3000, 1, 0xa4).unwrap(); // movsb
        m.write(0x3001, 1, 0xf4).unwrap();
        cpu.step(&mut m).unwrap();
        assert_eq!(m.read(0x7000, 1).unwrap(), 0x5a, "movsb lewat paging");
        assert_eq!(cpu.gpr[6], 0x40_0001);
        assert_eq!(cpu.gpr[7], 0x50_0001);
    }

    #[test]
    fn test_paging_rep_movsd_bulk_translates() {
        let mut m = mem();
        let mut cpu = pmode_cpu(&mut m);
        identity_pt(&mut m, 0x1000, 0x2000);
        m.write(0x1004, 4, 0x5000 | 0x07).unwrap(); // PDE[1] → PT 0x5000
        m.write(0x5000, 4, 0x6000 | 0x07).unwrap(); // 0x400000 → 0x6000
        m.write(0x5000 + 0x100 * 4, 4, 0x7000 | 0x07).unwrap(); // 0x500000 → 0x7000
        for i in 0..128u64 {
            m.write(0x6000 + i, 1, i).unwrap();
        }
        cpu.cr[3] = 0x1000;
        cpu.cr[0] |= 0x8000_0000;
        cpu.gpr[6] = 0x40_0000; // SI
        cpu.gpr[7] = 0x50_0000; // DI
        cpu.gpr[1] = 32; // ECX
        cpu.ip = 0x3000;
        m.write(0x3000, 1, 0xf3).unwrap(); // rep movsd
        m.write(0x3001, 1, 0xa5).unwrap();
        m.write(0x3002, 1, 0xf4).unwrap();
        cpu.step(&mut m).unwrap();
        for i in 0..128u64 {
            assert_eq!(
                m.read(0x7000 + i, 1).unwrap(),
                i,
                "byte {i} tersalin lewat paging"
            );
        }
        assert_eq!(cpu.gpr[6], 0x40_0080);
        assert_eq!(cpu.gpr[7], 0x50_0080);
        assert_eq!(cpu.gpr[1], 0, "REP selesai");
    }

    #[test]
    fn test_paging_cross_page_read32() {
        let mut m = mem();
        let mut cpu = pmode_cpu(&mut m);
        identity_pt(&mut m, 0x1000, 0x2000);
        m.write(0x1004, 4, 0x5000 | 0x07).unwrap(); // PDE[1]
        m.write(0x5000, 4, 0x6000 | 0x07).unwrap(); // 0x400000 → 0x6000
        m.write(0x5004, 4, 0x9000 | 0x07).unwrap(); // 0x401000 → 0x9000 (TIDAK kontigu)
        m.write(0x6ffe, 2, 0x2211).unwrap();
        m.write(0x9000, 2, 0x4433).unwrap();
        cpu.cr[3] = 0x1000;
        cpu.cr[0] |= 0x8000_0000;
        cpu.ip = 0x3000;
        for (i, b) in [0xa1u8, 0xfe, 0x0f, 0x40, 0x00, 0xf4].iter().enumerate() {
            m.write(0x3000 + i as u64, 1, *b as u64).unwrap();
        }
        cpu.step(&mut m).unwrap();
        assert_eq!(
            cpu.r32(0),
            0x4433_2211,
            "read32 lintas page memakai frame berbeda"
        );
    }

    #[test]
    fn test_paging_write_not_present_error_code() {
        let mut m = mem();
        let mut cpu = pmode_cpu(&mut m);
        pf_gate(&mut m, 0x300);
        cpu.idt_base = 0x300;
        identity_pt(&mut m, 0x1000, 0x2000);
        cpu.cr[3] = 0x1000;
        cpu.cr[0] |= 0x8000_0000;
        cpu.ip = 0x3000;
        let code = [
            0xc7, 0x05, 0x00, 0x00, 0x40, 0x00, 0x01, 0x00, 0x00, 0x00, 0xf4,
        ];
        for (i, b) in code.iter().enumerate() {
            m.write(0x3000 + i as u64, 1, *b as u64).unwrap();
        }
        cpu.step(&mut m).unwrap();
        assert_eq!(cpu.ip, 0x2000);
        assert_eq!(cpu.cr[2], 0x40_0000);
        let esp = cpu.gpr[4];
        assert_eq!(
            m.read(esp as u64, 4).unwrap(),
            2,
            "P=0, W/R=1 untuk write ke page not-present"
        );
    }

    #[test]
    fn test_paging_4mb_non_identity() {
        let mut m = mem_sized(0x100_0000); // 16 MB
        let mut cpu = pmode_cpu(&mut m);
        m.write(0x1000, 4, 0x87).unwrap(); // PDE[0] identity RW
                                           // PDE[1]: 4MB page base 0x800000 (bit 31..22 harus diekstrak).
        m.write(0x1004, 4, 0x80_4087).unwrap();
        m.write(0x80_4000, 4, 0x1122_3344).unwrap();
        m.write(0x80_8000, 4, 0xDEAD_BEEF).unwrap(); // jebakan mask salah
        cpu.cr[3] = 0x1000;
        cpu.cr[0] |= 0x8000_0000;
        cpu.ip = 0x3000;
        // mov eax, [0x404000] → fisik 0x804000
        for (i, b) in [0xa1u8, 0x00, 0x40, 0x40, 0x00, 0xf4].iter().enumerate() {
            m.write(0x3000 + i as u64, 1, *b as u64).unwrap();
        }
        cpu.step(&mut m).unwrap();
        assert_eq!(cpu.r32(0), 0x1122_3344, "base 4MB diekstrak benar");
    }

    #[test]
    fn test_paging_idt_gate_cross_page() {
        let mut m = mem();
        let mut cpu = pmode_cpu(&mut m);
        identity_pt(&mut m, 0x1000, 0x2000);
        m.write(0x1004, 4, 0x5000 | 0x07).unwrap(); // PDE[1]
        m.write(0x5000, 4, 0x6000 | 0x07).unwrap(); // 0x400000 → 0x6000
        m.write(0x5004, 4, 0x9000 | 0x07).unwrap(); // 0x401000 → 0x9000
                                                    // Gate vektor 0 di IDTR 0x400FFC: 4 byte terakhir di page berikutnya.
        for (a, v) in [
            (0x6ffc, 0x00u8),
            (0x6ffd, 0x20),
            (0x6ffe, 0x08),
            (0x6fff, 0x00),
            (0x9000, 0x00),
            (0x9001, 0x8e),
            (0x9002, 0x00),
            (0x9003, 0x00),
        ] {
            m.write(a, 1, v as u64).unwrap();
        }
        cpu.idt_base = 0x40_0ffc;
        cpu.cr[3] = 0x1000;
        cpu.cr[0] |= 0x8000_0000;
        cpu.ip = 0x3000;
        m.write(0x3000, 1, 0xcd).unwrap(); // int 0
        m.write(0x3001, 1, 0x00).unwrap();
        cpu.step(&mut m).unwrap();
        assert_eq!(cpu.ip, 0x2000, "gate lintas page dibaca benar");
    }

    #[test]
    fn test_paging_vga_mirror_uses_physical() {
        let mut m = mem();
        let mut cpu = pmode_cpu(&mut m);
        identity_pt(&mut m, 0x1000, 0x2000);
        // PDE[0x300] → PT 0x5000; PTE[0xB8] memetakan 0xC00B8000 → 0xB8000.
        m.write(0x1000 + 0x300 * 4, 4, 0x5000 | 0x07).unwrap();
        m.write(0x5000 + 0xB8 * 4, 4, 0xB_8000 | 0x07).unwrap();
        cpu.cr[3] = 0x1000;
        cpu.cr[0] |= 0x8000_0000;
        cpu.ip = 0x3000;
        // c6 05 00 80 0b c0 41 = mov byte [0xC00B8000], 'A'
        let code = [0xc6, 0x05, 0x00, 0x80, 0x0b, 0xc0, 0x41, 0xf4];
        for (i, b) in code.iter().enumerate() {
            m.write(0x3000 + i as u64, 1, *b as u64).unwrap();
        }
        cpu.step(&mut m).unwrap();
        assert_eq!(cpu.vga[0], b'A', "mirror VGA dari alamat fisik");
        assert_eq!(m.read(0xB_8000, 1).unwrap(), b'A' as u64);
    }

    #[test]
    fn test_paging_idt_translated() {
        let mut m = mem();
        let mut cpu = pmode_cpu(&mut m);
        identity_pt(&mut m, 0x1000, 0x2000);
        m.write(0x1004, 4, 0x5000 | 0x07).unwrap(); // PDE[1]
        m.write(0x5000, 4, 0x6000 | 0x07).unwrap(); // 0x400000 → 0x6000
                                                    // Gate vektor 0x13 di IDT virtual 0x400000 → fisik 0x6000.
        let gate = [0x00u8, 0x20, 0x08, 0x00, 0x00, 0x8E, 0x00, 0x00];
        for (i, b) in gate.iter().enumerate() {
            m.write(0x6000 + 0x13 * 8 + i as u64, 1, *b as u64).unwrap();
        }
        cpu.idt_base = 0x40_0000;
        cpu.cr[3] = 0x1000;
        cpu.cr[0] |= 0x8000_0000;
        cpu.ip = 0x3000;
        m.write(0x3000, 1, 0xcd).unwrap(); // int 0x13
        m.write(0x3001, 1, 0x13).unwrap();
        cpu.step(&mut m).unwrap();
        assert_eq!(cpu.ip, 0x2000, "gate dibaca lewat translasi IDT");
    }

    #[test]
    fn test_rdmsr_wrmsr_efer() {
        let code = [
            0x66, 0xb9, 0x80, 0x00, 0x00, 0xc0, // mov ecx, 0xC0000080
            0x66, 0xb8, 0x00, 0x09, 0x00, 0x00, // mov eax, 0x900
            0x66, 0x31, 0xd2, // xor edx, edx
            0x0f, 0x30, // wrmsr
            0x66, 0x31, 0xc0, // xor eax, eax
            0x66, 0x31, 0xd2, // xor edx, edx
            0x0f, 0x32, // rdmsr
            0xf4,
        ];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 7);
        assert_eq!(cpu.r32(0), 0x900, "EFER dibaca kembali");
        assert_eq!(cpu.r32(2), 0, "EDX tinggi");
    }

    /// PDPT 0x1000 → PD 0x2000 → PT 0x3000 identity 0..2MB.
    fn pae_identity_2mb(m: &mut MemoryMap) {
        m.write(0x1000, 8, 0x2000 | 1).unwrap();
        m.write(0x2000, 8, 0x3000 | 1).unwrap();
        for i in 0..512u64 {
            m.write(0x3000 + i * 8, 8, (i * 0x1000) | 7).unwrap();
        }
    }

    #[test]
    fn test_pae_4kb_translation() {
        let mut m = mem();
        let mut cpu = pmode_cpu(&mut m);
        pae_identity_2mb(&mut m);
        m.write(0x2000 + 2 * 8, 8, 0x4000 | 1).unwrap(); // PD[2] → PT 0x4000
        m.write(0x4000, 8, 0x6000 | 7).unwrap(); // 0x400000 → 0x6000
        m.write(0x6000, 4, 0x1234_5678).unwrap();
        cpu.cr[3] = 0x1000;
        cpu.cr[4] |= 0x20; // PAE
        cpu.cr[0] |= 0x8000_0000;
        cpu.ip = 0x8000;
        for (i, b) in [0xa1u8, 0x00, 0x00, 0x40, 0x00, 0xf4].iter().enumerate() {
            m.write(0x8000 + i as u64, 1, *b as u64).unwrap();
        }
        cpu.step(&mut m).unwrap();
        assert_eq!(cpu.r32(0), 0x1234_5678, "PAE 4KB non-identity");
    }

    #[test]
    fn test_pae_2mb_page() {
        let mut m = mem_sized(0x100_0000); // 16 MB
        let mut cpu = pmode_cpu(&mut m);
        pae_identity_2mb(&mut m);
        m.write(0x2000 + 2 * 8, 8, 0x80_0000 | 0x87).unwrap(); // 2MB page base 8MB
        m.write(0x80_0000, 4, 0xCAFE_BABE).unwrap();
        cpu.cr[3] = 0x1000;
        cpu.cr[4] |= 0x20;
        cpu.cr[0] |= 0x8000_0000;
        cpu.ip = 0x8000;
        for (i, b) in [0xa1u8, 0x00, 0x00, 0x40, 0x00, 0xf4].iter().enumerate() {
            m.write(0x8000 + i as u64, 1, *b as u64).unwrap();
        }
        cpu.step(&mut m).unwrap();
        assert_eq!(cpu.r32(0), 0xCAFE_BABE, "PAE 2MB page");
    }

    #[test]
    fn test_pae_not_present_fault() {
        let mut m = mem();
        let mut cpu = pmode_cpu(&mut m);
        pae_identity_2mb(&mut m);
        pf_gate_handler(&mut m, 0x300, 0x7000);
        cpu.idt_base = 0x300;
        // PD[2] sengaja 0 → 0x400000 tidak dipetakan.
        cpu.cr[3] = 0x1000;
        cpu.cr[4] |= 0x20;
        cpu.cr[0] |= 0x8000_0000;
        cpu.ip = 0x8000;
        for (i, b) in [0xa1u8, 0x00, 0x00, 0x40, 0x00, 0xf4].iter().enumerate() {
            m.write(0x8000 + i as u64, 1, *b as u64).unwrap();
        }
        cpu.step(&mut m).unwrap();
        assert_eq!(cpu.ip, 0x7000, "handler #PF PAE");
        assert_eq!(cpu.cr[2], 0x40_0000);
        let esp = cpu.gpr[4];
        assert_eq!(m.read(esp as u64, 4).unwrap(), 0, "P=0, read");
    }

    #[test]
    fn test_snapshot_restores_msr() {
        let mut cpu = X86Cpu::new();
        cpu.msr.insert(0xC000_0080, 0x900);
        let blob = cpu.snapshot().unwrap();
        let mut restored = X86Cpu::new();
        restored.restore(&blob).unwrap();
        assert_eq!(restored.msr.get(&0xC000_0080), Some(&0x900));
    }

    #[test]
    fn test_pae_pdpte_ps_reserved_fault() {
        let mut m = mem();
        let mut cpu = pmode_cpu(&mut m);
        m.write(0x1000, 8, 0x87).unwrap(); // PDPTE.PS (reserved di PAE 32-bit)
        cpu.cr[3] = 0x1000;
        cpu.cr[4] |= 0x20;
        cpu.cr[0] |= 0x8000_0000;
        assert!(cpu.translate(0x1000_0000, false, &m).is_err());
        assert_eq!(cpu.pf_err.get() & 1, 1, "P=1 (reserved)");
    }

    #[test]
    fn test_pae_without_pg_is_identity() {
        let mut m = mem();
        let mut cpu = pmode_cpu(&mut m);
        m.write(0x4000, 4, 0xDEAD_BEEF).unwrap();
        cpu.cr[3] = 0x1000; // CR3 sampah, PG=0 → diabaikan
        cpu.cr[4] |= 0x20;
        cpu.ip = 0x3000;
        for (i, b) in [0xa1u8, 0x00, 0x40, 0x00, 0x00, 0xf4].iter().enumerate() {
            m.write(0x3000 + i as u64, 1, *b as u64).unwrap();
        }
        cpu.step(&mut m).unwrap();
        assert_eq!(cpu.r32(0), 0xDEAD_BEEF);
    }

    #[test]
    fn test_pae_write_protect_4kb() {
        let mut m = mem();
        let mut cpu = pmode_cpu(&mut m);
        pae_identity_2mb(&mut m);
        pf_gate_handler(&mut m, 0x300, 0x7000);
        cpu.idt_base = 0x300;
        m.write(0x2000 + 2 * 8, 8, 0x4000 | 1).unwrap(); // PD[2] → PT 0x4000
        m.write(0x4000, 8, 0x6000 | 0x05).unwrap(); // RW=0
        cpu.cr[3] = 0x1000;
        cpu.cr[4] |= 0x20;
        cpu.cr[0] |= 0x8000_0000 | 0x1_0000; // PG | WP
        cpu.ip = 0x8000;
        let code = [
            0xc7, 0x05, 0x00, 0x00, 0x40, 0x00, 0x01, 0x00, 0x00, 0x00, 0xf4,
        ];
        for (i, b) in code.iter().enumerate() {
            m.write(0x8000 + i as u64, 1, *b as u64).unwrap();
        }
        cpu.step(&mut m).unwrap();
        assert_eq!(cpu.ip, 0x7000);
        let esp = cpu.gpr[4];
        assert_eq!(m.read(esp as u64, 4).unwrap(), 3, "P=1, W/R=1");
    }

    #[test]
    fn test_rdmsr_high_edx() {
        let code = [
            0x66, 0xb9, 0x80, 0x00, 0x00, 0xc0, // mov ecx, 0xC0000080
            0x66, 0xb8, 0x00, 0x00, 0x00, 0x00, // mov eax, 0
            0x66, 0xba, 0x01, 0x00, 0x00, 0x00, // mov edx, 1
            0x0f, 0x30, // wrmsr → 0x1_0000_0000
            0x66, 0x31, 0xc0, // xor eax, eax
            0x66, 0x31, 0xd2, // xor edx, edx
            0x0f, 0x32, // rdmsr
            0xf4,
        ];
        let mut m = mem();
        let mut cpu = load(&mut m, &code);
        run(&mut cpu, &mut m, 7);
        assert_eq!(cpu.r32(0), 0, "EAX rendah");
        assert_eq!(cpu.r32(2), 1, "EDX tinggi ikut");
    }

    // ── Long mode paging (4 level) ──

    /// Siapkan CPU long mode + tabel 4 level di RAM 16 MB.
    fn long_mode_cpu(m: &mut MemoryMap) -> X86Cpu {
        let mut cpu = pmode_cpu(m);
        // PML4 0x1000 → PDPT 0x2000
        m.write(0x1000, 8, 0x2000 | 3).unwrap();
        // PDPT[1] (0x40000000..) → PD 0x3000
        m.write(0x2000 + 8, 8, 0x3000 | 3).unwrap();
        cpu.cr[3] = 0x1000;
        cpu.cr[4] |= 0x20; // PAE
        cpu.cr[0] |= 0x8000_0000; // PG
        cpu.msr.insert(0xC000_0080, 0x100); // EFER.LME
        cpu
    }

    #[test]
    fn test_long_mode_4kb_translation() {
        let mut m = mem_sized(0x100_0000);
        let cpu = long_mode_cpu(&mut m);
        m.write(0x3000, 8, 0x4000 | 3).unwrap(); // PD[0] → PT 0x4000
        m.write(0x4000, 8, 0x80_0000 | 3).unwrap(); // 0x40000000 → 8MB
        assert!(cpu.long_mode_active());
        let pa = cpu.translate(0x4000_0000, false, &m).unwrap();
        assert_eq!(pa, 0x80_0000);
    }

    #[test]
    fn test_long_mode_2mb_page() {
        let mut m = mem_sized(0x100_0000);
        let cpu = long_mode_cpu(&mut m);
        m.write(0x3000, 8, 0x80_0000 | 0x87).unwrap(); // PD[0] PS 2MB
        let pa = cpu.translate(0x4000_0000, false, &m).unwrap();
        assert_eq!(pa, 0x80_0000);
    }

    #[test]
    fn test_long_mode_1gb_page() {
        let mut m = mem_sized(0x100_0000);
        let cpu = long_mode_cpu(&mut m);
        // PDPT[1] PS 1GB di basis fisik 0x8000_0000 (di luar RAM, cukup hitung).
        m.write(0x2000 + 8, 8, 0x8000_0000 | 0x87).unwrap();
        // Offset memakai bit >= 21 agar mask 2MB/4KB tidak ikut lulus.
        let pa = cpu.translate(0x4020_0000, false, &m).unwrap();
        assert_eq!(pa, 0x8020_0000, "offset 1GB page (bit 21) ikut");
    }

    #[test]
    fn test_long_mode_2mb_page_offset() {
        let mut m = mem_sized(0x100_0000);
        let cpu = long_mode_cpu(&mut m);
        m.write(0x3000, 8, 0x8000_0000 | 0x87).unwrap(); // PD[0] PS 2MB
        let pa = cpu.translate(0x4000_2345, false, &m).unwrap();
        assert_eq!(pa, 0x8000_2345, "offset 2MB page ikut");
    }

    // ── REX prefix + register 64-bit (r8..r15) ──
    fn rex_cpu(m: &mut MemoryMap) -> X86Cpu {
        let mut cpu = long_mode_cpu(m);
        // Identity-map 4KB pertama (PML4→PDPT→PD→PT) agar instruksi di
        // cs:ip (lin 0) bisa di-fetch melewati paging 4-level.
        m.write(0x2000, 8, 0x3000 | 3).unwrap(); // PDPT[0] → PD 0x3000
        m.write(0x3000, 8, 0x4000 | 3).unwrap(); // PD[0]  → PT 0x4000
        m.write(0x4000, 8, 3).unwrap();          // PT[0]  → 0x0 present
        cpu
    }

    #[test]
    fn test_rex_w_mov_r64_reg_to_reg() {
        let mut m = mem_sized(0x100_0000);
        let mut cpu = rex_cpu(&mut m);
        cpu.r64_set(0, 0x1122_3344_5566_7788); // rax
        cpu.r64_set(3, 0); // rbx
        // [0x48, 0x89, 0xC3] = mov rbx, rax  (REX.W, mod=3, reg=rax=0, rm=rbx=3)
        for (i, &b) in [0x48u8, 0x89, 0xC3].iter().enumerate() {
            m.write(i as u64, 1, b as u64).unwrap();
        }
        cpu.exec_one(&mut m).unwrap();
        assert_eq!(cpu.r64(3), 0x1122_3344_5566_7788, "mov rbx, rax via REX.W");
    }

    #[test]
    fn test_rex_w_b_mov_r12() {
        let mut m = mem_sized(0x100_0000);
        let mut cpu = rex_cpu(&mut m);
        cpu.r64_set(0, 0xAA); // rax
        // [0x49, 0x89, 0xC4] = mov r12, rax  (REX.W+B, mod=3, reg=rax=0, rm field=4+B → r12=12)
        for (i, &b) in [0x49u8, 0x89, 0xC4].iter().enumerate() {
            m.write(i as u64, 1, b as u64).unwrap();
        }
        cpu.exec_one(&mut m).unwrap();
        assert_eq!(cpu.r64(12), 0xAA, "mov r12, rax via REX.W+B");
    }

    #[test]
    fn test_rex_w_add_r64() {
        let mut m = mem_sized(0x100_0000);
        let mut cpu = rex_cpu(&mut m);
        cpu.r64_set(0, 5);  // rax
        cpu.r64_set(1, 7);  // rcx
        // [0x48, 0x01, 0xC8] = add rax, rcx  (REX.W, add r/m64, r64; mod=3, reg=rcx=1, rm=rax=0)
        for (i, &b) in [0x48u8, 0x01, 0xC8].iter().enumerate() {
            m.write(i as u64, 1, b as u64).unwrap();
        }
        cpu.exec_one(&mut m).unwrap();
        assert_eq!(cpu.r64(0), 12, "add rax, rcx = 12 via REX.W");
    }

    #[test]
    fn test_rex_ignored_outside_long_mode() {
        // Di non-long mode, 0x48 = dec eax (bukan REX); rex harus tetap 0.
        let mut m = mem_sized(0x100_0000);
        let mut cpu = X86Cpu::new();
        cpu.pmode = true;
        cpu.r32_set(0, 5);
        // [0x48] = dec eax → eax = 4
        m.write(0, 1, 0x48).unwrap();
        cpu.exec_one(&mut m).unwrap();
        assert_eq!(cpu.r32(0), 4, "0x48 = dec eax di non-long mode");
        assert_eq!(cpu.rex, 0);
    }

    // ── Long mode entry (far jump ke CS 64-bit) ──
    fn lm_cpu(m: &mut MemoryMap) -> X86Cpu {
        let mut cpu = long_mode_cpu(m);
        // Identity-map 4KB pertama (PML4→PDPT→PD→PT) agar fetch di lin 0 lolos paging.
        m.write(0x2000, 8, 0x3000 | 3).unwrap(); // PDPT[0] → PD 0x3000
        m.write(0x3000, 8, 0x4000 | 3).unwrap(); // PD[0]  → PT 0x4000
        m.write(0x4000, 8, 3).unwrap();          // PT[0]  → 0x0 present
        cpu
    }

    #[test]
    fn test_long_mode_far_jump_sets_cs64() {
        let mut m = mem_sized(0x100_0000);
        let mut cpu = lm_cpu(&mut m);
        cpu.ip = 0;
        // [0xea, off32=0, sel16=0x0008] = jmp 0x0008:0x0000 (far jump 32-bit, 6 byte)
        for (i, &b) in [0xeau8, 0x00, 0x00, 0x00, 0x00, 0x08, 0x00].iter().enumerate() {
            m.write(i as u64, 1, b as u64).unwrap();
        }
        assert!(!cpu.cs64);
        cpu.exec_one(&mut m).unwrap();
        assert!(cpu.cs64, "far jump di long mode → cs64");
        assert_eq!(cpu.cs, 0x0008);
        assert_eq!(cpu.ip, 0);
        assert!(cpu.long_mode_active());
    }

    #[test]
    fn test_long_mode_mov_rax_imm64() {
        let mut m = mem_sized(0x100_0000);
        let mut cpu = lm_cpu(&mut m);
        cpu.ip = 0;
        // Far jump masuk long mode (6 byte: ea + off32 + sel16).
        for (i, &b) in [0xeau8, 0x00, 0x00, 0x00, 0x00, 0x08, 0x00].iter().enumerate() {
            m.write(i as u64, 1, b as u64).unwrap();
        }
        cpu.exec_one(&mut m).unwrap();
        assert!(cpu.cs64);
        // [0x48, 0xb8, imm64] = mov rax, imm64 (REX.W + imm8-byte) di ip=7
        let imm: u64 = 0x1122_3344_5566_7788;
        for (i, &b) in [0x48u8, 0xb8].iter().enumerate() {
            m.write((7 + i) as u64, 1, b as u64).unwrap();
        }
        for i in 0..8 {
            m.write((9 + i) as u64, 1, (imm >> (i * 8)) as u64).unwrap();
        }
        cpu.ip = 7;
        cpu.exec_one(&mut m).unwrap();
        assert_eq!(cpu.r64(0), imm, "mov rax, imm64 via REX.W");
    }

    #[test]
    fn test_long_mode_non_canonical_fault() {
        let mut m = mem_sized(0x100_0000);
        let cpu = long_mode_cpu(&mut m);
        // Bit 47 = 0 tapi bit 48 = 1 → non-canonical.
        let err = cpu.translate(0x0001_0000_0000_0000, false, &m).unwrap_err();
        assert!(format!("{err:?}").contains("non-canonical"));
        assert!(
            cpu.pf_addr.get().is_none(),
            "kegagalan canonical bukan #PF (CR2 tidak diisi)"
        );
        // High-half canonical (bit 47..63 = 1) lolos cek canonical lalu #PF
        // not-present karena PML4[256] kosong.
        assert!(cpu.translate(0xFFFF_8000_0000_0000, false, &m).is_err());
        assert_eq!(cpu.pf_addr.get(), Some(0xFFFF_8000_0000_0000));
    }

    #[test]
    fn test_long_mode_lma_in_efer() {
        let mut m = mem_sized(0x100_0000);
        let mut cpu = long_mode_cpu(&mut m);
        // Identity-map 2 MB pertama agar kode di 0x8000 bisa dieksekusi.
        m.write(0x2000, 8, 0x3000 | 3).unwrap(); // PDPT[0] → PD
        m.write(0x3000, 8, 0x87).unwrap(); // PD[0] PS 2MB identity
        let code = [
            0xb9, 0x80, 0x00, 0x00, 0xc0, // mov ecx, 0xC0000080 (pmode 32-bit)
            0x0f, 0x32, // rdmsr
            0xf4, // hlt
        ];
        for (i, b) in code.iter().enumerate() {
            m.write(0x8000 + i as u64, 1, *b as u64).unwrap();
        }
        cpu.ip = 0x8000;
        cpu.step(&mut m).unwrap(); // mov ecx
        cpu.step(&mut m).unwrap(); // rdmsr
        let v = ((cpu.r32(2) as u64) << 32) | cpu.r32(0) as u64;
        assert_eq!(v & (1 << 8), 1 << 8, "LME");
        assert_eq!(v & (1 << 10), 1 << 10, "LMA dihitung dari mode aktif");
    }

    #[test]
    fn test_long_mode_lma_read_only() {
        // wrmsr EFER tidak boleh memalsukan LMA saat long mode mati.
        let code = [
            0xb9, 0x80, 0x00, 0x00, 0xc0, // mov ecx, 0xC0000080 (pmode 32-bit)
            0x0f, 0x30, // wrmsr
            0xf4,
        ];
        let mut m2 = mem_sized(0x100_0000);
        let mut c2 = pmode_cpu(&mut m2);
        c2.msr.insert(0xC000_0080, 0);
        for (i, b) in code.iter().enumerate() {
            m2.write(0x8000 + i as u64, 1, *b as u64).unwrap();
        }
        c2.ip = 0x8000;
        c2.r32_set(0, (1 << 8) | (1 << 10));
        c2.r32_set(2, 0);
        c2.step(&mut m2).unwrap(); // mov ecx
        c2.step(&mut m2).unwrap(); // wrmsr
        assert_eq!(
            c2.msr.get(&0xC000_0080).copied(),
            Some(1 << 8),
            "bit LMA dibuang saat ditulis"
        );
    }

    #[test]
    fn test_long_mode_not_present_fault() {
        let mut m = mem_sized(0x100_0000);
        let cpu = long_mode_cpu(&mut m);
        // PD[0] kosong → #PF not-present.
        let err = cpu.translate(0x4000_0000, false, &m).unwrap_err();
        assert!(format!("{err:?}").contains("page fault"));
        assert_eq!(cpu.pf_addr.get(), Some(0x4000_0000));
        assert_eq!(cpu.pf_err.get() & 1, 0, "P=0 not-present");
    }

    #[test]
    fn test_long_mode_pml4_ps_reserved() {
        let mut m = mem_sized(0x100_0000);
        let cpu = long_mode_cpu(&mut m);
        m.write(0x1000, 8, 0x2000 | 0x80 | 1).unwrap(); // PML4.PS reserved
        assert!(cpu.translate(0x4000_0000, false, &m).is_err());
        assert_eq!(cpu.pf_err.get() & 1, 1, "P=1 (reserved)");
    }

    #[test]
    fn test_long_mode_write_protect_4kb() {
        let mut m = mem_sized(0x100_0000);
        let mut cpu = long_mode_cpu(&mut m);
        m.write(0x3000, 8, 0x4000 | 3).unwrap(); // PD[0] → PT
        m.write(0x4000, 8, 0x80_0000 | 0x05).unwrap(); // P=1 RW=0
        cpu.cr[0] |= 0x1_0000; // CR0.WP
        let err = cpu.translate(0x4000_0000, true, &m).unwrap_err();
        assert!(format!("{err:?}").contains("write"));
        assert_eq!(cpu.pf_err.get(), 3, "P=1, W/R=1");
        // Baca tetap boleh.
        assert_eq!(cpu.translate(0x4000_0000, false, &m).unwrap(), 0x80_0000);
    }

    #[test]
    fn test_long_mode_write_requires_rw_all_levels() {
        let mut m = mem_sized(0x100_0000);
        let mut cpu = long_mode_cpu(&mut m);
        m.write(0x3000, 8, 0x4000 | 3).unwrap(); // PD[0] → PT
        m.write(0x4000, 8, 0x80_0000 | 3).unwrap(); // PTE RW
        cpu.cr[0] |= 0x1_0000; // CR0.WP
                               // PML4E RW=0 → write harus fault walau leaf RW=1.
        m.write(0x1000, 8, 0x2000 | 1).unwrap();
        assert!(cpu.translate(0x4000_0000, true, &m).is_err());
        // PML4E RW=1 tapi PDPTE RW=0.
        m.write(0x1000, 8, 0x2000 | 3).unwrap();
        m.write(0x2008, 8, 0x3000 | 1).unwrap();
        assert!(cpu.translate(0x4000_0000, true, &m).is_err());
        // Semua level RW=1 → write boleh.
        m.write(0x2008, 8, 0x3000 | 3).unwrap();
        assert_eq!(cpu.translate(0x4000_0000, true, &m).unwrap(), 0x80_0000);
    }

    #[test]
    fn test_long_mode_page_fault_sets_cr2() {
        let mut m = mem_sized(0x100_0000);
        let mut cpu = long_mode_cpu(&mut m);
        // Identity-map 2 MB pertama (fetch kode + IDT).
        m.write(0x2000, 8, 0x3000 | 3).unwrap(); // PDPT[0] → PD
        m.write(0x3000, 8, 0x87).unwrap(); // PD[0] PS 2MB identity
        pf_gate_handler(&mut m, 0x300, 0x7000);
        cpu.idt_base = 0x300;
        cpu.ip = 0x8000;
        // mov eax, [0x60000000] → PD[768] kosong → #PF.
        let code = [0xa1, 0x00, 0x00, 0x00, 0x60, 0xf4];
        for (i, b) in code.iter().enumerate() {
            m.write(0x8000 + i as u64, 1, *b as u64).unwrap();
        }
        cpu.step(&mut m).unwrap();
        assert_eq!(cpu.ip, 0x7000, "handler #PF long mode");
        assert_eq!(cpu.cr[2], 0x6000_0000, "CR2 = alamat fault");
        let esp = cpu.gpr[4];
        assert_eq!(m.read(esp as u64, 4).unwrap(), 0, "P=0, read");
    }

    #[test]
    fn test_snapshot_restores_high_cr() {
        let mut cpu = X86Cpu::new();
        cpu.cr[3] = 0x1_2345_6789;
        cpu.cr[2] = 0xFFFF_8000_DEAD_BEEF;
        let blob = cpu.snapshot().unwrap();
        let mut r = X86Cpu::new();
        r.restore(&blob).unwrap();
        assert_eq!(r.cr[3], 0x1_2345_6789, "CR3 > 4 GB utuh");
        assert_eq!(r.cr[2], 0xFFFF_8000_DEAD_BEEF, "CR2 64-bit utuh");
    }

    #[test]
    fn test_long_mode_lme_without_pg_is_identity() {
        let mut m = mem_sized(0x100_0000);
        let mut cpu = pmode_cpu(&mut m);
        cpu.cr[4] |= 0x20;
        cpu.msr.insert(0xC000_0080, 0x100); // LME tanpa CR0.PG
        assert!(!cpu.long_mode_active());
        assert_eq!(cpu.translate(0x1234_5678, false, &m).unwrap(), 0x1234_5678);
    }

    #[test]
    fn test_long_mode_cr3_above_4gb() {
        // CR3 64-bit: tabel di 0x1_0000_0000 harus dipakai utuh, bukan
        // terpotong ke 32 bit (MINOR-1 audit).
        let mut m = mem_sized(0x100_0000);
        m.add(
            RamRegion::new(
                Symbol::intern("hi"),
                0x1_0000_0000,
                0x10_000,
                RegionKind::Ram,
                false,
            )
            .unwrap(),
        )
        .unwrap();
        let mut cpu = pmode_cpu(&mut m);
        m.write(0x1_0000_0000, 8, 0x1_0000_1000 | 3).unwrap(); // PML4[0]
        m.write(0x1_0000_1000, 8, 0x1_0000_2000 | 3).unwrap(); // PDPT[0]
        m.write(0x1_0000_2000, 8, 0x87).unwrap(); // PD[0] 2MB
        cpu.cr[3] = 0x1_0000_0000;
        cpu.cr[4] |= 0x20;
        cpu.cr[0] |= 0x8000_0000;
        cpu.msr.insert(0xC000_0080, 0x100);
        assert!(cpu.long_mode_active());
        assert_eq!(cpu.translate(0x0012_3456, false, &m).unwrap(), 0x0012_3456);
    }

    #[test]
    fn test_long_mode_pml4_pdpt_not_present() {
        let mut m = mem_sized(0x100_0000);
        let cpu = long_mode_cpu(&mut m);
        // PML4[1] kosong → #PF P=0.
        assert!(cpu.translate(0x0080_0000_0000, false, &m).is_err());
        assert_eq!(cpu.pf_addr.get(), Some(0x0080_0000_0000));
        assert_eq!(cpu.pf_err.get() & 1, 0, "P=0 (PML4)");
        // PDPT[0] kosong (PDPT[1] sudah terisi) → #PF P=0.
        assert!(cpu.translate(0x0000_1234, false, &m).is_err());
        assert_eq!(cpu.pf_err.get() & 1, 0, "P=0 (PDPT)");
    }

    #[test]
    fn test_paging_disabled_is_identity() {
        // Tanpa CR0.PG, alamat linear dipakai apa adanya (regresi default).
        let mut m = mem();
        let mut cpu = pmode_cpu(&mut m);
        cpu.cr[3] = 0x1000; // CR3 sampah, diabaikan
        m.write(0x4000, 4, 0xDEAD_BEEF).unwrap();
        cpu.ip = 0x3000;
        for (i, b) in [0xa1u8, 0x00, 0x40, 0x00, 0x00, 0xf4].iter().enumerate() {
            m.write(0x3000 + i as u64, 1, *b as u64).unwrap();
        }
        cpu.step(&mut m).unwrap();
        assert_eq!(cpu.r32(0), 0xDEAD_BEEF);
    }

    // ── push64 / pop64 (REX.W) + syscall/sysret/swapgs ──

    #[test]
    fn test_push64_pop64_rex_b() {
        let mut m = mem_sized(0x100_0000);
        let mut cpu = lm_cpu(&mut m);
        cpu.r64_set(4, 0x800);
        cpu.r64_set(12, 0x1122_3344_5566_7788); // r12
        // [0x49, 0x54] = push r12 (REX.W+B).
        for (i, &b) in [0x49u8, 0x54].iter().enumerate() {
            m.write(i as u64, 1, b as u64).unwrap();
        }
        cpu.ip = 0;
        cpu.exec_one(&mut m).unwrap();
        assert_eq!(cpu.r64(4), 0x7f8, "RSP turun 8");
        assert_eq!(m.read(0x7f8, 8).unwrap(), 0x1122_3344_5566_7788, "mem[0x7f8] tersimpan");
        // [0x49, 0x5c] = pop r13 (REX.W+B, rm=5+8=13).
        for (i, &b) in [0x49u8, 0x5c].iter().enumerate() {
            m.write((2 + i) as u64, 1, b as u64).unwrap();
        }
        cpu.ip = 2;
        cpu.exec_one(&mut m).unwrap();
        assert_eq!(cpu.r64(12), 0x1122_3344_5566_7788, "pop r12");
        assert_eq!(cpu.r64(4), 0x800, "RSP kembali 0x800");
    }

    #[test]
    fn test_push64_imm() {
        let mut m = mem_sized(0x100_0000);
        let mut cpu = lm_cpu(&mut m);
        cpu.r64_set(4, 0x800);
        // [0x48, 0x6a, 0x2a] = push imm8 0x2a sign-extended (REX.W)
        for (i, &b) in [0x48u8, 0x6a, 0x2a].iter().enumerate() {
            m.write(i as u64, 1, b as u64).unwrap();
        }
        cpu.ip = 0;
        cpu.exec_one(&mut m).unwrap();
        assert_eq!(cpu.r64(4), 0x7f8);
        assert_eq!(m.read(0x7f8, 8).unwrap(), 0x2a, "mem[0x7f8] tersimpan oleh push64 imm");
        // [0x48, 0x58] = pop rax (REX.W, rm=0 → rax).
        for (i, &b) in [0x48u8, 0x58].iter().enumerate() {
            m.write((3 + i) as u64, 1, b as u64).unwrap();
        }
        cpu.ip = 3;
        cpu.exec_one(&mut m).unwrap();
        assert_eq!(cpu.r64(0), 0x2a, "pop rax = 0x2a (sign-extended imm8)");
        assert_eq!(cpu.r64(4), 0x800);
    }

    #[test]
    fn test_syscall_sysret() {
        let mut m = mem_sized(0x100_0000);
        let mut cpu = lm_cpu(&mut m);
        cpu.ip = 0;
        cpu.r64_set(9, 0x1234); // RCX dummy
        // LSTAR = 0x800 (MSR 0xC0000081); EFER.LME sudah nyala dari long_mode_cpu.
        cpu.msr.insert(0xC000_0081, 0x800);
        // [0x0f, 0x05] = syscall di 0x0.
        m.write(0x0, 1, 0x0f).unwrap();
        m.write(0x1, 1, 0x05).unwrap();
        cpu.exec_one(&mut m).unwrap();
        assert_eq!(cpu.ip, 0x800, "syscall → LSTAR");
        assert_eq!(cpu.r64(9), 0x2, "RCX = return RIP");
        // RFLAGS.IF = 1 (default cpu).
        assert_eq!(cpu.r64(11) & (1 << 9), 1 << 9, "R11.IF");
        // [0x0f, 0x07] = sysret di 0x800 → RIP = RCX = 0x2.
        m.write(0x800, 1, 0x0f).unwrap();
        m.write(0x801, 1, 0x07).unwrap();
        cpu.ip = 0x800;
        cpu.exec_one(&mut m).unwrap();
        assert_eq!(cpu.ip, 0x2, "sysret → RCX");
    }

    #[test]
    fn test_swapgs() {
        let mut m = mem_sized(0x100_0000);
        let mut cpu = lm_cpu(&mut m);
        cpu.r64_set(4, 0x7000);
        cpu.ip = 0;
        cpu.gs = 0;
        // MSR 0xC0000101 = 0x42.
        cpu.msr.insert(0xC000_0101, 0x42);
        // [0x0f, 0x01, 0xf8] = swapgs.
        for (i, &b) in [0x0fu8, 0x01, 0xf8].iter().enumerate() {
            m.write(i as u64, 1, b as u64).unwrap();
        }
        cpu.exec_one(&mut m).unwrap();
        assert_eq!(cpu.gs, 0x42, "GS = MSR 0xC0000101");
        assert_eq!(cpu.msr.get(&0xC000_0101).copied(), Some(0), "MSR = GS lama");
    }

    // ── bsf / bsr ──
    #[test]
    fn test_bsf_bsr() {
        // bsf rax, rbx: rbx = 0x0000_0000_0000_0800 → bit 11 → rax = 11.
        let mut m = mem_sized(0x100_0000);
        let mut cpu = lm_cpu(&mut m);
        cpu.r64_set(0, 0);
        cpu.r64_set(3, 0x800); // rbx
        // [0x48, 0x0f, 0xbc, 0xc3] = bsf rax, rbx (REX.W, mod=3, reg=rax=0, rm=rbx=3)
        for (i, &b) in [0x48u8, 0x0f, 0xbc, 0xc3].iter().enumerate() {
            m.write(i as u64, 1, b as u64).unwrap();
        }
        cpu.exec_one(&mut m).unwrap();
        assert!(!cpu.flag(FLAG_ZF), "bsf: ZF=0 (src != 0)");
        assert_eq!(cpu.r64(0), 11, "bsf rax = 11");
        // bsr rax, rbx: 0x800 → bit 11 → rax = 11.
        cpu.r64_set(0, 0);
        cpu.ip = 0;
        for (i, &b) in [0x48u8, 0x0f, 0xbd, 0xc3].iter().enumerate() {
            m.write(i as u64, 1, b as u64).unwrap();
        }
        cpu.exec_one(&mut m).unwrap();
        assert_eq!(cpu.r64(0), 11, "bsr rax = 11");
        // src = 0 → ZF = 1, register tidak diubah.
        cpu.r64_set(0, 0xdead);
        cpu.r64_set(3, 0);
        cpu.ip = 0;
        cpu.exec_one(&mut m).unwrap();
        assert!(cpu.flag(FLAG_ZF), "bsf: ZF=1 (src == 0)");
        assert_eq!(cpu.r64(0), 0xdead, "bsf: register tidak berubah saat src=0");
    }

    // ── cmpxchg ──
    #[test]
    fn test_cmpxchg() {
        let mut m = mem_sized(0x100_0000);
        let mut cpu = lm_cpu(&mut m);
        // cmpxchg rbx, rax (REX.W, mod=3, reg=rax=0, rm=rbx=3).
        // rbx == rax → ZF=1, rbx tidak berubah.
        cpu.r64_set(0, 0x5a); // rax = comp
        cpu.r64_set(3, 0x5a); // rbx = 0x5a
        for (i, &b) in [0x48u8, 0x0f, 0xb1, 0xc3].iter().enumerate() {
            m.write(i as u64, 1, b as u64).unwrap();
        }
        cpu.ip = 0;
        cpu.exec_one(&mut m).unwrap();
        assert!(cpu.flag(FLAG_ZF), "cmpxchg: ZF=1 (sama)");
        assert_eq!(cpu.r64(3), 0x5a, "cmpxchg: rbx tetap 0x5a");
        assert_eq!(cpu.r64(0), 0x5a, "cmpxchg: rax tetap comp");

        // rbx != rax → ZF=0, rax ditimpa rbx.
        cpu.r64_set(0, 0x00);
        cpu.r64_set(3, 0x12);
        cpu.ip = 0;
        cpu.exec_one(&mut m).unwrap();
        assert!(!cpu.flag(FLAG_ZF), "cmpxchg: ZF=0 (beda)");
        assert_eq!(cpu.r64(0), 0x12, "cmpxchg: rax = rbx lama");
    }

    // ── xadd ──
    #[test]
    fn test_xadd() {
        let mut m = mem_sized(0x100_0000);
        let mut cpu = lm_cpu(&mut m);
        // xadd rbx, rax (REX.W, mod=3, reg=rax=0, rm=rbx=3).
        // dst=rbx=10, src=rax=20 → sum=30. rbx = src lama = 20, rax = dst lama = 10.
        cpu.r64_set(0, 20); // rax
        cpu.r64_set(3, 10); // rbx
        for (i, &b) in [0x48u8, 0x0f, 0xc1, 0xc3].iter().enumerate() {
            m.write(i as u64, 1, b as u64).unwrap();
        }
        cpu.ip = 0;
        cpu.exec_one(&mut m).unwrap();
        assert_eq!(cpu.r64(3), 20, "xadd: rbx = rax lama (20)");
        assert_eq!(cpu.r64(0), 10, "xadd: rax = rbx lama (10)");
        assert!(!cpu.flag(FLAG_CF), "xadd: CF=0 (tidak carry)");
    }
}
