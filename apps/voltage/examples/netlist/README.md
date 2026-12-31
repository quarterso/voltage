Netlists to open in Voltage. Press **Open file…** and pick one of the `.cir` files.

- `low-pass.cir`: a filter with an op amp from `opx1.lib`, stepped over three loads, with two `.meas` lines and a limit for each. Under **Limits**, **Worst case** varies R1, R2, C1 and C2 by their tolerances.
- `low-pass-random.cir`: the same filter a hundred times at random, as PSpice writes it with `DEV` and `.MC`. The panel at the right has the spread and the yield.
- `opx1.lib`: a made-up op amp and two made-up transistors in PSpice's way of writing. They are no real parts and no copy of a maker's file.

By hand the corner is 1/(2 pi sqrt(R1 R2 C1 C2)) = 1023 Hz.
Voltage gives 1022.8 Hz, and 962 to 1088 Hz in the worst case, where the equation gives 962 to 1088 Hz. The hundred random runs go from 969 to 1080 Hz, and 65 of them pass.
