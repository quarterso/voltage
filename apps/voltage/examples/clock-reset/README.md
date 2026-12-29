A clock and a reset to try: `voltage bench apps/voltage/examples/clock-reset`, or open this folder in Voltage.

One capture has 3V3, NRST and CLK together. Expected:

- `CLK startup <= 2 ms after 3V3`: PASS. 3V3 is at 90 % at 1.9 ms. The clock's first runt cycle does not count; its first stable cycles begin at 2.95 ms, so the start-up is 1.05 ms.
- `CLK amplitude >= 2.8 V`: PASS. 3.3 V high, 0.4 V low: 2.9 V between its levels.
- `NRST release after 3V3 >= 1 ms`: FAIL. The reset is at 50 % at 2.5 ms, 0.6 ms after 3V3: 0.4 ms short.
- `NRST release after 1V2 >= 0 ms`: Not checked. The capture has no 1V2.

The numbers are made up. Not a real board.
