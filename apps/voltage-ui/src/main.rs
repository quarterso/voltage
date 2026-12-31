//! Voltage by Quarter: the window. Draw a circuit and see at once what it does.
//!
//! `voltage-app [FILE]` opens a drawing. The engine lives in `apps/voltage` and the crates it uses.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod side;
mod board;
mod chip;
mod deck;
mod sheet;
mod sim_out;
mod state;
mod captures;
mod paper;
mod limits;
mod ratings;
mod route;
mod spread;
mod sums;
mod tune;
mod unsaved;
mod view;
#[cfg(test)]
mod first_tests;

use std::path::PathBuf;

use gpui::{App, WindowOptions, prelude::*, px, size};
use quarter_settings::{Control, Item, Page, Scope, Section};
use state::Volt;

const fn item(key: &'static str, title: &'static str, about: &'static str, control: Control) -> Item {
    Item { key, title, about, scope: Scope::App, control }
}

pub const PAGES: &[Page] = &[
    Page {
        id: "circuit",
        title: "Circuit",
        icon: "voltage",
        sections: &[
            Section { title: "Working it out", items: &[item("run.live", "Work it out while I draw", "Otherwise press F5. A circuit that takes long is stopped when you change it.", Control::Switch { on: true })] },
            Section { title: "On the sheet", items: &[
                item("sheet.volts", "Show voltages on the wires", "Of the point of rest.", Control::Switch { on: true }),
                item("sheet.grid", "Show the grid", "", Control::Switch { on: true }),
            ] },
        ],
    },
    Page { id: "about", title: "About", icon: "info", sections: &[] },
];

fn main() {
    quarter_kit::timing::start();
    // Kernel and Hub ask what changed in a file of ours as `voltage-app --explain NAME BEFORE AFTER`: answered, no window.
    let asked: Vec<std::ffi::OsString> = std::env::args_os().collect();
    if let Some(code) = quarter_explain::serve(&asked, voltage::explain::parts, None) {
        std::process::exit(code);
    }
    env_logger::init();
    if let Some(d) = quarter_kit::settings::quarter_dir() {
        quarter_kit::crash::watch(d.join("Voltage"), "Voltage", env!("CARGO_PKG_VERSION"));
    }
    let file = std::env::args_os().nth(1).map(PathBuf::from).and_then(|f| std::path::absolute(f).ok());
    gpui_platform::application().with_assets(quarter_kit::Assets(&[])).run(move |cx: &mut App| {
        if let Err(e) = quarter_kit::load_fonts(cx) {
            eprintln!("voltage: the fonts did not load: {e}");
        }
        quarter_kit::settings::init("Voltage", PAGES, cx);
        quarter_kit::status::set_app_version(env!("CARGO_PKG_VERSION"));
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = quarter_kit::place::window_bounds("Voltage", size(px(1360.), px(860.)), cx);
        cx.open_window(
            WindowOptions { window_bounds: Some(bounds), window_min_size: Some(size(px(960.), px(600.))), ..quarter_kit::window_options("Voltage", "quarter.voltage") },
            move |window, cx| {
                cx.new(|cx| {
                    quarter_kit::place::remember("Voltage", window, cx);
                    Volt::new(file, window, cx)
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

#[cfg(test)]
mod save_tests {
    /// Every save dialog of this app starts where the kit says (next to the open file, then where the last file was used) and
    /// what it writes goes through the kit for its ending: one helper for all apps, in crates/kit/src/save.rs.
    #[test]
    fn every_save_dialog_starts_where_the_kit_says_and_adds_its_ending() {
        for (name, src) in [("paper.rs", include_str!("paper.rs")), ("state.rs", include_str!("state.rs"))] {
            let src = src.split("#[cfg(test)]").next().unwrap();
            assert_eq!(src.matches("prompt_for_new_path(").count(), src.matches("quarter_kit::save::dir(").count(), "{name}: a dialog starts somewhere else");
            assert!(src.contains("quarter_kit::save::with_extension(") || src.contains("quarter_kit::save::with_one_of(") || src.contains("with_type(") || src.contains("with_end("), "{name}: no ending is added");
        }
    }
}
