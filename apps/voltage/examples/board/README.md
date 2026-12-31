A board to route. Open `sensor-supply.kicad_pcb` in Voltage with **Open file…**, or press **Sample: board layout** under Examples.

A made-up supply for a sensor: a 5 V input, a 3.3 V regulator, an LED and a header for the sensor. Three nets are partly drawn, and 12 connections are left. They are listed at the right and shown as thin lines.

The same from the command line, on a copy:

```
voltage board sensor-supply.kicad_pcb --to try.kicad_pcb "track C1.1 U1.3 width 0.4" "rotate R2 180" "move R3 by 0,1"
```

Voltage writes the file in place and keeps the board as it was beside it as `.before`. No real board was made from this file.
