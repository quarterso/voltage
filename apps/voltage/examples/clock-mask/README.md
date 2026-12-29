A clock in every cycle, and under a mask, to try: `voltage bench apps/voltage/examples/clock-mask`, or open this folder in Voltage.

One capture has CLK and CLK90, 50 cycles of each. Expected:

- `CLK period worst cycle 98..102 ns` and `CLK period std dev <= 1 ns`: PASS. The periods lie from 99.3 ns to 100.8 ns, with a standard deviation of 0.57 ns.
- `CLK positive width 48..52 ns`: PASS. Every pulse is 50 ns long.
- `CLK overshoot <= 10 %`: PASS, about 5 %.
- `CLK90 overshoot <= 10 %`: FAIL, about 17 %.
- `phase from CLK to CLK90 80..100 deg`: PASS, between 87 and 89 degrees.
- `CLK mask clock.mask >= 40 cycles`: PASS. No cycle touches one of the three zones of `clock.mask`.

The numbers are made up. Not a real board.
