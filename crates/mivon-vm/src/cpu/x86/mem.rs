//! Alamat linear, paging, translasi, dan baca/tulis memori untuk X86Cpu.

use super::{w_trace_window, CpuFault, X86Cpu, VGA_TEXT_ADDR, VGA_TEXT_SIZE};
use crate::mem::MemoryPort;

impl X86Cpu {
    #[inline]
    pub(crate) fn lin(&self, seg: u16, off: u32) -> u64 {
        if self.pmode {
            let base = self.gdt_seg_base(seg);
            (base as u64 + off as u64) & 0xffff_ffff
        } else {
            (((seg as u64) << 4) + (off as u64)) & 0xf_ffff
        }
    }

    pub(crate) fn gdt_seg_base(&self, sel: u16) -> u32 {
        let idx = (sel >> 3) as usize;
        let off = idx * 8;
        if off + 7 >= self.gdt_cache.len() {
            return 0;
        }
        let g = &self.gdt_cache[off..off + 8];
        (g[2] as u32) | ((g[3] as u32) << 8) | ((g[4] as u32) << 16) | ((g[7] as u32) << 24)
    }

    /// L-bit (bit 5, byte 6) deskriptor code segment — 1 = mode 64-bit (long mode).
    pub(crate) fn gdt_l_bit(&self, sel: u16) -> bool {
        let idx = (sel >> 3) as usize;
        let off = idx * 8;
        if off + 7 >= self.gdt_cache.len() {
            return false;
        }
        self.gdt_cache[off + 6] & 0x20 != 0
    }

    #[inline]
    pub(crate) fn paging_enabled(&self) -> bool {
        self.pmode && self.cr[0] & 0x8000_0000 != 0
    }

    #[inline]
    pub(crate) fn long_mode_active(&self) -> bool {
        self.paging_enabled()
            && self.cr[4] & 0x20 != 0
            && self.msr.get(&0xC000_0080).is_some_and(|v| v & 0x100 != 0)
    }

    pub(crate) fn fault(&self, reason: String) -> CpuFault {
        CpuFault {
            pc: self.pc(),
            reason,
        }
    }

    pub(crate) fn page_fault(&self, la: u64, write: bool, present: bool) -> CpuFault {
        self.pf_addr.set(Some(la));
        self.pf_err.set((present as u32) | ((write as u32) << 1));
        self.fault(format!(
            "page fault @0x{:x}{}",
            la,
            if write { " (write)" } else { "" }
        ))
    }

    pub(crate) fn halt(&mut self, reason: &str) {
        self.halted = true;
        self.halt_reason = reason.to_string();
    }

    pub(crate) fn pc(&self) -> u64 {
        if self.pmode {
            self.gdt_seg_base(self.cs) as u64 + self.ip as u64
        } else {
            ((self.cs as u64) << 4) + self.ip as u64
        }
    }

    pub(crate) fn set_pc(&mut self, addr: u64) {
        self.cs = ((addr >> 4) & 0xffff) as u16;
        self.ip = (addr & 0xf) as u32;
    }

    #[inline]
    fn read_phys64(&self, mem: &dyn MemoryPort, addr: u64) -> Result<u64, CpuFault> {
        mem.read(addr, 8)
            .map_err(|e| self.fault(format!("paging read 0x{addr:x}: {e}")))
    }

    #[inline]
    pub(crate) fn translate(
        &self,
        la: u64,
        write: bool,
        mem: &dyn MemoryPort,
    ) -> Result<u64, CpuFault> {
        if !self.paging_enabled() {
            return Ok(la);
        }
        // TLB cache untuk baca: cek sebelum walk paging. Tulis selalu melalui
        // walk agar atribut writable/read-only dari halaman tetap terperiksa.
        if !write {
            let vpn = la >> 12;
            let tlb = self.tlb.borrow();
            if let Some(ppn) = tlb.lookup(vpn) {
                return Ok((ppn << 12) | (la & 0xFFF));
            }
        }
        // Walk paging (sumber kebenaran; untuk semua tulis dan miss baca).
        let phys = if self.long_mode_active() {
            self.translate_long(la, write, mem)
        } else if self.cr[4] & 0x20 != 0 {
            self.translate_pae(la, write, mem)
        } else {
            let la32 = la as u32 as u64;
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
            Ok((pte & 0xFFFF_F000) as u64 + (la32 & 0xFFF))
        }?;
        // Simpan ke TLB hanya untuk baca (present); tidak di-cache untuk tulis.
        if !write {
            self.tlb.borrow_mut().insert(la >> 12, phys >> 12);
        }
        Ok(phys)
    }

    /// Invalidate seluruh entri TLB — dipanggil saat CR3 (ruang alamat) atau
    /// mode paging (CR0.PG, CR4.PAE, EFER.LME) berubah, agar entri usang
    /// tidak digunakan.
    pub(crate) fn invalidate_tlb(&mut self) {
        self.tlb.borrow_mut().invalidate_all();
    }

    /// Invalidate satu halaman TLB (invlpg): hapus entri yang cocok dengan
    /// VPN `la >> 12`. Tidak ada efek bila halaman tidak di-cache.
    pub(crate) fn invalidate_tlb_page(&mut self, la: u64) {
        self.tlb.borrow_mut().invalidate_page(la >> 12);
    }

    fn translate_pae(&self, la: u64, write: bool, mem: &dyn MemoryPort) -> Result<u64, CpuFault> {
        let la32 = la as u32 as u64;
        let pdpt = self.cr[3] & 0xFFFF_FFE0;
        let e0 = self.read_phys64(mem, pdpt + ((la32 >> 30) & 3) * 8)?;
        if e0 & 1 == 0 {
            return Err(self.page_fault(la, write, false));
        }
        if e0 & 0x80 != 0 {
            return Err(self.page_fault(la, write, true));
        }
        let pd = e0 & 0x000F_FFFF_FFFF_F000;
        let e1 = self.read_phys64(mem, pd + ((la32 >> 21) & 0x1FF) * 8)?;
        if e1 & 1 == 0 {
            return Err(self.page_fault(la, write, false));
        }
        if e1 & 0x80 != 0 {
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
        if write && self.cr[0] & 0x1_0000 != 0 && e2 & 0x02 == 0 {
            return Err(self.page_fault(la, write, true));
        }
        Ok((e2 & 0x000F_FFFF_FFFF_F000) + (la32 & 0xFFF))
    }

    fn translate_long(&self, la: u64, write: bool, mem: &dyn MemoryPort) -> Result<u64, CpuFault> {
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
            return Err(self.page_fault(la, write, true));
        }
        let pdpt = e0 & 0x000F_FFFF_FFFF_F000;
        let e1 = self.read_phys64(mem, pdpt + ((la >> 30) & 0x1FF) * 8)?;
        if e1 & 1 == 0 {
            return Err(self.page_fault(la, write, false));
        }
        if e1 & 0x80 != 0 {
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

    pub(crate) fn read8(
        &self,
        mem: &mut dyn MemoryPort,
        seg: u16,
        off: u32,
    ) -> Result<u8, CpuFault> {
        let la = self.lin(seg, off);
        let a = self.translate(la, false, mem)?;
        mem.read(a, 1)
            .map(|v| v as u8)
            .map_err(|e| self.fault(format!("read8 0x{:x}: {}", a, e)))
    }
    pub(crate) fn read16(
        &self,
        mem: &mut dyn MemoryPort,
        seg: u16,
        off: u32,
    ) -> Result<u16, CpuFault> {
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
    pub(crate) fn read32(
        &self,
        mem: &mut dyn MemoryPort,
        seg: u16,
        off: u32,
    ) -> Result<u32, CpuFault> {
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
    pub(crate) fn read64(
        &self,
        mem: &mut dyn MemoryPort,
        seg: u16,
        off: u32,
    ) -> Result<u64, CpuFault> {
        let a = self.translate(self.lin(seg, off), false, mem)?;
        mem.read(a, 8)
            .map_err(|e| self.fault(format!("read64 0x{:x}: {}", a, e)))
    }
    pub(crate) fn write8(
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
    pub(crate) fn write16(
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
    pub(crate) fn write64(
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
    pub(crate) fn write32(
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
}
