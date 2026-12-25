# 5. Package — Mivon HDL

```mv
package counter_pkg {
    type Addr = logic[15:0]
    packed struct Packet { ... }
    enum State { ... }
    const VERSION = 32'h20260808

    func clog2(x : int) -> int {
        var r : int = 0
        var n : int = x - 1
        while (n > 0) {
            r = r + 1
            n = n >> 1
        }
        return r
    }

    task send(data : logic[7:0], out ok : bit) {
        #10
        ok = 1
    }
}
```
```

Emisi — **konstanta package ditulis lebih dulu, baru typedef**, karena dalam SV
deklarasi harus tampil sebelum dipakai (LRM 1800 §5.6/§8.2). Lebar enum sering
merujuk konstanta package (`const W = 4` + `enum(W) Dyn`); urutan tulis
`.mv` tidak menjamin const lebih dulu, jadi emitter yang menaruhnya setelah
typedef akan menghasilkan forward reference yang ditolak tool EDA:

```systemverilog
package counter_pkg;
    localparam logic [31:0] VERSION = 32'h20260808;
    typedef logic [15:0] Addr;
    typedef struct packed { ... } Packet;
    typedef enum logic [1:0] { ... } State;
endpackage
```

Penggunaan dari module `.mv`:

```mv
module counter {
    use counter_pkg::*
    ...
}
```

Emisi: `import counter_pkg::*;` di **scope file** — tepat setelah
`` `include "...svh" `` dan **sebelum** deklarasi module.

```systemverilog
`include "counter.svh"
import counter_pkg::*;

module counter (
    output counter_pkg::Packet packet,   // atau `Packet` — keduanya resolve
    ...
);
```

Alasan: nama di ANSI port list di-resolve di enclosing scope, sehingga
`import` yang diletakkan di body module **tidak** membuat tipe package
terlihat di sana. LRM 1800 §23.2.1.2 + §26.3. Bentuk `import` di body module
menghasilkan SV yang ditolak iverilog (`syntax error`) maupun verilator
(`Cannot find file containing interface: 'Packet'`).

Sifat import file-scope sedikit lebih luas daripada `use` per-module, tapi
aman: checker sudah menolak (E2005) kode yang merujuk tipe/package tanpa
`use`, jadi tidak ada kode valid yang bisa "bocor" lewat pelebaran ini.

## Fungsi & Task Level Package

Package boleh mendeklarasikan `func` dan `task` di dalam badannya. Mereka
di-emit ke `.svh` di dalam `package ... endpackage`, setelah typedef dan
sebelum `endpackage`. Fungsi/package task dipanggil dengan cara yang sama
seperti fungsi/file-level task, dan terlihat di module yang menggunakan
`use pkg::*`:

```mv
package utils_pkg {
    func clog2(x : int) -> int {
        var r : int = 0
        var n : int = x - 1
        while (n > 0) {
            r = r + 1
            n = n >> 1
        }
        return r
    }
}

module m {
    use utils_pkg::*
    out y : logic[7:0]
    comb {
        y = clog2(8)   // clog2 terlihat via `use utils_pkg::*`
    }
}
```

Emisi `.svh`:

```systemverilog
package utils_pkg;
    function int clog2(input int x);
        int r = 0;
        int n = x - 1;
        while (n > 0) begin
            r = r + 1;
            n = n >> 1;
        end
        return r;
    endfunction
endpackage
```

Emisi `.sv` (module yang memakai):

```systemverilog
`include "m.svh"
import utils_pkg::*;

module m (
    output logic [7:0] y
);
    always_comb begin
        y = clog2(8);
    end
endmodule
```

Aturan:
- Duplikasi nama func/task dalam satu package → E2007 (berposisi).
- `use pkg::*` membuat func/task package terlihat di scope module (lihat
  check E2001 untuk fungsi tak dikenal).
- Func/package task di-emit ke `.svh` (bukan `.sv`), bersama typedef/const
  package.

## `use` di Dalam Package

Package dapat mengimpor func/task dari package lain via `use` di dalam badan
package itu sendiri. Ini memungkinkan package B untuk menggunakan func/task
yang didefinisikan di package A:

```mv
package base_pkg {
    func clog2(x : int) -> int {
        var r : int = 0
        var n : int = x - 1
        while (n > 0) {
            r = r + 1
            n = n >> 1
        }
        return r
    }
}

package user_pkg {
    use base_pkg::*

    func use_it(x : int) -> int {
        return clog2(x)   // clog2 diimpor dari base_pkg
    }
}
```

Atau impor item tertentu:

```mv
package user_pkg {
    use base_pkg::clog2
    func use_it(x : int) -> int {
        return clog2(x)
    }
}
```

Emisi `.svh` — `import` ditempatkan di awal body package (LRM 1800 §26.3):

```systemverilog
package user_pkg;
    import base_pkg::*;

    function int use_it(input int x);
        return clog2(x);
    endfunction
endpackage
```

Aturan:
- `use pkg::*` mengimpor semua func dan task dari package target.
- `use pkg::item` mengimpor satu func atau task tertentu.
- Package target harus dikenal (E2001 jika tidak ditemukan).
- Item yang diimpor harus ada di package target (E2001 jika tidak ditemukan).
- `use` di dalam package hanya bisa mengimpor func/task (bukan typedef/const —
  itu diakses via `pkg::Nama` atau `use pkg::*` di module yang meng-`use` package tersebut).

## Circular Package Use

Package tidak boleh saling mengimpor secara siklus (circular use). Contoh yang
**ditolak** (E2001):

```mv
package pkg_a {
    use pkg_b::*   // pkg_a mengimpor pkg_b
    func fa(x : int) -> int { return x + 1 }
}
package pkg_b {
    use pkg_a::*   // pkg_b mengimpor pkg_a → SUSPEK CIRCULAR
    func fb(x : int) -> int { return x + 1 }
}
```

Siklus indirekt juga terdeteksi:

```mv
package pkg_a { use pkg_b::* ... }
package pkg_b { use pkg_c::* ... }
package pkg_c { use pkg_a::* ... }  // A→B→C→A: circular
```

Hal ini dicek oleh type-check sebelum emisi, sehingga SV yang dihasilkan tidak
akan pernah mengandung `import` siklus yang dapat merusak simulator EDA.

## Konteks gabungan (F9 / multi-file)

`mgen` dan `run` men-transpile SEMUA file `.mv` sekaligus dengan **konteks
gabungan** — tipe/package/konstanta dari satu file terlihat oleh file lain.
`types.mv` mendefinisikan `Addr`, `counter.mv` memakainya via
`use types_pkg::*`: keduanya lolos type-check & bisa disimulasikan bersama
(`mivon types.mv counter.mv --top counter`).

Duplikat package/tipe-level-file/class **lintas-file** → E2007 (error di level
`.mv`, bukan di SV hasil generate). Untuk scan **direktori**, konteks gabungan
dibatasi **per direktori**: dua subdirektori yang sama-sama mendefinisikan
`Word16` tetap independen (keduanya sah), sedangkan file satu direktori tetap
saling melihat.
