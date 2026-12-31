//! What is typed or drawn and not saved, kept beside the settings and brought back after a crash. The captures page, the
//! chip editor and the KiCad schematic bring theirs back where they open the file.

use std::path::{Path, PathBuf};

use gpui::{App, Context};
use quarter_kit::drafts::{Work, is_unfiled, said, unfiled, unfiled_waits, waiting};
use quarter_schematic::Sheet;
use voltage::lab::{Table, beside};
use voltage::sim_check;

use crate::limits::is_gone;
use crate::state::Volt;

impl Volt {
    /// All that is in no file yet.
    pub fn unsaved_work(&self, cx: &App) -> Vec<Work> {
        let mut all = vec![];
        // Also one that is as it was saved, when its file is gone: the window has the only copy.
        if self.drawing_unkept() {
            all.push(Work { file: self.file.clone().unwrap_or_else(|| unfiled("drawing")), text: self.desk.sheet.write(), was: self.desk.saved().write() });
        }
        if self.limits_unkept(cx) {
            all.push(Work { file: self.limits_place(), text: self.limits.text.read(cx).text().to_string(), was: self.limits_were(cx) });
        }
        // Beside a drawing with a file the lab table is written at every change, unless its file refuses it.
        if self.lab_unkept() {
            let file = self.file.as_ref().map(|f| beside(f)).unwrap_or_else(|| unfiled("lab table"));
            all.push(Work { file, text: self.lab.write(), was: self.lab_was.clone().unwrap_or_default() });
        }
        all.extend(self.captures.iter().flat_map(|k| [k.work(cx), k.box_work(cx)]).flatten());
        all.extend(self.chip.as_ref().and_then(|k| k.work(cx)));
        if let Some(p) = self.paper.as_ref().filter(|p| p.doc.is_dirty()) {
            let was = p.path.as_ref().map(|_| p.doc.seen().to_string()).unwrap_or_default();
            all.push(Work { file: p.path.clone().unwrap_or_else(|| unfiled("schematic")), text: p.doc.text().to_string(), was });
        }
        if let Some((d, x)) = self.bench.as_ref().and_then(|d| Some((d, d.edit.as_ref()?))).filter(|(_, x)| x.ed.doc().is_dirty()) {
            all.push(Work { file: d.path.clone(), text: x.ed.doc().text().to_string(), was: x.ed.doc().seen().to_string() });
        }
        all
    }

    fn limits_place(&self) -> PathBuf {
        self.file.as_ref().map(|f| sim_check::beside(f)).unwrap_or_else(|| unfiled("limits"))
    }

    fn put_drawing(&mut self, sheet: Sheet, cx: &mut Context<Self>) {
        // One step, so that undo goes back to what the file holds.
        self.desk.step();
        self.desk.sheet = sheet;
        self.picked(cx);
        self.changed(cx);
    }

    /// The drawing of a file that is gone. It is no step: behind it is only a blank sheet, and Undo would end there with nothing left
    /// to save. One that nobody changed is as it was saved, and it is unsaved as long as its file is gone.
    fn put_only_copy(&mut self, sheet: Sheet, typed: bool, cx: &mut Context<Self>) {
        self.desk.sheet = sheet;
        self.desk.version += 1;
        if !typed {
            self.desk.mark_saved();
        }
        self.picked(cx);
        self.changed(cx);
    }

    /// A line that stays, after what is said already.
    pub(crate) fn say_too(&mut self, text: String, cx: &mut Context<Self>) {
        let text = match &self.notice {
            Some((before, _)) => format!("{before} {text}"),
            None => text,
        };
        self.say(text, false, cx);
    }

    /// What came back, after a line about what did not.
    fn say_back(&mut self, (told, good): (String, bool), cx: &mut Context<Self>) {
        if self.notice.as_ref().is_some_and(|n| !n.1) { self.say_too(told, cx) } else { self.say(told, good, cx) }
    }

    /// What was kept of `what` cannot be read any more: its text is not lost, and the person hears where it is.
    pub(crate) fn say_unread(&mut self, file: &Path, what: &str, cx: &mut Context<Self>) {
        let place = match self.drafts.unread(file) {
            Some(to) => format!("Its text is in {}", to.display()),
            // Work without a file has room beside it. The draft of a file stays in its place, and new work is kept beside it.
            None if is_unfiled(file) => "It is still kept".to_string(),
            None => "It is still kept, but its text could not be written to a file of its own. Make room on the disk, then open the file again".to_string(),
        };
        self.say_too(format!("What you had not saved in {what} cannot be read any more. {place}."), cx);
    }

    /// A start with a file: it is opened, and new work of last time that no file has is named. Only a start without a file
    /// brings that back.
    pub(crate) fn open_first(&mut self, f: &Path, cx: &mut Context<Self>) {
        // Opening takes the notice away, and it may say that the app stopped.
        let before = self.notice.take().map(|n| n.0);
        self.open(f, cx);
        for text in before.into_iter().chain(unfiled_waits("Voltage", &self.drafts.left())) {
            self.say_too(text, cx);
        }
    }

    /// Whether the file of a drawing is gone and the drawing was kept last time: that is the only copy, and it opens without the file.
    pub(crate) fn only_kept(&self, f: &Path) -> bool {
        is_gone(f) && self.drafts.look(f, &Sheet::default().write()).is_some_and(|d| Sheet::read(d.text.as_bytes()).is_ok())
    }

    /// Whether this was kept only because its file was gone, with nothing changed in it, and a file is there again. That file counts then.
    /// A `limits.txt` beside captures that is empty or cannot be read is no such file: opening its folder brings the kept list back.
    fn only_was_gone(&self, f: &Path) -> bool {
        let there = if f.file_name().is_some_and(|n| n == voltage::bench::LIMITS) {
            f.parent().is_some_and(|d| voltage::bench::read_limits(d).is_ok_and(|t| !t.trim().is_empty()))
        } else {
            !is_gone(f)
        };
        there && self.drafts.look(f, "").is_some_and(|d| !d.typed())
    }

    /// The drawing that was just opened: what was not saved in it, and in its limits, last time. `kept`: its file is gone, see
    /// [`Volt::only_kept`].
    pub(crate) fn bring_back_drawing(&mut self, f: &Path, kept: bool, cx: &mut Context<Self>) {
        let was = self.desk.saved().write();
        let name = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if let Some(d) = self.drafts.find(f, &was) {
            match Sheet::read(d.text.as_bytes()) {
                // Nobody changed it, and another program put a file there since: that one is not covered.
                _ if !kept && !d.typed() => self.drafts.done(f),
                Ok(sheet) => {
                    if kept { self.put_only_copy(sheet, d.typed(), cx) } else { self.put_drawing(sheet, cx) }
                    if d.moved_on {
                        self.watch.behind();
                    }
                    let (told, good) = if kept {
                        (format!("{name} is no longer there. Its drawing is back as you had it last time, and it is in no file until you save it."), false)
                    } else {
                        said(&name, d.moved_on)
                    };
                    self.say(told, good, cx);
                }
                Err(_) => self.say_unread(f, &name, cx),
            }
        }
        let limits = self.limits_place();
        let was = self.limits.was.clone().unwrap_or_default().replace("\r\n", "\n");
        let found = self.drafts.find(&limits, &was);
        if found.as_ref().is_some_and(|d| !d.typed()) && self.limits.was.is_some() {
            // As with the drawing: nobody changed these, and the limits that were just read from the file count.
            self.drafts.done(&limits);
        } else if let Some(d) = found {
            self.limits.text.update(cx, |a, cx| a.set(&d.text, cx));
            // Another program wrote the limits since: that file is not written over.
            if d.moved_on {
                self.limits.other = self.limits.was.take().is_some();
            }
            self.hold_limits(cx);
            // Those that nobody changed are here because their file is gone, and there is none to look at before a save.
            self.say_back(said(&format!("the limits of {name}"), d.moved_on && d.typed()), cx);
        }
        let was = self.lab_was.clone().unwrap_or_default();
        if let Some(d) = self.drafts.find(&beside(f), &was) {
            self.lab = Table::parse(&d.text);
            // As with the limits.
            if d.moved_on {
                self.lab_was = None;
            }
            self.lab_rows(cx);
            self.say_back(said(&format!("the lab table of {name}"), d.moved_on), cx);
        }
    }

    /// At a start with no file: new work that was never saved is opened again, and work in files is named.
    pub fn restore_left(&mut self, cx: &mut Context<Self>) {
        let blank = Sheet::default().write();
        let (mut drawing, mut unread) = (None, false);
        if let Some(d) = self.drafts.find(&unfiled("drawing"), &blank) {
            drawing = Sheet::read(d.text.as_bytes()).ok();
            unread = drawing.is_none();
        }
        let limits = self.drafts.find(&unfiled("limits"), "");
        let lab = self.drafts.find(&unfiled("lab table"), "");
        if drawing.is_some() || limits.is_some() || lab.is_some() {
            self.show(Sheet::default(), "Untitled".into(), None, cx);
            if let Some(d) = limits {
                self.limits.text.update(cx, |a, cx| a.set(&d.text, cx));
            }
            if let Some(d) = lab {
                self.lab = Table::parse(&d.text);
                self.lab_rows(cx);
            }
            match drawing {
                Some(sheet) => self.put_drawing(sheet, cx),
                None => self.hold_limits(cx),
            }
            let (told, good) = said("the new drawing", false);
            self.say(told, good, cx);
            if unread {
                self.say_unread(&unfiled("drawing"), "the new drawing", cx);
            }
            return;
        }
        if unread {
            self.say_unread(&unfiled("drawing"), "the new drawing", cx);
        }
        // Also one that waits behind newer work, as "schematic#1".
        let schematic = unfiled("schematic").to_string_lossy().into_owned();
        if self.drafts.left().iter().any(|f| f.to_string_lossy().starts_with(&schematic)) {
            // Showing it takes the notice away.
            let before = self.notice.take();
            self.show_new_paper(cx);
            self.bring_back_paper(cx);
            if let Some((text, _)) = before {
                self.say_too(text, cx);
            }
            return;
        }
        let mut left: Vec<PathBuf> = self.drafts.left().into_iter().filter(|f| !self.only_was_gone(f)).map(its_drawing).collect();
        left.sort();
        left.dedup();
        // Nobody can choose a file that is gone, so its drawing comes back without being asked for. The next one does at the next start.
        let gone = left.iter().find(|f| self.only_kept(f)).cloned();
        if let Some(f) = gone {
            // Opening takes the notice away.
            let before = self.notice.take();
            self.open(&f, cx);
            if let Some((text, _)) = before {
                self.say_too(text, cx);
            }
            // With its limits and its lab table.
            left.retain(|f| !self.drafts.holds(f));
        }
        if let Some(t) = waiting(&left) {
            self.say_too(t, cx);
        }
    }
}

/// The drawing that a lab table or limits lie beside: that is the file to open, and it brings them back. The boxes beside captures come
/// back with their folder, which may have no setup.txt yet.
fn its_drawing(f: PathBuf) -> PathBuf {
    if f.file_name().is_some_and(|n| n == voltage::bench::SETUP)
        && let Some(folder) = f.parent()
    {
        return folder.into();
    }
    let name = f.to_string_lossy().into_owned();
    let drawing = name.strip_suffix(".lab.csv").or_else(|| name.strip_suffix(".limits.txt"));
    // A drawing, or else a netlist of that name.
    let drawing = drawing.and_then(|n| ["asc", "cir", "net", "sp", "spi", "spice", "ckt", "cki"].iter().map(|e| PathBuf::from(format!("{n}.{e}"))).find(|d| d.is_file()));
    drawing.unwrap_or(f)
}
