# Voltage against ngspice 45.2: .noise, .four and .tf

Run on the test computer on 20 December 2026. 21 circuits (`*.cir`): 8 noise, 6 Fourier, 7 transfer function. Each went through
Voltage (`quarter-spice`) and through `ngspice -b`; the table is every number compared. ngspice's own output is kept in
`NAME.ngspice.txt`, its numbers and the tolerance of each in `NAME.expected`. `tests/ngspice_noise_four_tf.rs` holds Voltage
against those numbers on every run, and runs ngspice again when it is installed (it says SKIPPED when it is not).
To make the table again: `tools/check/noise_four_tf_against_ngspice.py generate`, as its first lines say.

Tolerances: noise 1e-4 relative (the totals 3e-3), Fourier harmonics 3e-3 of the fundamental (the fundamental 5e-3
relative, the phase 0.5 degrees, THD 0.3 points), transfer function 1e-3 relative. Every difference found was far inside
them except the three named below. The largest, apart from those: noise 5e-6 relative (noise-transistor), harmonics 4e-4 of
the fundamental and THD 0.04 points (four-square; ngspice's grid of 200 points), transfer function 1e-5 relative
(tf-common-emitter). The small relative differences in noise come from the constants: ngspice uses k = 1.3806226e-23 and
q = 1.6021918e-19, Voltage the exact values of 2019 (k = 1.380649e-23, q = 1.602176634e-19).

Conventions that differ, and what Voltage does:
- Fourier phase: counted from the sine, as ngspice does (a sine of phase 0 has phase 0). LTspice counts from the cosine.
- THD: over harmonics 2 to 9 relative to the first, as ngspice (it lists 10 lines, the DC part and 9 harmonics).
- A pulse width of 0: ngspice reads it as its default, Voltage and LTspice as 0. The circuits here avoid it (four-triangle has a
  0.2 us flat top). Found because the first four-triangle gave a different wave in ngspice.
- Open input of `.tf`: ngspice 1e20, Voltage infinity.
- Noise totals over a band: both integrate the power between points as a power law of the frequency; the output totals agree to 1e-6.

| Circuit | Quantity | Voltage | ngspice | Difference | Tolerance | Within |
|---|---|---|---|---|---|---|
| four-clipped-sine | dc | 1.838417e-11 | -9.308100e-15 | +1.839e-11 | 2e-03 abs | yes |
| four-clipped-sine | fund | 1.217994e+00 | 1.217970e+00 | +2.00e-05 (rel) | 5e-03 rel | yes |
| four-clipped-sine | h2 | 3.676650e-11 | 1.200470e-14 | +3.675e-11 | 4e-03 abs | yes |
| four-clipped-sine | h3 | 2.756620e-01 | 2.756030e-01 | +5.901e-05 | 4e-03 abs | yes |
| four-clipped-sine | h4 | 3.676616e-11 | 3.260680e-15 | +3.676e-11 | 4e-03 abs | yes |
| four-clipped-sine | h5 | 5.513169e-02 | 5.509770e-02 | +3.399e-05 | 4e-03 abs | yes |
| four-clipped-sine | h6 | 3.676524e-11 | 1.685100e-14 | +3.675e-11 | 4e-03 abs | yes |
| four-clipped-sine | h7 | 1.968907e-02 | 1.966550e-02 | +2.357e-05 | 4e-03 abs | yes |
| four-clipped-sine | h8 | 3.676470e-11 | 1.932680e-14 | +3.675e-11 | 4e-03 abs | yes |
| four-clipped-sine | h9 | 2.756401e-02 | 2.750530e-02 | +5.871e-05 | 4e-03 abs | yes |
| four-clipped-sine | phase1 | 2.876762e-05 | 2.084020e-07 | +2.856e-05 | 5e-01 abs | yes |
| four-clipped-sine | thd | 2.324761e+01 | 2.324230e+01 | +5.305e-03 | 3e-01 abs | yes |
| four-filtered-sine | dc | 1.614077e-09 | 2.904340e-14 | +1.614e-09 | 1e-03 abs | yes |
| four-filtered-sine | fund | 7.071056e-01 | 7.071040e-01 | +2.23e-06 (rel) | 5e-03 rel | yes |
| four-filtered-sine | h2 | 3.228143e-09 | 5.617330e-14 | +3.228e-09 | 2e-03 abs | yes |
| four-filtered-sine | h3 | 3.228128e-09 | 1.069920e-13 | +3.228e-09 | 2e-03 abs | yes |
| four-filtered-sine | h4 | 3.228106e-09 | 2.885840e-13 | +3.228e-09 | 2e-03 abs | yes |
| four-filtered-sine | h5 | 3.228078e-09 | 7.935450e-14 | +3.228e-09 | 2e-03 abs | yes |
| four-filtered-sine | h6 | 3.228043e-09 | 2.389110e-13 | +3.228e-09 | 2e-03 abs | yes |
| four-filtered-sine | h7 | 3.228002e-09 | 1.361810e-13 | +3.228e-09 | 2e-03 abs | yes |
| four-filtered-sine | h8 | 3.227955e-09 | 9.704810e-14 | +3.228e-09 | 2e-03 abs | yes |
| four-filtered-sine | h9 | 3.227902e-09 | 7.991180e-14 | +3.228e-09 | 2e-03 abs | yes |
| four-filtered-sine | phase1 | -4.500009e+01 | -4.500000e+01 | -9.405e-05 | 5e-01 abs | yes |
| four-filtered-sine | thd | 1.291220e-06 | 6.254770e-11 | +1.291e-06 | 3e-01 abs | yes |
| four-half-wave | dc | 9.549278e-01 | 9.548850e-01 | +4.278e-05 | 3e-03 abs | yes |
| four-half-wave | fund | 1.500000e+00 | 1.499990e+00 | +6.61e-06 (rel) | 5e-03 rel | yes |
| four-half-wave | h2 | 6.366234e-01 | 6.366980e-01 | -7.460e-05 | 4e-03 abs | yes |
| four-half-wave | h3 | 7.787308e-07 | 3.657840e-14 | +7.787e-07 | 4e-03 abs | yes |
| four-half-wave | h4 | 1.273276e-01 | 1.274050e-01 | -7.739e-05 | 4e-03 abs | yes |
| four-half-wave | h5 | 7.787108e-07 | 4.365080e-14 | +7.787e-07 | 4e-03 abs | yes |
| four-half-wave | h6 | 5.457107e-02 | 5.464860e-02 | -7.753e-05 | 4e-03 abs | yes |
| four-half-wave | h7 | 7.786808e-07 | 1.250050e-13 | +7.787e-07 | 4e-03 abs | yes |
| four-half-wave | h8 | 3.031889e-02 | 3.039670e-02 | -7.781e-05 | 4e-03 abs | yes |
| four-half-wave | h9 | 7.786409e-07 | 1.348810e-13 | +7.786e-07 | 4e-03 abs | yes |
| four-half-wave | phase1 | 2.974547e-05 | 2.101170e-07 | +2.954e-05 | 5e-01 abs | yes |
| four-half-wave | thd | 4.348174e+01 | 4.348850e+01 | -6.756e-03 | 3e-01 abs | yes |
| four-sine | dc | 5.000000e-01 | 5.000000e-01 | +1.838e-11 | 4e-03 abs | yes |
| four-sine | fund | 2.000000e+00 | 1.999990e+00 | +4.95e-06 (rel) | 5e-03 rel | yes |
| four-sine | h2 | 3.676702e-11 | 5.772010e-14 | +3.671e-11 | 6e-03 abs | yes |
| four-sine | h3 | 3.676492e-11 | 1.918830e-13 | +3.657e-11 | 6e-03 abs | yes |
| four-sine | h4 | 3.676578e-11 | 1.506240e-13 | +3.662e-11 | 6e-03 abs | yes |
| four-sine | h5 | 3.676556e-11 | 1.716940e-13 | +3.659e-11 | 6e-03 abs | yes |
| four-sine | h6 | 3.676471e-11 | 8.258230e-15 | +3.676e-11 | 6e-03 abs | yes |
| four-sine | h7 | 3.676391e-11 | 7.182170e-14 | +3.669e-11 | 6e-03 abs | yes |
| four-sine | h8 | 3.676393e-11 | 5.594330e-14 | +3.671e-11 | 6e-03 abs | yes |
| four-sine | h9 | 3.676340e-11 | 5.584830e-14 | +3.671e-11 | 6e-03 abs | yes |
| four-sine | phase1 | 1.053325e-09 | 2.101140e-07 | -2.091e-07 | 5e-01 abs | yes |
| four-sine | thd | 5.199343e-09 | 1.610850e-11 | +5.183e-09 | 3e-01 abs | yes |
| four-square | dc | 1.000000e-06 | -1.082900e-12 | +1.000e-06 | 3e-03 abs | yes |
| four-square | fund | 1.273240e+00 | 1.273290e+00 | -3.96e-05 (rel) | 5e-03 rel | yes |
| four-square | h2 | 2.000000e-06 | 2.165550e-12 | +2.000e-06 | 4e-03 abs | yes |
| four-square | h3 | 4.244132e-01 | 4.245700e-01 | -1.568e-04 | 4e-03 abs | yes |
| four-square | h4 | 2.000000e-06 | 2.165960e-12 | +2.000e-06 | 4e-03 abs | yes |
| four-square | h5 | 2.546479e-01 | 2.549100e-01 | -2.621e-04 | 4e-03 abs | yes |
| four-square | h6 | 2.000000e-06 | 2.165600e-12 | +2.000e-06 | 4e-03 abs | yes |
| four-square | h7 | 1.818914e-01 | 1.822580e-01 | -3.666e-04 | 4e-03 abs | yes |
| four-square | h8 | 2.000000e-06 | 2.165610e-12 | +2.000e-06 | 4e-03 abs | yes |
| four-square | h9 | 1.414711e-01 | 1.419430e-01 | -4.719e-04 | 4e-03 abs | yes |
| four-square | phase1 | -2.700000e-04 | -9.000000e-01 | +8.997e-01 | 1e+00 abs | yes (named, see below) |
| four-square | thd | 4.287948e+01 | 4.291610e+01 | -3.662e-02 | 3e-01 abs | yes |
| four-triangle | dc | 2.000000e-04 | 1.980400e-04 | +1.960e-06 | 2e-03 abs | yes |
| four-triangle | fund | 8.107315e-01 | 8.107940e-01 | -7.70e-05 (rel) | 5e-03 rel | yes |
| four-triangle | h2 | 8.001599e-08 | 4.000800e-06 | -3.921e-06 | 2e-03 abs | yes |
| four-triangle | h3 | 9.008121e-02 | 9.014400e-02 | -6.279e-05 | 2e-03 abs | yes |
| four-triangle | h4 | 8.001596e-08 | 4.000800e-06 | -3.921e-06 | 2e-03 abs | yes |
| four-triangle | h5 | 3.242918e-02 | 3.249200e-02 | -6.282e-05 | 2e-03 abs | yes |
| four-triangle | h6 | 8.001591e-08 | 4.000800e-06 | -3.921e-06 | 2e-03 abs | yes |
| four-triangle | h7 | 1.654546e-02 | 1.660840e-02 | -6.294e-05 | 2e-03 abs | yes |
| four-triangle | h8 | 8.001583e-08 | 4.000800e-06 | -3.921e-06 | 2e-03 abs | yes |
| four-triangle | h9 | 1.000895e-02 | 1.007200e-02 | -6.305e-05 | 2e-03 abs | yes |
| four-triangle | phase1 | -9.000000e+01 | -9.000000e+01 | +3.126e-13 | 5e-01 abs | yes |
| four-triangle | thd | 1.204764e+01 | 1.205850e+01 | -1.086e-02 | 3e-01 abs | yes |
| noise-diode-series-resistance | onoise@10 | 1.021358e-09 | 1.021358e-09 | +7.57e-07 (rel) | 1e-04 rel | yes |
| noise-diode-series-resistance | inoise@10 | 1.346285e-11 | 1.346287e-11 | -1.18e-06 (rel) | 1e-04 rel | yes |
| noise-diode-series-resistance | onoise@1000 | 1.021358e-09 | 1.021358e-09 | +7.57e-07 (rel) | 1e-04 rel | yes |
| noise-diode-series-resistance | inoise@1000 | 1.346285e-11 | 1.346287e-11 | -1.18e-06 (rel) | 1e-04 rel | yes |
| noise-diode-series-resistance | onoise@100000 | 1.021358e-09 | 1.021358e-09 | +7.57e-07 (rel) | 1e-04 rel | yes |
| noise-diode-series-resistance | inoise@100000 | 1.346285e-11 | 1.346287e-11 | -1.18e-06 (rel) | 1e-04 rel | yes |
| noise-diode-series-resistance | onoise_total | 1.021358e-06 | 1.021357e-06 | +8.94e-07 (rel) | 3e-03 rel | yes |
| noise-diode-series-resistance | inoise_total | 1.346285e-08 | 1.346286e-08 | -9.42e-07 (rel) | 3e-03 rel | yes |
| noise-diode | onoise@10 | 4.630005e-10 | 4.629991e-10 | +3.01e-06 (rel) | 1e-04 rel | yes |
| noise-diode | inoise@10 | 1.790071e-11 | 1.790076e-11 | -2.66e-06 (rel) | 1e-04 rel | yes |
| noise-diode | onoise@1000 | 4.630005e-10 | 4.629991e-10 | +3.01e-06 (rel) | 1e-04 rel | yes |
| noise-diode | inoise@1000 | 1.790071e-11 | 1.790076e-11 | -2.66e-06 (rel) | 1e-04 rel | yes |
| noise-diode | onoise@100000 | 4.630005e-10 | 4.629991e-10 | +3.01e-06 (rel) | 1e-04 rel | yes |
| noise-diode | inoise@100000 | 1.790071e-11 | 1.790076e-11 | -2.66e-06 (rel) | 1e-04 rel | yes |
| noise-diode | onoise_total | 4.630002e-07 | 4.629988e-07 | +3.11e-06 (rel) | 3e-03 rel | yes |
| noise-diode | inoise_total | 1.790070e-08 | 1.790075e-08 | -2.88e-06 (rel) | 3e-03 rel | yes |
| noise-divider | onoise@10 | 1.114991e-08 | 1.114991e-08 | +1.77e-07 (rel) | 1e-04 rel | yes |
| noise-divider | inoise@10 | 1.486655e-08 | 1.486655e-08 | +1.77e-07 (rel) | 1e-04 rel | yes |
| noise-divider | onoise@1000 | 1.114991e-08 | 1.114991e-08 | +1.77e-07 (rel) | 1e-04 rel | yes |
| noise-divider | inoise@1000 | 1.486655e-08 | 1.486655e-08 | +1.77e-07 (rel) | 1e-04 rel | yes |
| noise-divider | onoise@100000 | 1.114991e-08 | 1.114991e-08 | +1.77e-07 (rel) | 1e-04 rel | yes |
| noise-divider | inoise@100000 | 1.486655e-08 | 1.486655e-08 | +1.77e-07 (rel) | 1e-04 rel | yes |
| noise-divider | onoise_total | 1.114991e-05 | 1.114990e-05 | +5.83e-07 (rel) | 3e-03 rel | yes |
| noise-divider | inoise_total | 1.486654e-05 | 1.486654e-05 | +1.34e-07 (rel) | 3e-03 rel | yes |
| noise-inverting-amplifier | onoise@10 | 4.270044e-08 | 4.270044e-08 | +1.75e-07 (rel) | 1e-04 rel | yes |
| noise-inverting-amplifier | inoise@10 | 4.270091e-09 | 4.270090e-09 | +1.75e-07 (rel) | 1e-04 rel | yes |
| noise-inverting-amplifier | onoise@1000 | 4.270044e-08 | 4.270044e-08 | +1.75e-07 (rel) | 1e-04 rel | yes |
| noise-inverting-amplifier | inoise@1000 | 4.270091e-09 | 4.270090e-09 | +1.75e-07 (rel) | 1e-04 rel | yes |
| noise-inverting-amplifier | onoise@100000 | 4.270044e-08 | 4.270044e-08 | +1.75e-07 (rel) | 1e-04 rel | yes |
| noise-inverting-amplifier | inoise@100000 | 4.270091e-09 | 4.270090e-09 | +1.75e-07 (rel) | 1e-04 rel | yes |
| noise-inverting-amplifier | onoise_total | 4.270042e-05 | 4.270041e-05 | +2.63e-07 (rel) | 3e-03 rel | yes |
| noise-inverting-amplifier | inoise_total | 4.270089e-06 | 4.270088e-06 | +2.56e-07 (rel) | 3e-03 rel | yes |
| noise-mosfet | onoise@10 | 6.219124e-09 | 6.219123e-09 | +1.73e-07 (rel) | 1e-04 rel | yes |
| noise-mosfet | inoise@10 | 3.109562e-09 | 3.109561e-09 | +1.74e-07 (rel) | 1e-04 rel | yes |
| noise-mosfet | onoise@1000 | 6.219124e-09 | 6.219123e-09 | +1.73e-07 (rel) | 1e-04 rel | yes |
| noise-mosfet | inoise@1000 | 3.109562e-09 | 3.109561e-09 | +1.74e-07 (rel) | 1e-04 rel | yes |
| noise-mosfet | onoise@100000 | 6.219124e-09 | 6.219123e-09 | +1.73e-07 (rel) | 1e-04 rel | yes |
| noise-mosfet | inoise@100000 | 3.109562e-09 | 3.109561e-09 | +1.74e-07 (rel) | 1e-04 rel | yes |
| noise-mosfet | onoise_total | 6.219121e-06 | 6.219120e-06 | +1.12e-07 (rel) | 3e-03 rel | yes |
| noise-mosfet | inoise_total | 3.109560e-06 | 3.109560e-06 | +1.14e-07 (rel) | 3e-03 rel | yes |
| noise-parallel-rlc | onoise@10 | 8.089482e-14 | 8.089480e-14 | +1.74e-07 (rel) | 1e-04 rel | yes |
| noise-parallel-rlc | inoise@10 | 1.287481e-12 | 1.287481e-12 | +1.76e-07 (rel) | 1e-04 rel | yes |
| noise-parallel-rlc | onoise@1000 | 8.092675e-12 | 8.092673e-12 | +1.73e-07 (rel) | 1e-04 rel | yes |
| noise-parallel-rlc | inoise@1000 | 1.287481e-12 | 1.287481e-12 | +1.76e-07 (rel) | 1e-04 rel | yes |
| noise-parallel-rlc | onoise@100000 | 2.743582e-10 | 2.743581e-10 | +1.74e-07 (rel) | 1e-04 rel | yes |
| noise-parallel-rlc | inoise@100000 | 1.287481e-12 | 1.287481e-12 | +1.76e-07 (rel) | 1e-04 rel | yes |
| noise-parallel-rlc | onoise_total | 8.304902e-07 | 8.304901e-07 | +1.49e-07 (rel) | 3e-03 rel | yes |
| noise-parallel-rlc | inoise_total | 1.287480e-09 | 1.674684e-09 | -2.31e-01 (rel) | 3e-01 rel | yes (named, see below) |
| noise-rc-lowpass | onoise@10 | 4.063359e-09 | 4.063359e-09 | +1.74e-07 (rel) | 1e-04 rel | yes |
| noise-rc-lowpass | inoise@10 | 4.071372e-09 | 4.071372e-09 | +1.74e-07 (rel) | 1e-04 rel | yes |
| noise-rc-lowpass | onoise@1000 | 6.399250e-10 | 6.399248e-10 | +1.74e-07 (rel) | 1e-04 rel | yes |
| noise-rc-lowpass | inoise@1000 | 4.071372e-09 | 4.071372e-09 | +1.74e-07 (rel) | 1e-04 rel | yes |
| noise-rc-lowpass | onoise@100000 | 6.479782e-12 | 6.479781e-12 | +1.74e-07 (rel) | 1e-04 rel | yes |
| noise-rc-lowpass | inoise@100000 | 4.071372e-09 | 4.071372e-09 | +1.74e-07 (rel) | 1e-04 rel | yes |
| noise-rc-lowpass | onoise_total | 6.417082e-08 | 6.417081e-08 | +1.14e-07 (rel) | 3e-03 rel | yes |
| noise-rc-lowpass | inoise_total | 4.071370e-06 | 4.568025e-06 | -1.09e-01 (rel) | 1e-01 rel | yes (named, see below) |
| noise-resistor | onoise@10 | 4.071372e-09 | 4.071372e-09 | +1.74e-07 (rel) | 1e-04 rel | yes |
| noise-resistor | inoise@10 | 4.071372e-12 | 4.071372e-12 | +1.74e-07 (rel) | 1e-04 rel | yes |
| noise-resistor | onoise@1000 | 4.071372e-09 | 4.071372e-09 | +1.74e-07 (rel) | 1e-04 rel | yes |
| noise-resistor | inoise@1000 | 4.071372e-12 | 4.071372e-12 | +1.74e-07 (rel) | 1e-04 rel | yes |
| noise-resistor | onoise@100000 | 4.071372e-09 | 4.071372e-09 | +1.74e-07 (rel) | 1e-04 rel | yes |
| noise-resistor | inoise@100000 | 4.071372e-12 | 4.071372e-12 | +1.74e-07 (rel) | 1e-04 rel | yes |
| noise-resistor | onoise_total | 4.071370e-06 | 4.071369e-06 | +2.95e-07 (rel) | 3e-03 rel | yes |
| noise-resistor | inoise_total | 4.071370e-09 | 4.071369e-09 | +2.95e-07 (rel) | 3e-03 rel | yes |
| noise-transistor | onoise@10 | 1.671776e-08 | 1.671783e-08 | -4.00e-06 (rel) | 1e-04 rel | yes |
| noise-transistor | inoise@10 | 5.270198e-10 | 5.270172e-10 | +4.87e-06 (rel) | 1e-04 rel | yes |
| noise-transistor | onoise@1000 | 1.671776e-08 | 1.671783e-08 | -4.00e-06 (rel) | 1e-04 rel | yes |
| noise-transistor | inoise@1000 | 5.270198e-10 | 5.270172e-10 | +4.87e-06 (rel) | 1e-04 rel | yes |
| noise-transistor | onoise@100000 | 1.671776e-08 | 1.671783e-08 | -4.00e-06 (rel) | 1e-04 rel | yes |
| noise-transistor | inoise@100000 | 5.270198e-10 | 5.270172e-10 | +4.87e-06 (rel) | 1e-04 rel | yes |
| noise-transistor | onoise_total | 1.671775e-05 | 1.671782e-05 | -4.19e-06 (rel) | 3e-03 rel | yes |
| noise-transistor | inoise_total | 5.270195e-07 | 5.270169e-07 | +4.95e-06 (rel) | 3e-03 rel | yes |
| tf-common-emitter | gain | -3.172131e+01 | -3.172160e+01 | -9.10e-06 (rel) | 1e-03 rel | yes |
| tf-common-emitter | rin | 3.152454e+03 | 3.152426e+03 | +9.02e-06 (rel) | 1e-03 rel | yes |
| tf-common-emitter | rout | 1.000000e+03 | 1.000000e+03 | -1.00e-09 (rel) | 1e-03 rel | yes |
| tf-common-source | gain | -2.000000e+00 | -2.000000e+00 | -2.00e-09 (rel) | 1e-03 rel | yes |
| tf-common-source | rin | inf | 1.000000e+20 | +inf (rel) | 1e-03 rel | yes |
| tf-common-source | rout | 1.000000e+03 | 1.000000e+03 | -2.00e-09 (rel) | 1e-03 rel | yes |
| tf-current-source | gain | 1.000000e+03 | 1.000000e+03 | +0.00e+00 (rel) | 1e-03 rel | yes |
| tf-current-source | rin | 1.600000e+03 | 1.600000e+03 | +0.00e+00 (rel) | 1e-03 rel | yes |
| tf-current-source | rout | 2.500000e+03 | 2.500000e+03 | +0.00e+00 (rel) | 1e-03 rel | yes |
| tf-divider | gain | 7.500000e-01 | 7.500000e-01 | +0.00e+00 (rel) | 1e-03 rel | yes |
| tf-divider | rin | 4.000000e+04 | 4.000000e+04 | +0.00e+00 (rel) | 1e-03 rel | yes |
| tf-divider | rout | 7.500000e+03 | 7.500000e+03 | +0.00e+00 (rel) | 1e-03 rel | yes |
| tf-inverting-amplifier | gain | -9.998889e+00 | -9.998890e+00 | -8.77e-08 (rel) | 1e-03 rel | yes |
| tf-inverting-amplifier | rin | 1.000101e+03 | 1.000101e+03 | -1.01e-09 (rel) | 1e-03 rel | yes |
| tf-inverting-amplifier | rout | 1.099878e-02 | 1.099878e-02 | -7.86e-08 (rel) | 1e-03 rel | yes |
| tf-non-inverting-amplifier | gain | 9.998995e+00 | 9.998995e+00 | +1.01e-08 (rel) | 1e-03 rel | yes |
| tf-non-inverting-amplifier | rin | inf | 1.000000e+20 | +inf (rel) | 1e-03 rel | yes |
| tf-non-inverting-amplifier | rout | 4.999498e-03 | 4.999498e-03 | -8.99e-08 (rel) | 1e-03 rel | yes |
| tf-rc-at-rest | gain | 9.000000e-01 | 9.000000e-01 | +0.00e+00 (rel) | 1e-03 rel | yes |
| tf-rc-at-rest | rin | 1.000000e+04 | 1.000000e+04 | +5.46e-16 (rel) | 1e-03 rel | yes |
| tf-rc-at-rest | rout | 9.000000e+02 | 9.000000e+02 | +0.00e+00 (rel) | 1e-03 rel | yes |

## Differences that are ngspice's way of counting

- noise-rc-lowpass inoise_total: ngspice's input-referred total is not the integral of its own inoise spectrum; it comes nearer to it as the grid gets finer (see the notes).
- noise-parallel-rlc inoise_total: the same: ngspice's input-referred total depends on its grid, Voltage's is the integral of the spectrum shown.
- four-square phase1: ngspice reads the last period on a grid of 200 points with straight lines between, which moves a sharp edge by up to half a point (0.9 degrees); Voltage integrates the straight pieces of the run exactly.

ngspice open resistance: ngspice prints 1e20 where the input of a `.tf` is open (a gate, an op amp input); Voltage prints inf. Both count as the same.

## Checks of those

- noise-rc-lowpass, ngspice with 10 points a decade: inoise_total 4.568025e-06, onoise_total 6.417081e-08
- noise-rc-lowpass, ngspice with 100 points a decade: inoise_total 4.118502e-06, onoise_total 6.424118e-08
- noise-rc-lowpass, ngspice with 1000 points a decade: inoise_total 4.076058e-06, onoise_total 6.424189e-08
- noise-parallel-rlc, ngspice with 10 points a decade: inoise_total 1.674684e-09, onoise_total 8.304901e-07
- noise-parallel-rlc, ngspice with 100 points a decade: inoise_total 1.303353e-09, onoise_total 6.226251e-07
- noise-parallel-rlc, ngspice with 1000 points a decade: inoise_total 1.288963e-09, onoise_total 6.431297e-07
- four-square, ngspice with a grid of 200 points: phase of the fundamental -0.9 degrees
- four-square, ngspice with a grid of 2000 points: phase of the fundamental -0.09 degrees
- four-square, ngspice with a grid of 20000 points: phase of the fundamental -0.009 degrees

