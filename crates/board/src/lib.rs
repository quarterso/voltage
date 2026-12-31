//! Schematics and layouts of real boards, in KiCad's own format.
//!
//! - [`node`]: the bracketed lists of its files, each with its place in the text.
//! - [`doc`]: a file as a document. The text itself is kept, so what nobody changed stays byte for byte.
//! - [`layout`]: the same for a `.kicad_pcb`.
//! - [`mine`]: which drawings are the person's own, and the file as it was before.
//! - [`draw`]: the commands that change it. The window, the command line and an agent send the same ones.
//! - [`parts`]: our own small set of symbols; [`library`] reads those of an installed KiCad.
//! - [`look`]: where everything stands on the sheet, to point at it.
//! - [`wired`]: what is joined to what.
//! - [`annotate`]: reference designators for every part (R?, then R7), over all sheets.
//! - [`check`]: what is wrong with a drawing, with the place.
//! - [`kicad`]: the parts and net names of a drawing or board, to say what changed; [`value`]: "4k7" is 4700.
//!   Small and without the rest of Voltage, so Kernel can hold firmware pins against a board on its own.

pub mod annotate;
pub mod check;
pub mod doc;
pub mod draw;
pub mod kicad;
pub mod layout;
pub mod library;
pub mod look;
pub mod mine;
pub mod node;
pub mod parts;
pub mod value;
pub mod wired;

pub use doc::Doc;
pub use draw::Command;
pub use mine::Known;
pub use node::At;
