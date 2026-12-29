Vendor models to try: open `bjt-bias.asc` or `inverting-amp.asc` in Voltage, press F5. The drawing names a model file beside it (`.lib discrete.lib BJT`, `.include ua741.lib`), and Voltage reads it.

- `bjt-bias.asc`: a 2N3904 (the `Q2N3904` model of `discrete.lib`, section BJT) with a divider bias. Expected: V(b) 1.96 V at 12 V is what ngspice 45.2 gives for 12 V, and Voltage is within 0.01 mV of it.
- `inverting-amp.asc`: a uA741 macro-model (`ua741.lib`) with gain -10 and 0.1 V in. Expected: V(out) about -1.0 V.
- Under the sheet, the Problems tab becomes "Models used" and says which file and which models and subcircuits were read.
- A model that Voltage does not work out, such as a MOSFET of level 2 or 3, is refused: the run says "Not checked", with the model, its file and its line, and no curve is drawn.

`parts.inc` holds a level 1 MOSFET, a `.func` and a subcircuit with `params:`, as the tests use them. `ua741.lib` is written out by hand from the Boyle model of 1974 and is not a maker's file. Not tried on a real board.
