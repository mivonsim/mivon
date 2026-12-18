# 8. Constraint .mcs & Timing Engine

## 8.1 .mcs — Mivon Constraint Specification

```text
clock clk {
    period = 10ns;
}
input_delay 2ns;
output_delay 2ns;
max_fanout 32;

false_path {
    from = rst;
}
multicycle_path 2 {
    from = reg_a;
    to = reg_b;
}
```

Pipeline: `.mcs` → Constraint IR → Timing Engine. (Sebelumnya bernama `.mdc` di draf v0.1; format `.mcs` diadopsi agar selaras dengan spesifikasi.)

## 8.2 Timing Engine

1. **Timing graph** — node = pin sel; edge = pin-delay + wire delay (route).
2. **Forward** — *arrival time* dari input port + FF clock-to-Q (rise/fall terpisah).
3. **Backward** — *required time* dari output port + FF setup/hold.
4. **Slack = required − arrival**; **WNS** & **TNS** (terminologi Vivado).
5. **Critical path** — segmen terpanjang:

```text
Critical Path:  clk → FF1 → ADD → MUX → NAND → FF2
delay = 8.7 ns   constraint = 10 ns   slack = +1.3 ns   (MEET)
delay = 12.4 ns                                           → TIMING VIOLATION
```
