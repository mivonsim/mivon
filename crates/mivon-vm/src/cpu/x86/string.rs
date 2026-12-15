//! String ops (movs/cmps/stos/lods) + REP untuk X86Cpu.

use super::{FLAG_AF, FLAG_CF, FLAG_DF, FLAG_IF, FLAG_OF, FLAG_PF, FLAG_SF, FLAG_ZF, w_trace_window, X86Cpu};
use crate::mem::MemoryPort;

impl X86Cpu {
    /// Cek apakah range [addr, addr+n) menyentuh buffer VGA text (0xB8000+).
    #[inline]
    pub(crate) fn vga_hits(&self, addr: u64, n: usize) -> bool {
        let va = super::VGA_TEXT_ADDR;
        let vr = super::VGA_TEXT_ADDR + super::VGA_TEXT_SIZE as u64;
        addr < vr && addr + n as u64 > va
    }

    pub(crate) fn movs(
        &mut self,
        mem: &mut dyn MemoryPort,
        n: u32,
        rep: bool,
        seg_ov: Option<u16>,
    ) -> Result<(), super::CpuFault> {
        let src_seg = seg_ov.unwrap_or(self.ds);
        if rep && n > 1 {
            let cnt = self.rep_cnt();
            if cnt == 0 {
                return Ok(());
            }
            if cnt >= 32 {
                let dir = self.dir_step(n) as i64;
                let total = cnt as u64 * n as u64;
                let (si, di) = (self.si32(), self.di32());
                let src_lin = self.lin(src_seg, si);
                let dst_lin = self.lin(self.es, di);
                let no_overlap = src_lin.wrapping_add(total) <= dst_lin
                    || dst_lin.wrapping_add(total) <= src_lin;
                if !self.paging_enabled()
                    && no_overlap
                    && !self.vga_hits(dst_lin, total as usize)
                {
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

    pub(crate) fn cmps(
        &mut self,
        mem: &mut dyn MemoryPort,
        n: u32,
        rep: bool,
        seg_ov: Option<u16>,
    ) -> Result<(), super::CpuFault> {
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
            self.set_flag(super::reg::FLAG_ZF, !neq);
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

    pub(crate) fn stos(
        &mut self,
        mem: &mut dyn MemoryPort,
        n: u32,
        rep: bool,
        _seg_ov: Option<u16>,
    ) -> Result<(), super::CpuFault> {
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
        if rep && n > 1 {
            let cnt = self.rep_cnt();
            if cnt == 0 {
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

    pub(crate) fn lods(
        &mut self,
        mem: &mut dyn MemoryPort,
        n: u32,
    ) -> Result<(), super::CpuFault> {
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
}
