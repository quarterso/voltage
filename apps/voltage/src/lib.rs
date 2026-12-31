//! Voltage by Quarter: the electrical app's readers and its engine.
//!
//! - [`bom`]: compare two BOMs by designator or part number; [`bom_out`] makes one from a KiCad schematic with its sheets.
//! - [`scope`]: compare two scope or DAQ captures channel by channel, with a tolerance.
//! - [`bench`]: a folder of captures, measured and held against limits; [`bench_out`] writes the table and the page.
//! - [`beside`]: a good capture under this one: where the two differ most, and where first.
//! - [`odd`]: which capture of a folder is different from the others in one measurement.
//! - [`captures_sample`]: four made-up captures, one over its limit, and a made-up RC step to fit.
//! - [`converter`]: the report of a DC-DC converter that was measured on a bench.
//! - [`lab_out`]: a circuit lab as a page: by hand, simulated and measured, with whether they agree.
//! - [`step_run`]: a part, a source or the temperature through several values, from the command.
//! - [`spread`]: the limits of a drawing held with every part at the ends of its tolerance.
//! - [`stress`]: every part held against its rated voltage, current and power.
//! - [`tune`]: a curve worked out from others, and what is different between two drawings.
//! - [`steps`]: the way to the answer of a circuit at rest, as one would write it on paper.
//! - [`wired`]: what is joined to what in a KiCad schematic.
//! - [`bring`]: a KiCad schematic as a circuit that can be worked out.
//! - [`foot`]: what fits into the page where a KiCad schematic is drawn.
//! - [`rest`]: its voltages at rest, each at its place on the schematic.
//! - [`rf`]: the file of a network analyser, or a phase noise curve, held against a mask.
//! - [`pcb`]: a KiCad board with the places of its parts and pads; [`placement`] writes the placement file.
//! - [`board_edit`]: a board layout that is changed: components moved, tracks and vias drawn and deleted.
//! - [`netlist`]: a KiCad schematic as the netlist file that KiCad's board editor imports, read back and held against it.
//! - [`footprints`]: the footprint of every part, held against a library and the pins of its symbol.
//! - [`review`]: a schematic held against a checklist; [`answers`] is the sheet that a person fills in.
//! - [`change`]: what a change of a schematic touches, what to test again, and the revision record.
//! - [`conform`]: every requirement of a specification with the results that show it.
//! - [`ask`]: a question about a circuit for the person's own agent program, read only.
//! - [`mcp`]: Voltage's tools for an agent over one folder, read only.
//! - [`cost`], [`thermal`], [`variants`]: the price of a board, a thermal log against ratings, and assembly variants.
//! - [`engine::VoltageEngine`]: both, behind the shared `Engine` trait.

pub mod explain;
pub mod against;
pub mod align;
pub mod beside;
pub mod answers;
pub mod change;
pub mod deck;
pub mod conform;
pub mod review;
pub mod annotate;
pub mod ask;
pub mod bench;
pub mod bench_out;
pub mod bom;
pub mod bom_out;
pub mod board_check;
pub mod board_edit;
pub mod bring;
pub mod circuit;
pub mod calc;
pub mod boards_sample;
pub mod captures_sample;
pub mod converter;
pub mod corners;
pub mod csv;
pub mod binwave;
pub mod isf;
pub mod sealed;
pub mod wfm;
pub mod desk;
pub mod engine;
pub mod foot;
pub mod footprints;
pub mod netlist;
pub mod pcb;
pub mod pins;
pub mod placement;
pub mod fit_lab;
pub mod forms;
pub use quarter_board::kicad;
/// The person's answers to "may this project run its own programs?": one list for the suite, which Kernel writes too.
pub use quarter_engine::git::Answers;
pub mod lab;
pub mod lab_out;
pub mod levels;
pub mod mcp;
pub mod meas_stats;
pub mod measure;
pub mod odd;
pub mod plan;
pub mod power;
pub mod rail_budget;
pub mod spectrum;
pub mod print11;
pub mod proof;
pub mod release;
pub mod rest;
pub mod rf;
pub mod run_says;
pub mod samples;
pub mod sim_check;
pub mod smith;
pub mod scope;
pub mod cmd;
pub mod compensate;
pub mod impedance;
pub mod rest_lab;
pub mod states;
pub mod spread;
pub mod step_run;
pub mod straps;
pub mod unitlog;
pub mod units;
pub mod steps;
pub mod tune;
pub mod stress;
pub mod survey;
pub mod synth_out;
pub mod table;
pub use quarter_board::value;
pub use quarter_board::wired;
pub mod cost;
pub mod testpoints;
pub mod thermal;
pub mod titles;
pub mod variants;
pub mod bringup;
pub mod inspect;
pub mod power_check;
pub mod probe;
pub mod testplan;
pub mod choose;
pub mod substances;
pub mod approved;
pub mod memmap;
pub mod revisions;
pub mod copper;
pub mod around;
pub mod spacing;
pub mod mask;
pub mod symbol;
pub mod timing;
pub mod magnetics;
pub mod matched;
pub mod stock;
pub mod drc;
pub mod current;
pub mod reflect;
pub mod eye;
pub mod paper;
pub mod block;
pub mod subsheet;
pub mod erc;
pub mod stackup;
pub mod arrange;
mod flip;
mod solid;
mod declare;
pub mod update;
pub mod land;
pub mod harness;
pub mod heat;
pub mod enclosure;
pub mod rows_b;
pub mod buses;
pub mod compliance;
pub mod feasible;
pub mod document;
pub mod production;
pub mod soak;
pub mod fault;
pub mod emc;
pub mod coupons;
pub mod fab;
pub mod drawings;
pub mod gerber;
pub mod gerber_check;
pub mod work;

use quarter_shell::{accent, base_palette, AppInfo, Capability, Palette};

pub fn app() -> AppInfo {
    AppInfo { name: "Voltage", discipline: "electrical", accent: accent::VOLTAGE }
}

/// The base commands plus this discipline's first ones.
pub fn palette() -> Palette {
    let mut p = base_palette();
    p.register("voltage.compare-bom", "Compare two BOMs by designator or part number", Capability::Compare).expect("unique");
    p.register("voltage.compare-capture", "Compare two scope or DAQ captures", Capability::Compare).expect("unique");
    p.register("voltage.bench-vs-limits", "Check a bench run against its limits", Capability::Runs).expect("unique");
    p.register("voltage.checkpoint-project", "Checkpoint the KiCad project", Capability::Checkpoints).expect("unique");
    p
}

#[cfg(test)]
mod tests {
    #[test]
    fn registers_its_commands() {
        assert!(super::palette().len() > 4);
    }
}
