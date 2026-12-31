//! A `.kicad_sch` as a document. The text of the file is the document: it is read to find the place of something, and
//! then only the words at that place are put in anew. So what nobody changed, and what we do not know, stays as it was,
//! and a file that nobody changed is written back byte for byte.

use std::collections::{BTreeMap, HashMap};
use std::hash::{BuildHasher, Hasher, RandomState};
use std::ops::Range;
use std::path::Path;

use crate::mine::{Known, before, lay, may_write, patient, print_of, real, settle_over, swap_in, write, write_over};
use crate::node::{Node, parse, quoted, tidy};
use crate::parts::{EIGHT, SEVEN};
use crate::wired::{Wired, read};

/// The format of KiCad 6, the first with this kind of file.
pub const OLDEST: u32 = 20211123;
/// The newest format that was looked at here: that of KiCad 10.0.
pub const NEWEST: u32 = 20260306;
/// Written into files that begin here, and the sign by which they are known again.
pub const MAKER: &str = "quarter_voltage";

/// Words put in the place of others.
#[derive(Debug, Clone, PartialEq)]
struct Edit {
    at: usize,
    old: String,
    new: String,
}

/// One command: its words, and the changes that it made one after the other.
#[derive(Debug, Clone)]
struct Step {
    id: u64,
    said: String,
    edits: Vec<Edit>,
}

#[derive(Debug, Clone)]
pub struct Doc {
    text: String,
    version: u32,
    /// Why nothing may be changed in it.
    locked: Option<String>,
    past: Vec<Step>,
    next: Vec<Step>,
    /// What the command that runs now did so far.
    now: Vec<Edit>,
    count: u64,
    saved: u64,
    /// The file as it was read or written last, to see when somebody else changed it.
    seen: u64,
    /// It is the person's own: whether it began here, or is a copy of somebody else's.
    mine: Option<bool>,
}

/// Why a file is not written over. It is true of a file from KiCad, of one that was drawn in Voltage on a different
/// computer, and of one that was moved and then changed.
pub const WHY: &str = "Voltage has no record of creating this file on this computer under this path.";

/// A new number for a new thing, of the kind that is drawn by lot.
pub fn uuid() -> String {
    let lot = || {
        let mut h = RandomState::new().build_hasher();
        h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
        h.finish()
    };
    let (a, b) = (lot(), lot());
    format!("{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}", a >> 32, a >> 16 & 0xffff, a & 0xfff, b >> 48 & 0x3fff | 0x8000, b & 0xffff_ffff_ffff)
}

impl Doc {
    /// An empty sheet that begins here. It is written as KiCad 8 does, so that 8, 9 and 10 open it.
    pub fn new() -> Doc {
        let text = format!("(kicad_sch\n\t(version {EIGHT})\n\t(generator \"{MAKER}\")\n\t(generator_version \"8.0\")\n\t(uuid \"{}\")\n\t(paper \"A4\")\n\t(lib_symbols)\n\t(sheet_instances\n\t\t(path \"/\"\n\t\t\t(page \"1\")\n\t\t)\n\t)\n)\n", uuid());
        Doc { mine: Some(true), ..Doc::read(text.as_bytes()).expect("our own first page") }
    }

    /// Reads a file, and looks up whether it is the person's own.
    pub fn open(path: &Path, known: &Known) -> Result<Doc, String> {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let d = Doc::read(&bytes)?;
        let mine = known.mine(d.root().uuid(), path, &bytes);
        Ok(Doc { mine, ..d })
    }

    pub fn read(bytes: &[u8]) -> Result<Doc, String> {
        Doc::of(bytes, "kicad_sch", "schematic", (OLDEST, NEWEST))
    }

    /// A file of this kind, and the oldest and the newest format of it that may be changed.
    pub(crate) fn of(bytes: &[u8], kind: &str, called: &str, (oldest, newest): (u32, u32)) -> Result<Doc, String> {
        let text = std::str::from_utf8(bytes).map_err(|_| "the text encoding is not UTF-8, which KiCad files use")?;
        let root = parse(text)?;
        if root.name() != kind {
            return Err(format!("it is not a KiCad {called} of version 6 or later"));
        }
        if !text[root.place().end..].trim().is_empty() {
            return Err("unexpected text after the last bracket".into());
        }
        let version: u32 = root.one("version").map_or("", |v| v.at(1)).parse().map_err(|_| "file format version missing")?;
        let locked = if version > newest {
            Some(format!("File format {version} is newer than this version of Voltage supports ({newest}). Opened read-only."))
        } else if version < oldest {
            Some(format!("File format {version} is from a development version before KiCad 6. Opened read-only. To edit it, save it in a current KiCad first."))
        } else {
            None
        };
        Ok(Doc { text: text.into(), version, locked, past: vec![], next: vec![], now: vec![], count: 0, saved: 0, seen: print_of(bytes), mine: None })
    }

    /// The whole file.
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn version(&self) -> u32 {
        self.version
    }

    pub fn locked(&self) -> Option<&str> {
        self.locked.as_deref()
    }

    /// It is the person's own, as the list of this computer has it. Only such a file is written over.
    pub fn ours(&self) -> bool {
        self.mine.is_some()
    }

    /// The program that wrote it last.
    fn maker(&self) -> String {
        self.root().one("generator").map_or(String::new(), |g| g.at(1).to_string())
    }

    /// Writes the file, and gives back what the person should know. `from` is the one that it was read from. A file that
    /// is there already is written over only when it is that one, the person's own, and nobody changed it since. The file
    /// as it was stays beside it. Whoever calls this holds the file ([`crate::mine::hold`]) from before it was read.
    pub fn keep(&mut self, to: &Path, from: Option<&Path>, known: &Known) -> Result<Vec<String>, String> {
        let mut said = vec![];
        let given = to;
        let (to, from) = (&real(to), from.map(real));
        let from = from.as_deref();
        if std::fs::symlink_metadata(given).is_ok_and(|m| m.is_symlink()) {
            said.push(format!("{} is a link. The changed file is {}.", given.file_name().unwrap_or_default().to_string_lossy(), to.display()));
        }
        let name = to.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let was = match std::fs::read(to) {
            Ok(_) if from != Some(to.as_path()) => return Err(format!("{} already exists. Choose a different name", to.display())),
            Ok(_) if !self.ours() => return Err(format!("{WHY} The original is not changed. Save your changes to a copy")),
            Ok(b) if print_of(&b) != self.seen => return Err(format!("{name} changed on disk since it was opened. Reopen it, or choose a different name")),
            Ok(_) if may_write(to).is_err() => return Err(may_write(to).unwrap_err()),
            Ok(b) if b == self.text.as_bytes() => Some(b),
            Ok(b) => {
                let maker = self.maker();
                if maker != MAKER && known.print(self.root().uuid(), to).is_some_and(|p| p != print_of(&b)) {
                    said.push(format!("This file was last saved by a different program ({maker}). That version is kept as {name}.before."));
                }
                Some(b)
            }
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("{}: {e}", to.display())),
            Err(_) => None,
        };
        // KiCad lays such a file beside each one that it has open.
        if [to.as_path(), given].iter().any(|f| f.with_file_name(format!("~{}.lck", f.file_name().unwrap_or_default().to_string_lossy())).exists()) {
            said.push(format!("KiCad appears to have {name} open. Reload it in KiCad before you save there. Otherwise this change is lost."));
        }
        let mut text = self.text.clone();
        // What was changed here says so, as KiCad wants it of every program.
        if !self.past.is_empty() && let Some(g) = self.root().one("generator").and_then(|g| g.items().get(1)).map(Node::place) {
            text.replace_range(g, &if self.version >= EIGHT { quoted(MAKER) } else { MAKER.into() });
        }
        // The new text is on the disk first, so a full disk is met before anything is replaced.
        let half = lay(to, text.as_bytes())?;
        let old = before(to);
        let mut earlier = None;
        if let Some(b) = was.as_deref().filter(|b| *b != self.text.as_bytes()) {
            earlier = Some(patient(|| std::fs::read(&old)));
            write(&old, b).inspect_err(|_| _ = std::fs::remove_file(&half))?;
        }
        if let Err(e) = settle_over(&half, to, was.as_deref()) {
            // The file is as it was, and so is the version before it: undo still goes back to that one.
            let back = match earlier {
                Some(Ok(b)) => write(&old, &b),
                Some(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => std::fs::remove_file(&old).map_err(|e| e.to_string()),
                _ => Ok(()),
            };
            return Err(back.err().map_or(e.clone(), |b| format!("{e}. {name}.before is now the same as {name}: the version before could not be put back ({b})")));
        }
        // Only what was written is noted. A note of a text that is not on the disk would keep undo away from the file.
        let begun = self.mine.unwrap_or(false);
        if let Err(e) = known.note(self.root().uuid(), to, text.as_bytes(), begun) {
            said.push(format!("Could not record that this schematic is yours ({e}). Next time, changes will be saved to a copy."));
        }
        (self.seen, self.mine) = (print_of(text.as_bytes()), Some(begun));
        self.mark_saved();
        Ok(said)
    }

    /// Puts the file back to how it was before it was written last. Done once more, it is as it was again.
    /// Gives back what the person should know.
    pub fn go_back(path: &Path, known: &Known) -> Result<Vec<String>, String> {
        let path = &real(path);
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let d = Doc::open(path, known)?;
        let Some(begun) = d.mine else { return Err(WHY.trim_end_matches('.').into()) };
        may_write(path)?;
        let old = std::fs::read(before(path)).map_err(|_| format!("nothing to undo: {name}.before does not exist"))?;
        let id = Doc::read(&old).map_err(|e| format!("{name}.before: {e}"))?.root().uuid().to_string();
        if id != d.root().uuid() {
            return Err(format!("{name}.before is a different schematic"));
        }
        if known.print(&id, path) != Some(d.seen) {
            return Err(format!("{name} was saved by a different program since the last run. Undo would lose those changes. The version before the last run is {name}.before"));
        }
        let now = d.text;
        // The newest text is on the disk before the drawing is touched, so it is not lost when this ends in between.
        let newest = lay(&before(path), now.as_bytes())?;
        let done = known.note(&id, path, &old, begun).and_then(|()| {
            // When it is not written, the note says again what is on the disk. Undo would else be refused from then on.
            write_over(path, Some(now.as_bytes()), &old).inspect_err(|_| _ = known.note(&id, path, now.as_bytes(), begun))
        });
        if let Err(e) = done {
            _ = std::fs::remove_file(&newest);
            return Err(e);
        }
        let kept = swap_in(&newest, &before(path), || Ok(()));
        Ok(kept.err().map(|e| format!("The last run was reverted, but {name}.before could not be replaced ({e}). The newer version is kept as {}. Undo does not bring it back.", newest.file_name().unwrap_or_default().to_string_lossy())).into_iter().collect())
    }

    pub fn root(&self) -> Node<'_> {
        parse(&self.text).expect("every change is read once before it stays")
    }

    /// What is joined on this sheet. Other sheets count as empty.
    pub fn wired(&self) -> Wired {
        read(&self.text, &|_| Some("(kicad_sch)".into())).unwrap_or_default()
    }

    pub fn is_dirty(&self) -> bool {
        self.past.last().map_or(0, |s| s.id) != self.saved
    }

    /// The text stands in its file now, as it is.
    pub(crate) fn written(&mut self) {
        self.seen = print_of(self.text.as_bytes());
        self.mark_saved();
    }

    pub fn mark_saved(&mut self) {
        self.saved = self.past.last().map_or(0, |s| s.id);
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.next.is_empty()
    }

    /// Takes the last command back.
    pub fn undo(&mut self) -> bool {
        let Some(step) = self.past.pop() else { return false };
        for e in step.edits.iter().rev() {
            self.text.replace_range(e.at..e.at + e.new.len(), &e.old);
        }
        self.next.push(step);
        true
    }

    /// Undoes the last step for good, as if it had never been.
    pub(crate) fn take_back(&mut self) {
        if self.undo() {
            self.next.pop();
        }
    }

    pub fn redo(&mut self) -> bool {
        let Some(step) = self.next.pop() else { return false };
        for e in &step.edits {
            self.text.replace_range(e.at..e.at + e.old.len(), &e.new);
        }
        self.past.push(step);
        true
    }

    /// Goes to where only the first so many commands are done.
    pub fn go_to(&mut self, count: usize) -> bool {
        let before = self.past.len();
        while self.past.len() > count && self.undo() {}
        while self.past.len() < count && self.redo() {}
        self.past.len() != before
    }

    /// The commands that were done, and those that were taken back and can be done again, in their order.
    pub fn steps(&self) -> (Vec<&str>, Vec<&str>) {
        (self.past.iter().map(|s| s.said.as_str()).collect(), self.next.iter().rev().map(|s| s.said.as_str()).collect())
    }

    /// Puts a whole text of this drawing back as one step, as it stood when it was not saved. Undo takes it away again.
    pub fn bring_back(&mut self, text: &str) -> Result<(), String> {
        let all = 0..self.text.len();
        self.step("bring back what was not saved", |d| d.splice(vec![(all, text.to_string())]))
    }

    /// A mark of the file as it was read or written last.
    pub fn seen(&self) -> u64 {
        self.seen
    }

    /// The drawing as it would be after a command, to show it before the press. The drawing itself stays.
    pub fn trial(&self, c: &crate::Command) -> Result<Doc, String> {
        let mut d = Doc { text: self.text.clone(), locked: self.locked.clone(), past: vec![], next: vec![], now: vec![], ..*self };
        d.run(c).map(|_| d)
    }

    /// Runs one command. When it fails, nothing of it stays.
    pub(crate) fn step<T>(&mut self, said: &str, run: impl FnOnce(&mut Doc) -> Result<T, String>) -> Result<T, String> {
        if let Some(why) = &self.locked {
            return Err(why.clone());
        }
        self.now.clear();
        let out = run(self);
        let edits = std::mem::take(&mut self.now);
        match out {
            Ok(v) => {
                if !edits.is_empty() {
                    self.count += 1;
                    self.past.push(Step { id: self.count, said: said.into(), edits });
                    self.next.clear();
                }
                Ok(v)
            }
            Err(e) => {
                for e in edits.iter().rev() {
                    self.text.replace_range(e.at..e.at + e.new.len(), &e.old);
                }
                Err(e)
            }
        }
    }

    /// How far the running command has come, and the way back to there.
    pub(crate) fn mark(&self) -> usize {
        self.now.len()
    }

    pub(crate) fn back_to(&mut self, mark: usize) {
        for e in self.now.drain(mark..).rev() {
            self.text.replace_range(e.at..e.at + e.new.len(), &e.old);
        }
    }

    /// Puts new words at places of the text as it is now. The places do not overlap.
    pub(crate) fn splice(&mut self, mut cuts: Vec<(Range<usize>, String)>) -> Result<(), String> {
        cuts.sort_by_key(|c| std::cmp::Reverse((c.0.start, c.0.end)));
        if cuts.windows(2).any(|w| w[1].0.end > w[0].0.start) {
            return Err("internal error: two changes at the same place in the file".into());
        }
        for (r, new) in cuts {
            if self.text[r.clone()] != new {
                let old = self.text[r.clone()].to_string();
                self.text.replace_range(r.clone(), &new);
                self.now.push(Edit { at: r.start, old, new });
            }
        }
        parse(&self.text).map(|_| ()).map_err(|e| format!("internal error: the change would damage the file: {e}"))
    }

    fn end(&self) -> &'static str {
        if self.text.contains("\r\n") { "\r\n" } else { "\n" }
    }

    /// A list as files of this version have it: over several lines since KiCad 8, in one before.
    fn laid(&self, list: &str, depth: usize) -> String {
        if self.version >= EIGHT { tidy(list, depth).replace('\n', self.end()) } else { format!("{}{list}", "  ".repeat(depth)) }
    }

    /// New things go before what KiCad writes last.
    pub(crate) fn add(&mut self, lists: &[String]) -> Result<(), String> {
        if lists.is_empty() {
            return Ok(());
        }
        let root = self.root();
        let before = root.items().iter().find(|n| matches!(n.name(), "sheet_instances" | "symbol_instances" | "embedded_fonts")).map_or(root.place().end - 1, |n| n.place().start);
        self.add_at(before, lists)
    }

    /// Puts new lists before this place, each on lines of its own.
    pub(crate) fn add_at(&mut self, before: usize, lists: &[String]) -> Result<(), String> {
        let (at, own) = self.line(before);
        let end = self.end();
        let mut new = String::new();
        for l in lists {
            // In a file without lines a new one is begun for each.
            if !own {
                new += end;
            }
            new += &self.laid(l, 1);
            if own {
                new += end;
            }
        }
        if !own {
            new += end;
        }
        self.splice(vec![(at..at, new)])
    }

    /// The begin of the line when only spaces stand before this place, and whether that is so.
    fn line(&self, at: usize) -> (usize, bool) {
        let from = self.text[..at].rfind('\n').map_or(0, |i| i + 1);
        if from > 0 && self.text[from..at].trim().is_empty() { (from, true) } else { (at, false) }
    }

    /// All of a thing, with the line it stands on when nothing else does.
    pub(crate) fn whole(&self, r: Range<usize>) -> Range<usize> {
        let (from, own) = self.line(r.start);
        let rest = &self.text[r.end..];
        let blank = rest.len() - rest.trim_start_matches([' ', '\t', '\r']).len();
        if own && rest[blank..].starts_with('\n') { from..r.end + blank + 1 } else { r }
    }

    /// Puts a symbol into the file, unless it is there.
    pub(crate) fn learn(&mut self, name: &str, text: &str) -> Result<(), String> {
        let root = self.root();
        let Some(lib) = root.one("lib_symbols") else {
            let after = ["paper", "uuid", "generator", "version"].iter().find_map(|n| root.one(n)).map_or(root.place().start + "(kicad_sch".len(), |n| n.place().end);
            let new = format!("{}{}", self.end(), self.laid(&format!("(lib_symbols {text})"), 1));
            return self.splice(vec![(after..after, new)]);
        };
        if lib.all("symbol").any(|s| s.at(1) == name) {
            return Ok(());
        }
        let place = lib.place();
        if lib.items().len() == 1 {
            let new = self.laid(&format!("(lib_symbols {text})"), 1).trim_start().to_string();
            return self.splice(vec![(place, new)]);
        }
        let (at, own) = self.line(place.end - 1);
        let new = self.laid(text, 2);
        let new = if own { new + self.end() } else { format!("{}{new}{}", self.end(), self.end()) };
        self.splice(vec![(at..at, new)])
    }

    /// The name of the project and the path of this sheet in it, as the parts that are there have them. Parts that were
    /// copied from elsewhere bring the names that they had there, so the one that most parts have counts.
    pub(crate) fn path(&self) -> Result<(String, String), String> {
        let root = self.root();
        let own = format!("/{}", root.uuid());
        let mut all: BTreeMap<(&str, &str), usize> = BTreeMap::new();
        for p in root.all("symbol").filter_map(|s| s.one("instances")).flat_map(|i| i.items()).filter(|p| p.name() == "project") {
            p.items().iter().filter(|x| x.name() == "path").for_each(|x| *all.entry((p.at(1), x.at(1))).or_default() += 1);
        }
        // The first sheet of a project is there once, whatever else is written.
        let Some(((project, path), _)) = all.iter().max_by_key(|(k, n)| (k.1 == own, **n)) else { return Ok((String::new(), own)) };
        let times = all.keys().filter(|k| k.0 == *project).count();
        if *path != own && times > 1 {
            return Err(format!("this sheet is used {times} times in its project, and each use needs its own reference. Do this in KiCad"));
        }
        Ok((project.to_string(), path.to_string()))
    }

    /// It is the first sheet of its project, and not one that another shows. The path of its parts has one step then. The
    /// step can be another number than that of the file, as after saving it under a new name.
    pub fn alone(&self) -> bool {
        // KiCad 6 keeps the names of all parts in the first sheet, so a sheet with parts and without names is another one.
        let old = self.is_old() && self.root().one("symbol_instances").is_none() && self.root().one("symbol").is_some();
        !old && self.path().is_ok_and(|p| p.1.matches('/').count() == 1)
    }

    /// How a new number is written: without quotes before KiCad 8.
    pub(crate) fn id(&self) -> String {
        let id = uuid();
        if self.version >= EIGHT { format!("(uuid {})", quoted(&id)) } else { format!("(uuid {id})") }
    }

    pub(crate) fn is_old(&self) -> bool {
        self.version < SEVEN
    }

    /// The thing with this number. Things without one, or with one that another has too, are called by their place in
    /// the file: "#12".
    pub(crate) fn thing<'b, 'a>(root: &'b Node<'a>, id: &str) -> Option<&'b Node<'a>> {
        match id.strip_prefix('#').and_then(|n| n.parse::<usize>().ok()) {
            Some(n) => root.items().get(n),
            None => root.items().iter().find(|n| n.uuid() == id && !id.is_empty()),
        }
    }

    /// The names that [`Doc::thing`] knows everything on the sheet by, in the order of the file.
    pub fn ids(root: &Node) -> Vec<String> {
        let mut seen: HashMap<&str, usize> = HashMap::new();
        root.items().iter().for_each(|n| *seen.entry(n.uuid()).or_default() += 1);
        root.items().iter().enumerate().map(|(i, n)| if n.uuid().is_empty() || seen[n.uuid()] > 1 { format!("#{i}") } else { n.uuid().to_string() }).collect()
    }
}

impl Default for Doc {
    fn default() -> Self {
        Doc::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_by_lot_are_all_different_and_of_the_right_form() {
        let all: std::collections::HashSet<String> = (0..20_000).map(|_| uuid()).collect();
        assert_eq!(all.len(), 20_000);
        assert!(all.iter().all(|u| u.len() == 36 && u.as_bytes()[14] == b'4' && b"89ab".contains(&u.as_bytes()[19])));
    }

    #[test]
    fn files_that_cannot_be_kept_are_refused_or_locked() {
        for (t, why) in [("(kicad_sch (version 20231120))x", "after the last bracket"), ("(kicad_pcb (version 20231120))", "not a KiCad schematic"), ("(kicad_sch)", "version missing"), ("(kicad_sch (version 20231120)", "before its brackets"), ("", "before its brackets")] {
            assert!(Doc::read(t.as_bytes()).unwrap_err().contains(why), "{t}");
        }
        assert!(Doc::read(b"(kicad_sch (version 20231120) \"\xff\")").unwrap_err().contains("UTF-8"));
        assert!(Doc::read(b"(kicad_sch (version 20270101))").unwrap().locked().unwrap().contains("newer"));
        assert!(Doc::read(b"(kicad_sch (version 20200101))").unwrap().locked().unwrap().contains("before KiCad 6"));
        assert!(Doc::new().locked().is_none() && Doc::new().ours() && !Doc::new().is_dirty());
    }

    #[test]
    fn a_step_goes_back_and_forth_and_a_failed_one_leaves_nothing() {
        let mut d = Doc::new();
        let first = d.text().to_string();
        d.step("one", |d| d.add(&["(junction (at 1 2))".into()])).unwrap();
        let second = d.text().to_string();
        assert!(second.contains("\t(junction\n\t\t(at 1 2)\n\t)\n\t(sheet_instances") && d.is_dirty());
        let r: Result<(), String> = d.step("two", |d| {
            d.add(&["(junction (at 3 4))".into()])?;
            Err("no".into())
        });
        assert!(r.is_err() && d.text() == second);
        assert!(d.undo() && d.text() == first && !d.is_dirty() && !d.undo());
        assert!(d.steps() == (vec![], vec!["one"]) && d.redo() && d.text() == second && !d.redo());
        d.mark_saved();
        assert!(!d.is_dirty() && d.undo() && d.is_dirty());
    }
}
