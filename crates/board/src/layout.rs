//! A `.kicad_pcb` as a document that is changed. As with a schematic, the text of the file is the document ([`Doc`]): new words
//! are put at the places that change, and everything else stays byte for byte. What a change means on the board is for the caller;
//! here are the text, its steps to undo, and the way back to the disk.

use std::ops::Range;
use std::path::{Path, PathBuf};

use crate::doc::{Doc, uuid};
use crate::mine::{before, lay, may_write, print_of, real, settle_over, write};
use crate::node::{Node, quoted};
use crate::parts::EIGHT;

/// The board format of KiCad 6.0, and that of KiCad 10.0, the newest that was looked at.
pub const OLDEST: u32 = 20211014;
pub const NEWEST: u32 = 20260206;

#[derive(Debug, Clone)]
pub struct Layout {
    doc: Doc,
    /// The file whose board from before is kept beside it already. A second save does not write over that one.
    kept: Option<PathBuf>,
}

impl Layout {
    pub fn read(bytes: &[u8]) -> Result<Layout, String> {
        Ok(Layout { doc: Doc::of(bytes, "kicad_pcb", "board", (OLDEST, NEWEST))?, kept: None })
    }

    /// The document with its steps, to look at.
    pub fn doc(&self) -> &Doc {
        &self.doc
    }

    pub fn undo(&mut self) -> bool {
        self.doc.undo()
    }

    /// Undoes the last step for good: there is nothing to redo.
    pub fn take_back(&mut self) {
        self.doc.take_back();
    }

    pub fn redo(&mut self) -> bool {
        self.doc.redo()
    }

    pub fn go_to(&mut self, count: usize) -> bool {
        self.doc.go_to(count)
    }

    pub fn bring_back(&mut self, text: &str) -> Result<(), String> {
        self.doc.bring_back(text)
    }

    /// The copper layers from the front to the back.
    pub fn copper(&self) -> Vec<String> {
        let root = self.doc.root();
        let mut all: Vec<String> = root.one("layers").map_or(vec![], |l| l.items().iter().skip(1).map(|n| n.at(1).to_string()).filter(|n| n.ends_with(".Cu")).collect());
        // Since KiCad 9 the file has the back before the inner ones.
        all.sort_by_key(|n| match n.as_str() { "F.Cu" => 0, "B.Cu" => 2, _ => 1 });
        all
    }

    /// How this file writes that a track is on a net: by its number, and since KiCad 10 by its name.
    pub fn net(&self, name: &str) -> Result<String, String> {
        let root = self.doc.root();
        let mut listed = root.all("net").peekable();
        if listed.peek().is_none() {
            return Ok(format!("(net {})", quoted(name)));
        }
        listed.find(|n| n.at(2) == name).map(|n| format!("(net {})", n.at(1))).ok_or_else(|| format!("the board has no net {name}"))
    }

    /// The number by lot of a new track, as this version writes it.
    pub fn id(&self) -> String {
        if self.doc.version() >= EIGHT { format!("(uuid \"{}\")", uuid()) } else { format!("(tstamp {})", uuid()) }
    }

    /// All of a thing, with the line it stands on when nothing else does.
    pub fn whole(&self, place: Range<usize>) -> Range<usize> {
        self.doc.whole(place)
    }

    /// One step: new words at places of the text, then new tracks and vias behind those that are there. When it fails, nothing
    /// of it stays.
    pub fn change(&mut self, said: &str, cuts: Vec<(Range<usize>, String)>, tracks: &[String]) -> Result<(), String> {
        self.doc.step(said, |d| {
            d.splice(cuts)?;
            if tracks.is_empty() {
                return Ok(());
            }
            let root = d.root();
            let track = |n: &Node| matches!(n.name(), "segment" | "arc" | "via");
            let items = root.items();
            let next = match items.iter().rposition(track) {
                Some(last) => items.get(last + 1),
                None => items.iter().find(|n| matches!(n.name(), "zone" | "group" | "generated" | "embedded_fonts" | "embedded_files")),
            };
            let at = next.map_or(root.place().end - 1, |n| n.place().start);
            d.add_at(at, tracks)
        })
    }

    /// Writes the board, and gives back what the person should know. `from` is the file that it was read from. That one is written
    /// over when nobody changed it since, and the board as it was opened stays beside it. No other file is ever written over.
    /// Whoever calls this holds the file ([`crate::mine::hold`]).
    pub fn keep(&mut self, to: &Path, from: Option<&Path>) -> Result<Vec<String>, String> {
        let given = to;
        let (to, from) = (&real(to), from.map(real));
        let name = to.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let mut said = vec![];
        if std::fs::symlink_metadata(given).is_ok_and(|m| m.is_symlink()) {
            said.push(format!("{} is a link. The changed file is {}.", given.file_name().unwrap_or_default().to_string_lossy(), to.display()));
        }
        let was = match std::fs::read(to) {
            Ok(_) if from.as_deref() != Some(to.as_path()) => return Err(format!("{} already exists. Choose a different name", to.display())),
            Ok(b) if print_of(&b) != self.doc.seen() => return Err(format!("{name} changed on disk since it was opened. Reopen it, or choose a different name")),
            Ok(b) => {
                may_write(to)?;
                Some(b)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("{}: {e}", to.display())),
        };
        // KiCad lays such a file beside each one that it has open.
        if to.with_file_name(format!("~{name}.lck")).exists() {
            said.push(format!("KiCad appears to have {name} open. Reload it in KiCad before you save there. Otherwise this change is lost."));
        }
        let text = self.doc.text().as_bytes();
        if was.as_deref() != Some(text) {
            // The new text is on the disk first, so a full disk is met before anything is replaced.
            let half = lay(to, text)?;
            if let Some(b) = was.as_deref().filter(|_| self.kept.as_ref() != Some(to)) {
                write(&before(to), b).inspect_err(|_| _ = std::fs::remove_file(&half))?;
                said.push(format!("The board as it was is kept as {name}.before."));
            }
            settle_over(&half, to, was.as_deref())?;
            self.kept = Some(to.clone());
        }
        self.doc.written();
        Ok(said)
    }
}
