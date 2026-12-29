# Voltage: getting started

> Downloads, when there are any, are under Releases. How to install one is under Install in the [README](../../README.md). To build the app yourself, see [BUILD.md](../../BUILD.md).

Voltage is the app for circuits: draw one, work it out, and check it against limits.

## Install: a plain folder
Nothing is installed and no administrator is needed. To remove Voltage, delete the folder. If you added it to the Start menu of Windows, delete that entry too: right-click it, **Open file location**. Your settings stay, [see where](settings.md#files). You need no account.

| System | Steps | The warning, because nothing is signed yet |
|---|---|---|
| Windows 10 or 11, 64 bit | Right-click the zip, **Properties**, tick **Unblock** if it is there. Unpack. Open `Voltage\Voltage.exe` | "Windows protected your PC": **More info**, **Run anyway** |
| macOS 12 or newer | Open the `.dmg`, drag the app to Applications. Open `Voltage.app` | macOS says it cannot check the app: **System Settings**, **Privacy & Security**, **Open Anyway** |
| Linux with a desktop | Unpack. In a terminal: `chmod +x Voltage/Voltage`, then `./Voltage/Voltage` | None |

Run only what you got from us. Check it first with `SHA256SUMS` from the same page ([how](start.md#check-the-download)).

## Your first task
No file of your own is needed.

1. On the start page click **Open worked example**. A small circuit opens with its curve. The **Limits** tab says that one of its two limits failed.
2. Open **Limits** and press **Try an example capture**. It is a made-up scope file of this circuit. It says **FAIL**: the board stays high for longer than the drawing does.
3. Click **V1**, the source at the left, and set **High for** to `7m` at the right. Both limits and the capture now pass.
4. Click **Save report…** at the top. The page holds the curves, the limits, and the capture against the simulation.

With your own scope file: **Limits**, **Add scope capture…** (a CSV with a heading such as `Time (s),CH1 (V)`). Pick the channel and the curve, move it in time if the scope triggered elsewhere, and set the band.

## A KiCad schematic of your own
**Open file…**, pick the `.kicad_sch`, then press **Simulate** at the bottom right. Each net's voltage at rest is written on the schematic. A net behind a part without a model says `not calculated`. A schematic that was made in Voltage opens in the editor instead.

## Next
[Voltage: how to](voltage.md) · [what it never checks](voltage-limits.md) · [every command](commands-voltage.md)

An answer looks wrong? [Tell us](report.md). Every check says PASS, FAIL or Not checked, and Not checked is never a pass.
