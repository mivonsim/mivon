//! Pass `WidthOpt` — bit-width optimization (SYNTHESIS.md §7).
//!
//! Menurunkan lebar node kombinasi ketika bit atas tidak pernah digunakan
//! oleh konsumen (contoh: `assign y[3:0] = a[7:0] + b[7:0];` di mana `y`
//! hanya 4-bit → adder 8-bit dapat disusutkan jadi 4-bit).
//!
//! Alur:
//! 1. Inisialisasi `required_width[v]` = lebar alami (natural width).
//! 2. Output port + register Q = lebar penuh (observable external).
//! 3. Propagasi mundur (worklist fixed-point): dari required output width
//!    tiap node → required width tiap input (tergantung jenis node).
//! 4. Truncate node jika natural width > required width.
//!
//! Hanya menyusutkan (tidak memperlebar); aman karena required width
//! dihitung dari konsumen yang sebenarnya membutuhkan bit.

use mivon_sir::{SirModule, SirNodeKind};

use crate::opt::node_alive;
use crate::pass::{SynthContext, SynthPass};

/// Pass: bit-width optimization.
pub struct WidthOpt;

impl SynthPass for WidthOpt {
    fn name(&self) -> &'static str {
        "width_opt"
    }

    fn run(&mut self, ctx: &mut SynthContext) -> Result<usize, mivon_core::error::SimError> {
        let m = &ctx.module;
        let n_values = m.values.len();
        let n_nodes = m.nodes.len();

        // required_width[v] = lebar minimum yang dibutuhkan nilai v.
        let mut req_width: Vec<usize> = (0..n_values).map(|v| m.value_width(v)).collect();

        // Output port observable → lebar port membatasi (bisa mengecilkan
        // required width dari natural width).
        for p in &m.outputs {
            let w = p.width;
            if w < req_width[p.value] {
                req_width[p.value] = w;
            }
        }
        // Register Q observable → lebar penuh (natural width = register width,
        // jadi min tidak mengubah, dipertahankan untuk klarifikasi).
        for r in &m.registers {
            let w = r.width;
            if w < req_width[r.q] {
                req_width[r.q] = w;
            }
        }

        // Consumer list: value → daftar node yang memakainya sebagai input.
        let mut consumers: Vec<Vec<usize>> = vec![vec![]; n_values];
        for (nid, node) in m.nodes.iter().enumerate() {
            for &inp in &node.inputs {
                consumers[inp].push(nid);
            }
        }

        // Worklist fixed-point.
        let mut worklist: Vec<usize> = (0..n_values).collect();
        let mut in_list: Vec<bool> = vec![true; n_values];

        while let Some(vid) = worklist.pop() {
            in_list[vid] = false;
            let cur = req_width[vid];

            for &nid in &consumers[vid] {
                let node = &m.nodes[nid];
                let out_rw = req_width[node.output];
                if out_rw == 0 {
                    continue;
                }
                let pos = match node.inputs.iter().position(|&i| i == vid) {
                    Some(p) => p,
                    None => continue,
                };
                let need = required_input_width(node, pos, out_rw, m);
                if need < cur {
                    req_width[vid] = need;
                    if !in_list[vid] {
                        worklist.push(vid);
                        in_list[vid] = true;
                    }
                }
            }
        }

        // Truncate node jika natural width > required width.
        // Kumpulkan dulu (hindari borrow conflict antara baca node dan tulis
        // ctx.module.nodes).
        let to_truncate: Vec<usize> = (0..n_nodes)
            .filter(|&nid| {
                if !node_alive(m, nid) {
                    return false;
                }
                let node = &m.nodes[nid];
                let rw = req_width[node.output];
                node.width > rw && rw > 0
            })
            .collect();
        let mut changed = 0usize;
        for nid in to_truncate {
            let rw = req_width[ctx.module.nodes[nid].output];
            // Untuk Slice, sesuaikan msb agar konsisten dengan lebar baru:
            // slice(msb, lsb) width=msb-lsb+1 → truncate ke rw berarti
            // new_msb = lsb + rw - 1 (output bit 0..rw-1 = input bit lsb..lsb+rw-1).
            let new_msb = if let SirNodeKind::Slice { msb: _, lsb } = ctx.module.nodes[nid].kind {
                Some(lsb + rw - 1)
            } else {
                None
            };
            let node = &mut ctx.module.nodes[nid];
            if let Some(msb_val) = new_msb {
                if let SirNodeKind::Slice { ref mut msb, .. } = node.kind {
                    *msb = msb_val;
                }
            }
            node.width = rw;
            changed += 1;
        }
        Ok(changed)
    }
}

/// Required input width for input at position `pos` given output required width.
fn required_input_width(
    node: &mivon_sir::SirNode,
    pos: usize,
    out_rw: usize,
    m: &SirModule,
) -> usize {
    match node.kind {
        // Boolean: input butuh lebar sama dengan output.
        SirNodeKind::And | SirNodeKind::Or | SirNodeKind::Xor => out_rw,
        SirNodeKind::Not => out_rw,
        // Aritmetika: input butuh lebar output.
        SirNodeKind::Add | SirNodeKind::Sub | SirNodeKind::Mul => out_rw,
        // Div/Mod: input butuh lebar alami (tidak aman mengecilkan).
        SirNodeKind::Div | SirNodeKind::Mod => m.value_width(node.inputs[pos]),
        // Shl: data input butuh lebar output. Shift amount: cukup untuk
        // merepresentasikan 0..width-1.
        SirNodeKind::Shl => {
            if pos == 0 {
                out_rw
            } else {
                shift_amount_width(m.value_width(node.inputs[0]))
            }
        }
        // Shr/Sar: sign extension / variabel shift → butuh lebar alami.
        SirNodeKind::Shr | SirNodeKind::Sar => m.value_width(node.inputs[pos]),
        // Perbandingan: input butuh lebar alami (banding semua bit).
        SirNodeKind::Eq
        | SirNodeKind::Ne
        | SirNodeKind::Lt
        | SirNodeKind::Le
        | SirNodeKind::Gt
        | SirNodeKind::Ge => m.value_width(node.inputs[pos]),
        // Reduksi: semua bit input digunakan.
        SirNodeKind::ReduceAnd | SirNodeKind::ReduceOr | SirNodeKind::ReduceXor => {
            m.value_width(node.inputs[pos])
        }
        // Concat: setiap input butuh lebar alami-nya.
        SirNodeKind::Concat => m.value_width(node.inputs[pos]),
        // Slice: input butuh `lsb + out_rw` bits (output bit k = input bit
        // lsb+k, untuk k in 0..out_rw).
        SirNodeKind::Slice { msb: _, lsb } => {
            let base_w = m.value_width(node.inputs[pos]);
            lsb.checked_add(out_rw).unwrap_or(base_w).min(base_w)
        }
        // Buffer: input butuh lebar output.
        SirNodeKind::Buffer => out_rw,
        // TriState: lebar alami.
        SirNodeKind::TriState => m.value_width(node.inputs[pos]),
        // Mux: sel butuh 1 bit, t/f butuh lebar output.
        SirNodeKind::Mux => {
            if pos == 0 {
                1
            } else {
                out_rw
            }
        }
    }
}

/// Lebar butuh shift amount untuk merepresentasikan 0..width-1.
fn shift_amount_width(data_width: usize) -> usize {
    if data_width <= 1 {
        return 1;
    }
    let mut need = 1usize;
    while (1usize << need) < data_width {
        need += 1;
    }
    need
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pass::SynthPipeline;
    use mivon_core::intern::Symbol;
    use mivon_core::LogicVec;
    use mivon_sir::{PortDir, SirModule, SirNodeKind, SirPort, SirRegister, SirValue};

    fn run_one(m: &mut SirModule, changed: usize) {
        let mut p = SynthPipeline::new();
        p.add(WidthOpt);
        let taken = std::mem::replace(m, SirModule::new(Symbol::intern("tmp")));
        let (m2, results) = p.run(taken).unwrap();
        *m = m2;
        assert_eq!(results[0].changed, changed, "changed count");
    }

    #[test]
    fn adder_truncated_when_output_narrow() {
        // add(a[7:0], b[7:0]) → y[3:0] hanya butuh 4-bit → adder 8-bit
        // disusutkan jadi 4-bit.
        let mut m = SirModule::new(Symbol::intern("top"));
        let a = m.add_value(SirValue::Const(LogicVec::from_u64(0xFF, 8))); // vid 0
        let b = m.add_value(SirValue::Const(LogicVec::from_u64(0xFF, 8))); // vid 1
        let nid = m.add_node(SirNodeKind::Add, vec![a, b], 8);
        let node_out = m.nodes[nid].output; // = 2
        m.add_value(SirValue::Node(nid)); // vid 2 = Node(0)

        // Output port width 4, driven by node output (vid 2).
        m.outputs.push(SirPort {
            name: Symbol::intern("y"),
            dir: PortDir::Output,
            width: 4,
            value: node_out,
        });
        // values[node_out] already = Node(nid) from add_value above.

        run_one(&mut m, 1);
        assert_eq!(
            m.nodes[nid].width, 4,
            "adder 8-bit harus disusutkan jadi 4-bit karena output hanya 4-bit"
        );
    }

    #[test]
    fn register_width_preserved() {
        // Register Q width 8 tidak boleh disusutkan (observable).
        let mut m = SirModule::new(Symbol::intern("top"));
        let clk = m.add_value(SirValue::Const(LogicVec::from_u64(0, 1))); // vid 0
        let d = m.add_value(SirValue::Const(LogicVec::from_u64(0, 8))); // vid 1
        let q = m.add_value(SirValue::Reg(0)); // vid 2
        m.registers.push(SirRegister {
            name: Symbol::intern("r"),
            d,
            q,
            clock: clk,
            reset: None,
            enable: None,
            width: 8,
        });
        // Node: Not(d) → feeds register D.
        let nid = m.add_node(SirNodeKind::Not, vec![d], 8);
        let _node_out = m.nodes[nid].output; // = 3
        m.add_value(SirValue::Node(nid)); // vid 3 = Node(0)
                                          // d (vid 1) = Not(d) output → replace d value with node output.
        m.values[d] = SirValue::Node(nid); // values[1] = Node(0)

        run_one(&mut m, 0);
        assert_eq!(
            m.nodes[nid].width, 8,
            "node yang feeding register D harus lebar penuh (8)"
        );
    }

    #[test]
    fn slice_truncates_input() {
        // slice(x[7:0], msb=5, lsb=2) → output 4-bit (bits 5..2).
        // Output port butuh 2-bit → slice output disusutkan jadi 2-bit,
        // input butuh lsb+2 = 4 bits (bits 2..3).
        let mut m = SirModule::new(Symbol::intern("top"));
        let x = m.add_value(SirValue::Const(LogicVec::from_u64(0xFF, 8))); // vid 0
        let nid = m.add_node(SirNodeKind::Slice { msb: 5, lsb: 2 }, vec![x], 4);
        let node_out = m.nodes[nid].output; // = 2
        m.add_value(SirValue::Node(nid)); // vid 2 = Node(0)

        // Output port 2-bit driven by slice output.
        m.outputs.push(SirPort {
            name: Symbol::intern("y"),
            dir: PortDir::Output,
            width: 2,
            value: node_out,
        });

        run_one(&mut m, 1);
        // Node output width disusutkan dari 4 jadi 2.
        assert_eq!(
            m.nodes[nid].width, 2,
            "slice output width harus disusutkan jadi 2-bit"
        );
        // msb disesuaikan: lsb=2, rw=2 → msb = 2+2-1 = 3.
        match m.nodes[nid].kind {
            SirNodeKind::Slice { msb, lsb } => {
                assert_eq!(msb, 3, "slice msb harus disesuaikan jadi 3");
                assert_eq!(lsb, 2, "slice lsb tetap 2");
            }
            _ => panic!("harus tetap Slice"),
        }
    }

    #[test]
    fn width_opt_idempotent() {
        // Menjalankan dua kali tidak boleh mengubah hasil kedua.
        let mut m = SirModule::new(Symbol::intern("top"));
        let a = m.add_value(SirValue::Const(LogicVec::from_u64(0xFF, 8)));
        let b = m.add_value(SirValue::Const(LogicVec::from_u64(0xFF, 8)));
        let nid = m.add_node(SirNodeKind::Add, vec![a, b], 8);
        let node_out = m.nodes[nid].output;
        m.add_value(SirValue::Node(nid));
        m.outputs.push(SirPort {
            name: Symbol::intern("y"),
            dir: PortDir::Output,
            width: 4,
            value: node_out,
        });

        run_one(&mut m, 1);
        run_one(&mut m, 0); // Kedua kali: tidak ada perubahan
    }
}
