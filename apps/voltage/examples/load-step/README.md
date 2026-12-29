A load step to try: `voltage bench apps/voltage/examples/load-step`, or open this folder in Voltage.

One capture has 3V3 and its load current I(3V3). The current goes from 0.1 A to 0.5 A at 1.01 ms (the middle of its edge). 3V3 drops from 3.3 V to 3.22 V and comes back. The row says where the step was found: from I(3V3). Expected:

- `3V3 dip <= 100 mV`: PASS. The lowest point after the step is 3.22 V, so the dip is 80 mV: 20 mV to spare.
- `3V3 recover <= 300 us`: FAIL. The band is 1 % of 3.3 V (33 mV). 3V3 is back inside it 383.75 us after the step: 83.75 us over.
- `3V3 recover <= 385 us`: Not checked. 383.75 us is closer to 385 us than the 10 us between two samples, so Voltage does not call it.

The numbers are made up. Not a real board.
