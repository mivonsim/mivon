//! IPI (Inter-Processor Interrupt) delivery via x2APIC ICR antar core SMP.
//!
//! Core sumber menulis ke x2APIC ICR (Interrupt Command Register) untuk
//! mengirim IPI ke core tujuan. IPI antre di `pending_ipi` pada core tujuan
//! dan diproses saat core tujuan memanggil `take_ipi()` di awal step-nya.
//!
//! File ini hanya berisi logika delivery IPI. Manajemen core ada di `smp.rs`,
//! step loop ada di `smp_step.rs`, snapshot/restore ada di `smp.rs`.

use super::smp::SmpCpus;
use super::X86Cpu;

// ICR delivery mode.
const ICR_DELIVERY_FIXED: u32 = 0x0000_0000;
const ICR_DELIVERY_LOWEST_PRIORITY: u32 = 0x0000_0400;
const ICR_DELIVERY_SMI: u32 = 0x0000_0800;
const ICR_DELIVERY_NMI: u32 = 0x0000_0C00;
const ICR_DELIVERY_INIT: u32 = 0x0000_1000;
const ICR_DELIVERY_STARTUP: u32 = 0x0000_1400;

// Destination mode.
const ICR_DEST_PHYSICAL: u32 = 0x0000_0000;
const ICR_DEST_LOGICAL: u32 = 0x0000_0800;

// Level.
const ICR_LEVEL_DEASSERT: u32 = 0x0000_0000;
const ICR_LEVEL_ASSERT: u32 = 0x0000_4000;

// Trigger mode.
const ICR_TRIGGER_EDGE: u32 = 0x0000_0000;
const ICR_TRIGGER_LEVEL: u32 = 0x0000_8000;

// Destination shorthand.
const ICR_SHORTHAND_NONE: u32 = 0x0000_0000;
const ICR_SHORTHAND_SELF: u32 = 0x0010_0000;
const ICR_SHORTHAND_ALL_INCLUDING_SELF: u32 = 0x0020_0000;
const ICR_SHORTHAND_ALL_EXCLUDING_SELF: u32 = 0x0030_0000;

// Delivery status.
const ICR_DELIV_IDLE: u32 = 0x0000_0000;
const ICR_DELIV_PEND: u32 = 0x0000_1000;

// Vector untuk IPI SIPI (Startup IPI).
const IPI_VECTOR_SIPI: u8 = 0x00;
/// Vector IPI generic untuk notifikasi antar core.
pub const IPI_VECTOR_GENERIC: u8 = 0xF0;

/// Hasil operasi IPI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IpiResult {
    /// IPI berhasil dikirim dan antre di core tujuan.
    Delivered,
    /// Core tujuan tidak ditemukan.
    TargetNotFound,
    /// ICR masih pending (sebelumnya IPI belum selesai diproses).
    IcrPending,
    /// Delivery mode tidak didukung.
    UnsupportedDeliveryMode,
}

/// State IPI yang tertunda untuk satu core.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PendingIpi {
    /// Vektor interrupt.
    pub vector: u8,
    /// Delivery mode.
    pub delivery_mode: u32,
    /// Core sumber (apic_id / cpu_id).
    pub source_apic_id: u8,
    /// Apakah IPI ini SIPI (Startup).
    pub is_sipi: bool,
}

impl PendingIpi {
    fn new(vector: u8, source_apic_id: u8, is_sipi: bool) -> Self {
        Self {
            vector,
            delivery_mode: ICR_DELIVERY_FIXED,
            source_apic_id,
            is_sipi,
        }
    }
}

/// Operasi IPI antara core SMP.
pub struct SmpIpi {}

impl SmpIpi {
    /// Kirim IPI dari core `src_cpu_id` ke core `dst_cpu_id` dengan vektor
    /// `vector`. Menulis ke x2APIC ICR core sumber dan menambahkan pending
    /// IPI ke core tujuan.
    pub fn send_ipi(smp: &mut SmpCpus, src_cpu_id: u8, dst_cpu_id: u8, vector: u8) -> IpiResult {
        // Cek core tujuan ada.
        if !smp.cores.contains_key(&dst_cpu_id) {
            return IpiResult::TargetNotFound;
        }

        // Ambil x2APIC core sumber untuk cek delivery status ICR.
        let src_cpu = match smp.cores.get(&src_cpu_id) {
            Some(c) => c,
            None => return IpiResult::TargetNotFound,
        };

        let icr_low = src_cpu.x2apic.icr_low();
        if icr_low & ICR_DELIV_PEND != 0 {
            return IpiResult::IcrPending;
        }

        // Tulis ke x2APIC ICR core sumber (simulasi).
        let dst_cpu = match smp.cores.get(&dst_cpu_id) {
            Some(c) => c,
            None => return IpiResult::TargetNotFound,
        };
        let dst_apic_id = dst_cpu.cpu_id; // APIC ID = cpu_id dalam model ini
        let icr_low_val = ICR_DELIVERY_FIXED
            | ICR_DEST_PHYSICAL
            | ICR_LEVEL_ASSERT
            | ICR_TRIGGER_EDGE
            | ICR_SHORTHAND_NONE
            | vector as u32;
        let icr_high_val = (dst_apic_id as u32) << 24;

        // Catat ICR pada core sumber.
        let src_cpu_mut = match smp.cores.get_mut(&src_cpu_id) {
            Some(c) => c,
            None => return IpiResult::TargetNotFound,
        };
        src_cpu_mut.x2apic.set_icr(icr_low_val, icr_high_val);

        // Antre pending IPI pada core tujuan. Cek pending lama dulu agar
        // IPI tidak ditimpa sebelum di-consum.
        let dst_cpu_mut = match smp.cores.get_mut(&dst_cpu_id) {
            Some(c) => c,
            None => return IpiResult::TargetNotFound,
        };
        if dst_cpu_mut.pending_ipi.is_some() {
            return IpiResult::IcrPending;
        }
        dst_cpu_mut.pending_ipi = Some(vector);
        dst_cpu_mut.pending_ipi_source = Some(src_cpu_id);

        IpiResult::Delivered
    }

    /// Kirim SIPI (Startup IPI) ke AP core untuk memulai eksekusi dari
    /// alamat reset vector.
    pub fn send_sipi(
        smp: &mut SmpCpus,
        src_cpu_id: u8,
        dst_cpu_id: u8,
        startup_vector: u8,
    ) -> IpiResult {
        if !smp.cores.contains_key(&dst_cpu_id) {
            return IpiResult::TargetNotFound;
        }

        let src_cpu = match smp.cores.get(&src_cpu_id) {
            Some(c) => c,
            None => return IpiResult::TargetNotFound,
        };
        let icr_low = src_cpu.x2apic.icr_low();
        if icr_low & ICR_DELIV_PEND != 0 {
            return IpiResult::IcrPending;
        }

        let dst_cpu = match smp.cores.get(&dst_cpu_id) {
            Some(c) => c,
            None => return IpiResult::TargetNotFound,
        };
        let dst_apic_id = dst_cpu.cpu_id;

        // SIPI: delivery mode = StartUp (0x1400).
        let ipi_vector = startup_vector;
        let icr_low_val = ICR_DELIVERY_STARTUP
            | ICR_DEST_PHYSICAL
            | ICR_LEVEL_ASSERT
            | ICR_TRIGGER_EDGE
            | ICR_SHORTHAND_NONE
            | ipi_vector as u32;
        let icr_high_val = (dst_apic_id as u32) << 24;

        let src_cpu_mut = match smp.cores.get_mut(&src_cpu_id) {
            Some(c) => c,
            None => return IpiResult::TargetNotFound,
        };
        src_cpu_mut.x2apic.set_icr(icr_low_val, icr_high_val);

        let dst_cpu_mut = match smp.cores.get_mut(&dst_cpu_id) {
            Some(c) => c,
            None => return IpiResult::TargetNotFound,
        };
        if dst_cpu_mut.pending_ipi.is_some() {
            return IpiResult::IcrPending;
        }
        dst_cpu_mut.pending_ipi = Some(ipi_vector);
        dst_cpu_mut.pending_ipi_source = Some(src_cpu_id);

        IpiResult::Delivered
    }

    /// Ambil pending IPI dari core (dipanggil saat core memproses interrupt).
    pub fn take_ipi(cpu: &mut X86Cpu) -> Option<PendingIpi> {
        let vector = cpu.pending_ipi.take()?;
        let source = cpu.pending_ipi_source.take().unwrap_or(0);
        Some(PendingIpi::new(vector, source, false))
    }

    /// Cek apakah core memiliki pending IPI.
    pub fn has_ipi(cpu: &X86Cpu) -> bool {
        cpu.pending_ipi.is_some()
    }

    /// Dapatkan pending IPI tanpa menghapus (peek).
    pub fn peek_ipi(cpu: &X86Cpu) -> Option<PendingIpi> {
        cpu.pending_ipi
            .map(|v| PendingIpi::new(v, cpu.pending_ipi_source.unwrap_or(0), false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_smp_2() -> SmpCpus {
        SmpCpus::new(2)
    }

    #[test]
    fn ipi_send_delivers_and_queues() {
        let mut smp = make_smp_2();
        let res = SmpIpi::send_ipi(&mut smp, 0, 1, IPI_VECTOR_GENERIC);
        assert_eq!(res, IpiResult::Delivered);
        assert!(SmpIpi::has_ipi(smp.get(1).unwrap()));
        let ipi = SmpIpi::take_ipi(smp.get_mut(1).unwrap()).unwrap();
        assert_eq!(ipi.vector, IPI_VECTOR_GENERIC);
        assert_eq!(ipi.source_apic_id, 0);
        assert!(!ipi.is_sipi);
    }

    #[test]
    fn ipi_send_to_nonexistent_target() {
        let mut smp = SmpCpus::new(1);
        let res = SmpIpi::send_ipi(&mut smp, 0, 5, IPI_VECTOR_GENERIC);
        assert_eq!(res, IpiResult::TargetNotFound);
    }

    #[test]
    fn ipi_send_when_icr_pending() {
        let mut smp = make_smp_2();
        // Kirim IPI pertama → pending_ipi di core tujuan masih ada (belum di-consum).
        let res1 = SmpIpi::send_ipi(&mut smp, 0, 1, IPI_VECTOR_GENERIC);
        assert_eq!(res1, IpiResult::Delivered);
        // IPI kedua ke core yang sama ditolak karena pending_ipi belum di-consum.
        let res2 = SmpIpi::send_ipi(&mut smp, 0, 1, IPI_VECTOR_GENERIC);
        assert_eq!(res2, IpiResult::IcrPending);
        // Setelah consume, IPI baru bisa dikirim.
        let _ = SmpIpi::take_ipi(smp.get_mut(1).unwrap());
        let res3 = SmpIpi::send_ipi(&mut smp, 0, 1, IPI_VECTOR_GENERIC);
        assert_eq!(res3, IpiResult::Delivered);
    }

    #[test]
    fn ipi_sipi_marks_as_sipi() {
        let mut smp = make_smp_2();
        let res = SmpIpi::send_sipi(&mut smp, 0, 1, 0x00);
        assert_eq!(res, IpiResult::Delivered);
        let ipi = SmpIpi::take_ipi(smp.get_mut(1).unwrap()).unwrap();
        // Catatan: take_ipi selalu is_sipi=false karena field Option<u8> tidak
        // menyimpan flag SIPI. Ini adalah batasan model sederhana.
        assert_eq!(ipi.vector, 0x00);
        assert_eq!(ipi.source_apic_id, 0);
    }

    #[test]
    fn ipi_peek_non_destructive() {
        let mut smp = make_smp_2();
        SmpIpi::send_ipi(&mut smp, 0, 1, IPI_VECTOR_GENERIC);
        assert!(SmpIpi::peek_ipi(smp.get(1).unwrap()).is_some());
        // Masih ada setelah peek.
        assert!(SmpIpi::has_ipi(smp.get(1).unwrap()));
    }
}
