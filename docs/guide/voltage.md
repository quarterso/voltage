# Voltage: how to

Voltage is the app for circuits. Draw one, and the answer is there while you draw. It is one of six apps: Statics, Voltage, Pilot, Entropy, Kernel and Wave.

New here? [Getting started](start-voltage.md). Many more jobs are on the command line: [every command](commands-voltage.md). An answer looks wrong? [Report it](report.md).

## The job: check a step response against a limit
Voltage's one job: draw a small RC filter, simulate it, and check its step response against a limit. Or open a scope capture and check its rise time. You end with a page to hand in, saved and printable, with a verdict for each limit.

**Route 1: a drawn RC filter.**
1. Under **Examples** click **RC charge**, or draw your own: a source, a resistor and a capacitor to ground (see Draw below).
2. Press an empty place and pick **Time**. The curve of the capacitor appears.
3. Double press the wire to show its curve. At the right stand the highest, the lowest, the mean, the RMS and the rise time of what is in sight.
4. **Save report…** (`Ctrl+E`) writes a page of the simulation, **Export to Excel…** a workbook. The page says what the simulator worked out, and has PASS, FAIL or Not checked for each limit of the drawing.
5. For a verdict on a simulation, write a limit in the drawing (see "Limits in the drawing" below). Or save the curve as CSV and use route 2, or fit a capture on the command line: see "An RC step, from the capture to the page" below.

**Limits in the drawing.** Add a SPICE directive text to the sheet that starts with `* limit`, then a limit as in a limits file: `* limit t63 value 0.9..1.1 ms` or `* limit V(out) max <= 3.6 V`. Name a `.meas` and the word `value`, with the unit. LTspice reads `*` as a comment and ignores the line. Each `.meas` shows PASS, FAIL or Not checked beside its number, failures first, and the first line says how many failed. A `.meas` that found nothing is Not checked, with the reason. A limit that cannot be read stops the check. A text that looks like a limit and is not read as one, such as a comment with `* limit` and a number in it, one behind the `;` of a directive, or `* limits t63 value <= 1 ms`, is Not checked and named. An ordinary comment is not. To switch a limit off, write `* note` in place of `* limit`. Try the example **RC charge with limits**, or on the command line `voltage check rc-limits.asc` (`--json` gives every check). Exit codes: 0 all passed, 3 a limit failed, 5 something not checked, 2 refused.

**Route 2: a scope capture, with limits.**
1. Save the captures of the test as CSV in one folder.
2. Under **Tools** click **Scope captures** (`Ctrl+Shift+K`) and select the folder.
3. Write the limits at the left, one per line, such as `CH1 rise time <= 5 us`. The verdicts update as you type, failures first.
4. Click a result to see the place that decided it. Click **Which one is different?** to compare the captures with each other, with or without limits.
5. **Save report…** writes the page, **Export to Excel…** the workbook. **Save** keeps the limits in `limits.txt` beside the captures.

Each limit gets PASS, FAIL or Not checked. How the limits are written is under "Check a folder of scope captures", below.

## What Not checked means
Not checked means Voltage could not decide. It is never a pass. It happens when:
- a limit names a channel that the file does not have;
- a channel has a name and no values, under a limit for every channel `*`. The message tells you to name the channels in the limit instead;
- the file is cut off, has no time, or has a time without a unit or in an unknown one. When the times are in seconds and the file does not say so, write `Time unit s` in the limits;
- a value is within two steps of the scope's converter of its limit, or a time is within one sample of its limit;
- a line of the limits cannot be read (the other lines are still checked, and the first line says which one was not read). When that line may be the accuracy, the rule, the bandwidth, a unit or a probe, it could change the other results, so none of them is a PASS until you correct it.

The page lists each one with its reason, and a file with one Not checked never counts as all passed. Exit codes on the command line: 0 all passed, 3 a limit failed, 5 something was not checked, 2 it could not run. More under "Check a folder of scope captures".

## Draw
Press a part at the left, then a place on the sheet. **R** turns it, **M** mirrors it. **W** draws a wire: press where it begins and where it ends. An end jumps to a pin nearby. **G** puts a ground, **N** names a wire. Hold Shift while placing to put more of the same.

The wheel zooms. The right or middle button moves the sheet. **F** shows everything.

## Change a part
Press it and type at the right. `4.7k`, `4k7`, `10u`, `1Meg`: write values as on paper. `m` is milli, `Meg` is mega. A source is steady, a sine, a pulse or a list of points.

## Open a SPICE netlist
Click **Open file…** and pick a `.cir`, `.net` or `.sp` file of LTspice, PSpice or ngspice. **Sample: SPICE netlist** under **Examples** needs no file. This part is new. Its tests pass, and nobody has tried it on a job yet.

1. The netlist stands where a drawing has its sheet. Change a line, and it is worked out again. Save writes the same file, with that change only. A netlist has to end with `.end`: without it nothing is checked, since the file may be cut off, and Save writes that line.
2. Model files that a `.lib` or `.include` line names are looked for beside the netlist. When the line has a folder of another computer, put a copy of the file beside the netlist. **Problems** says which file was read.
3. The curves stand in the list at the left. Press one to show it or to take it away. At first those of `.probe`, `.plot`, `.meas` and the limits are shown. The runs of a `.step` are drawn together.
4. Write a limit for a `.meas` as a comment, `* limit fc value 990..1060 Hz`, or type it under **Limits** without the first two words. The unit can be `dB`, `deg`, `J`, or `x` for a plain ratio.
5. **Limits**, **Worst case** varies every R, C and L outside a subcircuit by its tolerance: `tol=5` behind the value, or the three boxes. It says which part moves a limit, and how many of the random runs held.
6. For random runs in the netlist itself write `{mc(10k,0.05)}` as a value with `.step param run 1 100 1`, or as PSpice does: `DEV=5%` in the `.model` of the part and `.MC 100 AC V(out) YMAX`. The spread and the yield stand at the right.
7. **Save report…** writes all of it.

What Voltage does not work out, such as a MOSFET of level 3, is refused with its file and line, and no curve is drawn. What it read and did not use stands under **Problems**, and no limit passes when that could change the result.

## What to work out
Press an empty place. At the right, pick one:

- **Rest**: every voltage and current once nothing moves.
- **Time**: what a scope would show.
- **Frequency**: gain and phase, a Bode plot. One source needs a small signal of 1.
- **Sweep**: one source turned from a value to another.

## Read the curves
Double press a wire to show its curve, or tick it in the list. The wheel zooms, a drag moves, a double press shows everything. One press sets a cursor, one with Shift sets a second. At the right stand the highest, the lowest, peak to peak, mean, RMS, frequency, duty and rise time of what is in sight. A Bode plot shows its −3 dB corners. Of a resonance the corner is counted from the flat part, and when that is not in the sweep only the edges of the peak are given, by that name.

## Lay a real measurement over it
Drop a scope's CSV file on the sheet. Its curves are dashed. Times are in seconds and values in volts, also when the file has milliseconds, millivolts or only the number of each sample.

**How it was checked:** 32 files that scopes wrote, 28 of them of Rigol, Tektronix, Keysight, Siglent and LeCroy, 4 of a maker that the files do not name. For 9 Rigol and Tektronix files the time agrees with the scope's own settings. Files of PicoScope are read after its manual, and none of its own was tried yet. Pictures are not read. Of the scopes' own binary files, Tektronix .isf, the Tektronix .wfm of the kind WFM#003 with one analog waveform, and the .bin of Keysight and of the Rigol MSO5000 are read; a digital channel in a .bin is left out by name. A channel of a .wfm is called after the end of the file's name (`tek0001CH2.wfm` is CH2), since that is where the scope writes it, and by its label or the name of the file when there is none. When a folder has the .wfm and the .csv of one capture, both are judged.

## See the numbers of one capture
Drop a .csv or .tsv of a scope on the first page of Voltage, or press **Open file…**. Every channel has a line, and below it stand its curve and all that was measured. Nothing is checked until there is a limit: write one at the left, or keep a `limits.txt` beside the file. The other files of its folder are not opened. **Check its folder** opens all of them. A capture that you opened, or a folder of them, is on the start page under **Recent** the next time.

On the command line it is `voltage bench capture.csv`. Without a limit it lists the numbers and ends with exit code 5, "not checked".

## Check a folder of scope captures
Save the captures of a test as CSV, in one folder. Open **Tools** and press **Scope captures**, or use **File**, **Check scope captures…** (Ctrl+Shift+K), and select the folder. Write the limits at the left: the results update as you type, failures first. **Save report…** writes the page, **Export to Excel…** the workbook. **Save** keeps the limits in `limits.txt` beside the captures, and they are there the next time.

**See the place that decided a result.** Click a result: its curve opens below the list, with a cursor on the moment the value was read. For a limit on two signals, such as `1V8 after 3V3 1..2 ms`, both curves open and each moment has a cursor. A mean, an RMS value or a standard deviation has no single place, so you see the whole curve and the line above it says so. It also gives the reason when there is no place for a different cause, such as a load step without a dip, or a measurement through the bandwidth limit. A rail voltage in the power budget is also a mean. There the cursor is on the sample furthest from the planned voltage.

Each click checks that the capture is still the file that was read. If it changed or was removed, the folder is read again and a message says so: click the result once more. If the folder cannot be read, no curve is shown.

**See which capture is different.** With two captures or more, press **Which one is different?** and pick a channel and a measurement, such as CH1 and Max. The list then has one line for each capture:

- The middle value is the one with as many captures above it as below. One capture that is far off does not move it, as it would move a mean.
- The capture furthest from the middle value is first, with how far it is above or below.
- It is called "different from the others" when it is more than ten times as far away as the nearer half of the captures, and further than the steps and samples of the files can explain. With fewer than four values, none is called different.
- A capture without a value is last, with the reason.

Different is not a fault, and the table changes no result: a limit decides. Press **Start a limit** to begin one. It writes the channel and the measurement at the end of the limits, such as `CH1 max`, and you type the rest, such as `<= 3.6 V`. Click a line to see its curve. **Back to the results** closes the table.

**When limits.txt changes on disk.** Voltage looks at it every two seconds, when you come back to the window, and before it writes a report or a handover. If another program changed it, nothing is checked until that program is done, which takes a few seconds. Then the new limits are read and everything is checked again. If the file is deleted, the limits stay in the box and closing the window asks about them. When the file comes back and you typed nothing, its limits are read. If another program holds the file so that it cannot be opened, Voltage tries again by itself. If you typed limits and did not save them, they stay in the box and a message says that the file has other ones. The first **Save** then only asks, and the second writes over the file.

**Save** ends the last line with a line break. A file whose last line has none, such as `1V8 after 3V3`, may have been cut off before the time, so nothing is checked until you add the line break or press **Save**.

A limit is written with `<=`, `>=` or a range. A line with `<` or `>` is not read, and the message says what to write in its place. For a value with a tolerance write both ends: 3.3 V ± 5 % is `3.135..3.465 V`. The range holds only for the measurement in that line, and a mean can be inside it while the rail dips. For a rail that must never leave it, write two lines: `CH1 min >= 3.135 V` and `CH1 max <= 3.465 V`.

While a line is half written, the results of the other lines stay, and a message under the limits names the line and the reason. When the line may be the accuracy, the rule, the bandwidth, a unit or a probe, the results are marked "as of the last complete limits" and none of them is a PASS. The report, the handover, the command line and MCP refuse limits with a wrong line.

When you open the next folder and it has no limits, press **Use the limits from FOLDER** under the empty box. It copies the saved limits of the last folder that had some. Nothing is copied unless you press it, and **Save** writes them to the new folder.

The same on the command line:

```
voltage bench run-12                    # with the limits.txt in it, if there is one
voltage bench run-12/start.csv          # one capture, with the limits.txt beside it
voltage bench run-12 --limits supply.txt --to report.html --to table.xlsx --company "My company"
voltage bench run-12 --different "CH1 max"   # also the table of which capture is different
```

Every channel of every file is measured: max, min, peak to peak, mean, RMS, high and low level, frequency, period, duty cycle, rise and fall time, positive and negative width, overshoot and undershoot. A second sheet of the workbook, **Cycles**, has the count, mean, lowest, highest and standard deviation of all that repeats. The page opens in any browser and prints as PDF. The workbook opens in Excel with the numbers as numbers.

Each check has a **Margin**: how far the value is from its limit, in the unit and as a percent of the limit. A check that holds has a plus sign, one that fails a minus sign, and a range counts to the nearer end. A check that is not checked has none. The worst margin of the run stands under the headline, and the Excel table and `--json` carry the numbers.

In the saved report, the **Place** line under a curve gives the time of each result that has one. In `--json` it is `at_s`: up to two times from the time column of the file, in seconds. An empty list means that there is no single place, and `null` that the time of the file is not certain. `other` names the file and the channel of the second signal, whose time is the first of the two. For two switches that are on together, the times are the start and the end of that. For a rail in the power budget, `other` is the channel it was measured on. Its time is that of the sample furthest from the planned voltage, since the value is a mean.

The window asks once per folder for the equipment (scope and probe) and the operator, and takes the unit from the serial box. They are kept in `setup.txt` beside the captures, three plain lines (`Equipment: ...`, `Operator: ...`, `Unit: ...`), so Git shows a change. **Hand over** and **Save** above the limits keep them there too, and leaving the page asks about what is not kept. The company name is kept in the same file, as `Company: ...`, by **Save report…** and **Save**. The product, the revision and the condition are kept by **Hand over** only, and leaving the page asks about them too. The command line takes it from `--company` only. If another program changed one of these lines or the company since the window read them, **Save report…** and **Hand over** write nothing. The new lines go into the boxes, and what you typed stays. Look at the boxes, then press it once more. The report page and the workbook list them under Settings. On the command line, write the file by hand; `--serial` or `--unit` stands before the unit in the file.

Limits are a text file, one on each line, with a title after `#`:

```
# Supply, board 3
CH1 max <= 3.6 V
CH1 mean 3.2..3.4 V
start*.csv: CH2 rise time <= 5 us
* min >= -0.3 V
accuracy 1 % + 10 mV
lecroy*.csv: Ampl unit V
```

A limit is a channel, a measurement, a number and its unit. `highest`, `lowest`, `duty` and `rise` are still read. Before a colon stands the file, with `*` for any letters. Without one it holds for all files: a file that does not have the channel is then "not checked", so name the files when only some have it. `CH1`, `Channel 1` and Keysight's `1` are the same channel. `V(+12V)` and `V(-12V)` are two. Write one limit on each line, and no colon behind the channel.

Two more lines say what the captures do not: the **accuracy** of the scope and its probe, which is added to the doubt (in percent, or as a data sheet says it, a part in percent and an offset: `accuracy 1.5 % + 10 mV`), and the **unit** of a channel whose file names none, as LeCroy's do. The page says that they were given. When the time column has no unit and its times are in seconds, write `Time unit s`, for one file `run*.csv: Time unit s`: limits on a time are then checked. A file that names its own time unit keeps it. The times are not scaled, so no other unit can stand there: for milliseconds, write the unit in the heading of the time column, `Time (ms)`.

**Room to pass.** A value passes when it is further inside its limit than the doubt, so the accuracy and the volts per division decide how much of a range is left. In the example above, on a channel with steps of 4 mV, the doubt of the mean is 8 mV for two steps, 33 mV for 1 % of 3.3 V and 10 mV for the offset: 3.2 to 3.4 V passes from about 3.25 to 3.35 V. With `accuracy 3 %` no more than 1 mV on each side of 3.3 V was left. When the offset is given, a mean or an RMS over 1000 samples or more on 8 or more different codes of the converter is held with half a step in place of two: a sample is never rounded by more than half a step, so neither is their mean. An offset is not added to a peak to peak, a dip, an overshoot or an amplitude, since it falls out of a difference.

**The decision rule.** The rule is strict unless you change it: closer to a limit than the doubt is Not checked. The line `rule simple` lets the value alone decide, PASS inside the limits and FAIL outside. The page prints the rule, and each row that it decided inside the doubt says "up to 50 % risk of a wrong verdict". It is used only where the limits have two ends at least 4 times the doubt apart, which is the cap in the second rule of UKAS LAB 48, example 13, and for a voltage or a current only when the accuracy is given. Otherwise the row stays Not checked and says which of these is missing. What is clipped, cut off or has a hole stays Not checked under both rules, and the power budget is always held strictly.

**A limit for a part of the time.** Write the time after the limit: `CH1 max <= 3 V from 20 us to 5 ms`. The time is that of the time column, and what lies outside of it is not judged by this line, so an inrush that the requirement leaves out does not fail. The page names the time beside the measurement. If the capture does not reach over all of it, or has fewer than 16 samples in it, the line is Not checked. A value beyond the limit that was seen fails all the same. With a `bandwidth`, RMS and peak to peak have no limit for a part of the time.

**Every cycle of a capture.** A limit on `fall time`, `rise time`, `positive width`, `negative width`, `overshoot` or `undershoot` holds each edge or pulse in the capture, and the worst one is the answer: "505 µs, highest of 21 pulses, at 3.31 ms". `CLK period worst cycle <= 1.01 ms` does the same for a period, a frequency or a duty cycle. Their bare name is one value over all whole periods, as before. `mean` and `std dev` behind any of these names hold the mean or the standard deviation (over n - 1): `CLK period std dev <= 50 ps`, `CH1 overshoot mean <= 5 %`. The answer says how many were counted. A standard deviation needs 10 or more. A width and a period are taken at 50 % between the low and the high level. Overshoot and undershoot are in percent of the way between the two levels: `CH1 overshoot <= 10 %` is of every edge, and `3V3 overshoot <= 80 mV` is of a rail after its load step. Nothing passes when a pulse goes past the middle and does not reach the other level (a runt), when the clock stops before the capture ends, or when an overshoot follows an edge with fewer than two samples on it. A rise or fall time does not pass beside an edge that never goes all of the way between 10 % and 90 %, and it may pass on a clock that stops, for each edge that is there has its time. When the curve still goes towards its level where the capture ends, a rise or fall time is Not checked. When it goes only a little there, less than 0.5 % of its way in the last tenth, it still passes if an edge that lasts 25 % longer would pass too. A rise or fall time is Not checked too when the capture begins on that edge, or when the ADC steps are coarse and the curve comes to its last step only just before the end: with steps over 1 / 400 of the way it has to stay there for at least half as long as it took to come. So it is when the capture ends before a ring has come to rest, or sooner after the edge than the edge took. These look only at a curve with fewer than three edges one way. The level itself is known only to an ADC step: with about 25 steps a slow edge can read up to about 7 % short, also in a whole capture. Use more of the screen when the limit is close. An overshoot or undershoot of such a curve is Not checked when the curve still moves at the end, for then the level to count from is not known. When only one or two samples of a capture lie above, or below, the middle of its range, they may be wrong numbers. No limit on edges passes then, and a high or low level passes only when it passes without them too. To leave a quiet part out, name the time: `CLK period worst cycle <= 1.01 ms from 0 ms to 5 ms`. The time of one edge is known to one ADC step on its slope, and on an edge steeper than the samples to one sample interval, so a spread smaller than that is Not checked. No averaging over several captures.

**Phase and delay.** `phase from CH1 to CH2 85..95 deg` takes each cycle of CH1 from its rise at 50 % to the rise of CH2 at 50 %. It is above zero when CH2 comes later. Write both ends: a phase goes round, and 350 degrees is also -10. `mean` and `std dev` go before the numbers: `phase from CH1 to CH2 std dev <= 2 deg`. Both channels have to be in one file and repeat with the same frequency. When a channel has a rise too many or one that is missing, there is no one phase and the line is Not checked. For a delay in seconds at half of the way, write the level of the next kind of line in percent: `time from CH1 rising through 50 % to CH2 rising through 50 % <= 20 ns`.

**A mask test.** `CLK mask eye.mask >= 1000 cycles` lays every edge or every period of the capture over the others and fails when one of them goes into a forbidden zone. The mask is a text file beside the captures whose name ends in `.mask`:

```
# Receiver of the clock
on each rise
time ns
level V
zones 2
zone 1 0.5, 4 0.5, 4 2.4, 1 2.4
zone 0 3.6, 5 3.6, 5 9, 0 9
```

The first line can also be `on each fall` or `on each period`. Time 0 is where the edge goes through 50 %, and times before it are below zero. With `on each period` the time can be in `%` of the period. The level can be in volts, amperes, or `%` of the way from the low to the high level. A zone has its corners in their order around it, a time and a level each, and may have any shape. `zones 2` says how many there are, so that a file that was cut off is refused. PASS needs as many whole cycles as the limit names and none closer to a zone than its doubt: two ADC steps and the accuracy for the level, and the doubt of the edge for the time. After the last rise there is only a part of a period: a mask in seconds is held against it too, and a mask in `%` that the curve comes to there is Not checked, for nobody knows how long that period is. What lies before the first edge is held only where the mask has times below zero. The answer says how many cycles were seen and the nearest zone, or the first hit with its zone, its time in the capture and its level. The straight lines between the samples count too. After you change a mask file, open the folder again. The bits of a data signal without a clock are not cut out here, and the mask is not drawn on the curve. An example is in `apps/voltage/examples/clock-mask`.

**The time between two edges.** A delay is `time from IN falling through 1.65 V to OUT rising through 1.65 V <= 20 ns`. The dead time of a motor bridge is `dead time from CH6 falling through 2.0 V to CH5 rising through 2.0 V >= 200 ns`. The word `dead` matters: only then does the line fail wherever both channels are on at once, also when they are on at the start of the capture or up to its end, and also with `<=`. A line with `time from` says nothing of that, since the input and the output of a good inverter are both high for the length of its delay. If both channels are high at the start of such a line, the answer reminds you of `dead time from`. For gates that are on when they are low, write `dead time from CH6 rising ... to CH5 falling ...`. Both channels have to be in one file. Each falling edge of CH6 goes with the first rising edge of CH5 after it. The worst of all pairs is the answer, with its place: "149 ns, shortest of 24, at 1.2345 ms". If CH5 rises while CH6 has not fallen yet, the time is below zero, and a limit such as `>= 200 ns` fails, with either wording. When CH5 goes on like a clock and has such an edge too, the line is Not checked: the edge may belong to something else. Edges that lie closer together than their doubt count as one pair, whichever comes first. With `<=`, an edge that never gets its answer is Not checked. A curve that comes to the level and does not clearly pass it leaves the line Not checked, so choose a level well between low and high. With one channel on both sides the line measures the width of a pulse.

**A current probe.** When a probe gives 100 mV for each ampere and the scope saved volts, write `CH4 probe 100 mV per A` (or `0.1 V/A`, or `10 A per V`). The channel is then in amperes in every limit, the table and the curve, and the page prints the factor: `CH4 max <= 5 A`. A channel that the file already has in amperes is not scaled a second time: its limits are Not checked until you take the line out. A current with a mean near or below zero does not pass a limit with only an upper end, here or in `states.txt`, when it would cross that limit with its sign turned: the probe may be the wrong way round, so it is Not checked. A limit on the mean is held with the sign turned also when the mean is only a hair below zero. With a mean near zero, a limit on the max or the high level is held with the sign turned only when the current goes at least 1.5 times as far below zero as above it. Below that it looks like an alternating current, and passes. If the current may really flow back, as into a battery, write a range: `I(BAT) mean -1..0.45 A`. A mask and `voltage soak` do not look at the sign.

**A channel with a name and no values is not skipped**. A limit for every channel, `*`, lists it as "not checked" and the exit code is 5, for example when a scope writes the header of CH3 and CH3 is off. The answer says how to avoid it: "To check only some channels, name them in the limit instead of *." Write `CH1 highest <= 3.6 V` instead of `* highest <= 3.6 V`. The window, the page and the command line say the same words.

**Rail order.** To check the order of a power-up, write which rail must come after which, in the same limits file: `CH2 after CH1 1..5 ms` says that CH2 reaches 90 % of its settled level 1 to 5 ms after CH1 reaches 90 % of its own. `CH3 after CH2 >= 0.5 ms` and `CH2 after CH1 <= 5 ms` give one end only, and `CH1 before CH2` checks the order alone. Add `at 50 %` to count a rail as up at another part of its level. The row says PASS, FAIL or Not checked with the delay and its margin, beside the other limits. The percent is of the way from the low level of a rail to its settled level: for a rail that starts at 0 V that is the percent of its settled level, and one held at 1.0 V before it rises to 3.3 V is at 90 % at 3.07 V. Both rails have to be in one capture file, since two files have clocks of their own. If your scope writes one file for each channel, and both are of the same acquisition, make one table with the columns `Time (s)`, `CH1 (V)`, `CH2 (V)` and save it as `.csv` in a folder of its own. A rail that is already up in the first sample, that never settles, that rises twice or may be clipped is Not checked, and so is a delay within one sample interval of its limit. So is a rail that still goes up or rings where the capture ends, or came to its last ADC step only just before, or whose rise the capture begins on. When it goes up only a little there, less than 0.5 % of its way in the last tenth, that is a part of the doubt of the delay. The same goes for the reset below and for a time between two edges in percent. Voltage does not trigger the scope and does not guess a missing channel.

**Clocks and resets.** Three more kinds of line go in the same limits file, and their rows stand in the same table, page, Excel and JSON. `CLK startup <= 2 ms after 3V3` is the time from 3V3 having gone 90 % of the way from its low to its settled level to the first stable cycles of the clock. Stable means 4 cycles in a row, each period within 5 % of the settled period and each cycle reaching within 10 % of both levels, so a runt cycle at the start does not count; the settled period is the median of the second half of the capture. `at 50 %` at the end changes the 90 % of the rail. `CLK amplitude >= 2.8 V` is the high level less the low level of the settled clock, which is the second half of the capture; overshoot and undershoot do not count. The amplitude of a sine, also one with its tops cut, as a crystal or a TCXO gives it, is its peak to peak. Any other clock that stays at no level, because it rings all the time, can fail a least amplitude by its peak to peak and never pass one. `NRST release after 3V3 >= 1 ms` is the time from the rail reaching 90 % to the reset's rising edge at 50 % of its high level; add `at 70 %` for another level of the reset. Ranges (`1..5 ms`) and `[REQ-ID]` work as elsewhere. The channels have to be in one file. A clock that never settles, one whose swing still grows by more than 5 % from the third quarter of the capture to the last, a reset that never rises or that is already high in the first sample (it says "was already released when the capture began"), a rail that never reaches 90 %, a clipped channel, and a time within one sample interval of its limit are Not checked with the reason, and never a pass. Voltage does not trigger the scope, does not judge jitter or duty here (they have their own limits), and does not guess a channel. When the swing grows less than that, the start may be later by as much and by what two ADC steps hide, and that is a part of the doubt. An example is in `apps/voltage/examples/clock-reset`. Not tried on a real board yet.

**Vendor models.** A drawing can use a maker's SPICE model. Put the model file in the folder of the drawing and write one command on the sheet: `.include ua741.lib`, or `.lib discrete.lib BJT` for one section of a library file. Then use the model's name as the part's value (`Q2N3904`, `1N4148`, `ua741` on an op amp with supplies). Voltage reads `.model` cards (diode, NPN, PNP, NMOS and PMOS level 1, JFET, switches), subcircuits with `params:`, `.param`, `.func`, behavioural sources and POLY sources; values with suffixes, such as `IS=6.734f`, mean what the suffix says. The Problems tab then reads "Models used" and says which file, models, subcircuits and functions the run used, and the report says it too. What Voltage does not work out is refused and not guessed: a MOSFET of level 2 or 3 (or BSIM), a bipolar or diode of another level, a card it does not know (also inside a subcircuit), a formula in a model that cannot be worked out. The run then says Not checked with the model, the file and the line, and draws no curve. A model that stands in your file is used in place of Voltage's own of the same name. An example is in `apps/voltage/examples/vendor-models`, and `apps/voltage/tests/models/RESULT.md` says how far Voltage is from ngspice 45.2 on the same files. Not tried on a real board yet.

**Load step.** To see how a rail answers a sudden load, write three more kinds of line in the limits file: `3V3 dip <= 100 mV` is the largest drop below the rail's settled level after the step, `3V3 overshoot <= 80 mV` is the largest rise above it, and `3V3 recover <= 50 us` is the time from the step until the rail is back within 1 % of its settled level and stays there (`within 2 %` at the end changes the band). The settled level is where the rail is at the end of the capture, so capture for long enough. When the rail still moves over the last half of the time after the step, it may go all the way back to where it stood before the step: that distance is added to the doubt. A rail often settles a little lower under load, and scope noise moves its mean too. Voltage cannot tell that from a rail that is slowly on its way back, so the whole distance stays in the doubt, and a line can then be Not checked. Capture for longer after the step, so that the noise moves the mean less. When the rail moves by more than a tenth of the band from the third quarter of that time to the last, it also has to be back where it stood, to a quarter of the band, and slow down, else the line is Not checked. A move of 0.01 % of the level or less counts as still, so a rail that climbs even slower than that is judged by the level it has at the end, and a dip can then read too small. Noise can by chance hide a somewhat larger move too. A rail that stood above that level before the step comes down to it first: until it is there, only what rises higher than it stood is an overshoot, and the same the other way round for a dip. The step is the largest jump of the rail's current channel, `I(3V3)` or `3V3 current`, when it is in the same file; without one it is the rail's own largest drop. The row says which it used. Without a current channel, an overshoot or a recovery is Not checked when the rail rises before that drop by half of it or more, as at a power-up that rings or when a load is let go. It is judged when the rail stood within 1 % of its settled level, and within a quarter of the dip, for a tenth of the capture right before the drop. For the highest voltage write `3V3 max <= 3.6 V`. The rows stand in the same table, page, Excel and JSON as the other limits. A capture with no step, with two steps of similar size, with a rail that is still moving at its end (the recovery runs past the capture end), with a clipped channel, a band under two ADC steps, or a value within two ADC steps of its limit (a time: one sample interval and what one ADC step at the edge of the band can hide) is Not checked with the reason, and never a pass. So is a step that is only one or two samples wide, which may be a wrong number. A single low sample on a rail without a current channel still counts for the dip. A rail that moves by more than a quarter of its band over the last three tenths of the capture is still moving, and so is one that turns back there by more than its noise, as at the crest of a slow swing. When it moves less, Voltage does not work out how much is still to come: it takes as much again as a doubt. So record until the rail is flat. Voltage does not drive an electronic load, does not judge the stability of the loop and does not guess a settled level it cannot see. An example is in `apps/voltage/examples/load-step`. Not tried on a real board yet.

**Monte Carlo.** Give values as `{mc(1k,0.05)}`, add `.step param run 1 100 1` and a `.meas`. Click an empty place on the sheet: at the right stand the mean, standard deviation, lowest and highest of each `.meas` over the runs, a histogram and, with a limit, the yield. Try **Sample: Monte Carlo yield** under Examples.

**Loop margins.** Beside an AC curve that starts above 1 dB with a phase between -100 and 100 degrees and crosses 0 dB, Voltage gives the crossover, the phase margin and the gain margin, read as if the curve is the loop gain T. For a feedback circuit, plot T with a formula of two voltages at the place where you break the loop. Try **Loop gain and phase margin** under Examples.

**Channels of math.** Type `P = CH1 * CH2` under the curve of a capture and press **Add channel**. It is kept in `voltage-math.txt` beside the captures, one channel on each line, and applies to every capture of the folder. A sum can use `+ - * /`, brackets, `abs()` and numbers, and earlier channels of math; a channel whose name has spaces or other signs goes in quotation marks. The unit follows from the channels (V times A is W) or stands in brackets: `I [A] = CH3 / 0.1`. The channel is in every limit (`P max <= 10 W`), table, report and curve. A channel in W has its energy over the capture noted, one in A its charge. The doubt grows with what goes in: the steps of each channel and the accuracy you give are carried through. When one of its channels may be cut at the end of its range, so is the new one. Try **Sample: switch-on power** under Examples.

**Spectrum.** Press **Spectrum** over the curves of a run in time, or over the curve of a scope capture. Zoom in first to choose the time: the spectrum is of what is in sight. The curves show dB over 1 V (or 1 A) RMS, and beside them stand the strongest tones, the DC part, the resolution (1 over the time span) and the THD of the strongest tone with its harmonics 2 to 10. The window is Hann. The THD needs 5 periods. **Back to time** returns. Try **Sample: half-wave rectifier** under Examples.

**Rail budget from a schematic.** Open a KiCad schematic and press **Rail budget**. Voltage lists each power rail, what draws from it, and each regulator with its load, dropout and heat, as PASS, FAIL or Not checked. A rail is a net with a power pin, or with a voltage in its name such as `+3V3`. A part draws from the rail that its power input pin is on. Its current comes from a field `Supply current`, `Icc` or `Idd`, or from a line in `rail-budget.txt` beside the schematic, which you can also add in the window: `U3 120 mA`, `D1 +3V3 5 mA`, `load +5V 200 mA`. A current that is not there is Not checked, never zero, and the sum then says "at least". The same file takes `rail +3V3 3.3 V max 500 mA`, `ambient 40 C` and `regulator U1 dropout 2 V max 1 A theta 50 C/W tjmax 125 C quiescent 5 mA`. A switching regulator takes `efficiency 85 %`, and `from +12V to +5V` when its output goes through a coil, where the pins do not show it. `not regulator U9` is for a chip with a power output of its own that you do not count. Each capacitor between two rails, or a rail and ground, is held against its rated voltage (a field such as `Voltage`, or a value such as `10u 25V`) at 80 % of it, or what a line `derate 60 %` says. LEDs, resistors and connectors have no power pin: they are named as not counted until you add a line. **Copy as text** and **Save as CSV** give the table, and `voltage rails SCHEMATIC.kicad_sch --to rails.csv` does the same from the command line. Try **Sample: rail budget** under Examples. Not tried on a real board yet.

**Power budget.** To check that each rail is at its planned voltage, draws its planned current and that the supply is big enough, write the plan in `rails.txt` beside the captures: `rail 3V3  3.3 V ±3 %  max 450 mA  from 5V0`, `rail 1V2  1.2 V ±2 %  max 300 mA  from 3V3  efficiency 85 %` and `supply 5V0  5.0 V  max 1.5 A`. A tolerance can also be in volts (`±0.1 V`). Voltage takes the voltage of a rail from the mean of the channel named like it, and its current from the mean of `I(3V3)` or `3V3 current`; else from the Measured cell of a row with that name in a lab table (`*.lab.csv`) in the folder, with the error of the meter from its Meter ± cell (`0.5 % + 2 d`) as its doubt. Each row says which, and says so when no meter error is given. The measured current of a rail is its own, what its loads draw. Voltage adds the downstream current: what the rails fed from it take in (their power divided by their written efficiency) over this rail's voltage, so the rail is held to its max with both, and the page, the Excel table and the JSON show own, downstream and total in separate columns. The load on a supply is the sum, down the `from` lines, of (voltage x own current of a rail + what the rails fed from it take in) / efficiency, held against the supply's voltage times its max current. A rail without an efficiency makes the total of its supply, and the current of the rail above it, Not checked, since 100 % is never assumed. A circle of `from` is refused with the line where it closes. A `from` that names no rail, a missing measurement or a value without a unit is Not checked too. A capture with fewer than 16 samples passes nothing, and a FAIL in it stands. So is a rail whose current reads below zero, with every rail and the supply above it: the probe is then the wrong way round or its zero is off, and the row says so. A reading below zero that is within its doubt, or within 1 % of the rail's max in a capture or on a meter without its error, or within 1 % of the largest sample in a capture that shows no ADC step when no accuracy is given, counts as 0 A in a total. A capture that cannot be used, such as one with a blank sample, does not get this room when all its samples are below zero. Rows stand in the Limits table after the limits of `limits.txt`, with the margin, and exit codes are the same: 0, 3 fail, 5 not checked, 2 for a line of `rails.txt` that cannot be read, which names its number. Voltage does not measure, guess an efficiency, read a schematic for currents or change `limits.txt`. The budget is not part of the handover to Entropy yet. Not tried on a real board yet.

**Switch node of a converter.** In `converter.txt`, `switch rating 30 V` holds the highest sample of the switch node against the rating, and `dead time 10..60 ns` the stretch a diode drop below the low level before each rise. A probe of 10:1 on a channel set to 1:1 reads a tenth, and on a wide input range a tenth of 60 V looks like a real 6 V. So say the input of this capture on the line: `file switch sw.csv node SW vin 24 V`, or name its input channel, `file switch sw.csv node SW input VIN` (its mean is taken). The high level is then held against the topology at that input (a buck at the input, a boost at the output and a diode, a flyback at the input and the reflected voltage); a reading near a tenth or ten times that is Not checked, "Probe scale?". With only a range wider than 3 to 1 and no input, the rating is Not checked, "Give the input voltage of this capture". A diode drop before a rise does not stand in for the input: it is read through the same probe as the node. An input of the capture more than 15 % outside the input range of the specification is not believed either, since the same wrong probe may read both: Not checked, "Input voltage outside the specified range, probe scale?". A dead time is a stretch in which the node rests a diode drop below its low level: a plateau, flat or drooping one way, with an edge at each end. A spike or a ringing that dips below it before a rise is a dome, wider half way down than at the line and bent, and is not one; the dead time is then Not checked. So is a stretch of fewer than three samples. Noise on the low level is taken off with a running middle of up to nine samples before the stretch is looked at. A dead time on a low level with so much noise that the diode drop cannot be told from it is Not checked with that reason.

**Two interim rules for the switch node, until a final rule is chosen.** (1) The switch rating is judged only when the probe setting of each channel on the `file switch` line is stated: write `probe x10` (or `probe x1`, `probe 10:1`) behind the node, and behind the input channel when one is named, such as `file switch sw.csv node SW probe x10 input VIN probe x10`. It says that the scope channel was set for the probe that was on it, so the file holds the volts at that point. All the checks above still apply. Without it the rating is Not checked, "Probe scale not stated: state the probe setting of each channel". (2) A dead time limit is judged only from the two gate drives: `gate HS LS` names the gate of the upper switch, then of the lower one, such as `file switch sw.csv node SW gate HS LS`. On each edge the dead time is the time from one gate going below the middle of its own swing to the other going above it (read between samples, a tenth of the swing beyond the middle before an edge counts), and below zero when both are on at once, which fails any dead time limit. Measure the gates gate to source (a differential or isolated probe on the upper one): a gate measured to ground rides on the node. An edge whose other gate did not switch since the last one, or whose other end is outside the capture, is left out. From the switch node alone the dead time is shown as an estimate, the plateau described above, and its limit is Not checked, "add the gate channels".

**Anything that cannot be decided is "not checked" and never counts as a pass:** a file that was cut off or whose last row has no line break, samples beyond the screen, a curve that reaches the end of the converter, a file without a time or with one in an unknown unit, a channel that is not there, a folder in the folder with more tables, a row with a number behind the last column of the heading ("3,900" in a file with commas between its columns does that; empty cells and a remark in words at the end do not), a row with a number in a last column of notes, units, dates or times and something behind it, a file with a quotation mark that is not closed (the rows after it are then in one cell), an `.isf` file with more than one curve. On the command line, a line that cannot be read refuses the whole list. In the window the other limits are checked while you write, and the first line says which one was not read. Nothing is checked while the line of the accuracy or of a unit cannot be read, since it changes the others. Exit codes: 0 all passed, 3 a limit failed, 5 something was not checked, 2 it could not run.

**A scope's own file that Voltage does not read** (.trc, .tss, .psdata, .tdms, .h5, .mat, and a .wfm of another kind) counts as a capture that nobody judged. The folder then ends with exit code 5, and the words, the page, the JSON and the window say what to do: open it in the scope or its program, save each waveform as .csv, and put those files there in its place. A file without such an ending is told by its first bytes. A folder inside this one with captures in it counts as not read too.

**Too close to the limit to call** is not checked either. A scope writes its voltages in steps, and its own readout can be two steps away from its own file. A value within two steps of its limit is not checked. Neither is a time within one sample of its limit. An edge with fewer than two samples has only an upper bound, the time between the samples around it: it passes when that is not above an upper limit, and fails when it is not above a lower one. A flat line has no steps to see: 2 % of its value are taken then. Only the steps are counted, unless you give the accuracy: a wrong probe factor and peaks between two samples are never seen.

**The header is compared with the time column.** Some files give a sample interval above the data. When it is not the step of the time column, and rounding does not explain it (it never explains more than 12 %), the file contradicts itself: every limit that depends on time is Not checked, and the answer gives both numbers. These are rise and fall time, frequency, period, widths, delays, the recovery after a load step, limits for a part of the time, masks, and RMS or peak to peak with a `bandwidth`. Max, min, mean, duty cycle, the peak of a switch node over its rating and the dip and overshoot of a load step keep their result. The eye, the converter report, `voltage fit` and `voltage against` do the same, and `voltage align` refuses the file. Export the file again, or correct the line that is wrong.

- **What has to agree:** the sample interval, under the names that Tektronix, Siglent, GW Instek, OWON, Keysight, Yokogawa, LabVIEW and loggers use. Also a sample rate or a duration, when the header gives the number of samples too and the file has that many rows.
- **What is only a warning in the report:** a sample rate without that number, since an instrument can sample faster than it exports; a file with fewer or more points over the same time; peak detect and envelope files; a logger whose clock is not even and is within 10 % of its interval; more rows than the header lists. The time column is used and no result changes.
- **What is not compared:** seconds per division, the trigger point, and the horizontal unit of the screen. They say nothing about the step.

**The number of samples in the header is compared with the rows.** A file with fewer rows than the header counts was cut off, and nothing passes on it. `Memory length` and `Points` can be those of the scope, so they count only when the sample interval in the header is that of the file too. Fewer points over the same time are only a warning.

**One time for all channels.** When each channel has a time column of its own (`Time,CH1,Time,CH2`) and the times are different, every limit that depends on time is Not checked. Save each channel with its own time in a file of its own.

**The unit in the header is compared with the unit of the column.** When `Vertical Units` says V and the column title says mV, the channel is taken without a unit, and a limit in volts is Not checked. If you know that the numbers are in volts, write `CH1 unit V`. The same holds for a title and a row of units under it that name two units. When these are the units of the time, every limit that depends on time is Not checked. A file with one unit for each column (`Vertical Units,V,A`) gives each channel its own.

**Volts per division.** When the values of a channel go beyond 20 divisions of the scale in the header, the report has a warning: the probe factor may be in one of the two only. Smaller mistakes of the probe factor are not seen.

**Clipping** is seen where the file marks it (Keysight), where a curve goes over all 256 values of the converter, and where the file names the volts in a division (Tektronix TDS, Siglent). Elsewhere a clean square wave and one that was cut off look the same in the file. A limit that passes on a waveform that stays flat at its highest or lowest value then has a warning with it, in the window, in the report and in the terminal: look at that channel on the scope, and check that it is not cut off at the edge of the screen. `voltage units`, `voltage states` and `voltage conform` list the same warning, and a handover takes it along, so Entropy shows it with the boards. What was seen beyond a limit still fails, and is written as "at least 5.08 V". A curve that only happens to go over all 256 values (255 steps) is Not checked too, for example a rail with noise from a scope of more than 8 bits. Over 254 or 256 steps it is judged. One sample that was cut looks the same in the file, so Voltage cannot tell the two apart. Capture it again with more volts per division.

**Frequency** is given only when the curve repeats for one and a half periods or more, with its rises and falls equally far apart. A burst that rings several times in each period gets none, and its mean and RMS are of the whole capture. **Rise** goes from 10 to 90 % between the levels where the curve stays, so an overshoot does not make it longer. Every complete edge is measured: the slowest has to keep a longest time, the fastest a shortest. With fewer than two samples on the edge, the page says only what it is shorter than. A channel with only noise has no edge.

**Mean and RMS.** When the curve repeats, both are taken over its whole periods, and the answer names them: "1.65 V, over 2 whole periods from 495 µs". A scope that shows the mean of its whole screen can show a different number, because the screen seldom begins and ends at the same place of a period. In one capture the screen of a DS1054Z showed 1.61 V, and over the two whole periods in it the mean is 1.45 V. For the same number as Voltage, set the scope to the cycle mean and cycle RMS. For the mean of a part of the time, name it in the limit: `CH1 mean <= 1.6 V from 0 ms to 5 ms`. In that part, too, the whole periods are taken when it has one and a half of them or more. When no periods are named, the value is of the whole capture. In `--json`, `whole_periods` of a channel has their count and their start.

**Samples at an end that do not belong to the curve.** Some scopes write a few samples from before the trigger at the start of a file. A DS1102D wrote four of 8.40 V before a square wave of 3.2 V. They are left out for the levels, the frequency, the mean and the RMS when all of this is so: they are fewer than 1 % of the samples and all in one place at the start or the end, no other sample is in their half of the span, the rest covers a quarter of the span or more, and the curve repeats only without them. A note in the report gives their number. The file does not say whether they were real, such as an inrush. So max, min and peak to peak include them, a mean, an RMS or a level passes only when it also passes with them, and a limit on edges, cycles, phase or masks does not pass. In `voltage converter`, a switch node or a gate with such samples does not pass either. If they are not real, name the time of the rest in the limit, `CH2 rise time <= 1 us from 0 ms to 5 ms`, or save the capture without them. A ripple on a rail that was switched on is under a quarter of the span, so nothing is left out there. A simulated run never leaves anything out.

**How it was checked:** on 32 files with 81 channels: 28 of Rigol, Tektronix, Keysight, Siglent and LeCroy scopes and 4 whose files name no maker. The proof of each file is kept in `apps/voltage/proofs/scopes.json`, and the About page of Voltage says how many. 1,749 numbers and verdicts are the same as in a second program, which finds frequencies, rises and the steps of the converter another way: `tools/check/bench.py`. For two captures there is a photo of the scope's screen with its own readouts: the frequency is the same, and the highest value and the mean of the whole capture are within the two steps. In one channel that repeats, a burst with two rises in each period, Voltage gives no frequency and says so. One file gives no unit for its time, and its frequency was compared with `Time unit s` in the limits. Files of Rigol's DHO800 and DHO900 are read by one that somebody posted, and were not tried with a real one. Pictures are not read. The window was seen with eight of these files on a Mac; nobody has clicked through it on a job yet.

### A good capture under this one
A board behaves differently from the one that works. Save the same capture of both and lay one under the other.

In the window, under **Scope captures**:

1. Open the folder with the good capture, click the capture and press **This one is good**.
2. Click a different capture, or open a different folder. The good one stays marked. Its curve is the dashed line under the one that you clicked.
3. Read the line over the chart. It says where the two differ most, such as `Differs most at 2.41 ms: 2.10 V here, 3.28 V on the good one, 1.18 V apart.`, and the chart goes there. Without a difference it says `No difference over 37.5 mV.`, and when only a part was compared, `No difference over 37.5 mV in the 98.7 % that was compared.` **Biggest difference** and **First difference** bring you to the two places.
4. If the curves do not lie well over each other, choose how they are lined up: **First edge**, **Times in the files** or **By hand**. By hand, type a time such as `-1 ms`, or press minus or plus to move the good one by one sample.
5. **Stop comparing** takes the good curve away.

A second line has the warnings: the two could not be lined up, only a part of this capture was compared, a curve may be clipped, or one file has far fewer samples. When there is no difference and the good one was moved, it says how far. **Details** opens the rest: how the two were lined up, how far the good one was moved, how much of the time they differ, what was not compared and why, and the levels and first rise times of both. Click it again to close it.

A click on a result of a limit still shows the place of that result, now with the good curve under it. Limits, results and reports do not change. When the file of the good capture changes or is gone, the window says so and stops comparing. The window uses the units and the current probes in `limits.txt` of each folder. The command does not, so there the two can differ. Lining up on a channel of your choice or on a falling edge is only in the command.

On the command line:

```
voltage beside good.csv this.csv
voltage beside good.csv this.csv --on EN            # line up on the first rising edge of EN
voltage beside good.csv this.csv --as-triggered     # take the times as they are in the files
voltage beside good.csv this.csv --shift "-1 ms"    # move the good one by hand, here 1 ms earlier
```

For each channel that both files have, you get the place where the two differ most, the first moment where they differ, and the share of the time in which they do: `Differs most at 2.41 ms: 2.10 V here, 3.28 V or more on the good one within 2.00 µs. That is 1.18 V apart.` It gives no PASS and no FAIL. It shows where to look.

**How they are lined up.** This capture keeps its time and the good one is moved. There is one shift for all channels, so a rail that comes late after its enable is still late. The command always gives the shift, and in the window it is under **Details**: two captures can look the same after one of them was moved by 1 ms. So when the window finds no difference, it also says in its second line that the good one was moved, if that is more than two samples. The edge has to go from under 35 % to over 65 % of the levels of the good one, and its time is taken at 50 %. When there is no such edge, the answer says why, the times of the files are used, and the exit code is 5.

**What counts as a difference.** Each sample is compared with the lowest and the highest value that the other capture has shortly before and after it, two sample intervals each way. Less than that is not a difference in time. In volts there is a floor: 3 ADC steps, 6 times the noise of the good one, or 0.1 % of the peak to peak value, whichever is largest. More noise on this capture than on the good one is a difference. The answer names the floor. `--over "50 mV"` sets your own.

**What it cannot show:**
- Slow or bandwidth limited noise is estimated too small. Set the floor with `--over` there.
- Where a capture repeats with fewer than 50 samples in a period, noise cannot be told from the shape. It counts for a third of the peak to peak value of the good one at most, and a smaller difference can be under the floor. Capture it with a faster sample rate.
- Ringing with few samples in each period differs from the sampling alone: up to 1.3 % of its amplitude with 20 samples in a period, and 30 % with 4. Capture it with a faster sample rate.
- A pulse shorter than the sample interval of one file is not in that file. The answer says so when one file is much coarser than the other.
- The first and the last two sample intervals are not compared. Beside a much slower file that can be most of a short capture. When it is more than 1 %, the answer says how much was compared. A stretch without samples or without numbers is not compared either, and the answer names it.
- The command does not read `limits.txt`. Its units and probe factors are those of the files.

Exit codes: 0 compared, also when they differ; 2 could not run; 5 something was not compared, or the two are not lined up as you asked.

### Files of a temperature logger
`voltage thermal LOG.csv PARTS.csv` reads the export of a logger as it is. Title lines above the heading may stay: the heading is the first line that has every column named in `PARTS.csv`, and the output says which line that is. Numbers above it that look like samples are refused, since the file then has two tables. When the logger stopped for a while, the result is Not checked with the two clock times of the file: "There is no sample from 10:47:00 to 11:04:30, where one comes every 60.0 s". With a `Date` column beside the clock, a stop of a whole day is found too. When its dates are blank or not recognized, such as `24 Dec 2026`, the result is Not checked: write them as `2026-12-24`.

### Files of an EMC receiver
`voltage emc` reads the export of a receiver as it is: title lines, headings such as `Frequency (MHz)` or `Level (dBµV)`, semicolons and decimal commas. Columns of a limit or a margin are named as not used.

```
voltage emc qp.csv av.csv --kind conducted --limit B --detector both --rbw 9 --unsure 2 --factors none
voltage emc plus=plus.csv minus=minus.csv --lines plus,minus --kind conducted --limit B --detector both --rbw 9 --unsure 2 --factors none
```

- **Both detectors, one result.** With `--detector both` the quasi-peak and the average levels are two columns of one file, or two files. Which file is which comes from the heading or from a title line such as `Detector: Average`. When the files do not say it, write `--detector quasi-peak,average` in the order of the files. A column `Detector` with `QP` or `AV` in its rows is read too, and so are names in the line above the units. A file that names a different detector than the one you typed is refused, and so is one that names two for one column of levels.
- **Every line of the port.** The limits are for each line, L and N or plus and minus. Name them with `--lines`, and a line without a scan is Not checked, and so is the whole. A file whose title or `Line` column names a different line is refused. Without `--lines` the output says that one line was scanned.
- **Steps of the scan.** A narrow line between two points reads too low on both: about 6 dB in steps of the whole bandwidth, 1.9 dB in steps of 5 kHz with 9 kHz, and 1.5 dB in steps of half the bandwidth. At an end of a band there is a point on one side only, so the step from there to the first point counts twice. When that is more than the room under the limit, the result is Not checked. When it is more only together with `--unsure`, the band passes and a note beside it says so. Scan in smaller steps, with a point on each end of a band.
- **The table of factors.** Between two rows the factor is worked out. When most rows come evenly, in MHz or in parts of a decade, and some are missing, the band is Not checked, and the reason names the gap. One or two missing rows are not seen. Missing rows are also not seen in a table with uneven steps, such as 1, 2 ... 10, 20, 30 MHz, or in one that is too coarse everywhere: put a row at each resonance of the antenna.
- `--factors none` says that the levels are already corrected for the LISN, the cable and the amplifier.

### One restricted substance
`voltage substances BOM.csv DECLARED.csv --only lead` answers a requirement on one substance. The other nine are listed as not asked, and do not make the result Not checked. If one of them is declared over its limit, the output says so. The result is not a declaration for RoHS: for that, leave out `--only`.

The amounts are in a column `ppm`, a column `%`, or a column `Amount` with the unit in each cell (`0.08 %`, `800 ppm`). An amount of an oxide, such as `PbO`, is worked out as its metal, and the output lists each one: "0.1 % of PbO is worked out as 928.32 ppm of Pb". Other compounds are refused.

### The BOM of a schematic against another BOM

`voltage bom SCHEMATIC.kicad_sch --compare BOM.csv` compares each reference: value, footprint, part number, manufacturer, LCSC number and rated voltage. The rated voltage is a column or a field named `Rated voltage`, `Voltage rating` or `Voltage`. `50 V` is the same as `50V`, and `6V3` the same as `6.3 V`.

Many schematics have no part numbers. The output then says so once, with how many part numbers of the BOM are not compared, and the result is Not checked (exit code 5), or FAIL when something else differs. The same is true of a rated voltage that only one of the two names. A BOM without references can only be compared by part number: when the schematic has none, the compare is refused (exit code 2).

### The dead time of a motor bridge

A folder for `voltage converter` may hold only gate drives. Then `converter.txt` needs no `vin`, `vout` and `rated`:

```text
name Bridge, dead time
dead time >= 200 ns at 2.0 V
file switch u.csv gate CH5 CH6 phase U
file switch v.csv gate CH5 CH6 phase V
```

`gate CH5 CH6` names the upper gate, then the lower one. With `at 2.0 V` both gates are timed where they go through 2.0 V. Without it each is timed at the middle of its own swing, which can give a different time and a different answer. Each phase has its own row, such as "Dead time of phase U at 2.00 V". The row names the worst edge, "CH5 off to CH6 on", with its place in the capture, and the shortest time of the edges the other way.

The uncertainty has two samples and the time that each edge takes to go clearly through the level. A level that is not clearly between low and high, a gate that comes to the level and does not go through it, a copy of the capture of a different phase, and a capture with only one of the two edges are Not checked. When both gates are on at once, the time is below zero and the line fails.

For a single dead time between two edges of one file, `voltage bench` has `dead time from CH6 falling through 2.0 V to CH5 rising through 2.0 V >= 200 ns`. Write the word `dead`: without it the line is a delay, and both gates on at the start of the capture do not fail it.

### Several units, and low-power states
`voltage units boards/` holds the captures of several units, a folder for each, against one `limits.txt`: the worst unit, the spread and the margin of every limit. The spread is that of the units that you measured. It is not a yield.

`voltage states FOLDER` checks each low-power state. Put a `states.txt` beside the captures:

```
accuracy 1 %
state Sleep: board.csv from 10 ms to 50 ms
3V3 mean 3.2..3.4 V
I(BAT) mean <= 20 uA
```

Every state needs a limit in V and one in A. The capture does not show that the firmware really was in that state: you say so in the file.

### A product against its specification

`voltage conform requirements.csv FOLDER` holds a product against its specification. `requirements.csv` has the columns `ID` and `Requirement`. The folder holds the captures of one product, and each line in `limits.txt` names its requirement at the end: `3V3 mean 3.2..3.4 V [PWR-001]`. A requirement passes when all results that name it pass. One without a result is Not checked, and so is the whole. Read for yourself that each limit says the same as its requirement: `--to page.html` puts them side by side.

## Draw a schematic for a PCB
Under **Tools** click **Board schematic (KiCad)**. The file is a KiCad schematic, so you can continue in KiCad at any time. The line at the bottom says what to do next.

- Type in the list on the left to find a symbol: `res`, `ldo`, `conn 4`, `+3V3`. If KiCad is installed on this computer, its libraries are searched too. The preview at the pointer shows the schematic as it will be after the click.
- **W** draws a wire from pin to pin. The pin that the wire will connect to is named at the pointer before you click. Click an empty spot to add a corner.
- **P** places a power symbol, **G** a ground, **N** a net label, **Q** a no-connect flag.
- Drag a component and its wires stay connected. **R** rotates, **M** mirrors horizontally, **Shift+M** vertically. Double-click to edit the value.
- The last command is shown at the bottom. Edit it and press Return to repeat it with the new values.
- **Ctrl+Shift+P** finds a command by name. It also accepts the commands below.

On the right is the result of the ERC (Electrical Rules Check): unconnected pins, short circuits between power symbols, output pins connected together, nets without a power output, labels on fewer than two pins, duplicate references, wire ends close to a pin, and more. The list under the result names every check that ran and what was not checked, with the names of the nets that this applies to. **Voltage runs fewer checks than KiCad. Run KiCad's ERC before you order.** Whether the circuit is correct is your decision.

Voltages are shown on the nets and updated after every change. Blue ones are simulated (DC operating point). Gray ones are assumed from the name of a power symbol. A net without a DC path to ground has no voltage, so none is shown, and the panel on the right says why. A capacitor is not such a path.

The same on the command line, for you or your agent. All commands are done, or none:

```
voltage draw supply.kicad_sch "place R at 101.6,50.8 value 10k" "power +5V at R1.1" "power GND at R1.2"
voltage draw supply.kicad_sch --json            # components, nets, wires and the ERC result
voltage draw supply.kicad_sch - < commands.txt  # one command per line
voltage parts ldo 3.3                           # find a symbol
```

A position is `x,y` in millimeters, with y pointing down, or a pin: `U1.VOUT`. The other commands are `wire`, `label`, `no-connect`, `junction`, `move`, `rotate`, `mirror`, `delete`, `value`, `reference`, `footprint` and `annotate`. Identify an item by its reference, its id, or a position on it: `delete 80.01,50.8` deletes the wire there. `--json` lists components, wires, labels, junctions and no-connect flags with their ids. The older words `turn`, `name` and `number` still work.

**No command changes the netlist silently.** Wires and power symbols move with a component. When a component is deleted, the power symbols and net labels that were only on its pins are deleted too, and this is reported. A new component that is placed on a label or a wire reports the net of each pin. A rotation or a mirroring that would connect or disconnect nets is refused, with the pins named. Add `anyway` to do it all the same. A component that is moved onto a different pin is connected to it, and this is reported. Exit codes: 0 no ERC errors, 1 ERC errors or a changed netlist, 2 not done, file not changed.

**Undo:** `voltage draw supply.kicad_sch undo` reverts the last run. Run it again to redo. The previous version is kept as `supply.kicad_sch.before`. `--to TRY.kicad_sch` tries commands on a copy. Several agents of one user can work on one file on one computer: each run waits for the one before. When another program saves the file in between, that save stays, and the run ends with exit code 2. When a run or an undo cannot write the file, it and `supply.kicad_sch.before` stay as they were, and undo still works.

**Which KiCad opens it.** A new schematic is written in the format of KiCad 8 (`20231120`). KiCad 10.0.8 opens it: that is tested. KiCad 8 and 9 know this format too, but it was not tried with them. KiCad 6 and 7 are older than the format. We have not tried them either, so expect them to refuse the file: KiCad 10 also refuses a file that is newer than itself. Your schematic keeps the format that it has: one from KiCad 6 stays in the format of KiCad 6.

**KiCad and back.** Save in KiCad and continue here. Voltage keeps a list of your own schematics on this computer, with the id that each received when it was created and its location. What the file claims about itself is not used. Close the schematic in KiCad, or reload it there, before you change it here.

**Files from other people are never overwritten.** Open one, click **Edit a copy**, and save it with a new name. This also applies to your own schematic on a second computer, and to one that was moved and then changed. Anything in a file that Voltage does not support is kept unchanged. Files from a KiCad newer than 10.0 open read-only. A file that is write-protected is not changed. If the file name is a link, the real file is changed and named.

**Check the pin numbers against the data sheet before you order.** Our transistors have the SOT-23 pinout, the regulator the 1117 pinout, the op amp the MCP6001 pinout. Other packages have other pinouts. Voltage does not check capacitor values against the data sheet of a regulator.

**How this was tested:** with KiCad 10.0.8. A 5 V to 3.3 V supply was drawn with commands only. KiCad's ERC reports no errors, and the netlist is the same. Of 20 faults added to it, 16 were found by both, 3 only by Voltage, and one by neither: an LED with reversed polarity. 89 schematics from other people, KiCad 6 to 10, are saved byte for byte. A new value in 76 of them changed nothing else, and KiCad exported the same nets. 283 components in them were moved: the nets did not change, or Voltage reported what was connected. In four real circuits with 44 components, every component was rotated by 90, 180 and 270 degrees, mirrored both ways and moved one grid step each way: 396 changes. 387 left KiCad's netlist unchanged, 9 rotations of large components were refused with the reason. The window does not draw on several sheets or change a board. On the command line, `voltage sheet` adds a sheet, and `arrange` and `update` write a changed copy of a board ([every command](commands-voltage.md)). Voltage does not draw buses or route tracks.

### Give it to the layout

```
voltage netlist board.kicad_sch --to board.net
voltage footprints board.kicad_sch
```

The first writes the netlist for KiCad's board editor (File, Import, Netlist), and reads the saved file back: every net, pin, value and footprint. The second holds every footprint against the library that the project's `fp-lib-table` names, or the one that came with KiCad, or `--library FOLDER`. A pin without a pad is a FAIL. A library that is not on this computer is Not checked. That the land pattern fits the part you buy is not checked: hold it against the data sheet.

### Make a footprint from the data sheet

```
voltage land My.pretty SOT23-5 drawing.csv --symbol My.kicad_sym:LDO
```

`drawing.csv` has the columns `Item,Value`, in mm, and you type the dimensions of the recommended land pattern from the data sheet. None is built in. `Kind` is `dual`, `quad`, `sot`, `bga` or `row`. This is a part with 5 pins, three on the left and two on the right:

```
Item,Value
Kind,sot
Pins,5
Pitch,0.95
Span,2.6
Pad length,1.1
Pad width,0.6
Body length,2.9
Body width,1.6
Courtyard,0.25
```

For `bga` give `Rows`, `Columns`, `Pad diameter` and, when some places have no ball, `Without`, such as `A1 D4..F6`. `Pins` is the number of balls and has to match. The numbers above are an example and not those of your part. The file is read back before it is written, and `--symbol` compares its pads with the pins of your symbol. The [list of commands](commands-voltage.md) has every item.

### Review it

`voltage review board.kicad_sch --sheet review.csv` runs the checks that Voltage has, and writes a sheet with the points for a person. Fill in `Answer` (ok, not ok, n/a) and `By`, save it as CSV, and run the command again. `--list points.txt` takes your own points, one on a line. While a point is open the exit code is 5, and also when all are closed, for then the review rests on a person's word. When the schematic changes, the old answers no longer count: start a new sheet.

### Change it

```
voltage change old.kicad_sch new.kicad_sch --tests tests.csv --sheet retest.csv
voltage change old.kicad_sch new.kicad_sch --tests tests.csv --sheet retest.csv --record revisions.csv --rev B --by "Ada" --why "FB was too low"
```

It lists what changed, the nets it touches and the components on them, and the tests to do again. `tests.csv` has the columns `Test`, `On` (nets or components, such as `+3V3 U1`) and `Requirement`. A touched net that no test names is said. Only the wires are followed: what a chip does with a change on its other pins is for you to look at. Fill in the retest sheet as you test. `--record` adds a line with the date, both versions, the changes and how the tests stand.

## View a KiCad board
Open a `.kicad_pcb` or a `.kicad_sch` from KiCad 6 or later. A board opens for editing: see [Edit a board layout](#edit-a-board-layout). A schematic that you created in Voltage on this computer opens for editing. Every other one opens read-only with the reason, and **Edit a copy**.

- **Layers** on the left: click one to show or hide it. **Show back** shows the back side.
- Click a track or a pad to highlight its net. On the right are the net's length, the width of that track, and every component on the net.
- Type a reference or a net name to go there.
- A schematic lists its components and its sheets. Click a sheet to open it.

Above the board are its size, the number of copper layers, the holes and the minimum track width. Above a schematic are its components and nets, with all sheets below it. Where nets cannot be followed, because of a bus or because the sheet belongs to a larger project, there is no number of nets and the reason is shown.

**How this was tested:** all 20 boards and 116 sheets in KiCad's own examples open, the largest with 85 MB in half a second. 99.6 % of the symbol pins meet a wire, a label or a different pin. The view has not been compared with KiCad's own. Not shown: dimensions, images, and copper zones that were not filled.

**Mounting holes.** `voltage measure board.kicad_pcb --between H1 H2` gives the distance between the centers of two holes, the part across and up or down, and the distance from edge to edge. The reference alone names the hole of a footprint whose hole has no pad number, and the large hole of one with a ring of vias. A footprint with more holes than one, such as a connector, has `J1.hole1` and `J1.hole2`; the program lists them when you write `J1`. A hole goes with a pad (`H1 R1.1`) or a place (`H1 10.5,20`) too. `voltage place` lists the mounting holes with size and place below its result. They are not in the placement file.

**The files for the board house (command line only).** `voltage gerber-check FOLDER HOUSE.csv` reads the Gerber and Excellon files that you are about to send, from any program, and holds them against what your board house can make. Unpack the ZIP first and name the folder. It says PASS, FAIL or Not checked for each of these: every file read to its end, every layer there, the outline closed, copper and holes inside it, and for each copper layer the narrowest drawn track and the narrowest gap, then the smallest drill and the least wall between two holes or slots, each with its place on the board. `HOUSE.csv` is the table of `voltage fab`, or type the numbers: `--track 0.15 --gap 0.15 --drill 0.3 --wall 0.5`. No number is built in: one that you do not give is Not checked, and the command ends with 5. `--layers 4` says how many copper layers you order. `--without mask` and `--without holes` are for a board that has none. The whole width of each drill has to lie inside the outline, not only its middle. A module with plated half holes on its edge says how many there are: `--half-holes 24`. Then exactly 24 have to be there, their pads may reach over the edge too, and a hole that is not plated still may not reach over the edge. Three or more small ones in a row on the edge, 1 mm or less and not plated, are Not checked: boards are broken off along such rows. A hole in a loop inside the outline is Not checked: a cutout and a board in a panel are drawn the same way. `--to page.html` writes the report with the SHA-256 of every file, so that you can show later which files were checked.

A layer that is not read exactly gets no PASS for its track and gap. That is so for shapes that take copper away (clear polarity, as some programs write their pours), for copies by step and repeat, for a plane drawn as its gaps, and for a file without its end. It does not know nets, so it sees no short and no open; annular rings and mask openings are not in it. The narrowest track is that of the drawn lines. Filled areas are held against the same limit, for some programs write their tracks that way: one that may be narrower somewhere, in a neck or in a spike sharper than 40 degrees, makes the check Not checked and names the place. Look at the files in a Gerber viewer too. An example is in `apps/voltage/examples/gerber-check`.

## Edit a board layout
Open a `.kicad_pcb` from KiCad 6 to 10, or **Sample: board layout** under Examples.

- **Move:** drag a component. It goes by the grid that is set at the right. Type X, Y or the angle to place it exactly. R rotates it by 90 degrees, and the button beside it puts it on the other side of the board. Tracks stay where they are.
- **Draw a track:** press X, click a pad, a track or a via, click for corners, and click a pad of the same net to finish. Double-click ends it in an empty place. L goes on with the next copper layer and places a via. Esc cancels the track, and Esc once more puts the tool away.
- **Delete:** click a track or a via and press Delete. Shift-click selects more.
- **Undo** and **Redo** go through every step. The history is on the right.
- **Save** writes the file. The board as you opened it is kept beside it as `NAME.kicad_pcb.before`. When KiCad saved the file meanwhile, nothing is written over.

Thin lines show the connections that are still missing, and the list on the right names them. Copper of different nets that touches is listed as a short circuit. Pads with copper of a shape that Voltage does not understand, and blind, buried and micro vias, are named as Not checked. A track that would touch a different net is refused, and one that is nearer than the clearance is drawn and named. Clearance, width and via size come from the net class Default of the `.kicad_pro` beside the board, or are 0.2 mm, 0.2 mm and 0.6 mm with a 0.3 mm hole.

```
voltage board sensor-supply.kicad_pcb                                  # what is not connected
voltage board sensor-supply.kicad_pcb "move R1 to 110,112" "rotate R2 180"
voltage board sensor-supply.kicad_pcb --to try.kicad_pcb "track C1.1 U1.3 width 0.4"
```

**Not there yet:** filling copper zones (press B in KiCad after a change), adding or removing components, updating the board from the schematic, pushing tracks aside, arcs, net classes other than Default, keepout areas, and drawing the board outline. Run KiCad's DRC before you order.

## Simulate a KiCad schematic
You do not have to redraw the circuit. On the command line:

```
voltage bring board.kicad_sch
voltage bring board.kicad_sch --volts VCC=5 --volts VIN=12
voltage bring board.kicad_sch --to board.asc
```

In the window: open the schematic, press **Simulate** at the right, and read the voltages there. **Open as a circuit** gives you the drawing for a run in time.

Voltage follows the wires, labels, power symbols and sheets as KiCad does and simulates the components that it supports. The result is the DC operating point: the voltage of every net, the current of each supply, and every component that was not included, with the reason. Use it to check a divider, a pull-up or a feedback pin before you order. `--to` saves the circuit as an LTspice schematic with the components in the same places, for transient, AC and sweep analysis. A name that ends in `.cir` gives a netlist.

To compare with the board: `voltage bring board.kicad_sch --sheet bench.csv` writes the table of the nets. Fill in the column `Measured (V)`, and `Meter ±` such as `0.5 % + 2 d`, then run `voltage bring board.kicad_sch --measured bench.csv --tol "5 %"`. Each net is PASS, FAIL or Not checked. A net that has no row in the table is Not checked too, also a named one whose voltage could not be worked out; a supply without a row is only named. `--report page.html` or `.xlsx` saves it. Without `--tol` nothing is judged.

- **Supply voltages** are assumed from the names of the power symbols: `+3V3` is 3.3 V, `VBUS` is 5 V. For names such as `VCC`, enter the voltage with `--volts`. All grounds are treated as one ground.
- **Values** are read in the usual forms: `4k7 1%`, `100nF/50V`, `R1206_10K_1%`. An ambiguous value is not used, and this is reported.
- **Components**: resistors, capacitors, inductors, ferrite beads, fuses, diodes, LEDs, Zener diodes, bipolar transistors, MOSFETs, op amps, batteries and sources, with KiCad's simulation fields. A transistor without a model is simulated as a similar one, and this is reported. Model files next to the schematic are used.
- **ICs, connectors and switches** are not included and draw no current. A net that depends on an output of an IC has no voltage, and the reason is shown with the pin. The same applies to a component whose value is not recognized, and to a supply whose voltage is not known. The same applies to a net that only diodes lead to. A net with a power symbol such as `+3V3` keeps its voltage.
- **Buses are not followed.** Nets that are connected only through a bus are separate here, and the result says so. A bus without names such as `D[0..7]` joins nothing in KiCad either.

**How this was tested:** on 20 of KiCad's own example projects. In 17 of them all 2,459 pins are on the same net as in KiCad's netlist. The other three connect 128 of their 1,719 pins through buses. Six operating points agree with ngspice within 0.2 %. Boards with many ICs have few voltages here, because most nets depend on an IC: in the 20 projects, 74 of 353 nets have one. To repeat it: `tools/check/kicad.py`.

## Chip designs
**HDL project** on the start page, or **Open HDL project…** in the **File** menu, takes a folder with Verilog, SystemVerilog or VHDL. **New HDL project…** makes a small one with tests: a light that blinks, and a sender for a serial line.

- At the left are the tests, then the modules. A test is a module without ports that begins by itself, with an `initial` block.
- **Run all** runs every test, **F5** the one in front. Voltage uses Icarus Verilog for Verilog and GHDL for VHDL. When one is missing, the line that gets it stands at the right.
- A test passes when it says so, with `PASS` or `0 errors`, and fails with `$error`, `$fatal`, or words like `FAILED`. A test that says nothing is called that: it ran, and checked nothing.
- After a change of the design the marks go grey, until the tests ran again.
- You do not have to write `$dumpvars`. Voltage records the waves by itself.
- While you type, a list offers what can stand there: names of the file, modules with their ports, and blocks. **Tab** takes one. **Enter** does so too once you went through the list by the arrows, and else begins a new line. **Ctrl+Space** asks for the list. Behind a dot in a connection stand the ports that are left. Mistakes are marked beside their line before you save.
- In the waves, the wheel goes closer, a drag moves, a press sets a cursor and **Shift** a second one. The arrow keys go to the next change of the signal that is picked.
- **Read** UART, I2C, SPI or CAN: press the signals that it asks for, and what was said stands in a row of its own. The mode of SPI is found from the lines, or you pick it.
- After a second run, the signals that are other than before stand at the right. The first one is the one to look at.
- **Synthesis** is a tab beside Simulation. It runs Yosys on the module at the top, for generic gates or for iCE40, ECP5 or Xilinx 7 series, and says what it came to: cells, LUTs and flip-flops, with each kind of cell below. On ECP5 a carry cell counts as 2 LUTs and a 16 x 4 RAM as 6. Yosys is a separate program that Voltage never installs: when it is not here, the page says so and gives the line that gets it (`sudo apt install --no-install-recommends yosys` on Linux, the OSS CAD Suite of YosysHQ on Windows and macOS). Mistakes and warnings stand at their file and line, and a press opens the file there. This is synthesis only: nothing is placed, nothing is routed, nothing is timed, nothing is fitted into a device, and the counts do not say that the design works on a board. Save report and Export to Excel name the target. In a terminal: `voltage synth FOLDER [--top NAME] [--target generic|ice40|ecp5|xilinx] [--json] [--trust]`. It asks before it runs in a folder that you have not trusted: once in a Git repository, and after each change in a folder without Git; in a terminal, trust the folder first or add `--trust` for one run. Exit 0 synthesized, 2 bad input, 3 Yosys found mistakes, 5 Yosys is not installed or nothing was checked.

A `.vcd` file opens as waves alone, and so does the CSV file of a logic analyser.

## Calculators
**Ctrl+K**. Pick one, write the numbers as you would on paper (`4k7`, `100n`, `0.2 mm`), and the answer follows. Under each title stands the formula or the standard that it uses.

### From a board or a sweep
`voltage impedance board.kicad_pcb --ohms 50` gives the trace width on every copper layer, from the stackup in Board Setup. A layer that the board does not call a power layer has to be named with `--plane`. Solder mask is not in it: ask the board house for its own width.

`voltage compensate plant.csv --crossover 10k --margin 60 --gbw 10M --bottom 3.3k --least 45` gives the resistors and capacitors around an error amplifier that inverts (type I, II or III). The sweep is that of the plant alone, from the output of the error amplifier to the output of the regulator. How the plant changes with load, input voltage and temperature is not in it.

## For your agent
`voltage mcp --root FOLDER` is an MCP server for Claude Code, Codex or any other client. This is new and has not been through a full test run.

```
claude mcp add voltage -- voltage mcp --root /path/to/project
```

The agent can list the files that Voltage reads, read and simulate a KiCad schematic, run the board check and the bench check, check a drawing against its limits, compare two BOMs, measure a capture and use the calculators. Then ask, for example: "Does the KiCad project in this folder pass its board check? Say what was not checked."

- **Read only.** It writes no file, starts no program and reads nothing outside FOLDER. A link that leads out of it is refused.
- A check answers PASS, FAIL or Not checked with the reason. A tool that only reports gives no result of that kind.
- An answer about files has their SHA-256. It covers every file that was read: also the other sheets of a schematic, the model files, and the limits files of a drawing.
- A folder of captures without limits is Not checked. This server does not read a file above 64 MB, and stops a simulation after 2 minutes: neither gives a PASS.
- The commands and the window read a capture of up to 2 GB (2,048 MB), and `voltage converter` one of up to 1 GB. For a capture above 64 MB, let the agent run `voltage bench FOLDER --json`, or run it yourself. A file above 2 GB is named as not read there, and is never a PASS.

The steps for other clients are in `apps/voltage/examples/agent/README.md`.

## The serial line of a board
**Serial monitor…** (`Ctrl+Shift+M`) shows what a board says. Numbers in its lines become curves: `temp=23.5 hum=40`, rows with commas, or what the plotter of Arduino reads. **Save as CSV** writes them to a file, which Entropy and any spreadsheet open.

## The lab table
Compare by hand, simulated and measured. Pick what to compare, type your own numbers, and see how far apart they are in percent. It is saved as `NAME.lab.csv` beside the drawing. When that file cannot be written, the window says why, and asks before you leave the drawing.

**A page to hand in (command line).** `voltage lab DRAWING.asc --to lab.html --to lab.xlsx` makes a page of the circuit lab from the drawing and its `NAME.lab.csv`: the working, a table of by hand, simulated and meter numbers, and the curves. Add two columns to the lab table: `Simulated` (when empty, Voltage works it out again) and `Meter ±`, how far the meter may be off, written as on its data sheet: `0.5 % + 2 d` (a percent of the reading and two counts of its last digit) or `0.02 V`. The two numbers agree when they are no further apart than that. **Without a `Meter ±` nothing is held**: the page says "not checked". Exit codes: 0 all agree, 3 one does not, 5 something is not checked, 2 it could not run. An old table of three columns is read as it was. The window has no button for this yet.

**A number from a table of measurements.** `voltage fit ohm.csv --x 'V (V)' --y 'I (mA)' --model line --expect 'slope=0.2128 mA/V ± 5 %'` fits two columns by their headers and gives each number with its 95 % interval. Models: `line`, `exp` (a step: cut it at the step with `--from 0`, and `tau` is the time constant with its error), `saturation`, `power`. `--y-power 2` fits the square of a column. `--derive 'emratio N=130 R=0.1475±0.0005 m I=1.50±0.01 A'` turns the slope of r² against V of a Helmholtz pair into e/m, with errors that add in quadrature. A column whose header names no unit takes `--x-unit` or `--y-unit`. A verdict is held when the fitted value is inside the expected value plus or minus the tolerance and the ± of its interval is not more than the tolerance. For a line it may be up to twice the tolerance, as a table of a few readings has, and a note then says that the true value can lie outside. With `saturation`, `--x-from` names the step, also when the file begins later. It is crossed when the value is further away than the tolerance and the interval together, and not checked between the two. It is never held when the fit has a doubt of its own, when R² is under 0.9, when fewer than 2 degrees of freedom are left (a number inside the interval but outside the tolerance is not an agree). A crop `--x-from 2ms` is read in the unit of the column. A file from Excel with decimal commas (cells divided by semicolons or tabs) is read. The error counts no error in x and weighs no point by its meter. The same fit holds Entropy's Fit, and both are held to NIST's certified values.

**An RC step, from the capture to the page.** `voltage sample rc-step FOLDER` writes `rc-step.csv`, a capture that nobody measured: 5 V through 10 kΩ and 100 nF, read in 8 bits with noise. Then `voltage fit rc-step.csv --x 'Time (s)' --y 'CH1 (V)' --model exp --x-from 0 --r '10 kohm +- 1 %' --c '100 nF +- 5 %' --to rc.html --to rc.xlsx` gives tau with its 95 % error and holds it against R × C, whose tolerance is the two parts' as a worst case (here 6.05 % over and 5.95 % under: both high is (1+r)(1+c)−1, both low is 1−(1−r)(1−c)). The parts are the ones typed from their labels, not measured, and the page says so. Cut at the step with `--x-from`: without it the fit is a doubt and never an agree, since even a few flat samples before the step move tau by more than the printed interval. Held means: the fitted tau is inside R × C plus or minus the parts' tolerance. It does not count the generator's output resistance or the probe's load, which add to R and C. `--title`, `--author` and `--company` put a title, a name and a company on the page and in the workbook. The page has a table of inputs (R, C and their tolerances, the model, the crop, the file and its SHA-256), the data with the fit drawn over them, and the residuals with a zero line, both with axes and units. The workbook has a sheet of every point (time, measured, fit, residual) and number formats. A file that begins `Made up by Quarter` says so on its page. With your own capture, name its two columns with `--x` and `--y`.

## Keys
| Key | Does |
|---|---|
| Ctrl+N, Ctrl+Alt+N | New schematic, new KiCad schematic |
| Ctrl+O | Open file… |
| Ctrl+Shift+K | Check scope captures… |
| Ctrl+K | Calculators |
| Ctrl+Shift+M | Serial monitor… |
| Ctrl+S, Ctrl+Shift+S | Save, save as |
| Ctrl+E | Save report… |
| Ctrl+Z, Ctrl+Shift+Z | Undo, redo |
| Ctrl+C, X, V, A | Copy, cut, paste, pick everything |
| W, G, N | Wire, ground, name a wire |
| P, Q | Power symbol, no-connect flag (KiCad schematics) |
| R, M, Shift+M | Rotate, mirror, mirror vertically |
| Shift+R, C, L, V, D | Place resistor, capacitor, inductor, voltage source, diode |
| V | Edit the value (KiCad schematics) |
| Alt+Up, Alt+Down | Value of the picked part one step up or down (circuits) |
| T | Add a curve, such as V(a,b) (circuits) |
| K | Keep this run to compare (circuits) |
| Delete | Delete what is picked |
| F | Zoom to fit |
| S | Steps to the answer |
| F5 | Work it out, or run the test |
| Shift+F5 | Worst case of the limits (circuits), run all tests (chip designs) |
| Ctrl+Shift+A | Ask an agent about this circuit |
| Ctrl+Shift+P | Find a command |
| Ctrl+, | Settings |

On a Mac, Cmd takes the place of Ctrl. [All settings and keys](settings.md).

## When something is wrong
Voltage circles the place and says it in words: no ground, a wire that nothing holds, a loop with no resistance, a part with no model.

## Files
Drawings are LTspice's `.asc` files: plain text that Git can follow. Yours open here, and go back. What Voltage does not know in a file is kept as it was. Parts that Voltage does not know yet are drawn as a box and named.

Saving never replaces a file that is read-only: use **Save as…** with another name. When the file name is a link, the file that it leads to is saved, and the link stays.

## What it knows
R, L, C, coupled coils, sources, diodes, LEDs, Zeners, bipolar transistors, MOSFETs, JFETs, op amps, switches, sources by formula, subcircuits and parameters. Models from a file beside the drawing are read with `.include`. 

**How it was checked:** against theory, and against ngspice on 13 circuits. Twelve stay within 0.4 % of full scale at every point. The thirteenth, an oscillator, switches the same number of times, with each switch at most 0.5 µs apart in a run of 8 ms; smaller steps bring the two closer. Run it yourself: `tools/check/spice_against_ngspice.py`.

**Sweeps with `.step`.** Write a `.step` line on the drawing, as in LTspice: `.step param C list 10n 100n 1u`, `.step param R 1k 10k 1k`, `.step dec param R 1k 1Meg 3`, `.step temp -40 85 25`, or `.step V1 0 5 1`. The circuit is worked out once for each value, up to three `.step` lines one inside the other and 200 runs. Each curve is named with its step, such as `V(out) [C=10n]`, in a colour of its own. The values at rest of every step are one more plot, **Steps at rest**, along the first `.step`: a diode's drop over six temperatures is six points along temp. The values on the drawing are those of the first step, and the notes under the curves say so. In a transient, each run takes its own time steps: each curve is then drawn, measured and written to a report or a CSV file on the points of its own run, and the notes say that too. A model parameter (`.step NPN 2N2222(VAF) ...`) is refused in words: step a `.param` that the model uses.

**Numbers from a curve with `.meas`.** Write `.meas` lines as in LTspice: `.meas tran t63 WHEN V(out)=0.632*5`, `.meas tran v1 FIND V(out) AT=1m`, `.meas tran rise TRIG V(out) VAL=0.5 RISE=1 TARG V(out) VAL=4.5 RISE=1`, `.meas tran ripple PP V(out) FROM=10m TO=20m` (and AVG, MAX, MIN, RMS, INTEG), `.meas ac fc WHEN vdb(out)=-3`, and `.meas tau PARAM t63*1` of the ones above. The answers stand at the right under **Measured (.meas)**, one for each step of a `.step` and for each curve of a sweep of two sources, and in the report. One whose condition never happens says **not found** and why, never 0. In AC a voltage is its size.

**Limits on a simulation.** `voltage check DRAWING.asc --limits limits.txt --to page.html --to table.xlsx` works the drawing out and holds it against limits, one on each line, as `voltage bench` does for captures: `V(out) max <= 3.6 V` or `V(out) rise time <= 2 ms` measures a curve, and `t63 value 0.9..1.1 ms` holds a `.meas` (or a value at rest, such as `V(out) value 3.2..3.4 V`). It also checks the limits in the drawing itself (`* limit t63 value 0.9..1.1 ms`) and those in `NAME.limits.txt` beside `NAME.asc`, where the window keeps them. All of them are checked together, also when you name a file with `--limits`. The answer names the file beside the drawing with its SHA-256. A line of it that cannot be read is Not checked, and so is the whole file when it cannot be opened. With `.step` a limit holds for each step. A net, a curve or a `.meas` that is not there is not checked, and says so. Exit codes: 0 all passed, 3 a limit failed, 5 something not checked, 2 could not run.

**Limits in the window.** Open **Limits** under the drawing and type one limit on each line, as above. After each run every row says **Passed** in green, **Failed** in red with the value found, or **Not checked** in grey with the reason; with `.step` there is one row for each step. A line that cannot be read yet says its number and why, and the others still hold. The limits are kept beside the drawing, as `NAME.limits.txt`, and `voltage check` reads them there. When another program changes this file, the drawing or a model file that it includes, the window reads them again by itself, also while another window is in front. What you typed or drew and did not save is never written over: then no limit passes until you open the drawing again. When the limits file is gone, the limits stay in the box, and **Save** writes them again. When it comes back and you typed nothing, it is read. **Save as…** into another folder works the drawing out again when it names model files: they are read from the new folder. **Add scope capture…** lays a scope's CSV file over a curve in time: pick the channel and the curve, type the shift and the band. The capture and both edges of the band are drawn on the curves, with a cursor on the first point outside. When the capture's file changes, it is read and held again. Measured curves that you dropped on the sheet are read once. After a change, press **Remove measured** and drop the file again.

**A file that may be cut off.** When the file of a drawing has no line break at its end, parts or limits may be missing. The window says so, and every limit, rating and worst case is Not checked. Open the whole file. If you see that the drawing is whole, save it, and it is checked. When you only typed limits or lab values, **Save** writes those and not the drawing: then use **Save as…** with the same name.

**Worst case: do the limits hold with 1 % resistors and 10 % capacitors?** Open **Limits**, press **Worst case** at the right of the tabs, then **Run worst case** (`Shift+F5`). At the left are three boxes, R 1 %, C 10 % and L 20 %: they are used where a part has no tolerance of its own. Pick a part, on the sheet or in the list, and type its own in **Tolerance** at the right: it is written into the drawing as LTspice's `tol=5`, and undo takes it back. The drawing is copied for each run and never changed by the check. The runs are: as drawn; each part alone at both ends; every combination of the ends of the six parts that move the limits most (with more than six, also all parts pushed the way that raises and that lowers each limit, 40 such runs at the most: with very many limits the page says that only some had theirs); and 32 runs with random values from seed 1.

Each limit has one row: PASS, FAIL or Not checked, its value as drawn, its lowest and its highest, the parts where it is worst, and which part moves it, such as `C1 91 %, R1 9 %`. That is the part to buy tighter. One run that fails makes it FAIL. A run that was not worked out, was stopped, or found no value makes it Not checked. Press a row to see the curve as drawn with the lowest and the highest run dashed, and **Keep these values** to put the worst values on the sheet as one step. A change of the drawing, a limit or a tolerance takes the result away. **Save report…** has the table, the tolerances, the seed and what was not varied.

What it does not do: sources, diodes, transistors, op amps and values that are formulas stay as they are, and are listed by name. Between the corners values are tried at random only. With more than six parts not every combination is run, and the page says so. A drawing that has `mc()`, `gauss()` or `.options worst` of its own is refused here: run it as drawn. Try it on the example **RC charge with limits**: its time to 63 % passes as drawn and fails at 0.891 and 1.11 ms.

**Ratings: is a part over its voltage, current or power?** Open **Ratings** under the drawing after a run. Each part has a row for each thing that it is rated for, with what it takes in this run and when: a resistor its power; a capacitor its voltage and its ripple current; an inductor its peak current; a diode its reverse voltage and its average current; a MOSFET or JFET VDS, ID and power; a bipolar transistor VCE, IC and power. Press a row to pick the part on the sheet. Its curves are shown with the cursor at the worst place: **Show its curve** goes there. Then type the ratings of its data sheet at the right, under **Ratings**. **Use at most 80 % of a rating** is the margin that you keep, and you can change it. The row says PASS or FAIL with the part of the rating that is used, a part that fails has a red ring on the sheet, and rows that fail stand first.

A voltage and a peak current are held at the highest point of the run. Power, ripple current and the average current of a diode are means (the current of a diode counts in both directions, for a Zener diode carries it backwards), so the run has to be at rest or to repeat. If it does neither, the row passes only when even the peak is allowed, and is Not checked otherwise: run it for longer. A part that is under its rating once it has settled, but not with its start, is Not checked too: the start is for the pulse rating in the data sheet. Not checked are also a part without a rating, a run over frequency, a subcircuit or op amp, a polarised capacitor that is the wrong way round, and a result that is too close to call. With `.step` each row shows its worst step and names it. **Save report…** has the table.

The ratings are in the drawing, and LTspice still opens it. Resistors, capacitors and inductors have them in LTspice's own fields (`pwr=`, `V=`, `Irms=`, `Ipk=`). LTspice has none for diodes and transistors, so theirs are a comment on the sheet, `* rating M1 Vds=30 Id=5 Pd=1.4`, and the margin is `* derate 80`. They change no curve and no limit. Heat, pulse ratings, the safe operating area and ageing are not checked. Try it on the example **Half-wave rectifier**: C1 has about 9.3 V, so 10 V fails and 25 V passes.

**Add a curve that is worked out from others.** In **Curves**, press `T` and type a formula: `V(in,out)` is the voltage between two nets, `V(in,out)*I(R1)` the power of R1 in watts. Enter draws it in a colour of its own, with its numbers at the right. `+ - * /`, brackets, `abs()`, `sqrt()`, `max()` and the other functions of the simulator work, and so do `Ic(Q1)`, `Id(M1)` and, in a run over time, `time`. When a name is not in the run, the line over the curves says so with the names that are, and nothing is drawn. With `.step` there is one curve for each run. Over frequency a difference keeps its phase; a voltage times a current is refused there, because it is not the power. The curve follows each new run until you press its chip. Where a formula divides by 0 the curve has a gap, and in a run over time no Max, Mean or RMS. It is in the CSV file of the curves. It is not saved in the drawing, and not in the report: for a number that has to be kept or held, write a `.meas`.

**Tune a value and see what it does.** Press `K`, **Keep this run**: the curves stay as pale dashed lines named *before*. Now pick a part and press `Alt+Up` or `Alt+Down` on the sheet, or Up and Down in its **Value** box: the value goes to the next one of E24, with Shift in the box to the next one of E96. The run follows, the numbers at the right show *before* under the new ones, and the line over the curves says what is different: `Before: R1 100. Now: R1 150.` Each press is one step for undo, and the part stays picked. `K` again keeps the newer run, and the x on **before** takes the kept one away. It also goes, and the window says so, when another drawing is opened or the run is of another kind, such as Frequency after Time. No limit, rating or report is held against the kept run. A formula, a waveform, a model name and an empty value are not stepped, and the window says why. With **Work it out while I draw** off, press F5 after a step. Try it on the example **RLC ringing** with R1.

**A capture against the simulation.** `voltage against DRAWING.asc CAPTURE.csv --trace "V(out)" --channel CH1 --shift "-1 ms" --band "0.1 V, 50 us"` lays a scope's capture over the drawing's run in time. It says the largest difference and where. With `--band`, every point of the capture is held in a band around the simulated curve, like a scope's mask: 0.1 V above and below it, and 50 µs before and after. The first point outside is named with its time and the band there. Time of the simulation that the capture does not cover is not checked, and listed. The same goes for a place where the simulation goes up or down and back between two samples by more than the volts of the band: the capture cannot show whether it did that too. Record more samples there. Exit codes: 0 inside, 3 a point outside, 5 some of the time not checked, 2 could not run.

**Tolerance: Monte Carlo and worst case.** Give a part a value with a tolerance, as in LTspice: `{mc(1k,0.05)}` is even within 1 kΩ ± 5 %, `{1k*(1+gauss(0.05/3))}` Gaussian, also `flat()`, `unif()`, `aunif()` and `agauss()`. With `.step param run 1 200 1` each run draws new values. The notes say the seed: `.options seed=1234` makes the same runs again. **Steps at rest** shows each run along run, and the notes give how far each voltage and each `.meas` spreads. `.options worst` puts every value with a tolerance at each of its ends, in every combination (up to 8 values, 256 runs). Without a `.step` or `.options worst`, each value is its middle, as before.

**Noise, harmonics and the transfer function.** Three lines of a netlist or a drawing: `.noise V(out) V1 dec 10 1 1Meg` (the noise at V(out), and what it would be at V1, in V/√Hz, with the share of each part and the totals), `.four 1k V(out)` after a `.tran` (the DC part, nine harmonics with their phase counted from the sine, and THD over harmonics 2 to 9 of the last period) and `.tf V(out) V1` (gain, input resistance and output resistance at rest). `voltage run DRAWING` prints them, and also the voltages at rest, the lowest, highest and last value of each voltage in `.tran` and `.dc`, the top and the corner in `.ac`, and each `.meas`. It does not hold the limits: its last line says that they were not checked, or that there are none. Checked against closed forms and against ngspice 45.2 (see `crates/spice/tests/ngspice_noise_four_tf/RESULT.md`); flicker noise is worked out only for diodes and bipolar transistors that have KF, and JFETs and VDMOS count as quiet.

[20 things to do with it](voltage-uses.md)
