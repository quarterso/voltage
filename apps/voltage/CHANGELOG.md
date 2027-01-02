# Changelog

## 0.3.1 (2027-01-01)

Early work. Tested automatically on Linux. No person has tried these on Windows or macOS, and the builds are not signed.

Version 0.3.0 was never released. This is that version with these faults mended:

- `voltage gerber` refuses a board whose copper zone was filled before a pad, a track or a via of another net came there, and says where. Before, that short circuit was written into the files.
- Opening such a board says so too.
- The board editor names pads whose copper it does not understand, and vias that do not go through all layers, as Not checked.

New since 0.2.0:

- Board layout, first part: open a KiCad board (6 to 10), move and rotate parts, draw tracks and vias, save. KiCad has not yet opened a board that Voltage saved.
- Smaller programs. The Linux download is a .tar.xz file.

## 0.1.13 

The first source release. Early work.
