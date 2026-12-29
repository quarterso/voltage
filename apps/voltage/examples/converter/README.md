The bench report of a DC-DC converter to try: `voltage converter apps/voltage/examples/converter`. Add `--to report.html` or `--to report.xlsx` for the page or the workbook.

`converter.txt` says what the converter has to do and which file holds which measurement. What comes out:

- Efficiency at 5 A is 89.0 % (3.2938 V x 5 A = 16.469 W out, 12 V x 1.5421 A = 18.505 W in): FAIL under 90 %, by 1.0 %.
- Efficiency at 0.1 A is Not checked: the smallest load in the table is 0.5 A, and Voltage works nothing out below it.
- Efficiency at 2.5 A passes, and the row says that it is interpolated between 2 A and 3 A.
- The rest passes: regulation, loop gain, start, ripple, switch node and dead time.
- The switch rating is judged because the `file switch` line states the probe setting of the node (`probe x10`). The dead time is timed from the two gate drives that the line names (`gate HS LS`); from the node alone it would be an estimate and Not checked. Both are interim rules until the way to judge them is decided.

Beside the measured ripple of 30 mV stands what `output-filter.asc` gives for it, with the gap.

The numbers are made up by formulas. Not a real board, and no real part.
