# Real KiCad files read by Voltage: result of 20 December 2026

Project: Glasgow Interface Explorer revC3 (0BSD), in `glasgow-revC3/`. Test: `apps/voltage/tests/real_kicad_glasgow.rs`,
which runs by default (no `--ignored`, no `KICAD_DIR`, no `kicad-cli`).

## What ran

- `count.py` (Python 3, standard library only, `python3 -I count.py .`, no code shared with Voltage) counted each fact
  from the files.
- The test reads the same files with Voltage's own readers (`voltage::kicad::read`, `voltage::wired::read`,
  `voltage::bom::read`) and asserts the counts. It printed what Voltage said, below.
- The test computer (Ubuntu in WSL on the test computer) has no `kicad-cli` (checked 20 December, nothing installed). `kicad_wired.rs`
  stays ignored for that reason. A Mac with KiCad 10.0.8 wrote the netlist `kicad-cli-10.0.8.net` once, and the test holds
  Voltage's nets against it.
- Run on the test computer, in the room `pc`: `cargo test -p voltage -p voltage-ui`, 397 passed, 0 failed, 5 ignored.

## Counts, side by side

| Fact | Independent script | Voltage | Same |
|---|---|---|---|
| Footprints on the board (`(footprint` nodes) | 272 | 265 parts (7 have the reference `REF**`: three logos and four kikit panel tabs, which Voltage does not list as parts) | yes, after the stated rule |
| Parts with a real reference on the board | 265 | 265 | yes |
| Nets of the board that a person named (not `Net-(` or `unconnected-(`) | 192 | 192 | yes |
| Pads on those named nets | 1024 | 1024 | yes |
| Nets declared on the board | 251 | not printed by Voltage's board reader | the netlist below has 251 too |
| Parts of `glasgow.kicad_sch` by its own reference | 95 | 95 | yes |
| Parts of `io_banks.kicad_sch` | 27 | 27 | yes |
| Parts of `io_buffer.kicad_sch` | 68 | 68 | yes |
| Label names of the three sheets | 47, 73, 61 | 47, 73, 61 | yes |
| Sheet boxes (file, sheet name) | glasgow shows io_banks; io_banks shows io_buffer twice (IO_Buffer_A, IO_Buffer_B); io_buffer shows none | the same files, in the same order | yes |
| Hierarchy | `/`, `/IO_Banks/`, `/IO_Banks/IO_Buffer_A/`, `/IO_Banks/IO_Buffer_B/` | the same four | yes |
| Distinct references over all sheets (by `instances` paths, io_buffer drawn twice) | 257 | 257 | yes |
| References of the schematic missing on the board | 0 | 0 | yes |
| Board parts with no schematic part | FID1 to FID6, FID8, NONO_HANA (8) | 7 FID plus NONO_HANA on the board | yes |
| Nets in KiCad's own netlist | 251 | 251 (Voltage's nets over the hierarchy) | yes |
| Pins in KiCad's netlist and the net each is on | 1063 pins | 1063 pins, 0 on a different net | yes |

The 272 against 265 is not a loss: the seven are footprints with the reference `REF**` (OSHW logo, two silk logos and four
kikit tabs), which the reader skips on purpose. I listed them with `count.py`'s own functions; the test asserts the 265.

## Planted mistakes (each applied by `sed` or Python to the test computer's copy of the job, then restored)

| Mistake | Caught by | What the test said |
|---|---|---|
| Schematic reader skips parts whose reference starts with U | `each_real_sheet_gives_its_parts_labels_and_sheets` | glasgow.kicad_sch parts 87, not 95 |
| Schematic reader drops `hierarchical_label` | the same | io_banks label names 67, not 73 |
| Board reader skips parts whose reference starts with C | `the_real_board_is_read_whole`, and the hierarchy test | board parts 173, not 265 |
| Hierarchy reader accepts at most 2 sheets | the hierarchy test and the netlist test | "it has more than 2 sheets" |
| Labels no longer join the wires they stand on | `every_pin_of_the_real_schematic_is_on_the_net_that_kicad_wrote` | 192 pins on another net than KiCad's |
| Global labels no longer name nets on all sheets | **not caught** | Glasgow has no global label in any of its three sheets |
| Junctions are ignored | **not caught** | none of the 1063 pins needs a junction to join, as Voltage reads this schematic |

## What is not proven

- **Net connectivity against KiCad was checked against a stored netlist, not a live KiCad.** The netlist is a file that
  KiCad 10.0.8 wrote for this schematic. Another KiCad version might write another one. `kicad_wired.rs` still does the
  live comparison where `kicad-cli` exists, and it was not run here.
- **One project.** Nothing here says Voltage reads KiCad 8 or 9 files or version 6 files of other styles. The files
  are KiCad 7 format (`version 20221018` board, `20230121` schematic).
- **Global labels and junctions are not exercised** (table above). A bug in either would pass these tests.
- **Buses are not followed by Voltage** and `Wired::buses` was true for Glasgow. The pins that only a bus joins happened
  to come out right here (0 wrong) because KiCad's netlist and Voltage agree on every pin of the 1063. That does not
  show buses are handled, only that this netlist has no pin that needs one.
- **The independent script is mine, not KiCad's.** It agrees with Voltage on counts, which rules out Voltage dropping
  things the script sees, and does not rule out both reading the same way wrong (for example a reference rule both
  adopted). The netlist from KiCad is the only count here that comes from KiCad itself.
- **The board's nets are named nets only** (192 of 251). The 59 that nobody named are not compared by name.
- The pad position, copper and layers of the board are not read by this reader and not tested here.
- `kicad_real.rs` (`KICAD_DIR`) is unchanged and still ignored: it reads whatever folder it is given and says how many
  files it could not read.
