// F39 — fork/join (konkurrensi branch) di Mivon HDL.
// `fork { ... } { ... } join / join_any / join_none`
// Jalankan:
//   mivon mgen examples/mv/forkjoin.mv
//   mivon sim  examples/mv/forkjoin.sv --top tb_fj -T 100

module tb_fj {
    sig a : logic[7:0]
    sig b : logic[7:0]
    sig order : logic[7:0]

    initial {
        order = 0
        // join — tunggu SEMUA branch selesai
        $display("FJ_ANY   a=%0d b=%0d", a, b)
        #20
        $1inish
    }

    // join_none — lanjut segera; branch jalan di background
    initial {
        fork {
            #10
            b = 22
        } join_none
        $display("FJ_NONE0 a=%0d b=%0d", a, b)
        #15
        $display("FJ_NONE1 a=%0d b=%0d", a, b)
        $finish
    }
}
