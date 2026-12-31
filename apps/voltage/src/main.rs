//! Voltage by Quarter. With no arguments it prints its name and palette.
//!
//! voltage compare A.csv B.csv [--key designator|part_number|TIME] [--bom|--scope]
//!         [--tol ABS] [--rel FRACTION] [--channel-tol NAME=ABS]... [--values] [--text]
//!
//! voltage run DRAWING.asc [--step R1=500,1k,2k | --step temp=-40,25,85 | --step V1=3,5]...
//! voltage steps DRAWING.asc [--part NAME]
//! voltage lab DRAWING.asc [--to PAGE.html|TABLE.xlsx]...
//! voltage fit FILE.csv --x COLUMN --y COLUMN [--model line|exp|saturation|power] [--x-from X] [--x-to X] [--y-power N] [--y-is radius|diameter] [--force]
//!         [--expect 'NAME=VALUE UNIT ± TOLERANCE' | --r 'R ± %' --c 'C ± %'] [--to PAGE.html|X.xlsx]...
//! voltage sample rc-step [FOLDER]
//! voltage synth DESIGN_FOLDER [--top NAME] [--target generic|ice40|ecp5|xilinx] [--json] [--trust]
//! voltage ask DRAWING.asc QUESTION [--agent claude|codex] [--show]
//!
//! `steps` writes the way to the answer of a circuit at rest, and what one part sees of the rest (Thévenin).
//! `ask` gives the circuit as text and the question to the agent program you already have. It can change nothing.
//! With --show the text is printed and nothing is started.
//!
//! voltage draw FILE.kicad_sch [--to COPY.kicad_sch] [--json] [COMMAND]...
//! voltage draw FILE.kicad_sch undo
//!
//! voltage annotate FILE.kicad_sch [--all] [--dry-run]
//! voltage parts WORDS... [--json]
//! voltage calc [ID [NAME=VALUE]...] [--json]
//!
//! `draw` changes a KiCad schematic by commands such as "wire R1.2 C1.1", or begins one. Without a command it says what is
//! on it. The commands stand in `quarter_board::draw`.
//!
//! voltage rf FILE.s2p [--mask rf.txt] [--against OTHER.s2p] [--to PAGE.html|TABLE.xlsx]... [--json]
//! voltage rf PHASE-NOISE.csv [--mask pn.txt] [--carrier "100 MHz"]
//!
//! `compare` prints the engine report as JSON (or a short text summary) and exits with the
//! engine's codes: 0 same, 1 differs, 2 refused, 5 something not checked.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use quarter_engine::CompareRequest;
use quarter_schematic::Sheet;
use quarter_shell::describe;
use voltage::engine::{Detail, Kind, VoltageEngine};
use voltage::{app, palette};

/// Every command with its explanation.
fn whole_help() -> String {
    let mut t = format!("usage: voltage run DRAWING [--step NAME=VALUE,VALUE]...\n         works a drawing out and prints, in words, the voltages at rest, what each curve of .tran, .ac and .dc did, and what its .noise, .four, .tf, .step and .meas lines found. It holds no limit and says so: voltage check does that. --step R1=500,1k,2k, --step temp=-40,25,85 or --step V1=3,5 runs it once for each value, without changing the file; up to three, one inside the other; exit 2 when it could not run\n       voltage compare A B [--key K] [--bom|--scope] [--tol ABS] [--rel FRACTION] [--channel-tol NAME=ABS] [--values] [--text]\n       voltage steps DRAWING [--part NAME]\n       voltage lab DRAWING [--parts-tol PERCENT] [--force] [--to PAGE.html|TABLE.xlsx]...\n         the lab table beside a drawing (DRAWING.lab.csv: by hand, measured, simulated, meter ±) as a page to hand in; exit codes: 0 all agree within the meter error, 2 could not run, 3 a row disagrees, 5 something not checked\n       voltage fit FILE.csv --x COLUMN --y COLUMN [--model line|exp|saturation|power] [--x-from X] [--x-to X] [--y-power N] [--y-is radius|diameter] [--force] [--expect 'NAME=VALUE UNIT ± TOLERANCE' | --r '10 kΩ ± 1 %' --c '100 nF ± 5 %'] [--title T] [--author NAME] [--company NAME] [--to PAGE.html|X.xlsx]...\n         fits two columns of a table (by their headers) and gives the number with its 95 % error, held against what theory says (with --r and --c, an RC step's tau against R × C); exit codes: 0 agrees, 2 could not run, 3 does not agree, 5 not checked or the fit has a doubt\n       voltage sample rc-step [FOLDER]\n         writes a made-up capture of an RC charge (rc-step.csv) to try voltage fit on\n       voltage ask DRAWING QUESTION [--agent claude|codex] [--show]\n       voltage bring SCHEMATIC.kicad_sch [--volts NAME=VOLTS]... [--to DRAWING.asc|NETLIST.cir] [--sheet TABLE.csv] [--measured TABLE.csv [--tol \"5 %\"|\"50 mV\"] [--report PAGE.html|TABLE.xlsx]] [--json]\n         works a KiCad schematic out: the voltage of every net at rest; --to writes it as a drawing for Voltage and LTspice, or as a netlist; --sheet writes the table of the nets to fill in at the bench, and --measured compares it, each net within --tol, and a net without a row is not checked; exit 0 worked out (and every net agrees), 1 a fault in the circuit, 2 refused, 3 a net is off, 5 a net not checked\n       voltage draw FILE.kicad_sch [--to COPY.kicad_sch] [--json] [COMMAND]...\n         edits a KiCad schematic, or creates one. Commands: \"place R at 101.6,50.8 value 10k\", \"power +5V at J1.1\", \"wire R1.2 C1.1\", label, no-connect, junction, move, rotate, mirror, delete, value, reference, footprint, annotate. - reads commands from standard input, one per line. All commands are done, or none. Identify an item by its reference, its id, or a position x,y on it. --to saves to a copy and leaves the file unchanged. Without a command, lists the components, the nets and the ERC result. undo, on its own, reverts the last run: the previous version is kept as FILE.before. Exit codes: 0 no ERC errors, 1 ERC errors or a changed netlist, 2 not done, file not changed\n       voltage parts WORDS... [--json]\n         finds symbols for draw: its own, and those of the KiCad on this computer, such as Device:R\n       voltage calc [ID [NAME=VALUE]...] [--json]   (lmatch also --smith NEW.svg [--force]: the match on a Smith chart)\n         the calculators: without an ID the list; with one, its inputs and results. voltage calc filter corner=1k shape=bessel. An input that is not given has its starting value, and no limit is then judged on it. Exit codes: 0 fine, 2 refused, 3 a limit failed, 5 something not checked\n       voltage check DRAWING.asc|PROJECT [--limits FILE] [--json] [--to PAGE.html|TABLE.xlsx]... [--force]\n         works a drawing out and holds it against limits as bench does: V(out) max <= 3.6 V on a curve, t63 value 0.9..1.1 ms on a .meas or a value at rest. Limits are also read from the drawing's own SPICE directives, `* limit t63 value 0.9..1.1 ms`, which LTspice ignores, and from NAME.limits.txt beside NAME.asc, where the window keeps them. All of them are checked, also with --limits. A text on the sheet that looks like a limit and is not read as one is not checked, and is named. The first line says how many checks failed; --json gives every check; exit codes: 0 all passed, 2 could not run, 3 a limit failed, 5 something not checked\n         PROJECT is a KiCad project (its folder, or its .kicad_pro, .kicad_sch or .kicad_pcb): the board check, five checks, each PASS, FAIL with the refs named, or Not checked with the reason; values, footprints and nets of the board are held against the schematic, and a pad on another net than its pin is a line of its own; --json, --to PAGE.html|TABLE.xlsx; exit codes: 0 all passed, 2 could not run, 3 a check failed, 5 something not checked\n       voltage against DRAWING.asc CAPTURE.csv [--trace V(out)] [--channel CH1] [--shift \"-1 ms\"] [--band \"0.1 V, 50 us\"]\n         lays a scope capture over the run in time of a drawing: the largest difference and where; with --band, every point held in the band around the simulated curve; exit codes: 0 inside, 2 could not run, 3 a point outside, 5 some time not covered by the capture\n       voltage bench FOLDER|FILE [--limits FILE] [--to PAGE.html|TABLE.xlsx|TABLE.csv]... [--company NAME] [--json] [--force] [--different \"CH1 max\"] [--hand-over [--unit NAME] [--product P] [--serial S] [--revision R] [--condition C]]\n         measures every capture in a folder, or one capture, and checks it against limits, one per line: CH1 max <= 3.6 V; without limits it lists what was measured; exit codes: 0 all passed, 2 could not run, 3 a limit failed, 5 something not checked, also when there is no limit\n         --different \"CH1 max\" also prints that measurement of every capture, the one that is most different from the others first, and says by how much. It needs four values to call one different, and it changes no result and no exit code\n         --hand-over writes FOLDER/measured.quarter.txt for Entropy, which pools several units: one folder for each board, with limits.txt beside the captures. The unit is named by its folder unless --unit names it; a retest of the same board keeps its --serial; a serial is unique only inside its --product. A limit may end with the requirement it checks: CH1 mean 3.2..3.4 V [PWR-001]\n         a rails.txt beside the captures adds a power budget: `rail 3V3 3.3 V ±3 % max 450 mA from 5V0 [efficiency 85 %]` and `supply 5V0 5.0 V max 1.5 A`, each rail and supply held as the other limits\n       voltage synth DESIGN_FOLDER [--top NAME] [--target generic|ice40|ecp5|xilinx] [--json] [--to PAGE.html|TABLE.xlsx]... [--company NAME] [--force] [--trust]\n         only in a folder that you trust, or with --trust for this run\n         synthesizes a Verilog design with Yosys, which has to be on this computer (Voltage never installs it): the cells, LUTs and flip-flops it comes to. Not placed, not routed, no timing. VOLTAGE_YOSYS=PATH names the program, VOLTAGE_YOSYS=none says there is none; exit codes: 0 synthesized, 2 bad input, 3 Yosys found errors, 5 Yosys is not installed or nothing was checked\n       {}\n", voltage::converter::USAGE);
    t += &format!("       {}\n", voltage::rf::USAGE);
    for u in [voltage::units::USAGE, voltage::states::USAGE, voltage::impedance::USAGE, voltage::compensate::USAGE, voltage::netlist::USAGE, voltage::bom_out::USAGE, voltage::rail_budget::USAGE, voltage::cost::USAGE, voltage::thermal::USAGE, voltage::variants::USAGE, voltage::footprints::USAGE, voltage::review::USAGE, voltage::change::USAGE, voltage::conform::USAGE, voltage::placement::USAGE, voltage::survey::USAGE, voltage::testpoints::USAGE, voltage::pins::USAGE, voltage::straps::USAGE, voltage::levels::USAGE, voltage::align::USAGE, voltage::beside::USAGE, voltage::release::USAGE, voltage::unitlog::USAGE, voltage::corners::USAGE, voltage::print11::USAGE, voltage::bringup::USAGE, voltage::inspect::USAGE, voltage::power_check::USAGE, voltage::probe::USAGE, voltage::testplan::USAGE, voltage::choose::USAGE, voltage::substances::USAGE, voltage::approved::USAGE, voltage::memmap::USAGE, voltage::revisions::USAGE, voltage::spacing::USAGE, voltage::mask::USAGE, voltage::symbol::USAGE, voltage::timing::USAGE, voltage::magnetics::USAGE, voltage::matched::USAGE, voltage::stock::USAGE, voltage::drc::USAGE, voltage::current::USAGE, voltage::reflect::USAGE, voltage::eye::USAGE, voltage::paper::USAGE, voltage::paper::WHERE, voltage::block::USAGE, voltage::subsheet::USAGE, voltage::erc::USAGE, voltage::stackup::USAGE, voltage::arrange::USAGE, voltage::update::USAGE, voltage::land::USAGE, voltage::harness::USAGE, voltage::heat::USAGE, voltage::enclosure::USAGE, voltage::mcp::USAGE] {
        t += &format!("       {}\n", u.trim_start_matches("usage: "));
    }
    voltage::rows_b::usages().for_each(|u| t += &format!("       {}\n", u.trim_start_matches("usage: ")));
    t
}

/// A wrong or a missing argument: one line that says which, and the usage of that command. The whole help pushed that line out of the terminal.
fn usage() -> ! {
    eprint!("{}", quarter_report::usage::wrong(&whole_help(), "voltage", &std::env::args().skip(1).collect::<Vec<_>>()));
    std::process::exit(2);
}

/// The drawing as it stands in its file, its title, and its folder: that is where its commands may read files.
fn opened(file: &str) -> (Sheet, String, PathBuf) {
    let path = std::path::absolute(file).unwrap_or_else(|_| file.into());
    let bytes = quarter_report::read_file(&path, voltage::csv::LARGEST_CAPTURE).unwrap_or_else(|e| refuse(&format!("{file} was not opened: {e}.")));
    if let Some(why) = voltage::work::cut_off_in(file, &bytes) {
        eprintln!("{file}: {why}. What follows is of the part that is there.");
    }
    let sheet = Sheet::open(file, &bytes).unwrap_or_else(|e| refuse(&format!("{file} was not opened: {e}.")));
    (sheet, path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), path.parent().map(PathBuf::from).unwrap_or_default())
}

/// The drawing, worked out.
fn drawing(file: &str) -> (Sheet, String, voltage::work::Answer, PathBuf) {
    let (sheet, title, dir) = opened(file);
    let a = voltage::work::work(&sheet, &title, Some(&dir), &AtomicBool::new(false));
    (sheet, title, a, dir)
}

/// An output file is named by `--to` and has to be one of `allowed`. Said before anything runs, so that a mistake such as
/// `--to 5ms` for a crop is found at once and not after the work.
fn check_to(f: &std::path::Path, allowed: &[&str]) {
    let kind = f.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if !allowed.contains(&kind.as_str()) || (kind == "htm" && !allowed.contains(&"html")) {
        refuse(&format!("{} ends with none of {}. --to names the file to write. To crop the x of a fit, use --x-from and --x-to.", f.display(), allowed.iter().map(|a| format!(".{a}")).collect::<Vec<_>>().join(", ")));
    }
}

/// Writes the files. A file that is there already may have been handed in, so it stays unless `force` is given. Says what
/// was not written, and returns whether all were.
fn write_all(files: &[(PathBuf, Vec<u8>)], force: bool) -> bool {
    let mut all = true;
    for (f, bytes) in files {
        let mut open = std::fs::OpenOptions::new();
        if force { open.write(true).create(true).truncate(true) } else { open.write(true).create_new(true) };
        match open.open(f).and_then(|mut o| std::io::Write::write_all(&mut o, bytes)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                eprintln!("{} was not written: it is there already, and may have been handed in. Use --force to replace it, or name another file.", f.display());
                all = false;
            }
            Err(e) => {
                eprintln!("{} was not written: {e}.", f.display());
                all = false;
            }
        }
    }
    all
}

fn refuse(why: &str) -> ! {
    eprintln!("{why}");
    std::process::exit(2);
}

fn steps(mut args: impl Iterator<Item = String>) {
    let file = args.next().unwrap_or_else(|| usage());
    let mut part = None;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--part" => part = Some(args.next().unwrap_or_else(|| usage())),
            _ => usage(),
        }
    }
    let (sheet, _, a, dir) = drawing(&file);
    if let Some(f) = a.faults.first() {
        refuse(&f.text);
    }
    let mut out = voltage::steps::steps(&sheet, &a);
    if let Some(name) = part {
        let i = sheet.parts().find(|(_, p)| p.name().eq_ignore_ascii_case(&name)).unwrap_or_else(|| refuse(&format!("There is no part {name} in this drawing."))).0;
        match voltage::steps::thevenin(&sheet, &a, i, Some(&dir), &AtomicBool::new(false)) {
            Some(b) => out.insert(0, b),
            None => refuse("Only a resistor, a capacitor, a coil or a diode can be asked what it sees."),
        }
    } else if let Some(b) = voltage::steps::lone_store(&sheet).and_then(|i| voltage::steps::thevenin(&sheet, &a, i, Some(&dir), &AtomicBool::new(false))) {
        out.insert(0, b);
    }
    print!("{}", voltage::steps::text(&out));
}

/// Works a drawing out and says what each of its runs found, in words, and that no limit was held. Exit 2 when it could not run.
fn run_drawing(mut args: impl Iterator<Item = String>) {
    let file = args.next().filter(|a| !a.starts_with("--")).unwrap_or_else(|| usage());
    let mut steps = vec![];
    while let Some(a) = args.next() {
        match a.as_str() {
            "--step" => steps.push(args.next().unwrap_or_else(|| usage())),
            _ => usage(),
        }
    }
    let (mut sheet, title, dir) = opened(&file);
    for s in &steps {
        voltage::step_run::add(&mut sheet, s).unwrap_or_else(|e| refuse(&format!("{}.", e.trim_end_matches('.'))));
    }
    let a = voltage::work::work(&sheet, &title, Some(&dir), &AtomicBool::new(false));
    if let Some(f) = a.faults.first() {
        refuse(&f.text);
    }
    for d in &a.doubts {
        eprintln!("{}", d.text);
    }
    print!("{}{}", voltage::run_says::results_text(&a), voltage::step_run::text(&a));
    // Exit 0 says that it ran. Without this line it can be read as a pass.
    let (limits, unread) = voltage::sim_check::in_drawing(&a.netlist);
    let beside = voltage::sim_check::read_beside(&std::path::absolute(&file).unwrap_or_else(|_| file.clone().into()));
    print!("{}", voltage::run_says::unheld(&file, limits.len() + unread.len() + voltage::sim_check::unsaid(&sheet, beside.as_ref().map_or(0, |b| b.limits.all.len())).len(), beside.as_ref().map(|b| b.name.as_str())));
}

/// A number from two columns of a table, with its error and a verdict against what is expected.
fn fit(mut args: impl Iterator<Item = String>) {
    let file = args.next().filter(|a| !a.starts_with("--")).unwrap_or_else(|| usage());
    let (mut force, mut r, mut c) = (false, None, None);
    let (mut title, mut author, mut company) = (String::new(), String::new(), String::new());
    let (mut x, mut y, mut kind, mut ask, mut to) = (None, None, voltage::fit_lab::Kind::Line, voltage::fit_lab::Ask { x: String::new(), y: String::new(), kind: voltage::fit_lab::Kind::Line, from: None, to: None, y_power: None, expect: None, derive: None, x_unit: None, y_unit: None, y_is: None }, vec![]);
    while let Some(a) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| usage());
        match a.as_str() {
            "--x" => x = Some(value()),
            "--y" => y = Some(value()),
            "--model" => kind = voltage::fit_lab::Kind::parse(&value()).unwrap_or_else(|| refuse("--model is one of line, exp, saturation and power.")),
            "--x-from" | "--from" => ask.from = Some(value()),
            "--x-to" | "--to-x" => ask.to = Some(value()),
            "--y-is" => ask.y_is = Some(value()),
            "--force" => force = true,
            "--y-power" => ask.y_power = Some(value().parse().unwrap_or_else(|_| refuse("--y-power is a number."))),
            "--expect" => ask.expect = Some(value()),
            "--title" => title = value(),
            "--author" => author = value(),
            "--company" => company = value(),
            "--r" => r = Some(value()),
            "--c" => c = Some(value()),
            "--derive" => ask.derive = Some(value()),
            "--x-unit" => ask.x_unit = Some(value()),
            "--y-unit" => ask.y_unit = Some(value()),
            "--to" => {
                let f = PathBuf::from(value());
                check_to(&f, &["html", "htm", "xlsx"]);
                to.push(f);
            }
            _ => usage(),
        }
    }
    ask.x = x.unwrap_or_else(|| refuse("Name the column of x with --x."));
    ask.y = y.unwrap_or_else(|| refuse("Name the column of y with --y."));
    ask.kind = kind;
    let path = std::path::absolute(&file).unwrap_or_else(|_| file.clone().into());
    let bytes = quarter_report::read_file(&path, voltage::csv::LARGEST_CAPTURE).unwrap_or_else(|e| refuse(&format!("{file} was not opened: {e}.")));
    let text = String::from_utf8_lossy(&bytes);
    // An RC step: what is expected is R times C, with the tolerance of the parts.
    let mut rc_note = None;
    let mut rc_inputs = vec![];
    if r.is_some() || c.is_some() {
        if ask.expect.is_some() {
            refuse("--r and --c say what is expected (tau = R × C): give them or --expect, not both.");
        }
        let (Some(r), Some(c)) = (&r, &c) else { refuse("--r and --c go together: the resistor and the capacitor of the circuit, such as --r '10 kΩ ± 1 %' --c '100 nF ± 5 %'.") };
        let (expect, note) = voltage::fit_lab::rc_expect(r, c).unwrap_or_else(|e| refuse(&e));
        ask.expect = Some(expect);
        rc_note = Some(note);
        rc_inputs = voltage::fit_lab::rc_inputs(r, c).unwrap_or_else(|e| refuse(&e));
    }
    let mut done = voltage::fit_lab::run(&text, &ask).unwrap_or_else(|e| refuse(&format!("{e}.").replace("..", ".")));
    if let Some(note) = rc_note {
        done.notes.insert(0, note);
    }
    (done.title, done.author, done.company, done.inputs) = (title, author, company, rc_inputs);
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let report = voltage::fit_lab::report(&done, &ask, &name, &bytes).unwrap_or_else(|e| refuse(&format!("{e}.").replace("..", ".")));
    let mut files = vec![];
    for f in &to {
        let bytes = match f.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default().as_str() {
            "xlsx" => quarter_report::book::book(&report).unwrap_or_else(|e| refuse(&format!("{} was not written: {e}.", f.display()))),
            _ => quarter_report::page::page(&report).into_bytes(),
        };
        files.push((f.clone(), bytes));
    }
    // The verdict first: a file that cannot be written must not hide it.
    print!("{}", voltage::fit_lab::words(&done, &report));
    let written = write_all(&files, force);
    let code = if written { report.exit_code() } else { 2 };
    // A fit with a doubt of its own is never a clean 0, with or without an expectation.
    std::process::exit(if code == 0 && !done.doubts.is_empty() { 5 } else { code });
}

/// A made-up capture to try the fit on, written into a folder.
fn sample(mut args: impl Iterator<Item = String>) {
    if args.next().as_deref() != Some("rc-step") {
        refuse("The only sample is rc-step: voltage sample rc-step [FOLDER].");
    }
    let folder = PathBuf::from(args.next().unwrap_or_else(|| ".".into()));
    if args.next().is_some() {
        usage();
    }
    let file = voltage::captures_sample::put_rc_step(&folder).unwrap_or_else(|e| refuse(&e));
    println!("{}", voltage::captures_sample::RC_WORDS);
    println!("Written: {}", file.display());
    println!("Try: voltage fit {} --x \"Time (s)\" --y \"CH1 (V)\" --model exp --x-from 0 --r \"10 kohm +- 1 %\" --c \"100 nF +- 5 %\" --to rc-step.html --to rc-step.xlsx", file.display());
}

/// A circuit lab: the drawing worked out, laid beside what the person worked out and what the meter showed.
fn lab(mut args: impl Iterator<Item = String>) {
    let file = args.next().filter(|a| !a.starts_with("--")).unwrap_or_else(|| usage());
    let (mut to, mut force, mut parts) = (vec![], false, None);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--to" => {
                let f = PathBuf::from(args.next().unwrap_or_else(|| usage()));
                check_to(&f, &["html", "htm", "xlsx"]);
                to.push(f);
            }
            "--force" => force = true,
            "--parts-tol" => parts = Some(args.next().unwrap_or_else(|| usage()).trim_end_matches('%').trim().parse::<f64>().ok().filter(|p| p.is_finite() && *p > 0. && *p < 100.).unwrap_or_else(|| refuse("--parts-tol is the tolerance of the resistors, capacitors and coils in percent, such as 5.")) / 100.),
            _ => usage(),
        }
    }
    let path = std::path::absolute(&file).unwrap_or_else(|_| file.clone().into());
    let drawing_bytes = quarter_report::read_file(&path, voltage::csv::LARGEST_CAPTURE).unwrap_or_else(|e| refuse(&format!("{file} was not opened: {e}.")));
    let (sheet, _, a, dir) = drawing(&file);
    if let Some(f) = a.faults.first() {
        refuse(&f.text);
    }
    let beside = voltage::lab::beside(&path);
    let lab_bytes = quarter_report::read_file(&beside, voltage::csv::LARGEST_CAPTURE).unwrap_or_else(|_| refuse(&format!("There is no lab table beside the drawing. Make {} with the columns Quantity, By hand, Measured, Simulated, Meter ±.", beside.display())));
    let table = voltage::lab::Table::parse(&String::from_utf8_lossy(&lab_bytes));
    if table.rows.is_empty() && table.torn.is_empty() {
        refuse(&format!("{} has no quantity in it, so there is nothing to compare.", beside.display()));
    }
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let report = {
        let spread = parts.map(|t| voltage::lab_out::spread(&sheet, &a, &table, Some(&dir), t));
        voltage::lab_out::report_with(&sheet, &a, &table, &name, &drawing_bytes, &lab_bytes, spread.as_ref())
    };
    let mut files = vec![];
    for f in &to {
        let bytes = match f.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default().as_str() {
            "xlsx" => quarter_report::book::book(&report).unwrap_or_else(|e| refuse(&format!("{} was not written: {e}.", f.display()))),
            _ => quarter_report::page::page(&report).into_bytes(),
        };
        files.push((f.clone(), bytes));
    }
    print!("{}", voltage::lab_out::words(&report));
    let written = write_all(&files, force);
    std::process::exit(if written { report.exit_code() } else { 2 });
}

/// A capture laid over the simulation of a drawing: the largest difference and where, and with --band, whether every
/// point lies in the band around the simulated curve.
fn against(mut args: impl Iterator<Item = String>) {
    let (Some(file), Some(capture)) = (args.next().filter(|a| !a.starts_with("--")), args.next().filter(|a| !a.starts_with("--"))) else { usage() };
    let (mut trace, mut channel, mut by, mut band) = (None, None, 0., None);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--trace" => trace = Some(args.next().unwrap_or_else(|| usage())),
            "--channel" => channel = Some(args.next().unwrap_or_else(|| usage())),
            "--shift" => by = voltage::against::shift(&args.next().unwrap_or_else(|| usage())).unwrap_or_else(|| refuse("--shift is a time, such as \"-1 ms\".")),
            "--band" => band = Some(args.next().unwrap_or_else(|| usage())),
            _ => usage(),
        }
    }
    let (_, _, a, _) = drawing(&file);
    if let Some(f) = a.faults.first() {
        refuse(&f.text);
    }
    let Some(plot) = a.plots.iter().rev().find(|p| p.x.len() > 1 && p.axis_unit == "s") else { refuse("The drawing has no run in time (.tran), so there is no curve to lay the capture over.") };
    let name = trace.unwrap_or_else(|| "V(out)".into());
    // On the points of its own run: with .step a short pulse can fall between the points that the runs share.
    let Some((plot, sim)) = a.curve(plot, &name) else { refuse(&format!("{name} is not in the run in time of this drawing. Name a curve with --trace, such as --trace \"V(out)\".")) };
    // A band around a current is in amperes: 0.1 V read as 0.1 A would be no band that anybody asked for.
    let of = if sim.unit.is_empty() { "V" } else { sim.unit };
    let tol = band.map(|b| voltage::against::tolerance_in(&b, of).unwrap_or_else(|| refuse(&format!("--band is a tolerance in {of} and seconds around {name}, such as \"0.1 {of}, 50 us\"."))));
    let bytes = quarter_report::read_file(&capture, voltage::csv::LARGEST_CAPTURE).unwrap_or_else(|e| refuse(&format!("{capture} was not opened: {e}.")));
    let cap = voltage::scope::read_table_text(&String::from_utf8_lossy(&bytes)).map(|(c, _)| c).unwrap_or_else(|e| refuse(&format!("{capture} is no capture that can be read: {}.", e.message)));
    let ch = match &channel {
        Some(c) => cap.channels.iter().find(|x| x.name.eq_ignore_ascii_case(c)).unwrap_or_else(|| refuse(&format!("{capture} has no channel {c}. It has {}.", cap.channels.iter().map(|x| x.name.as_str()).collect::<Vec<_>>().join(", ")))),
        None => cap.channels.first().unwrap_or_else(|| refuse(&format!("{capture} has no channel."))),
    };
    let unit = ch.unit.as_deref().and_then(voltage::scope::unit).map_or(of, |u| u.1);
    match voltage::against::largest((&cap.time, &ch.samples), (&plot.x, &sim.values), by) {
        Some(l) => println!("{} against {name}: {}", ch.name, voltage::against::words(&l, unit)),
        None => println!("{} against {name}: they share no time. Move the capture with --shift.", ch.name),
    }
    // The largest difference may be in a row that was not read.
    let torn = voltage::scope::torn(&cap.notes);
    if let Some(why) = torn {
        println!("Not checked: {why}");
    }
    let Some(tol) = tol else { std::process::exit(if torn.is_some() { 5 } else { 0 }) };
    // Amperes inside a band around volts say nothing, and neither does a value or a time that nobody gave a unit.
    if let Some(why) = voltage::against::unlike(&cap, (ch.name.as_str(), ch.unit.as_deref()), (name.as_str(), of)) {
        println!("Not checked: {why}");
        std::process::exit(5);
    }
    if let Some(why) = voltage::against::undecided(&a, (&cap.time, &ch.samples), (&plot.x, &sim.values), by, tol) {
        println!("{why}");
        std::process::exit(5);
    }
    let b = voltage::against::band((&cap.time, &ch.samples), (&plot.x, &sim.values), by, tol);
    println!("{}", voltage::against::band_words(&b, tol, unit));
    // What came after the end of a file that was cut off was never compared.
    let cut = !cap.whole || [&file, &capture].iter().any(|f| quarter_report::read_file(f, voltage::csv::LARGEST_CAPTURE).ok().and_then(|b| voltage::work::cut_off_in(&f.to_string(), &b)).is_some());
    if cut && b.exit() == 0 {
        println!("Not checked: the last line of the drawing or of the capture has no line break, as in a file that was cut off. If it is whole, add an empty line at its end.");
        std::process::exit(5);
    }
    std::process::exit(b.exit());
}

/// A drawing worked out and held against limits, as a folder of captures is by bench.
fn check(mut args: impl Iterator<Item = String>) {
    let file = args.next().filter(|a| !a.starts_with("--")).unwrap_or_else(|| usage());
    // A KiCad project (its folder, or one of its files) gets the board check; a drawing is worked out as before.
    let project = std::path::Path::new(&file);
    if project.is_dir() || ["kicad_pro", "kicad_sch", "kicad_pcb"].iter().any(|e| project.extension().is_some_and(|x| x.eq_ignore_ascii_case(e))) {
        return board_check(project, args);
    }
    let (mut list, mut to, mut force, mut json) = (None, vec![], false, false);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--limits" => list = Some(PathBuf::from(args.next().unwrap_or_else(|| usage()))),
            "--to" => {
                let f = PathBuf::from(args.next().unwrap_or_else(|| usage()));
                check_to(&f, &["html", "htm", "xlsx"]);
                to.push(f);
            }
            "--force" => force = true,
            "--json" => json = true,
            _ => usage(),
        }
    }
    // The limits of the file named, those of NAME.limits.txt beside the drawing, where the window keeps them, and those written in
    // the drawing as `* limit ...` comments are checked together: no limit is left out.
    let (mut limits, named) = match &list {
        Some(list) => {
            let text = quarter_report::read_text(list, voltage::csv::LARGEST_CAPTURE).unwrap_or_else(|e| refuse(&format!("{} was not opened: {e}.", list.display())));
            let limits = voltage::sim_check::limits(&text).unwrap_or_else(|e| refuse(&format!("{} has errors, so nothing was checked:\n{e}", list.display())));
            (limits, Some(quarter_report::sha256(text.as_bytes())))
        }
        None => (quarter_report::limits::Limits::default(), None),
    };
    let path = std::path::absolute(&file).unwrap_or_else(|_| file.clone().into());
    let beside = voltage::sim_check::together(&mut limits, voltage::sim_check::read_beside(&path), named.as_deref());
    let bytes = quarter_report::read_file(&path, voltage::csv::LARGEST_CAPTURE).unwrap_or_else(|e| refuse(&format!("{file} was not opened: {e}.")));
    // Half a value is a value too, and a limit must not pass on it.
    if let Some(why) = voltage::work::cut_off_in(&file, &bytes) {
        refuse(&format!("{file}: {why}. Nothing was checked."));
    }
    let (sheet, title, a, dir) = drawing(&file);
    let (written, unread) = voltage::sim_check::in_drawing(&a.netlist);
    if !unread.is_empty() {
        refuse(&format!("{file} has limits that cannot be read, so nothing was checked:\n{}", voltage::sim_check::unread_words(&unread)));
    }
    let in_drawing = written.len();
    limits.all.extend(written);
    let mut unread = beside.as_ref().map(|b| b.unread.clone()).unwrap_or_default();
    // What looks like a limit and was not read as one is not left out either.
    unread.extend(voltage::sim_check::unsaid(&sheet, limits.all.len()));
    if limits.all.is_empty() && unread.is_empty() {
        refuse("There are no limits. Write one in the drawing as a SPICE directive, such as `* limit t63 value 0.9..1.1 ms`, or in NAME.limits.txt beside NAME.asc, or name a file: voltage check DRAWING.asc --limits limits.txt.");
    }
    // The seed of random runs, or that the worst case was run, is said: the same runs can be made again from it.
    for d in a.doubts.iter().filter(|d| d.text.starts_with("Random values from seed") || d.text.starts_with("Worst case")) {
        eprintln!("{}", d.text);
    }
    let mut verdicts = voltage::sim_check::check(&a, &limits);
    // A limit that could not be read counts as one that was not checked.
    let asked = limits.all.len() + unread.len();
    verdicts.extend(unread);
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    // Every file that was read: the drawing, its limits and its models.
    let mut sources = vec![quarter_report::Source { name: name.clone(), sha256: quarter_report::sha256(&bytes) }];
    sources.extend(list.iter().zip(&named).map(|(f, sum)| quarter_report::Source { name: f.file_name().unwrap_or(f.as_os_str()).to_string_lossy().into_owned(), sha256: sum.clone() }));
    sources.extend(beside.iter().filter(|b| !b.sha256.is_empty()).map(|b| quarter_report::Source { name: b.name.clone(), sha256: b.sha256.clone() }));
    let home = quarter_report::place::real(&dir).unwrap_or(dir);
    sources.extend(a.files.iter().map(|(f, sum)| quarter_report::Source { name: quarter_report::place::within(f, &home), sha256: sum.clone() }));
    let report = quarter_report::Report {
        title: if limits.title.is_empty() { format!("{title}: limits on the simulation") } else { limits.title.clone() },
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{asked} limits held against what {name} worked out."),
        places: vec!["Curve".into()],
        verdicts: verdicts.clone(),
        limits: asked,
        sources,
        last_word: "This report holds what the simulator worked out from the drawing against the limits. Whether the circuit does what it should on the bench is for the engineer.".into(),
        ..quarter_report::Report::default()
    };
    let mut files = vec![];
    for f in &to {
        let bytes = match f.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default().as_str() {
            "xlsx" => quarter_report::book::book(&report).unwrap_or_else(|e| refuse(&format!("{} was not written: {e}.", f.display()))),
            _ => quarter_report::page::page(&report).into_bytes(),
        };
        files.push((f.clone(), bytes));
    }
    // The verdicts first: a file that cannot be written must not hide them.
    if json {
        println!("{:#}", voltage::sim_check::json_with(&verdicts, asked, in_drawing, beside.as_ref()));
    } else {
        println!("{}", voltage::sim_check::headline(&verdicts, asked));
        print!("{}", voltage::sim_check::words(&verdicts));
        if let Some(b) = &beside {
            let sum = if b.sha256.is_empty() { String::new() } else { format!(" SHA-256: {}", b.sha256) };
            println!("{}{sum}", b.says(list.as_ref().map(|l| l.display().to_string()).as_deref()));
        }
    }
    let wrote = write_all(&files, force);
    std::process::exit(if wrote { voltage::sim_check::exit(&verdicts) } else { 2 });
}

/// A design folder, synthesized by Yosys when it is on this computer. Nothing is placed, routed or timed.
fn synth(mut args: impl Iterator<Item = String>) {
    use quarter_chip::{Design, Target, Tool, Tools};
    let folder = args.next().filter(|a| !a.starts_with("--")).unwrap_or_else(|| usage());
    let (mut top, mut target, mut json, mut to, mut company, mut force) = (None, Target::Generic, false, vec![], String::new(), false);
    let mut trust = false;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--top" => top = Some(args.next().unwrap_or_else(|| usage())),
            "--target" => target = args.next().and_then(|t| Target::parse(&t)).unwrap_or_else(|| refuse("--target is one of generic, ice40, ecp5, xilinx.")),
            "--to" => {
                let f = PathBuf::from(args.next().unwrap_or_else(|| usage()));
                check_to(&f, &["html", "htm", "xlsx"]);
                to.push(f);
            }
            "--company" => company = args.next().unwrap_or_else(|| usage()),
            "--force" => force = true,
            "--trust" => trust = true,
            "--json" => json = true,
            _ => usage(),
        }
    }
    let root: PathBuf = std::path::absolute(&folder).unwrap_or_else(|_| folder.clone().into());
    if !root.is_dir() {
        refuse(&format!("{folder} is not a folder."));
    }
    // As in the window: nothing of a project is given to a program before the person said yes to it.
    if !trust && voltage::Answers::mine().and_then(|a| a.answer(&root)) != Some(true) {
        let named = root.display().to_string();
        refuse(&format!("Nothing was run: you have not trusted {named}, or it changed since (without Git, each change asks again). If you trust it, say so once in Voltage, in Kernel or with: {}\nor add --trust for this run only.", match quarter_report::place::typed(&root) { Some(p) => format!("control trust {p}"), None => "control trust . (typed in that folder)".to_string() }));
    }
    let design = Design::folder(&root);
    let top = quarter_chip::choose_top(&design, top.as_deref()).unwrap_or_else(|e| refuse(&e));
    let files = quarter_chip::source_files(&design, &top);
    // VOLTAGE_YOSYS names the program to use, or "none" for no Yosys at all. Else it is looked for as the simulators are.
    let mut tools = Tools::find();
    match std::env::var("VOLTAGE_YOSYS") {
        Ok(v) if v == "none" => tools.yosys = None,
        Ok(v) if !v.is_empty() => tools.yosys = Some(Tool { path: v.into(), version: String::new() }),
        _ => {}
    }
    let version = tools.yosys.as_ref().map(|t| t.version.clone()).unwrap_or_default();
    let out = root.join(".out").join("synth");
    let s = quarter_chip::synth(&files, &design.includes, &top, target, &tools, &out, std::time::Duration::from_secs(300), &AtomicBool::new(false));
    let sources: Vec<(String, Vec<u8>)> = files.iter().filter_map(|f| Some((quarter_report::place::within(f, &root), quarter_report::read_file(f, voltage::csv::LARGEST_CAPTURE).ok()?))).collect();
    let report = voltage::synth_out::report(&s, &company, &version, &sources);
    let mut written = vec![];
    for f in &to {
        let bytes = match f.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default().as_str() {
            "xlsx" => quarter_report::book::book(&report).unwrap_or_else(|e| refuse(&format!("{} was not written: {e}.", f.display()))),
            _ => quarter_report::page::page(&report).into_bytes(),
        };
        written.push((f.clone(), bytes));
    }
    if json {
        println!("{:#}", voltage::synth_out::json(&s, &version));
    } else {
        print!("{}", voltage::synth_out::words(&s));
    }
    let wrote = write_all(&written, force);
    std::process::exit(if wrote { s.exit() } else { 2 });
}

/// A folder of captures, or one capture, measured and held against limits.
fn bench(mut args: impl Iterator<Item = String>) {
    let folder = args.next().filter(|a| !a.starts_with("--")).unwrap_or_else(|| usage());
    let (mut list, mut to, mut company, mut json, mut force) = (None, vec![], String::new(), false, false);
    let (mut hand, mut id, mut different) = (false, voltage::bench_out::UnitId::default(), None);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--hand-over" => hand = true,
            "--different" => different = Some(args.next().unwrap_or_else(|| usage())),
            "--unit" => id.name = Some(args.next().unwrap_or_else(|| usage())),
            "--serial" => id.serial = Some(args.next().unwrap_or_else(|| usage())),
            "--product" => id.product = Some(args.next().unwrap_or_else(|| usage())),
            "--revision" => id.revision = Some(args.next().unwrap_or_else(|| usage())),
            "--condition" => id.condition = Some(args.next().unwrap_or_else(|| usage())),
            "--limits" => list = Some(PathBuf::from(args.next().unwrap_or_else(|| usage()))),
            "--to" => {
                let f = PathBuf::from(args.next().unwrap_or_else(|| usage()));
                check_to(&f, &["html", "htm", "xlsx", "csv"]);
                to.push(f);
            }
            "--force" => force = true,
            "--company" => company = args.next().unwrap_or_else(|| usage()),
            "--json" => json = true,
            _ => usage(),
        }
    }
    let whole: PathBuf = std::path::absolute(&folder).unwrap_or_else(|_| folder.clone().into());
    let beside = voltage::bench::folder_of(&whole).to_path_buf();
    if hand && whole.is_file() {
        refuse(&format!("--hand-over hands over one board, which is a folder of captures. Name the folder: {}", beside.display()));
    }
    if hand && list.is_some() {
        refuse(&format!("--hand-over takes the {} beside the captures, so that Entropy can check it again. Leave out --limits.", voltage::bench::LIMITS));
    }
    // As in the window: the list that lies beside the captures, when no other is named.
    let (name, text) = match &list {
        Some(f) => (f.display().to_string(), quarter_report::read_text(f, voltage::csv::LARGEST_CAPTURE).map_err(|e| format!("{} was not opened: {e}", f.display()))),
        None => (voltage::bench::LIMITS.to_string(), voltage::bench::read_limits(&beside)),
    };
    let text = text.unwrap_or_else(|e| refuse(&format!("{e}.")));
    voltage::bench::last_limit_open(&text).unwrap_or_else(|e| refuse(&format!("{name}: {e}.")));
    let limits = voltage::bench::limits(&text).unwrap_or_else(|e| refuse(&format!("{name} has errors, so nothing was checked:\n{e}")));
    let mut b = voltage::bench::bench_by(&whole, limits, list.as_deref()).unwrap_or_else(|e| refuse(&format!("{e}.")));
    // The same table as in the window. It is asked for before anything is written.
    let odd = different.map(|w| voltage::odd::asked(&b, &w).map(|(channel, what)| voltage::odd::table(&b, &channel, what)).unwrap_or_else(|e| refuse(&format!("--different: {e}."))));
    // Two serials for one board: Entropy goes by the one in the file and calls such a handover changed.
    let other_serial = id.serial.as_ref().map(|s| s.trim()).filter(|s| !b.setup.unit.is_empty() && b.setup.unit != *s).map(|s| format!("{} has the serial {}, and this handover is of {s}. Entropy shows it as changed until {0} has {s} too.", voltage::bench::SETUP, b.setup.unit));
    // A unit named on the command line stands before the one in the file.
    if let Some(u) = id.serial.clone().or_else(|| id.name.clone()) {
        b.setup.unit = u;
    }
    if b.power_from.unwrap_or(b.limits.all.len()) == 0 && (list.is_some() || beside.join(voltage::bench::LIMITS).exists()) {
        eprintln!("{name} has no limit in it, so {}.", if b.unheld() { "nothing was checked" } else { "only the power budget was" });
    } else if json && b.exit() == 5 {
        // The words on the page have it already.
        if let Some(why) = voltage::bench_out::list_not_read(&b) {
            eprintln!("{why}");
        } else if b.unheld() {
            eprintln!("There is no {} beside the captures, so nothing was checked.", voltage::bench::LIMITS);
        }
    }
    let report = voltage::bench_out::report(&b, &company);
    let mut files = vec![];
    for f in &to {
        let bytes = match f.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default().as_str() {
            "xlsx" => quarter_report::book::book(&report).unwrap_or_else(|e| refuse(&format!("{} was not written: {e}.", f.display()))),
            "csv" => quarter_report::book::csv(&voltage::bench_out::measurements(&b)).into_bytes(),
            _ => quarter_report::page::page(&report).into_bytes(),
        };
        files.push((f.clone(), bytes));
    }
    let handed = hand.then(|| voltage::bench_out::hand_over(&b, &whole, &id).unwrap_or_else(|e| refuse(&e)));
    if json {
        let mut all = voltage::bench_out::json(&b);
        if let Some(o) = &odd {
            all["different"] = o.json();
        }
        println!("{all:#}");
    } else {
        print!("{}", voltage::bench_out::words(&b));
        if let Some(o) = &odd {
            print!("\n{}", o.words());
        }
    }
    let written = write_all(&files, force);
    if let Some((at, wrote)) = handed {
        let said = format!("Handed over to Entropy{}: {}", if wrote { "" } else { ", unchanged" }, at.display());
        if json { eprintln!("{said}") } else { println!("{said}") }
        if let Some(why) = &other_serial {
            eprintln!("{why}");
        }
    }
    std::process::exit(if written { b.exit() } else { 2 });
}

/// A KiCad project held against the checks that Voltage can run on a real board.
fn board_check(project: &std::path::Path, mut args: impl Iterator<Item = String>) {
    let (mut to, mut force, mut json) = (vec![], false, false);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--to" => {
                let f = PathBuf::from(args.next().unwrap_or_else(|| usage()));
                check_to(&f, &["html", "htm", "xlsx"]);
                to.push(f);
            }
            "--force" => force = true,
            "--json" => json = true,
            _ => usage(),
        }
    }
    let r = voltage::board_check::check(project).unwrap_or_else(|e| refuse(&format!("{e}.")));
    let report = r.report();
    let files: Vec<(PathBuf, Vec<u8>)> = to.iter().map(|f| {
        let bytes = match f.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default().as_str() {
            "xlsx" => quarter_report::book::book(&report).unwrap_or_else(|e| refuse(&format!("{} was not written: {e}.", f.display()))),
            _ => quarter_report::page::page(&report).into_bytes(),
        };
        (f.clone(), bytes)
    }).collect();
    if json {
        println!("{:#}", r.json());
    } else {
        println!("{}", r.headline());
        print!("{}", r.words());
    }
    let wrote = write_all(&files, force);
    std::process::exit(if wrote { r.exit() } else { 2 });
}

/// A drawing reads model files from its own folder only, so the ones it names go there with it. Says what it did. A file
/// that is there already is the person's own and stays.
fn take_along(drawing: &str, open: &impl Fn(&str) -> Option<String>, to: &std::path::Path) -> Vec<String> {
    let named = drawing.split(['\n', '!']).flat_map(|l| l.split("\\n")).filter_map(|l| {
        let mut w = l.split_whitespace();
        w.next().filter(|k| [".include", ".inc", ".lib"].iter().any(|n| k.eq_ignore_ascii_case(n)))?;
        Some(w.next()?.trim_matches('"').to_string())
    });
    let names: std::collections::BTreeSet<String> = named.filter(|n| std::path::Path::new(n).components().all(|c| matches!(c, std::path::Component::Normal(_)))).collect();
    names.into_iter().filter_map(|n| {
        let (text, file) = (open(&n)?, to.join(&n));
        if text.is_empty() {
            return None;
        }
        if let Some(d) = file.parent() {
            std::fs::create_dir_all(d).ok();
        }
        let made = std::fs::OpenOptions::new().write(true).create_new(true).open(&file).and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes()));
        Some(match made {
            Ok(()) => format!("{n} went beside the drawing: it reads its models there."),
            Err(_) if quarter_report::read_file(&file, voltage::csv::LARGEST_CAPTURE).is_ok_and(|b| b == text.as_bytes()) => return None,
            Err(e) => format!("{n} did not go beside the drawing: {e}. The drawing needs it there."),
        })
    }).collect()
}

/// The parts that `voltage draw` can place: ours, and those of the KiCad on this computer.
fn parts(args: impl Iterator<Item = String>) {
    use quarter_board::{library, parts};
    let (flags, words): (Vec<String>, Vec<String>) = args.partition(|a| a.starts_with("--"));
    if flags.iter().any(|f| f != "--json") {
        usage();
    }
    let typed = words.join(" ");
    let mut found: Vec<(String, String)> = parts::search(&typed).into_iter().map(|p| (p.name.to_string(), p.title.to_string())).collect();
    let folder = library::folder();
    if let Some(f) = folder.as_ref().filter(|_| !typed.is_empty()) {
        found.extend(library::search(&library::index(f), &typed, 60).into_iter().map(|s| (s.name.clone(), s.about.clone())));
    }
    if flags.is_empty() {
        found.iter().for_each(|(n, about)| println!("{n}  {about}"));
        if folder.is_none() {
            println!("KiCad was not found on this computer. Only Voltage's own symbols are listed.");
        }
    } else {
        println!("{:#}", serde_json::json!(found.iter().map(|(n, about)| serde_json::json!({"name": n, "about": about})).collect::<Vec<_>>()));
    }
}

/// Changes a KiCad schematic by commands, or begins one, and says what is on it.
fn draw(mut args: impl Iterator<Item = String>) {
    use quarter_board::{Doc, Known, check, draw::net_called, look, mine, node::mm};
    let file = args.next().filter(|a| !a.starts_with("--")).unwrap_or_else(|| usage());
    let (mut to, mut json, mut lines) = (None, false, vec![]);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--to" => to = Some(PathBuf::from(args.next().unwrap_or_else(|| usage()))),
            "--json" => json = true,
            "-" => lines.extend(std::io::stdin().lines().map(|l| l.unwrap_or_else(|e| refuse(&format!("Could not read standard input: {e}."))))),
            a if a.starts_with("--") => usage(),
            _ => lines.push(a),
        }
    }
    lines.retain(|l| !l.trim().is_empty() && !l.trim_start().starts_with("//"));
    let path = std::path::absolute(&file).unwrap_or_else(|_| file.clone().into());
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("kicad_sch")) {
        refuse(&format!("{file}: file type not supported. Use a .kicad_sch file."));
    }
    let to = to.map(|t| std::path::absolute(&t).unwrap_or(t));
    let known = Known::here();
    // Held from before it is read until it is written, so that of many runs at once none writes over another. One file has one lock,
    // however it is called, and a run that took it twice would wait for itself.
    let hold = |p: &std::path::Path| mine::hold(p).unwrap_or_else(|e| refuse(&format!("File not changed: {e}.")));
    let turns = (!lines.is_empty() || to.is_some()).then(|| (hold(&path), to.as_deref().filter(|t| mine::real(t) != mine::real(&path)).map(hold)));
    let mut notes = vec![];
    if lines.iter().any(|l| l.trim() == "undo") {
        if lines.len() > 1 || to.is_some() {
            refuse("File not changed. Use undo on its own: it reverts the whole last run.");
        }
        notes = Doc::go_back(&path, &known).unwrap_or_else(|e| refuse(&format!("File not changed: {e}.")));
        lines.clear();
    }
    let mut doc = match path.try_exists() {
        Ok(false) if !lines.is_empty() => Doc::new(),
        _ => Doc::open(&path, &known).unwrap_or_else(|e| refuse(&format!("Could not open {file}: {e}."))),
    };
    let mut done = vec![];
    for (k, l) in lines.iter().enumerate() {
        match doc.say(l) {
            Ok(d) => done.push(serde_json::json!({"command": l, "said": d.said, "nets_changed": d.wrong, "new": d.made})),
            Err(e) => refuse(&format!("Command {} failed ({l}): {e}. File not changed.", k + 1)),
        }
    }
    if !lines.is_empty() || to.is_some() {
        let own = doc.ours();
        notes = doc.keep(to.as_deref().unwrap_or(&path), Some(&path), &known).unwrap_or_else(|e| refuse(&format!("File not changed. {e}.{}", if own || to.is_some() { "" } else { " Enter its name with --to COPY.kicad_sch." })));
    }
    // It is written. The next run need not wait for the checks, nor for whoever reads the answer.
    drop(turns);
    let (wired, found) = (doc.wired(), check::check(&doc));
    let (ran, not) = check::scope(&doc);
    let place = |p: quarter_board::At| format!("{},{}", mm(p.0), mm(p.1));
    if json {
        let parts: Vec<_> = look::things(&doc.root()).into_iter().filter(|t| matches!(t.kind, look::Kind::Part | look::Kind::Sign)).map(|t| {
            let on = |p: &quarter_board::At| wired.units.iter().chain(&wired.signs).filter(|u| u.id == t.id).flat_map(|u| &u.pins).find(|q| q.at == *p).map(|q| net_called(&wired, q.net));
            let pins: Vec<_> = t.pins.iter().zip(&t.points).map(|(p, at)| serde_json::json!({"number": p.0, "name": p.1, "at": place(*at), "net": on(at)})).collect();
            serde_json::json!({"name": t.name, "value": t.value, "symbol": t.symbol, "footprint": t.footprint, "id": t.id, "at": place(t.at), "pins": pins})
        }).collect();
        let found: Vec<_> = found.iter().map(|f| serde_json::json!({"wrong": f.wrong.word(), "at": place(f.at), "text": f.text, "ids": f.ids})).collect();
        let net = |p: quarter_board::At| wired.wires.iter().find(|w| w.from == p || w.to == p).map(|w| w.net).or_else(|| wired.labels.iter().find(|l| l.at == p).map(|l| l.net)).or_else(|| wired.crosses.iter().find(|c| c.1 == p).map(|c| c.2)).map(|n| net_called(&wired, n));
        let things = look::things(&doc.root());
        let all = |k: look::Kind| things.iter().filter(move |t| t.kind == k);
        let wires: Vec<_> = all(look::Kind::Wire).filter(|t| t.points.len() > 1).map(|t| serde_json::json!({"id": t.id, "from": place(t.points[0]), "to": place(t.points[t.points.len() - 1]), "net": net(t.points[0])})).collect();
        let labels: Vec<_> = all(look::Kind::Label).map(|t| serde_json::json!({"id": t.id, "name": t.name, "at": place(t.at), "net": net(t.at)})).collect();
        let dots: Vec<_> = all(look::Kind::Dot).map(|t| serde_json::json!({"id": t.id, "at": place(t.at)})).collect();
        let crosses: Vec<_> = all(look::Kind::Cross).map(|t| serde_json::json!({"id": t.id, "at": place(t.at), "net": net(t.at)})).collect();
        println!("{:#}", serde_json::json!({"done": done, "notes": notes, "parts": parts, "wires": wires, "labels": labels, "junctions": dots, "no_connects": crosses, "wrong": found, "checked": ran, "not_checked": not, "read_only": doc.locked(), "yours": doc.ours()}));
    } else {
        for d in &done {
            let all: Vec<&str> = d["nets_changed"].as_array().into_iter().flatten().filter_map(|s| s.as_str()).collect();
            all.iter().take(3).for_each(|s| println!("NETLIST CHANGED by {}: {s}", d["command"].as_str().unwrap_or_default()));
            match all.len().saturating_sub(3) { 0 => {}, 1 => println!("and 1 more netlist change"), n => println!("and {n} more netlist changes. --json lists them all") }
            d["said"].as_array().into_iter().flatten().filter_map(|s| s.as_str()).for_each(|s| println!("{}: {s}", d["command"].as_str().unwrap_or_default()));
        }
        notes.iter().for_each(|n| println!("{n}"));
        doc.locked().into_iter().for_each(|l| println!("{l}"));
        for u in &wired.units {
            println!("{}  {}  at {}", u.name, u.value, place(u.at));
            for p in &u.pins {
                println!("    {}{}  at {}  on {}", p.number, if matches!(p.name.as_str(), "" | "~") { String::new() } else { format!(" ({})", p.name) }, place(p.at), net_called(&wired, p.net));
            }
        }
        found.iter().for_each(|f| println!("ERC at {}: {}", place(f.at), f.text));
        println!("{}.", check::headline(found.len()));
        println!("Checked ({}): {}.", ran.len(), ran.join(", "));
        println!("Not checked: {}.", not.join(", "));
        println!("{}", check::REST);
    }
    let changed = done.iter().any(|d| d["nets_changed"].as_array().is_some_and(|w| !w.is_empty()));
    std::process::exit(i32::from(changed || !found.is_empty()));
}

/// Reference designators for a KiCad drawing and its sheets.
fn annotate(mut args: impl Iterator<Item = String>) {
    let file = args.next().filter(|a| !a.starts_with("--")).unwrap_or_else(|| usage());
    let (mut all, mut dry) = (false, false);
    for a in args {
        match a.as_str() {
            "--all" => all = true,
            "--dry-run" => dry = true,
            _ => usage(),
        }
    }
    let out = voltage::annotate::run(&std::path::absolute(&file).unwrap_or_else(|_| file.clone().into()), all, dry);
    out.lines.iter().for_each(|l| if out.code != 2 { println!("{l}") } else { eprintln!("{l}") });
    std::process::exit(out.code);
}

/// A KiCad schematic with its sheets, worked out.
fn bring(mut args: impl Iterator<Item = String>) {
    let file = args.next().unwrap_or_else(|| usage());
    let (mut volts, mut to, mut json) = (vec![], None, false);
    let (mut table, mut measured, mut tol, mut page) = (None, None, None, voltage::cmd::Opts::default());
    while let Some(a) = args.next() {
        match a.as_str() {
            "--volts" => {
                let spec = args.next().unwrap_or_else(|| usage());
                let (name, v) = spec.split_once('=').unwrap_or_else(|| usage());
                volts.push((name.to_string(), v.trim_end_matches(['V', 'v']).parse().ok().filter(|v: &f64| v.is_finite()).unwrap_or_else(|| refuse(&format!("{v} is not a number of volts.")))));
            }
            "--to" => to = Some(PathBuf::from(args.next().unwrap_or_else(|| usage()))),
            "--sheet" => table = Some(PathBuf::from(args.next().unwrap_or_else(|| usage()))),
            "--measured" => measured = Some(PathBuf::from(args.next().unwrap_or_else(|| usage()))),
            "--tol" => tol = Some(voltage::rest_lab::tolerance(&args.next().unwrap_or_else(|| usage())).unwrap_or_else(|e| refuse(&format!("{e}.")))),
            "--report" => { page.take("--to", &mut args).unwrap_or_else(|e| refuse(&format!("{e}."))); }
            "--json" => json = true,
            _ => usage(),
        }
    }
    if measured.is_none() && (tol.is_some() || !page.to.is_empty()) {
        refuse("--tol and --report go with --measured TABLE.csv.");
    }
    let path = std::path::absolute(&file).unwrap_or_else(|_| file.clone().into());
    let dir = path.parent().map(PathBuf::from).unwrap_or_default();
    let title = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let text = quarter_report::read_file(&path, voltage::csv::LARGEST_CAPTURE).unwrap_or_else(|e| refuse(&format!("{file} was not opened: {e}.")));
    let open = voltage::work::beside(&dir);
    let wired = voltage::wired::read(&String::from_utf8_lossy(&text), &open).unwrap_or_else(|e| refuse(&format!("{file} was not opened: {e}.")));
    let b = voltage::bring::bring(&wired, &open, &volts).unwrap_or_else(|e| refuse(&format!("{file} was not worked out: {e}.")));
    let a = voltage::work::work(&b.sheet, &title, Some(&dir), &AtomicBool::new(false));
    if let Some(to) = &to {
        let text = if to.extension().is_some_and(|x| x.eq_ignore_ascii_case("cir") || x.eq_ignore_ascii_case("net")) { a.netlist.replace('§', "_") } else { b.sheet.write() };
        // A drawing that is there already can be the person's own work.
        let made = std::fs::OpenOptions::new().write(true).create_new(true).open(to).and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes()));
        made.unwrap_or_else(|e| refuse(&format!("{} was not written: {e}.", to.display())));
        let there = std::path::absolute(to).ok().and_then(|t| t.parent().map(PathBuf::from)).unwrap_or_default();
        if there != dir {
            take_along(&text, &open, &there).iter().for_each(|l| eprintln!("{l}"));
        }
    }
    let out = voltage::bring::said(&b, &a);
    if (table.is_some() || measured.is_some()) && !a.faults.is_empty() {
        refuse(&format!("{file} has a fault, so there is nothing to compare with: {}", a.faults[0].text));
    }
    if let Some(t) = &table {
        // What somebody filled in at the bench is not written over.
        std::fs::OpenOptions::new().write(true).create_new(true).open(t).and_then(|mut f| std::io::Write::write_all(&mut f, voltage::rest_lab::sheet(&out).as_bytes())).unwrap_or_else(|e| refuse(&format!("{} was not written: {e}.", t.display())));
    }
    if let Some(m) = &measured {
        let bytes = quarter_report::read_file(m, voltage::csv::LARGEST_CAPTURE).unwrap_or_else(|e| refuse(&format!("{} was not opened: {e}.", m.display())));
        let c = voltage::rest_lab::compare(&out, &String::from_utf8_lossy(&bytes), tol).unwrap_or_else(|e| refuse(&format!("{}: {e}.", m.display())));
        let r = c.report(&title, &m.display().to_string(), &bytes, "");
        page.json = json;
        std::process::exit(page.end(&r, &c.words(&r), &c.json(&r)).unwrap_or_else(|e| refuse(&e)));
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&out.json()).expect("a report is text"));
    } else {
        print!("{}", out.text(&title));
    }
    std::process::exit(if a.faults.is_empty() { 0 } else { 1 });
}

fn ask(mut args: impl Iterator<Item = String>) {
    let (file, question) = match (args.next(), args.next()) {
        (Some(f), Some(q)) => (f, q),
        _ => usage(),
    };
    let (mut agent, mut show) = (None, false);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--agent" => agent = Some(args.next().unwrap_or_else(|| usage())),
            "--show" => show = true,
            _ => usage(),
        }
    }
    let (sheet, title, a, dir) = drawing(&file);
    let lab = quarter_report::read_text(voltage::lab::beside(&dir.join(format!("{title}.asc"))), voltage::csv::LARGEST_CAPTURE).map(|t| voltage::lab::Table::parse(&t)).unwrap_or_default();
    let text = voltage::ask::prompt(&question, &voltage::ask::context(&sheet, &title, &a, &lab)).unwrap_or_else(|e| refuse(&e));
    if show {
        return print!("{text}");
    }
    let found = voltage::ask::find();
    let pick = match &agent {
        None => found.first(),
        Some(n) => {
            let known = voltage::ask::AGENTS.iter().find(|a| a.program == n).unwrap_or_else(|| refuse(&format!("{n} is not an agent Voltage can ask. It can ask {}.", voltage::ask::AGENTS.iter().map(|a| a.program).collect::<Vec<_>>().join(" and "))));
            Some(found.iter().find(|f| f.agent == *known).unwrap_or_else(|| refuse(&format!("{} is not on this computer.", known.name))))
        }
    };
    let Some(f) = pick else { refuse("There is no agent on this computer that Voltage can ask. Claude Code or Codex would do.") };
    eprintln!("Asking {}. {}", f.agent.name, f.agent.held);
    match voltage::ask::ask(f, &text, &AtomicBool::new(false), voltage::ask::LIMIT) {
        Ok(t) => println!("{t}"),
        Err(e) => refuse(&e),
    }
}

/// A tolerance of `compare`: a number of 0 or more. No difference is above "nan" or "inf", so those are refused.
fn number(v: Option<String>) -> f64 {
    v.and_then(|s| s.parse::<f64>().ok()).filter(|x| x.is_finite() && *x >= 0.).unwrap_or_else(|| usage())
}

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    // `voltage COMMAND --help` or `voltage help COMMAND`: that command alone. It reads no file and writes none.
    let asked = match &words[..] {
        [h, c] if h == "help" => Some(c),
        [c, rest @ ..] if quarter_report::usage::asks(rest) => Some(c),
        [h] if matches!(h.as_str(), "help" | "--help" | "-h") => {
            println!("{}\nHelp for one command: voltage COMMAND --help", whole_help());
            return;
        }
        _ => None,
    };
    if let Some(text) = asked.and_then(|c| quarter_report::usage::of(&whole_help(), "voltage", c)) {
        print!("{text}");
        return;
    }
    let mut args = words.into_iter();
    match args.next().as_deref() {
        None => {
            print!("{}", describe(&app(), &palette()));
            return;
        }
        Some("compare") => {}
        Some("steps") => return steps(args),
        Some("run") => return run_drawing(args),
        Some("ask") => return ask(args),
        Some("bring") => return bring(args),
        Some("draw") => return draw(args),
        Some("annotate") => return annotate(args),
        Some("parts") => return parts(args),
        Some("calc") => {
            let (text, code) = voltage::calc::cli::cli(&args.collect::<Vec<_>>());
            if code == 2 { eprint!("{text}") } else { print!("{text}") }
            std::process::exit(code);
        }
        Some("bench") => return bench(args),
        Some("converter") => std::process::exit(voltage::converter::cli(args)),
        Some("synth") => return synth(args),
        Some("rf") => std::process::exit(voltage::rf::cli(args)),
        Some("units") => std::process::exit(voltage::units::cli(args)),
        Some("states") => std::process::exit(voltage::states::cli(args)),
        Some("impedance") => std::process::exit(voltage::impedance::cli(args)),
        Some("compensate") => std::process::exit(voltage::compensate::cli(args)),
        Some("netlist") => std::process::exit(voltage::netlist::cli(args)),
        Some("bom") => std::process::exit(voltage::bom_out::cli(args)),
        Some("rails") => std::process::exit(voltage::rail_budget::cli(args)),
        Some("cost") => std::process::exit(voltage::cost::cli(args)),
        Some("thermal") => std::process::exit(voltage::thermal::cli(args)),
        Some("variants") => std::process::exit(voltage::variants::cli(args)),
        Some("footprints") => std::process::exit(voltage::footprints::cli(args)),
        Some("measure") => std::process::exit(voltage::survey::cli(args)),
        Some("testpoints") => std::process::exit(voltage::testpoints::cli(args)),
        Some("pinmap") => std::process::exit(voltage::pins::cli(args)),
        Some("straps") => std::process::exit(voltage::straps::cli(args)),
        Some("levels") => std::process::exit(voltage::levels::cli(args)),
        Some("align") => std::process::exit(voltage::align::cli(args)),
        Some("beside") => std::process::exit(voltage::beside::cli(args)),
        Some("release") => std::process::exit(voltage::release::cli(args)),
        Some("log") => std::process::exit(voltage::unitlog::cli(args)),
        Some("corners") => std::process::exit(voltage::corners::cli(args)),
        Some("print") => std::process::exit(voltage::print11::cli(args)),
        Some("place") => std::process::exit(voltage::placement::cli(args)),
        Some("review") => std::process::exit(voltage::review::cli(args)),
        Some("change") => std::process::exit(voltage::change::cli(args)),
        Some("bringup") => std::process::exit(voltage::bringup::cli(args)),
        Some("inspect") => std::process::exit(voltage::inspect::cli(args)),
        Some("power") => std::process::exit(voltage::power_check::cli(args)),
        Some("probe") => std::process::exit(voltage::probe::cli(args)),
        Some("testplan") => std::process::exit(voltage::testplan::cli(args)),
        Some("choose") => std::process::exit(voltage::choose::cli(args)),
        Some("substances") => std::process::exit(voltage::substances::cli(args)),
        Some("approved") => std::process::exit(voltage::approved::cli(args)),
        Some("memmap") => std::process::exit(voltage::memmap::cli(args)),
        Some("revisions") => std::process::exit(voltage::revisions::cli(args)),
        Some("spacing") => std::process::exit(voltage::spacing::cli(args)),
        Some("mask") => std::process::exit(voltage::mask::cli(args)),
        Some("symbol") => std::process::exit(voltage::symbol::cli(args)),
        Some("timing") => std::process::exit(voltage::timing::cli(args)),
        Some("magnetics") => std::process::exit(voltage::magnetics::cli(args)),
        Some("match") => std::process::exit(voltage::matched::cli(args)),
        Some("stock") => std::process::exit(voltage::stock::cli(args)),
        Some("drc") => std::process::exit(voltage::drc::cli(args)),
        Some("current") => std::process::exit(voltage::current::cli(args)),
        Some("reflect") => std::process::exit(voltage::reflect::cli(args)),
        Some("eye") => std::process::exit(voltage::eye::cli(args)),
        Some("plot") => std::process::exit(voltage::paper::cli(args)),
        Some("where") => std::process::exit(voltage::paper::cli_where(args)),
        Some("block") => std::process::exit(voltage::block::cli(args)),
        Some("sheet") => std::process::exit(voltage::subsheet::cli(args)),
        Some("erc") => std::process::exit(voltage::erc::cli(args)),
        Some("arrange") => std::process::exit(voltage::arrange::cli(args)),
        Some("update") => std::process::exit(voltage::update::cli(args)),
        Some("land") => std::process::exit(voltage::land::cli(args)),
        Some("harness") => std::process::exit(voltage::harness::cli(args)),
        Some("heat") => std::process::exit(voltage::heat::cli(args)),
        Some("enclosure") => std::process::exit(voltage::enclosure::cli(args)),
        Some("conform") => std::process::exit(voltage::conform::cli(args)),
        Some("mcp") => std::process::exit(voltage::mcp::cli(args)),
        Some("check") => return check(args),
        Some("against") => return against(args),
        // The build: the room holds every program it hands on to the commit it was built from.
        Some("--version") => return println!("voltage {} ({})", env!("CARGO_PKG_VERSION"), option_env!("QUARTER_COMMIT").unwrap_or("unknown")),
        Some("lab") => return lab(args),
        Some("fit") => return fit(args),
        Some("sample") => return sample(args),
        Some(c) if voltage::rows_b::has(c) => std::process::exit(voltage::rows_b::cli(c, args)),
        Some(_) => usage(),
    }
    let (a, b) = match (args.next(), args.next()) {
        (Some(a), Some(b)) => (a, b),
        _ => usage(),
    };
    let mut req = CompareRequest { a, b, key: Vec::new(), show_values: false };
    let mut engine = VoltageEngine::default();
    let mut text = false;
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--key" => req.key = vec![args.next().unwrap_or_else(|| usage())],
            "--bom" => engine.kind = Some(Kind::Bom),
            "--scope" => engine.kind = Some(Kind::Scope),
            "--tol" => engine.tolerance.abs = number(args.next()),
            "--rel" => engine.tolerance.rel = number(args.next()),
            "--channel-tol" => {
                let spec = args.next().unwrap_or_else(|| usage());
                let (name, v) = spec.split_once('=').unwrap_or_else(|| usage());
                engine.tolerance.per_channel.insert(name.to_string(), number(Some(v.to_string())));
            }
            "--values" => req.show_values = true,
            "--text" => text = true,
            _ => usage(),
        }
    }
    let out = engine.compare_full(&req);
    let open: &[String] = match &out.detail { Detail::Bom(d) => &d.not_checked, Detail::Scope(d) => &d.not_checked, Detail::None => &[] };
    // Nothing differs and something was not compared: that is not "same", in no word of it.
    let verdict = if out.exit == quarter_engine::ExitCode::Unchecked { "not checked: nothing differs in what was compared, and some of it was not compared".to_string() } else { out.report.verdict() };
    if text {
        println!("{verdict}");
        match &out.detail {
            Detail::Bom(d) => {
                for p in &d.added {
                    println!("  added    {} {} {}", p.key, p.value, p.footprint);
                }
                for p in &d.removed {
                    println!("  removed  {} {} {}", p.key, p.value, p.footprint);
                }
                for c in &d.changes {
                    println!("  {:<9}{} {:?}: {} -> {}", "changed", c.key, c.kind, c.a, c.b);
                }
                for q in &d.quantity_changes {
                    println!("  quantity {}: {} -> {}", q.part, q.a, q.b);
                }
                for n in &d.notes {
                    println!("  note     {n}");
                }
                for n in &d.not_checked {
                    println!("  not checked  {n}");
                }
            }
            Detail::Scope(d) => {
                for c in &d.channels {
                    let mark = if c.exceeds { "EXCEEDS" } else { "ok" };
                    println!(
                        "  {:<8} {} max diff {:.6} at t={:.6e} (limit {:.6}); mean {:.6} -> {:.6}, rms {:.6} -> {:.6}",
                        mark, c.name, c.max_abs_diff, c.at_time, c.limit, c.a.mean, c.b.mean, c.a.rms, c.b.rms
                    );
                }
                for n in &d.not_checked {
                    println!("  not checked: {n}");
                }
            }
            Detail::None => {}
        }
    } else {
        let mut j = serde_json::to_value(&out.report).expect("report serializes");
        j["verdict"] = serde_json::json!(verdict);
        j["exit_code"] = serde_json::json!(out.exit.code());
        j["not_checked"] = serde_json::json!(open);
        println!("{j:#}");
    }
    std::process::exit(out.exit.code());
}
