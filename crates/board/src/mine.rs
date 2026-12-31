//! Which drawings are the person's own. A file cannot say that of itself: KiCad writes its own name into it at every
//! save, and a file of a stranger can say anything. So this computer keeps a list of what was written here: the number
//! that each drawing got by lot when it began, where it lies, and what was written last.
//!
//! A drawing is known again when it has that number and lies where it was written, whoever saved it since. One that was
//! moved or renamed is known when nobody changed it in between. Everything else is of somebody else.

use std::fs::{self, File, TryLockError};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// More drawings than one person makes. The oldest go first.
const MOST: usize = 5000;

/// The list, as a text file: number, print of what was written last, "begun" or "copy", and the place.
#[derive(Debug, Clone, Default)]
pub struct Known {
    file: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq)]
struct Entry {
    id: String,
    print: u64,
    begun: bool,
    path: PathBuf,
}

/// The same number for the same bytes, on every computer and in every version.
pub(crate) fn print_of(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3))
}

/// Where a file really is, also when it is not there yet. Behind a link it is the file that the link means.
pub fn real(path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.into());
    let mut found = fs::canonicalize(&path);
    let mut left = if cfg!(windows) { 50 } else { 0 };
    while left > 0 && replaced_now(&found) {
        left -= 1;
        std::thread::sleep(Duration::from_millis(10));
        found = fs::canonicalize(&path);
    }
    found.ok().or_else(|| Some(fs::canonicalize(path.parent()?).ok()?.join(path.file_name()?))).unwrap_or(path)
}

/// Whether another program was putting a new file in the place of this one while Windows was asked for its real path. Then it
/// cannot be opened, or what was opened is the old file, and that one lies in a hidden folder of the disk until all let go of it.
fn replaced_now(found: &std::io::Result<PathBuf>) -> bool {
    match found {
        Ok(p) => p.components().any(|c| c.as_os_str() == "$Extend"),
        Err(e) => matches!(e.raw_os_error(), Some(5 | 32 | 33 | 303)),
    }
}

/// Beside the file, with its name and ".before" behind it.
pub fn before(path: &Path) -> PathBuf {
    let mut n = path.file_name().unwrap_or_default().to_os_string();
    n.push(".before");
    path.with_file_name(n)
}

/// Writes a file whole or not at all.
pub(crate) fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    settle(&lay(path, bytes)?, path, || Ok(()))
}

/// The same, but only while the file still holds what it held when it was read, or is still not there. Another program may
/// not know the lock, and what it saved meanwhile stays.
pub(crate) fn write_over(path: &Path, was: Option<&[u8]>, bytes: &[u8]) -> Result<(), String> {
    settle_over(&lay(path, bytes)?, path, was)
}

/// The second half of [`write_over`], for a text that lies beside the file already.
pub(crate) fn settle_over(half: &Path, path: &Path, was: Option<&[u8]>) -> Result<(), String> {
    settle(half, path, || {
        let now = match fs::read(path) {
            Err(e) if e.kind() == ErrorKind::NotFound => None,
            read => Some(read?),
        };
        if now.as_deref() == was { Ok(()) } else { Err(std::io::Error::other("changed on disk since it was opened")) }
    })
}

fn settle(half: &Path, path: &Path, same: impl Fn() -> std::io::Result<()>) -> Result<(), String> {
    swap_in(half, path, same).map_err(|e| {
        _ = fs::remove_file(half);
        format!("{}: {e}", path.display())
    })
}

/// Writes the new text of a file beside it, and says where. [`swap_in`] then puts it in its place. It is on the disk by then,
/// and not only on its way there: after a power cut the name would else stand for an empty file.
pub(crate) fn lay(path: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
    lay_by(path, bytes, File::sync_all)
}

fn lay_by(path: &Path, bytes: &[u8], sync: impl FnOnce(&File) -> std::io::Result<()>) -> Result<PathBuf, String> {
    let mut n = path.file_name().unwrap_or_default().to_os_string();
    n.push(format!(".{}.tmp", std::process::id()));
    let half = path.with_file_name(n);
    // The new file may be read and written by whom the old one was.
    let rights = |half: &Path| fs::metadata(path).map_or(Ok(()), |m| fs::set_permissions(half, m.permissions()));
    let fill = |mut f: File| -> std::io::Result<()> {
        f.write_all(bytes)?;
        rights(&half)?;
        sync(&f).or_else(|e| if cannot_sync(&e) { Ok(()) } else { Err(e) })
    };
    File::create(&half).and_then(fill).map_err(|e| {
        _ = fs::remove_file(&half);
        format!("{}: {e}", path.display())
    })?;
    Ok(half)
}

/// Some disks, mostly of a network, do not know the request to put a file on the disk now. A drawing is saved there all the same.
fn cannot_sync(e: &std::io::Error) -> bool {
    let codes: &[i32] = if cfg!(windows) { &[1, 50] } else if cfg!(target_os = "macos") { &[25, 45] } else { &[] };
    matches!(e.kind(), ErrorKind::Unsupported | ErrorKind::InvalidInput) || e.raw_os_error().is_some_and(|c| codes.contains(&c))
}

/// `same` is asked before each try whether the file may still be replaced: who held it can have written it.
pub(crate) fn swap_in(half: &Path, path: &Path, same: impl Fn() -> std::io::Result<()>) -> std::io::Result<()> {
    patient(|| same().and_then(|()| fs::rename(half, path)))
}

/// On Windows a virus scanner or the search of the system can hold a file for a moment. Then nothing takes its place, and
/// sometimes nobody else may read it.
pub(crate) fn patient<T>(act: impl Fn() -> std::io::Result<T>) -> std::io::Result<T> {
    let mut left = if cfg!(windows) { 25 } else { 0 };
    loop {
        match act() {
            Err(e) if left > 0 && matches!(e.raw_os_error(), Some(5 | 32 | 33)) => left -= 1,
            done => return done,
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A file that a person set to read-only stays as it is.
pub(crate) fn may_write(path: &Path) -> Result<(), String> {
    if fs::metadata(path).is_ok_and(|m| m.permissions().readonly()) {
        return Err(format!("{} is read-only. Save to a copy with --to COPY.{}, or remove the write protection", path.file_name().unwrap_or_default().to_string_lossy(), path.extension().unwrap_or_default().to_string_lossy()));
    }
    Ok(())
}

/// The file that is locked for a drawing at this real path.
fn lock_file(place: &Path) -> std::io::Result<File> {
    let name = print_of(place.as_os_str().as_encoded_bytes());
    let at = std::env::temp_dir().join(format!("quarter-drawing-{name:016x}.lock"));
    // To read too: Windows locks no file that is open only to add to it.
    let mut way = File::options();
    way.read(true).append(true);
    match way.clone().create_new(true).open(&at) {
        Ok(f) => {
            // On Linux all people share this folder. The file is empty, and the next one who wants the lock has to open it.
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                _ = f.set_permissions(fs::Permissions::from_mode(0o644));
            }
            Ok(f)
        }
        // The one that somebody else made may only be read, and that is enough to lock it.
        Err(e) if e.kind() == ErrorKind::AlreadyExists => way.open(&at).or_else(|e| File::open(&at).map_err(|_| e)),
        Err(e) => Err(e),
    }
}

/// Waits for its turn with a file, and keeps it until this is dropped. The system lets go when a program ends, however it
/// ends, so no lock is ever left behind. It is for the runs of one person on one computer: on Windows and on a Mac each
/// person has a temp folder of their own. Whoever writes looks once more whether the file is still the one that was read.
pub fn hold(path: &Path) -> Result<File, String> {
    let cannot = |e: std::io::Error| format!("could not lock {}: {e}", path.display());
    let begun = Instant::now();
    let late = || begun.elapsed() >= Duration::from_secs(20);
    let busy = || format!("a different run is still working on {}. Try again when it is finished", path.display());
    loop {
        let place = real(path);
        let f = lock_file(&place).map_err(cannot)?;
        while let Err(e) = f.try_lock() {
            match e {
                TryLockError::Error(e) => return Err(cannot(e)),
                TryLockError::WouldBlock if late() => return Err(busy()),
                TryLockError::WouldBlock => std::thread::sleep(Duration::from_millis(15)),
            }
        }
        // The real path was asked for without the lock, while another run could be writing the file. Only now, with the lock, does
        // the answer stay. If it is a different one now, this lock keeps nobody out, and the right one is waited for.
        if real(path) == place {
            return Ok(f);
        }
        if late() {
            return Err(busy());
        }
    }
}

impl Known {
    /// The list of this person on this computer.
    pub fn here() -> Known {
        let var = |k: &str| std::env::var_os(k).map(PathBuf::from).filter(|p| p.is_absolute());
        let base = if cfg!(windows) {
            var("APPDATA")
        } else if cfg!(target_os = "macos") {
            var("HOME").map(|h| h.join("Library/Application Support"))
        } else {
            var("XDG_CONFIG_HOME").or_else(|| var("HOME").map(|h| h.join(".config")))
        };
        Known { file: base.map(|b| b.join("Quarter/Voltage/drawings.txt")) }
    }

    pub fn at(file: &Path) -> Known {
        Known { file: Some(file.into()) }
    }

    /// A list that cannot be read is an error, and not an empty one: it would be written back without its drawings.
    fn entries(&self) -> std::io::Result<Vec<Entry>> {
        let Some(file) = &self.file else { return Ok(vec![]) };
        let bytes = match patient(|| fs::read(file)) {
            Err(e) if e.kind() == ErrorKind::NotFound => vec![],
            read => read?,
        };
        let text = String::from_utf8_lossy(&bytes);
        Ok(text.lines().filter_map(|l| {
            let mut w = l.splitn(4, '\t');
            let (id, print, kind, path) = (w.next()?, w.next()?, w.next()?, w.next()?);
            Some(Entry { id: id.into(), print: u64::from_str_radix(print, 16).ok()?, begun: kind == "begun", path: path.into() })
        }).collect())
    }

    /// Nothing for a file of somebody else. For one of the person's own: whether it began here, or is a copy of another.
    pub(crate) fn mine(&self, id: &str, path: &Path, bytes: &[u8]) -> Option<bool> {
        let (path, print) = (real(path), print_of(bytes));
        self.entries().unwrap_or_default().iter().rev().find(|e| !id.is_empty() && e.id == id && (e.path == path || e.begun && e.print == print)).map(|e| e.begun)
    }

    /// What was written last at this place.
    pub(crate) fn print(&self, id: &str, path: &Path) -> Option<u64> {
        let path = real(path);
        self.entries().unwrap_or_default().iter().rev().find(|e| e.id == id && e.path == path).map(|e| e.print)
    }

    /// Notes what is written now.
    pub(crate) fn note(&self, id: &str, path: &Path, bytes: &[u8], begun: bool) -> Result<(), String> {
        let file = self.file.as_ref().ok_or("no settings folder on this computer")?;
        let path = real(path);
        if path.to_str().is_none_or(|p| p.contains(['\n', '\r'])) {
            return Err("the file name contains a line break".into());
        }
        fs::create_dir_all(file.parent().ok_or("no folder")?).map_err(|e| e.to_string())?;
        // Two drawings can be written at once, and both want to stand here.
        let _turn = hold(file)?;
        let mut all = self.entries().map_err(|e| format!("{}: {e}", file.display()))?;
        all.retain(|e| e.path != path);
        all.push(Entry { id: id.into(), print: print_of(bytes), begun, path });
        let from = all.len().saturating_sub(MOST);
        let text: String = all[from..].iter().map(|e| format!("{}\t{:016x}\t{}\t{}\n", e.id, e.print, if e.begun { "begun" } else { "copy" }, e.path.display())).collect();
        write(file, text.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("quarter-mine-{name}-{}", std::process::id()));
        _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// Two runs of `voltage draw` once had locks of two names for one file, and one change was lost. On Windows the name went
    /// wrong when the file was replaced at that moment. A link that is pointed elsewhere does the same on every other system.
    #[cfg(unix)]
    #[test]
    fn a_turn_is_for_the_file_that_is_there_when_it_comes() {
        let d = room("moved");
        let (a, b, link) = (d.join("a.txt"), d.join("b.txt"), d.join("link.txt"));
        fs::write(&a, "a").unwrap();
        fs::write(&b, "b").unwrap();
        std::os::unix::fs::symlink(&a, &link).unwrap();
        let first = hold(&a).unwrap();
        let mine = std::thread::scope(|s| {
            let waits = s.spawn(|| hold(&link).unwrap());
            std::thread::sleep(Duration::from_millis(200));
            fs::remove_file(&link).unwrap();
            std::os::unix::fs::symlink(&b, &link).unwrap();
            drop(first);
            waits.join().unwrap()
        });
        assert!(matches!(lock_file(&real(&b)).unwrap().try_lock(), Err(TryLockError::WouldBlock)), "the lock is not the one of the file");
        drop(mine);
        assert!(lock_file(&real(&b)).unwrap().try_lock().is_ok());
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn many_turns_lose_nothing() {
        let d = room("many");
        let f = d.join("n.txt");
        fs::write(&f, "0").unwrap();
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    for _ in 0..10 {
                        let _turn = hold(&f).unwrap();
                        let n: usize = fs::read_to_string(&f).unwrap().parse().unwrap();
                        write(&f, (n + 1).to_string().as_bytes()).unwrap();
                    }
                });
            }
        });
        assert_eq!(fs::read_to_string(&f).unwrap(), "80");
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn what_somebody_else_saved_meanwhile_is_not_written_over() {
        let d = room("over");
        let f = d.join("a.txt");
        write_over(&f, None, b"one").unwrap();
        write_over(&f, Some(b"one"), b"two").unwrap();
        assert!(write_over(&f, Some(b"one"), b"three").unwrap_err().contains("changed on disk"));
        assert!(write_over(&f, None, b"three").unwrap_err().contains("changed on disk"));
        assert_eq!(fs::read(&f).unwrap(), b"two");
        assert_eq!(fs::read_dir(&d).unwrap().count(), 1, "no half file stays");
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn a_new_text_is_on_the_disk_before_it_takes_the_place_of_the_old_one() {
        let d = room("sync");
        let f = d.join("a.txt");
        fs::write(&f, "old").unwrap();
        // All of it is written when the disk is asked, and the old file is still there.
        let half = lay_by(&f, b"new", |h| {
            assert_eq!((h.metadata()?.len(), fs::read(&f)?), (3, b"old".to_vec()));
            Ok(())
        });
        assert_eq!(fs::read(half.unwrap()).unwrap(), b"new");
        // A disk that fails then: nothing new stays. One that does not know the request is as good as before.
        assert!(lay_by(&f, b"new", |_| Err(ErrorKind::StorageFull.into())).is_err());
        assert_eq!((fs::read(&f).unwrap(), fs::read_dir(&d).unwrap().count()), (b"old".to_vec(), 1));
        assert!(lay_by(&f, b"new", |_| Err(ErrorKind::Unsupported.into())).is_ok());
        fs::remove_dir_all(&d).ok();
    }

    #[cfg(unix)]
    #[test]
    fn a_list_that_cannot_be_read_is_not_begun_anew() {
        use std::os::unix::fs::PermissionsExt;
        let d = room("list");
        let f = d.join("drawings.txt");
        let known = Known::at(&f);
        known.note("1", &d.join("a"), b"a", true).unwrap();
        known.note("2", &d.join("b"), b"b", true).unwrap();
        let was = fs::read(&f).unwrap();
        fs::set_permissions(&f, fs::Permissions::from_mode(0)).unwrap();
        // The administrator can read every file.
        if fs::read(&f).is_err() {
            assert!(known.note("3", &d.join("c"), b"c", true).is_err());
        }
        fs::set_permissions(&f, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(fs::read(&f).unwrap(), was);
        fs::remove_dir_all(&d).ok();
    }

    /// On a Linux with one temp folder for all, the first person's lock once kept everybody else out for good.
    #[cfg(unix)]
    #[test]
    fn a_lock_that_may_only_be_read_still_locks() {
        use std::os::unix::fs::PermissionsExt;
        let d = room("read");
        let f = d.join("a.txt");
        fs::write(&f, "a").unwrap();
        lock_file(&real(&f)).unwrap().set_permissions(fs::Permissions::from_mode(0o444)).unwrap();
        let mine = hold(&f).unwrap();
        assert!(matches!(lock_file(&real(&f)).unwrap().try_lock(), Err(TryLockError::WouldBlock)));
        drop(mine);
        fs::remove_dir_all(&d).ok();
    }

    #[cfg(windows)]
    #[test]
    fn a_file_that_was_just_replaced_is_no_real_path() {
        assert!(replaced_now(&Ok(PathBuf::from(r"\\?\C:\$Extend\$Deleted\00120000000010BB87A6F3F0"))));
        assert!(replaced_now(&Err(std::io::Error::from_raw_os_error(5))));
        assert!(!replaced_now(&Ok(PathBuf::from(r"\\?\C:\boards\a.kicad_sch"))));
        assert!(!replaced_now(&Err(std::io::Error::from_raw_os_error(2))));
    }
}
