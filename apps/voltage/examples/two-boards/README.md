Two boards of one type, one capture each: `voltage bench apps/voltage/examples/two-boards`, or open this folder in Voltage. Board 01 works. Board 04 sometimes does not start.

Each capture has EN and 3V3. EN goes high at 1 ms, 3V3 follows, and at 5 ms the board begins to work and draws more. Expected:

- `3V3 after EN <= 2 ms`: board 01 PASS at 0.86 ms. Board 04 FAIL at 2.36 ms: its rail comes 1.5 ms later.
- `3V3 min >= 3.1 V from 4.9 ms to 8 ms`: board 01 PASS at 3.25 V. Board 04 FAIL at 2.93 V: it dips when the load comes.
- `3V3 max <= 3.47 V`: PASS on both.

`voltage beside board-01.csv board-04.csv` in this folder lays the good one under the other and says where they differ first: at 1.4 ms, where the good rail begins to rise.

The numbers are made up. Not a real board. `tools/make/two_boards.py` writes the files.
