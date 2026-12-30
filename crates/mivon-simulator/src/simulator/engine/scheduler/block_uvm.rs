use super::*;

impl SimulationEngine {
    /// F18: apakah queue item sequencer (untuk objek `this` saat ini) kosong?
    /// Dipakai `get_next_item` blocking: driver -> sequencer (via sequencer_id),
    /// atau sequencer langsung. Selain itu dianggap tidak kosong (bukan UVM
    /// sequencer — biarkan dispatch normal yang menangani).
    pub(crate) fn uvm_queue_empty(&self, obj_id: ObjId) -> bool {
        // Driver: cari sequencer yang terhubung.
        if let Some(dd) = self.uvm_driver_data.get(&obj_id) {
            if let Some(seqr_id) = dd.sequencer_id {
                if let Some(sd) = self.uvm_sequencer_data.get(&seqr_id) {
                    return sd.item_queue.is_empty();
                }
            }
            // Driver tanpa sequencer terhubung → belum ada item → block.
            return true;
        }
        // Sequencer langsung (`seqr.get_next_item(...)`).
        if let Some(sd) = self.uvm_sequencer_data.get(&obj_id) {
            return sd.item_queue.is_empty();
        }
        false
    }
}
