The files of an order to try: `voltage gerber-check apps/voltage/examples/gerber-check/files apps/voltage/examples/gerber-check/house.csv`.

A board of 30 by 20 mm with two copper layers, six plated holes and two that are not. Expected: all 11 checks pass. On the top layer the narrowest track is 0.25 mm and the narrowest gap 0.2 mm, on the bottom layer 0.4 mm. The filled area on the bottom layer is nowhere narrower than the limit. The smallest drill is 0.3 mm, and 0.7 mm of board is left between the two small holes.

- Leave out `house.csv`: Not checked, because no limit is given, and exit code 5.
- Type `--track 0.15 --gap 0.25 --drill 0.3 --wall 0.5` in its place: FAIL. The gap of 0.2 mm lies at y 5.225 mm.
- Add `--layers 4`: FAIL. Layers 2 and 3 are missing.

The board and the numbers of the house are made up.
