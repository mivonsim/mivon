//! Snapshot/restore state CPU untuk X86Cpu.
//! EMULATOR.md §14 (fase R5): blob biner, versi di byte pertama.

use std::collections::BTreeMap;

use super::{X86Cpu, VGA_TEXT_SIZE, X86_SNAPSHOT_VER};
use crate::snapshot::{Reader, Writer};

impl X86Cpu {
    /// Snapshot state CPU ke blob biner. Versi `X86_SNAPSHOT_VER` di byte pertama.
    pub fn snapshot(&self) -> Result<Vec<u8>, String> {
        let mut w = Writer::new();
        w.u8(X86_SNAPSHOT_VER);
        self.snapshot_raw(&mut w)?;
        Ok(w.buf)
    }

    /// Snapshot state CPU tanpa version byte (digunakan oleh SmpCpus yang
    /// menangani versi sendiri). Tidak mencakup `cpu_id` — itu ditangani
    /// oleh pemanggil (SmpCpus).
    pub fn snapshot_raw(&self, w: &mut Writer) -> Result<(), String> {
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
        w.blob(&self.apic.snapshot_state());
        w.blob(&self.ioapic.snapshot_state());
        w.blob(&self.x2apic.snapshot_state());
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
        // Pending IPI (SMP): vektor + sumber + flag kehadiran.
        w.u8(self.pending_ipi.map_or(0, |_| 1));
        w.u8(self.pending_ipi.unwrap_or(0));
        w.u8(self.pending_ipi_source.unwrap_or(0));
        Ok(())
    }

    /// Restore blob hasil [`X86Cpu::snapshot`]. State hanya berubah bila blob
    /// lengkap & versi cocok.
    pub fn restore(&mut self, blob: &[u8]) -> Result<(), String> {
        let mut r = Reader::new(blob);
        let ver = r.u8()?;
        if ver != X86_SNAPSHOT_VER {
            return Err(format!(
                "x86 snapshot: versi {} (didukung {})",
                ver, X86_SNAPSHOT_VER
            ));
        }
        self.restore_raw(&mut r)
    }

    /// Restore state CPU tanpa version byte (digunakan oleh SmpCpus yang
    /// menangani versi sendiri). Tidak mencakup `cpu_id` — itu ditangani
    /// oleh pemanggil (SmpCpus).
    pub fn restore_raw(&mut self, r: &mut Reader) -> Result<(), String> {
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
        let apic_blob = r.blob()?.to_vec();
        let ioapic_blob = r.blob()?.to_vec();
        let x2apic_blob = r.blob()?.to_vec();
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
        // Pending IPI (SMP): vektor + sumber + flag kehadiran.
        let pending_ipi_has = r.u8()? != 0;
        let pending_ipi_val = r.u8()?;
        let pending_ipi_source = r.u8()?;
        // Validasi UART/PIC/PIT pada salinan dulu — state CPU tidak berubah
        // bila blob perangkat rusak/versi beda.
        let mut uart = self.uart.clone();
        uart.restore_state(&uart_blob)?;
        let mut pic = self.pic.clone();
        pic.restore_state(&pic_blob)?;
        let mut pit = self.pit.clone();
        pit.restore_state(&pit_blob)?;
        let mut apic = self.apic.clone();
        apic.restore_state(&apic_blob)?;
        let mut ioapic = self.ioapic.clone();
        ioapic.restore_state(&ioapic_blob)?;
        let mut x2apic = self.x2apic.clone();
        x2apic.restore_state(&x2apic_blob)?;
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
        self.apic = apic;
        self.ioapic = ioapic;
        self.x2apic = x2apic;
        self.msr = msr;
        self.cr = cr;
        self.pmode = pmode;
        self.halted = halted;
        self.halt_reason = halt_reason;
        self.out = out;
        self.cd_drive = cd_drive;
        self.vga = vga;
        self.uart = uart;
        self.pending_ipi = if pending_ipi_has {
            Some(pending_ipi_val)
        } else {
            None
        };
        self.pending_ipi_source = if pending_ipi_has {
            Some(pending_ipi_source)
        } else {
            None
        };
        // Prefetch cache instruksi = cache murni → invalidate.
        self.pf_valid = false;
        self.pf_len = 0;
        Ok(())
    }
}
