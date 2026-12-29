# Voltage with vendor models, against ngspice 45.2

Run on the test computer (Ubuntu in WSL) on 20 December 2026. ngspice 45.2 (`ngspice-version.txt`). The text that both read is in this
folder: `NAME.cir` with the model files beside it. ngspice's `-b` output is kept as `NAME.ngspice.txt`; the tolerance of each
circuit stands in `CIRCUITS` at the top of `apps/voltage/tests/vendor_models.rs` and nowhere else. Two tests hold Voltage to
those files: one against the kept outputs, one against an ngspice on the PATH (it skips when there is none).

A difference is a failure when it is over `abs + rel * |ngspice|` (abs 1e-5 V or 1e-9 A, rel 1e-3 for circuits worked out with
ngspice's defaults; abs 2e-6 V, rel 1e-5 for `_tight`, which set RELTOL 1e-9, VNTOL 1e-12, ABSTOL 1e-15, GMIN 1e-15).
Voltage is read at ngspice's own points (linear between its own).

## Models used (named, none downloaded)

| File | What | Where it comes from |
|---|---|---|
| `ua741.lib` | uA741 macro-model, 5 pins | Boyle, Cohn, Pederson, Solomon, IEEE J. Solid-State Circuits SC-9 (6), Dec 1974, pp. 353-364. **Written out by hand from the listing as it is circulated in SPICE example sets. Not a maker's file, and not compared with the paper's table**: a typing slip is possible. Both simulators read the same text, so the comparison holds either way. |
| `discrete.lib` section DIODE | 1N4148 | the `.model` already in `tools/check/spice_against_ngspice.py` |
| `discrete.lib` section BJT | Q2N3904 (Is=6.734f ...) | the set already in `crates/spice/src/device.rs` (test `the_same_numbers_as_ngspice`) |
| `discrete.lib` section ZENER | 5.1 V zener | `tools/check/spice_against_ngspice.py` |
| `parts.inc` | level 1 NMOS, `.func soft`, subcircuit with `params:` | the NC model of `tools/check/spice_against_ngspice.py`; the rest is ours |

## The largest difference of each column

| Circuit | What it holds | Column | Largest difference | At | ngspice there |
|---|---|---|---|---|---|
| opamp_noninv | uA741, gain 11, `.dc` -1..1 V | v(out) | 1.6e-5 V | Vin -1 V | -10.9909 V |
| | | i(Vcc) | 4.4e-9 A | 0.5 V | -1.66697 mA |
| opamp_noninv_tight | same, tight | v(out) / i(Vcc) | 1.6e-5 V / 4.4e-9 A | same | same |
| diode_iv | 1N4148 and 1k, `.dc` 0..5 V | v(d) | 3.3e-4 V | 2.5 V | 0.6143193 V |
| | | i(Vs) | 3.3e-7 A | 2.5 V | -1.88568 mA |
| diode_iv_tight | same, tight | v(d) / i(Vs) | 2.6e-7 V / 4.2e-9 A | 5 V / 4 V | |
| rectifier | 1N4148 half wave, RC load, `.tran` 3 ms, options RELTOL 1e-6, step 2 us | v(out) | 1.0e-4 V | 1.0875 ms | 1.940352 V |
| | | v(a) | 9.8e-5 V | 1.294 ms | 4.810374 V |
| rectifier_default | the same with ngspice's defaults | v(out) | **3.3e-2 V** | 2.093 ms | 2.049699 V |
| | | v(a) | 1.4e-3 V | 1.733 ms | -4.97146 V |
| bjt_bias | Q2N3904 divider bias, `.dc` Vcc 10 and 12 V | v(b) / v(c) / v(e) | 3.5e-6 / 1.1e-4 / 2.4e-5 V | 12 V | 1.963016 / 6.082431 / 1.272316 V |
| | | i(Vcc) | 4.8e-8 A | 12 V | -2.90336 mA |
| bjt_bias_tight | same, tight | v(b) / v(c) / v(e) | 5.4e-7 / 1.3e-6 / 3.0e-7 V | | |
| mosfet_switch | level 1 NMOS, 1k load, `.dc` Vg 0..5 V | v(d) | 7.5e-4 V | Vg 2.75 V | 1.132758 V |
| | | i(Vdd) | 7.5e-7 A | 2.75 V | -3.86724 mA |
| mosfet_switch_tight | same, tight | v(d) / i(Vdd) | 4.1e-7 V / 4.9e-9 A | | |
| func_subckt | `.func` and `params:` in a subcircuit | v(out) / v(out2) | 3.3e-7 / 3.3e-6 V | | 1.83333 / -2.83333 V (printed to 6 digits) |
| zener_reg | 5.1 V zener, `.dc` 0..12 V | v(out) | 1.7e-3 V | 9 V | 5.133224 V |
| | | i(Vs) | 3.6e-6 A | 9 V | -8.22718 mA |
| zener_reg_tight | same, tight | v(out) / i(Vs) | 4.9e-7 V / 4.6e-8 A | 11 V | |

## What the differences are

- **ngspice's defaults, not Voltage.** With ngspice's RELTOL of 1e-3 its own DC answers move by up to 1e-3 of the value. At
  the worst points Voltage is where a converged ngspice is: diode_iv at 2.5 V gives 0.6143193 V (default), 0.6139935 V
  (tight) and Voltage 0.6139937 V; mosfet_switch at 2.75 V gives 1.132758 / 1.133505 V and Voltage 1.133505 V; zener_reg at
  9 V gives 5.133224 / 5.131554 V and Voltage 5.131554 V. That is why the `_tight` circuits exist: against them, no DC value
  is more than 1.6e-5 V or 5e-8 A apart.
- **rectifier_default, 3.3e-2 V,** is ngspice's own step error. At 2.093 ms ngspice with defaults gives 2.049699 V and
  with RELTOL 1e-6 and 2 us steps 2.016928 V; Voltage gives about 2.0167 V (ngspice's default minus the 3.3e-2 V above). The same circuit with those options (`rectifier`)
  is 1.0e-4 V from Voltage at worst. The default one is held to 6e-2 V only to show the size of ngspice's error; it says
  nothing about Voltage.
- **The op amp, 1.6e-5 V in 11 V (1.5e-6 of the value),** is the same with default and tight limits, so it is not a
  tolerance. It is not explained: the macro-model has diodes with a saturation current of 800 aA and several POLY sources,
  and the cause may be how each program adds GMIN across junctions. It is far below anything a drawing would show, and it is
  left as it is.
- **The transient** (rectifier) was compared at 1923 points of ngspice with Voltage's output read between its own points.
  Voltage's own step choice and ngspice's differ, so a few of 1e-4 V at the corners are in that.

## What was not compared

- `.ac` and `.noise` with these models. Only `.dc` and `.tran` are held here.
- Temperature (`.temp`): every run is at 27 C.
- MOSFET level 2 and 3, BSIM: **refused** (Not checked, with the model, file and line). They are not worked out and not
  guessed, so there is nothing to compare. Bipolar and diode levels other than 1 are refused the same way.
- ua741.lib was never compared with a maker's file, only with the paper's circuit as typed here. No file of a maker was
  used or downloaded.
- Nothing here was tried on a real board.

## Planted mistakes (`tools/check/voltage-models-redseen.sh`, 20 December)

Each was put into the job's copy of a source file and the test run; each turned its test red, and the file was put back.

| Mistake | Test | Result |
|---|---|---|
| a `.param` default of a subcircuit not put in | `a_param_of_a_subcircuit_is_its_default_and_is_set_by_the_call` | red |
| a model unit ignored (`10f` read as 10) | `femto_and_other_suffixes_of_a_model_value_are_the_numbers_they_say` | red |
| the same, seen by the ngspice comparison | `voltage_holds_with_the_ngspice_output_that_is_kept` | red |
| a model of level 3 worked out as level 1 with no word | `a_mosfet_of_level_3_is_refused_with_its_file_and_line_and_level_1_is_not` | red |
| a card that is not known inside a subcircuit dropped with no word | `a_card_that_is_not_known_is_refused_inside_a_subcircuit_and_at_the_top` | red |
