# Voltage

Voltage is a desktop app for circuits, written in Rust. It draws small circuits and simulates them, reads KiCad schematics and boards and LTspice drawings, checks scope captures against limits and compares parts lists. It also has a command line, `voltage`. It does not lay out boards. It needs no account.

## How far it is

From our own list of the daily and weekly jobs of this field, as of 14 to 16 December 2026. "Works" means done from start to end in the app and checked by a test, a second program or by hand. It does not mean an engineer has used it. Later changes are not all in this list, and some were never run.

**Works:** simulating a circuit at rest, over time and over frequency (compared with ngspice on 13 circuits); reading KiCad schematics and looking at boards; calculators; looking at digital waves; drawing a circuit for simulation; sweeping a source; comparing scope captures and parts lists.

**Partly:** simulating a KiCad schematic (only nets that do not depend on an IC); Verilog and VHDL (VHDL was never run with a real GHDL); limits on measurements; electrical rule check (fewer checks than KiCad's); drawing a schematic for a real board; reading I2C, SPI, UART and CAN (tried with made signals only, no real capture).

**Not there:** placing and routing a board, layout rule check, connectors and pins of a whole machine, checking firmware pins against the board.

## What is not proven

- **This is pre-release software, built with Claude Code.** No engineer outside the project is known to have used it for real work. Do not rely on an answer without your own check.
- This copy was built and its tests were run on 30 December 2026 on Ubuntu under Windows (WSL). It has not been tried by a person on Windows or macOS, and the ten minute try below has not been run on it.
- Some tests need files that are not in this repository. They were removed, and other tests may fail for the same reason.

The app answers PASS, FAIL or Not checked. Something that is missing or cannot be read is meant to show as Not checked, never as a pass. If you see otherwise, that is a bug. What it never checks is in [docs/guide/voltage-limits.md](docs/guide/voltage-limits.md).

## Install

Downloads are under [Releases](../../releases). If there are none yet, build the app as shown below.

| System | File | Steps |
|---|---|---|
| Windows 10 or 11, 64 bit | `Voltage-VERSION-windows-x64.exe` | Run it. It installs for you only and needs no administrator |
| The same, without installing | `Voltage-VERSION-windows-x64.zip` | Unpack it and open `Voltage\Voltage.exe`. Keep the folder together |
| macOS 12 or newer | `Voltage-VERSION-macos-arm64.dmg` for Apple Silicon, `-macos-x64.dmg` for Intel | Open it and drag Voltage to Applications |
| Linux, 64 bit, glibc 2.35 or newer | `Voltage-VERSION-linux-x64.tar.gz` | Unpack it and start `Voltage/Voltage`. `./add-to-menu.sh` in that folder adds it to your menu. You need a Vulkan driver |

**The builds are not signed.** Windows and macOS cannot tell who made them, and they warn you:

- **Windows** shows "Windows protected your PC" (SmartScreen). Choose **More info**, then **Run anyway**.
- **macOS** says that Apple could not verify the app (Gatekeeper). Close the message with **Done**. Open **System Settings**, **Privacy & Security**, scroll down, and choose **Open Anyway** beside Voltage. You do this once for each version.

That allows this one app. Leave SmartScreen and Gatekeeper switched on. Take the file only from the Releases page of this repository, and compare it with `SHA256SUMS` there: `Get-FileHash FILE` on Windows, `shasum -a 256 FILE` on macOS, `sha256sum FILE` on Linux. If you see a different warning, or a virus scanner removes the file, do not go around it: open an issue.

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
