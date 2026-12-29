A power budget to try: `voltage bench apps/voltage/examples/power-budget`, or open this folder in Voltage.

- 3V3 is at 3.28 V and draws 0.2 A of its own. 1V2 is fed from it and takes 0.338 W in (1.15 V x 0.25 A over its 85 %), which is 0.103 A downstream on 3V3: 0.303 A in all, PASS under 450 mA. The Power budget table shows own, downstream and total.
- 1V2 is at 1.15 V, under its 1.176 V: FAIL, by 26 mV.
- The load on the 5V0 supply is Not checked: 3V3 has no `efficiency` in rails.txt, and Voltage never assumes 100 %.

The numbers are made up. Not a real board.
