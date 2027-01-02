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
//! Submodul (1 file = 1 tanggung jawab):
//! - reg   — register umum & FLAGS
//! - mem   — alamat linear, paging, translasi, baca/tulis memori
//! - port  — I/O port UART/PIC/PIT
//! - fetch — prefetch & baca instruksi
//! - stack — push/pop 16/32/64-bit
//! - ea    — ModRM, alamat efektif, read_op/write_op
//! - exec  — exec_loop, dispatch opcode
//! - arith — grup aritmatika, ALU imm, shift, f6/f7, ff, shld/shrd
//! - group0f — prefix 0f, jcc, syscall/sysret, cpuid, MSR, paging sistem
//! - string — movs/cmps/stos/lods + REP
//! - interrupt — INT dispatch, BIOS stub (10/12/13/15/16/1a/21), IDT
//! - disk — FileDisk, baca disk/CD
//! - boot — muat boot sector / boot image
//! - snapshot — snapshot/restore state CPU

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io::Write;
use std::sync::OnceLock;

use crate::apic::Apic;
use crate::ioapic::IoApic;
use crate::pic::{Pic8259, PIC1_CMD, PIC1_DATA, PIC2_CMD, PIC2_DATA};
use crate::pit::{Pit8254, PIT_CH0, PIT_CH1, PIT_CH2, PIT_CMD};
use crate::serial::{Serial16550, COM1_BASE, UART_REGS};
use crate::uefi_x86::UefiX86;
use crate::x2apic::X2Apic;

pub mod arith;
pub mod disk;
pub mod ea;
pub mod exec;
pub mod fetch;
pub mod group0f;
pub mod interrupt;
pub mod mem;
pub mod ops;
pub mod port;
pub mod reg;
pub mod snapshot;
pub mod stack;
pub mod step;
pub mod string;
pub mod tlb;

#[cfg(feature = "jit")]
pub mod jit;

pub use crate::cpu::{CpuCore, CpuFault, CpuStep, Isa};
pub use disk::{FileDisk, X86Disk};
pub use reg::{FLAG_AF, FLAG_CF, FLAG_DF, FLAG_IF, FLAG_OF, FLAG_PF, FLAG_SF, FLAG_TF, FLAG_ZF};
pub const X86_SNAPSHOT_VER: u8 = 6;

// Window write-trace memori (debug): `MIVON_X86_WTRACE=addr:len` —
// print setiap tulis CPU ke rentang itu (step/pc/addr/val). Berguna utk
// menemukan instruksi yang merusak stack frame (mis. epilogue biosdisk).
static WTRACE: OnceLock<Option<(u64, u64)>> = OnceLock::new();
pub(crate) fn w_trace_window() -> Option<(u64, u64)> {
    *WTRACE.get_or_init(|| {
        std::env::var("MIVON_X86_WTRACE").ok().and_then(|s| {
            let parse = |x: &str| u64::from_str_radix(x.trim_start_matches("0x"), 16).ok();
            let mut it = s.split(':');
            let a = parse(it.next()?)?;
            let l = it.next().and_then(|x| parse(x)).unwrap_or(16);
            Some((a, l))
        })
    })
}

/// Alamat VGA text mode buffer (real mode linear / low memory).
pub const VGA_TEXT_ADDR: u64 = 0xB8000;
/// Ukuran buffer VGA text mode yang di-mirror (16 KB, text mode 4 KB + slack).
pub const VGA_TEXT_SIZE: usize = 0x4000;

/// Interpreter x86 real-mode. Register internal 64-bit (16/32-bit view sesuai
/// prefix 66). Memori dipinjam dari pemanggil via `MemoryPort`.
pub struct X86Cpu {
    /// ID unik core dalam SMP (0 = BSP, 1..N = AP). Default 0 untuk single-core.
    pub cpu_id: u8,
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
    pub disk: Option<Box<dyn crate::cpu::x86::X86Disk>>,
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
    /// Local APIC (xAPIC mode) — MMIO base 0xFEE00000.
    pub apic: Apic,
    pub ioapic: IoApic,
    /// Local APIC x2APIC mode — MSR 0x800–0x8FF, aktif bila bit 10
    /// IA32_APIC_BASE diset. Satu core pada model saat ini.
    pub x2apic: X2Apic,
    /// UEFI x86-64 (Boot Services, memory map, LoadImage, ExitBootServices).
    pub uefi_x86: UefiX86,
    /// Pending IPI vektor yang menunggu delivery ke IDT core ini (SMP).
    pub pending_ipi: Option<u8>,
    /// APIC ID sumber IPI pending (untuk trace/debug).
    pub pending_ipi_source: Option<u8>,
    /// Alamat linear page fault terakhir (CR2), transien (tidak di-snapshot).
    pf_addr: Cell<Option<u64>>,
    /// Error code #PF terakhir (bit0 P, bit1 W/R), transien.
    pf_err: Cell<u32>,
    /// TLB cache terjemahan halaman (baca saja). Di-invalidasi pada CR3/mode
    /// paging. Akses lewat RefCell karena `translate` dipanggil dengan &self.
    tlb: RefCell<tlb::Tlb>,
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
    pub pf_valid: bool,
    pf_cs: u16,
    pf_base: u32,
    pf_len: usize,
    pf_data: [u8; 16],
    /// XMM0–XMM15 (128-bit setiap). Digunakan SSE/SSE2. Di-init nol.
    pub xmm: [[u8; 16]; 16],
}

impl X86Cpu {
    pub fn new() -> Self {
        Self {
            cpu_id: 0,
            gpr: [0; 16],
            cs: 0,
            ds: 0,
            es: 0,
            ss: 0,
            fs: 0,
            gs: 0,
            ip: 0,
            flags: reg::FLAG_IF, // IF aktif default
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
            apic: Apic::new(0),
            ioapic: IoApic::new(),
            x2apic: X2Apic::new(0),
            uefi_x86: UefiX86::new(),
            pending_ipi: None,
            pending_ipi_source: None,
            pf_addr: Cell::new(None),
            pf_err: Cell::new(0),
            tlb: RefCell::new(tlb::Tlb::new()),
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
            xmm: [[0; 16]; 16],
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
}

impl Default for X86Cpu {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests;

pub mod smp;
pub mod smp_ipi;
pub mod smp_machine;
pub mod smp_step;
