# Voltage

Voltage is a desktop app for circuits, written in Rust. It draws small circuits and simulates them, reads KiCad schematics and boards and LTspice drawings, checks scope captures against limits and compares parts lists. It also has a command line, `voltage`. It does not lay out boards. It needs no account.

## How far it is

From our own list of the daily and weekly jobs of this field, as of 14 to 16 December 2026. "Works" means done from start to end in the app and checked by a test, a second program or by hand. It does not mean an engineer has used it. Later changes are not all in this list, and some were never run.

**Works:** simulating a circuit at rest, over time and over frequency (compared with ngspice on 13 circuits); reading KiCad schematics and looking at boards; calculators; looking at digital waves; drawing a circuit for simulation; sweeping a source; comparing scope captures and parts lists.

**Partly:** simulating a KiCad schematic (only nets that do not depend on an IC); Verilog and VHDL (VHDL was never run with a real GHDL); limits on measurements; electrical rule check (fewer checks than KiCad's); drawing a schematic for a real board; reading I2C, SPI, UART and CAN (tried with made signals only, no real capture).

**Not there:** placing and routing a board, layout rule check, connectors and pins of a whole machine, checking firmware pins against the board.

## What is not proven

- **This is pre-release software, built with Claude Code.** No engineer outside the project is known to have used it for real work. Do not rely on an answer without your own check.
- This copy was built and its tests were run on 29 December 2026 on Ubuntu under Windows (WSL). It has not been built on Windows or macOS, and the ten minute try below has not been run on it.
- Some tests need files that are not in this repository. They were removed, and other tests may fail for the same reason.

The app answers PASS, FAIL or Not checked. Something that is missing or cannot be read is meant to show as Not checked, never as a pass. If you see otherwise, that is a bug. What it never checks is in [docs/guide/voltage-limits.md](docs/guide/voltage-limits.md).

## Build

You need Git and [rustup](https://rustup.rs). The system packages for Linux, Windows and macOS are in [BUILD.md](BUILD.md).

    cargo app

This is short for a release build of the window and the command line. Do not add `--locked`: the lock file was trimmed from a larger workspace, and Cargo drops what is not needed on the first build. The versions that stay do not change.

## Try it in ten minutes

After the build, start `target/release/voltage-app`.

1. On the start page click **Open worked example**. A small circuit opens with its curve. The **Limits** tab says one of its two limits failed.
2. Open **Limits** and press **Try an example capture**, a made-up scope file of this circuit. It says FAIL.
3. Click the source **V1** and set **High for** to `7m`. Both limits and the capture now pass.
4. Click **Save report…**.

## More

The guide starts at [docs/guide](docs/guide/README.md). To send a change, read [CONTRIBUTING.md](CONTRIBUTING.md). The licence is Apache 2.0, in [LICENSE](LICENSE), with [NOTICE](NOTICE).
