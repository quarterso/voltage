Files of a network analyser to try. All numbers are made up. No real part was measured.

`voltage rf apps/voltage/examples/rf/lna-measured.s2p --against apps/voltage/examples/rf/lna-simulated.s2p --mask apps/voltage/examples/rf/lna.txt --to lna.html`

An amplifier. In its band everything passes, and it still FAILS:

- `S11 <= -10 dB 2.4..2.5 GHz`: PASS. The worst point is -16.77 dB at 2.4 GHz.
- `S21 within 0.5 dB 2..3 GHz`: PASS. The measured and the simulated file are at most 0.12 dB apart.
- `mu > 1 all`: FAIL. The lowest mu is 0.842 at 3.1 GHz, outside its band: with the wrong load it can oscillate there.

`voltage rf apps/voltage/examples/rf/low-pass.s2p --mask apps/voltage/examples/rf/low-pass.txt`

A low-pass filter. Both bands PASS: 0.483 dB are lost at 700 MHz, and 28.63 dB at 3 GHz.

`voltage rf apps/voltage/examples/rf/oscillator.csv --mask apps/voltage/examples/rf/oscillator.txt`

Phase noise of a 100 MHz oscillator with two spurs. All PASS: the rms jitter from 12 kHz to 20 MHz is 228 fs, with the spur at 1 MHz in it.
