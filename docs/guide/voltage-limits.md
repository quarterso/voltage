# Voltage: what it never checks

A PASS from Voltage is about the lines you wrote and the files you gave it. It is not a sign-off.

- The real circuit. A simulation says what its models say, not what a built board does.
- Channels of a capture other than the one you picked. The report names them as not compared.
- That you said the right thing in a file. A capture does not show which state the firmware was in.
- A wrong probe factor in a capture, and peaks between two samples of it. A warning in the report names a channel whose values do not fit the volts per division in the header, and nothing smaller than that. `probe` checks the setup that you describe, not the one on the bench.
- A signal that was cut off at the edge of the screen, in a file that does not show the range of the scope. It looks like a clean square wave. A limit that passes on a clearly flat top has a warning beside it. A cut-off signal with a little noise on its top may have none.
- That a footprint fits your part. `footprints` compares its pad numbers with the pins of the symbol, not with the data sheet.
- Capacitor values against the data sheet of a regulator.
- Units that you did not measure. A spread is that of the measured ones, and `production` works a yield from your results file.
- EMC compliance, electrical safety, or any standard. `emc` holds a pre-compliance scan against limits, and `spacing` holds a board against rules that you type. Neither is a test at a lab.

What it could not decide is shown as Not checked, never as a pass. More in [Voltage: how to](voltage.md).
