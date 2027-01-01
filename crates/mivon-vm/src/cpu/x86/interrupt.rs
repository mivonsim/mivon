//! INT dispatch, BIOS stub (10/12/13/15/16/1a/21), IDT untuk X86Cpu.

use super::{CpuFault, X86Cpu, FLAG_CF, FLAG_IF, FLAG_TF, FLAG_ZF};
use crate::mem::MemoryPort;

impl X86Cpu {
    pub(crate) fn exec_int(&mut self, n: u8, mem: &mut dyn MemoryPort) -> Result<(), CpuFault> {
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
            return self.int_dispatch(n, mem);
        }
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
            let la = base_la + i as u64;
            let pa = match self.translate(la, false, mem) {
                Ok(pa) => pa,
                Err(_) => {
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

    pub(crate) fn deliver_idt(
        &mut self,
        n: u8,
        mem: &mut dyn MemoryPort,
    ) -> Result<bool, CpuFault> {
        self.deliver_idt_frame(n, None, mem)
    }
    pub(crate) fn deliver_idt_error(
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
        let eflags = self.flags as u32;
        let cs = self.cs as u32;
        let eip = self.ip;
        self.push32(mem, eflags)?;
        self.push32(mem, cs)?;
        self.push32(mem, eip)?;
        if let Some(e) = error {
            self.push32(mem, e)?;
        }
        if kind == 0x0E {
            self.set_flag(FLAG_IF, false);
        }
        self.set_flag(FLAG_TF, false);
        self.cs = selector;
        self.ip = offset;
        Ok(true)
    }

    pub(crate) fn try_deliver_irq(&mut self, mem: &mut dyn MemoryPort) -> Result<bool, CpuFault> {
        if !self.pmode || !self.flag(FLAG_IF) {
            return Ok(false);
        }
        // APIC dulu: timer/LINT0/ICR vektor (biasanya >= 0x20) sebelum x2APIC/IO-APIC/PIC.
        if let Some(vector) = self.apic.take_vector() {
            if self.idt_gate(vector, mem).is_none() {
                return Ok(false);
            }
            self.deliver_idt(vector, mem)?;
            return Ok(true);
        }
        // x2APIC: timer/LINT0/ICR vektor via MSR (biasanya >= 0x20), sebelum IO-APIC/PIC.
        if let Some(vector) = self.x2apic.take_vector() {
            if self.idt_gate(vector, mem).is_none() {
                return Ok(false);
            }
            self.deliver_idt(vector, mem)?;
            return Ok(true);
        }
        // IO-APIC: IRQ 0-23 diekspor ke vektor (biasanya 0x20+), sebelum PIC.
        // peek_vector non-destruktif: cek gate IDT sebelum take_vector
        // membersihkan pending, sehingga vektor tidak hilang bila gate belum ada.
        if let Some((vector, _dest)) = self.ioapic.peek_vector() {
            if self.idt_gate(vector, mem).is_none() {
                return Ok(false);
            }
            let Some((vector, _dest)) = self.ioapic.take_vector() else {
                return Ok(false);
            };
            self.deliver_idt(vector, mem)?;
            return Ok(true);
        }
        let Some(vector) = self.pic.pending_vector() else {
            return Ok(false);
        };
        if self.idt_gate(vector, mem).is_none() {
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
                self.halt(&format!("INT 0x{:02x} belum didukung", n));
                Ok(())
            }
        }
    }
    fn int10(&mut self, _mem: &mut dyn MemoryPort) -> Result<(), CpuFault> {
        match self.r8h(0) {
            0x0e => {
                self.console_emit(self.r8(0));
            }
            _ => {}
        }
        Ok(())
    }
    fn int12(&mut self, _mem: &mut dyn MemoryPort) -> Result<(), CpuFault> {
        self.r16_set(0, 640);
        Ok(())
    }
    fn int13(&mut self, mem: &mut dyn MemoryPort) -> Result<(), CpuFault> {
        let ah = self.r8h(0);
        match ah {
            0x00 => {
                self.r8h_set(0, 0);
            }
            0x02 => {
                let cyl = (self.r8h(1) as u64) | (((self.r8(1) >> 6) & 3) as u64) << 8;
                let sect = (self.r8(1) & 0x3f) as u64;
                let dh = self.r8h(2) as u64;
                let al = self.r8(0) as u64;
                let spt = self.drive_spt as u64;
                let heads = self.drive_heads as u64;
                let lba = ((cyl * heads + dh) * spt) + (sect - 1);
                let buf_seg = self.es;
                let buf_off = self.r16(3);
                let mut data = vec![0u8; (al * 512) as usize];
                match self.read_disk(lba, al as u16, &mut data) {
                    Ok(()) => {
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
                self.r16_set(3, 0xaa55);
                self.r8h_set(0, 0);
                self.r16_set(1, 0x0007);
                self.set_flag(FLAG_CF, false);
            }
            0x08 => {
                self.r8h_set(2, (self.drive_heads - 1) as u8);
                self.r8_set(1, (self.drive_spt & 0x3f) as u8);
                self.r8h_set(1, 0);
                self.r8_set(2, 0x80);
                self.set_flag(FLAG_CF, false);
            }
            0x42 => {
                let si = self.si() as u32;
                let count = self.read16(mem, self.ds, si + 2)?;
                let off = self.read16(mem, self.ds, si + 4)?;
                let seg = self.read16(mem, self.ds, si + 6)?;
                let lba = self.read32(mem, self.ds, si + 8)? as u64
                    | ((self.read32(mem, self.ds, si + 12)? as u64) << 32);
                let is_cd = self.is_cd_drive(self.dl());
                let unit: u64 = if is_cd { 2048 } else { 512 };
                let mut data = vec![0u8; (count as usize) * unit as usize];
                match if is_cd {
                    self.read_cd_blocks(lba, count, &mut data)
                } else {
                    self.read_disk(lba, count, &mut data)
                } {
                    Ok(()) => {
                        let mut o = off as u32;
                        let mut idx = 0usize;
                        while idx < data.len() {
                            let win = (0x10000u32 - o) as usize;
                            let n = win.min(data.len() - idx);
                            let dst_lin = self.lin(seg, o);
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
                            o = 0;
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
                let al = self.r8(0);
                let Some(dn) = self.cd_drive else {
                    self.r8h_set(0, 0x31);
                    self.set_flag(FLAG_CF, true);
                    return Ok(());
                };
                match al {
                    0x01 => {
                        let off = self.si() as u32;
                        let ds = self.ds;
                        self.write8(mem, ds, off.wrapping_add(1), 0)?;
                        self.write8(mem, ds, off.wrapping_add(2), dn)?;
                        self.r8h_set(0, 0);
                        self.set_flag(FLAG_CF, false);
                    }
                    _ => {
                        self.r8h_set(0, 0x05);
                        self.set_flag(FLAG_CF, true);
                    }
                }
            }
            _ => self.halt(&format!("INT 13h AH=0x{:02x} belum didukung", ah)),
        }
        Ok(())
    }
    fn int15(&mut self, mem: &mut dyn MemoryPort) -> Result<(), CpuFault> {
        let eax = self.r32(0);
        if eax == 0xe820 {
            let di = self.r16(7) as u32;
            let buf_seg = self.es;
            let ram = 0x400_0000u64;
            for (i, v) in [0u64, ram, 1u64, 1u64].iter().enumerate() {
                let off = di + (i as u32) * 8;
                self.write32(mem, buf_seg, off, *v as u32)?;
                self.write32(mem, buf_seg, off + 4, (v >> 32) as u32)?;
            }
            self.r32_set(1, 0);
            self.r32_set(2, 24);
            self.r32_set(3, 0x534d4150);
            self.set_flag(FLAG_CF, false);
            return Ok(());
        }
        match self.r8h(0) {
            0x88 => {
                self.r16_set(0, ((0x400_0000 - 0x100000) / 1024) as u16);
                self.set_flag(FLAG_CF, false);
            }
            0xc0 => {
                self.r16_set(3, 0);
                self.r8h_set(0, 0);
                self.set_flag(FLAG_CF, false);
            }
            _ => {
                self.set_flag(FLAG_CF, true);
            }
        }
        Ok(())
    }
    fn int16(&mut self, _mem: &mut dyn MemoryPort) -> Result<(), CpuFault> {
        match self.r8h(0) {
            0x00 => {
                self.r16_set(0, 0);
            }
            0x01 => {
                self.set_flag(FLAG_ZF, true);
            }
            _ => {}
        }
        Ok(())
    }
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
    fn int21(&mut self, mem: &mut dyn MemoryPort) -> Result<(), CpuFault> {
        match self.r8h(0) {
            0x02 | 0x06 => {
                self.console_emit(self.r8(2));
            }
            0x09 => {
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
    pub(crate) fn raise_interrupt(&mut self, irq: u32, level: bool) {
        if irq < 16 {
            if level {
                self.pic.raise(irq as u8);
            } else {
                self.pic.lower(irq as u8);
            }
        } else {
            // irq >= 16 diarahkan ke Local APIC (timer/LINT0/ICR).
            if irq == 0x20 {
                // Timer interrupt via LVT timer.
                self.apic.raise_timer();
            } else if irq == 0x21 {
                // LINT0 (ExtINT).
                self.apic.raise_lint0();
            }
            // ICR vektor lain diabaikan (boot awal tidak pakai IPI).
        }
    }
}
