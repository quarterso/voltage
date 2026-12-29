# Rigol and Keysight .bin layouts: published values against `src/binwave.rs`

Read on 20 December 2026 from web pages only (nothing downloaded). On 21 December 2026 the layouts of real public files were
reported by a reviewer who read their bytes; R4 was read the same day. No real file, and nothing copied from one, is here.
Offsets are from the start of the waveform header; the file header is 12 bytes.

Sources
- K1: Keysight Infiniium user guide, "BIN File Format": https://helpfiles.keysight.com/csg/d9300a/Help/Infiniium-UG/Content/Topics/Files/BIN_File_Format.htm (field names, order, enumerations; no byte sizes, no byte order)
- K2: Keysight's example reader `binary-to-csv.py`, linked from K1: https://helpfiles.keysight.com/csg/d9300a/Help/examples/XR8/binary-to-csv.py (struct formats and offsets; host byte order, no `<`)
- K3: older Agilent copy of K1: https://dpacontest.telecom-paris.fr/agilent_bin_format.txt and https://github.com/FaustinCarter/agilent_read_binary (README: 32 bit integers, 16 bit shorts)
- R1: Rigol MSO8000 programming/user manual, "Binary Data Format (.Bin)": https://www.manualslib.com/manual/2739565/Rigol-Mso8064.html?page=336 (file header table, waveform type 0/1; the page stops there)
- R2: RigolWFM (Scott Prahl) MSO5000 module: https://rigolwfm.readthedocs.io/en/latest/_modules/RigolWFM/mso5000.html (magic `RG01`, little endian float32, unit codes, header size 144 in the concatenated-file check)
- R3: EEVblog "MSO5000 waveform data format problem": https://eevblog.com/forum/testgear/mso5000-waveform-data-format-problem (offsets 0x44 date, 0x54 time, 0x64 model, samples from 0xA8; a forum post, no vendor document cited)
- R4: RigolWFM format descriptions `ksy/rigol_mso5000_bin.ksy` and `ksy/agilent_agxx_bin.ksy` at commit 18abaf0: https://github.com/scottprahl/RigolWFM (Rigol header 140 with "header_size - 140" more bytes; waveform type 6 logic; Agilent buffer types 5 logic_u8, 6 digital_u8)

| Field | Published | Source | Code |
|---|---|---|---|
| cookie | `AG` Keysight; `RG` Rigol | K1, R1 | matches |
| version | Keysight: "two bytes", no value; its script never checks it. Rigol: `01` (`RG01`) | K1, K2, R2 | Keysight was fixed to "10" (not published): now any two digits, with a note. Rigol `01` only, matches |
| file size | i32, total bytes (R1). Keysight script: "always zero in Infiniium" | R1, K2 | It is wrong in some real files. The walk through the waveforms has to end where the file ends; a size that disagrees is a note |
| number of waveforms | i32 | K1, K2, R1 | matches |
| waveform header size | Keysight 140 (bytes 0..139 in K2). Rigol MSO5000 144 (12 + 144 + 12 = 168 = 0xA8) | K2, R2, R3 | WAS 140 for both: Rigol was then 144 only. Now 140 or 144, as the header itself says (R4, and real files) |
| waveform type | i32, 1 = normal (K3 also 1 = raw); 0 unknown | K1, K3, R1, R4 | 1 read; 6 (logic) stepped over and named as left out; others refused |
| buffers | i32 at 8 | K2 | only 1 read |
| points | i32 at 12 | K2 | matches |
| count | i32 at 16 | K2 | not used |
| x display range | f32 at 20 | K2 | not used |
| x display origin | f64 at 24 | K2 | not used |
| x increment | f64 at 32 | K2 | matches |
| x origin | f64 at 40, "time of the first point" (K1 mislabels it "Y origin") | K1, K2 | matches |
| x units, y units | i32 at 48, 52. 0 unknown, 1 volt, 2 second, 3 constant, 4 amp, 5 dB (Rigol also 6 Hz) | K1, R2 | matches (2 = s; 1 = V, 4 = A) |
| date, time, frame, label | 16, 16, 24, 16 chars at 56, 72, 88, 112 | K2, R3 (0x44, 0x54, 0x64 = 12 + 56, 72, 88) | matches |
| time tag f64 at 128, segment index u32 at 136 | K2 | not used |
| Rigol bytes 140..143 | NOT PUBLISHED | none | skipped, not read |
| data header | 12 bytes: size i32, buffer type i16, bytes per point i16, buffer size i32 | K1, K2 | matches |
| buffer type | 1 = normal float32, 2 max, 3 min, 4 time, 5 counts, 6 digital u8 | K1 | only 1 read; 6, and 5 at 1 byte a point (R4), are digital: stepped over by their own size |
| samples | float32; R3 describes 8 bit raw values for the MSO5000, R2 reads float32 | K1, R2, R3 | float32 only; anything else is Not checked |
| time | x origin + x increment x index | K1 | matches |
| byte order | Keysight: NOT STATED (script is host order). Rigol: little endian | K2, R2 | little endian; a big endian Keysight file fails the header size check and is Not checked |

Still unconfirmed
- Keysight version values, and byte order in words (only inferred).
- What Rigol's last 4 header bytes hold, and whether DS1000Z, DS2000 or DS6000 `.bin` files use 144 (RigolWFM lists them as `.wfm`); only the MSO5000 layout has evidence. Other sizes are Not checked.
- Rigol 8 bit sample files (R3): two real ones say 4 bytes a point and have lengths that do not fit. They are refused in those words.
- The Rigol manual pages for the waveform header continue past what was readable (R1 stops at waveform type).

## Tektronix .wfm, kind WFM#003, little endian (`src/wfm.rs`)
Opened on 24 December 2026. No file was downloaded and nothing of one is here; the tests write the bytes.
- W1: RigolWFM (Scott Prahl) test of its Tektronix reader: https://raw.githubusercontent.com/scottprahl/RigolWFM/main/tests/test_tek.py
  (codes -10, -5, 0, 5, 10 with scale 0.05 V, offset 0.25 V, 1.25 ns a sample from -2.5 ns; and of a real analog file 50,000 points from
  -1.0e-6 s every 4.0e-11 s, 32 samples in front of the record, first -0.148 V, last 0.144 V)
