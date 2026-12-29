//! What fits into the page where a KiCad schematic is drawn. It knows no window: the widths of the letters are a table, so
//! a test can say for every width of a window that the panel at the right is whole. The window asks here what to show.
//! Also how wide a label on a wire of the other sheet is.

pub use quarter_shell::font::width;

/// The list of symbols at the left, and the panel with the properties and the ERC at the right.
pub const LIST: f32 = 226.;
pub const SIDE: f32 = 290.;
/// The room at both edges of the window and between the three.
const GAPS: f32 = 4. * 6.;
/// The smallest window that the app allows.
pub const LEAST: f32 = 960.;

/// How wide the sheet in the middle is. The panels keep their width, whatever stands at the foot.
pub fn middle(window: f32) -> f32 {
    (window - LIST - SIDE - GAPS).max(0.)
}

/// What to do next, by what is going on.
pub const HINTS: [(&str, &str); 10] = [
    ("part", "Click to place the component."),
    ("power", "Click a pin or a wire to place the power symbol."),
    ("no-connect", "Click a pin that is intentionally unconnected."),
    ("wire 0", "Click a pin to start a wire."),
    ("wire 1", "Click a pin to finish, or an empty spot for a corner."),
    ("drag", "Release to place. Wires stay connected."),
    ("selected", "Drag to move. Double-click to edit the value."),
    ("empty", "Select a first component in the list on the left."),
    ("good", "ERC: no errors. Place the next component, or save."),
    ("wrong", "Fix the marked ERC errors."),
];

pub fn hint(id: &str) -> &'static str {
    HINTS.iter().find(|h| h.0 == id).map_or("", |h| h.1)
}

/// The line at the foot: what to do or what was said, the keys for it, and the last command in a box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Foot {
    pub keys: bool,
    /// How wide the box of the last command is. 0: there is no room, and it still stands in the history.
    pub last: f32,
    /// What is left over. Below 0 the first sentence is cut.
    pub left: f32,
}

/// The sentence comes first, then the box, then the keys: those are all there or not at all.
pub fn foot(window: f32, what: &str, keys: &str, last: bool) -> Foot {
    const BOX: (f32, f32) = (110., 330.);
    let room = middle(window) - 24. - width(what, 13.);
    let label = width("Last", 12.) + 2. * 12.;
    let keys_wide = width(keys, 12.) + 8.;
    let boxed = if last && room - label >= BOX.0 { (room - label).min(BOX.1) } else { 0. };
    let used = if boxed > 0. { boxed + label } else { 0. };
    let shown = !keys.is_empty() && room - used >= keys_wide;
    Foot { keys: shown, last: boxed, left: room - used - if shown { keys_wide } else { 0. } }
}

/// The size of the letters of a wire's label, and the room of its ground at each side.
pub const LABEL: (f32, f32) = (10.5, 5.);

/// How wide a wire's label is at most, with its ground.
pub fn label(text: &str) -> f32 {
    width(text, LABEL.0) + 2. * LABEL.1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_at_the_foot_pushes_the_panel_out() {
        let long = "R rotates, M mirrors, Delete deletes, W draws a wire";
        for window in (LEAST as usize..=2600).map(|w| w as f32) {
            assert_eq!(LIST + middle(window) + SIDE + GAPS, window);
            for (id, what) in HINTS {
                for last in [false, true] {
                    let f = foot(window, what, long, last);
                    assert!(f.left >= -0.01, "{id} at {window}: {} too wide", -f.left);
                    assert!(f.last == 0. || f.last >= 110. && last, "{id} at {window}: {f:?}");
                }
            }
        }
        // The windows of the pictures: all of it in the large one, and the box stays in the one of 1040.
        assert!(foot(1360., hint("selected"), long, true).last >= 110. && foot(1040., hint("selected"), long, true).last >= 110.);
        assert!(foot(1360., hint("good"), "Ctrl+S saves", true) == Foot { keys: true, last: 330., ..foot(1360., hint("good"), "Ctrl+S saves", true) });
        // A sentence that is longer than the line is cut, and nothing else is there.
        let f = foot(LEAST, &"long ".repeat(60), long, true);
        assert!(f.left < 0. && f.last == 0. && !f.keys);
    }

    #[test]
    fn no_sentence_is_wider_in_our_fonts_than_the_table_says() {
        for file in [&include_bytes!("../../../crates/kit/assets/fonts/Geist-SemiBold.ttf")[..], include_bytes!("../../../crates/kit/assets/fonts/Geist-Medium.ttf"), include_bytes!("../../../crates/kit/assets/fonts/Geist-Regular.ttf")] {
            let face = ttf_parser::Face::parse(file, 0).unwrap();
            for text in HINTS.iter().map(|h| h.1).chain(["Last", "R rotates, M mirrors, Delete deletes, W draws a wire"]) {
                let real: f32 = text.chars().map(|c| f32::from(face.glyph_hor_advance(face.glyph_index(c).unwrap()).unwrap()) * 13. / f32::from(face.units_per_em())).sum();
                assert!(width(text, 13.) + 0.1 >= real, "{text}: {real}");
            }
        }
    }

    /// A fixed width for each letter was too little for short values: "10 mV" needs 41 and got 31. A sign that the font
    /// lacks comes from the system, and is not counted here.
    #[test]
    fn no_label_of_a_wire_is_wider_than_its_room() {
        let face = ttf_parser::Face::parse(include_bytes!("../../../crates/kit/assets/fonts/Geist-Regular.ttf"), 0).unwrap();
        for text in ["5 V", "10 V", "10 mV", "100 mV", "200 mA", "10.00 MW", "DC: 10 mV", "n1  3.300 V", "0.71 V ∠−45° at 1 kHz", "0.51 V at 5 ms"] {
            let real: f32 = text.chars().filter_map(|c| face.glyph_hor_advance(face.glyph_index(c)?)).map(f32::from).sum::<f32>() * LABEL.0 / f32::from(face.units_per_em());
            assert!(label(text) + 0.1 >= real + 2. * LABEL.1, "{text}: {real}");
        }
    }
}
