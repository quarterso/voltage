//! A folder of board files from the disk. The one place in this crate that opens files.
//!
//! Only plain files that lie directly in the folder are read. Links are not followed, folders inside are not
//! entered, and nothing a file says can cause another file to be read. So nothing outside the folder is ever opened.

use std::path::Path;

use crate::check::Board;
use crate::{Error, Limits};

/// Reads the board files of one folder, in the order of their names. Files that are neither Gerber nor Excellon
/// are named in [`Board::skipped`]; files over the limits in [`Board::unread`]; links and folders in
/// [`Board::not_entered`].
pub fn read_folder(dir: &Path, limits: &Limits) -> Result<Board, Error> {
    read_folder_with(dir, limits, &mut |_, _| {})
}

/// The same, and hands the name and the bytes of each file to `seen`, for a program that writes down which files it
/// checked.
pub fn read_folder_with(dir: &Path, limits: &Limits, seen: &mut dyn FnMut(&str, &[u8])) -> Result<Board, Error> {
    let (mut names, mut not_entered) = (Vec::new(), Vec::new());
    for entry in std::fs::read_dir(dir).map_err(|e| Error::Disk(e.to_string()))? {
        let entry = entry.map_err(|e| Error::Disk(e.to_string()))?;
        // The type of the entry itself: a link is a link, whatever it points at.
        let kind = entry.file_type().map_err(|e| Error::Disk(e.to_string()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        if !kind.is_file() {
            if not_entered.len() < limits.files {
                not_entered.push(name);
            }
            continue;
        }
        names.push((name, entry.path()));
        if names.len() > limits.files {
            return Err(Error::TooMany("files in the folder"));
        }
    }
    names.sort();
    not_entered.sort();
    let mut board = Board { limits: limits.clone(), not_entered, ..Board::default() };
    let mut total = 0u64;
    for (name, path) in names {
        // Asked again without following a link, in case the entry was swapped since it was listed.
        let meta = match std::fs::symlink_metadata(&path) {
            Ok(m) if m.is_file() => m,
            Ok(_) => {
                board.not_entered.push(name);
                continue;
            }
            Err(e) => {
                board.unread.push((name, Error::Disk(e.to_string())));
                continue;
            }
        };
        if meta.len() > limits.bytes as u64 {
            board.unread.push((name, Error::TooBig { bytes: meta.len(), limit: limits.bytes as u64 }));
            continue;
        }
        total = total.saturating_add(meta.len());
        if total > limits.folder_bytes {
            return Err(Error::TooBig { bytes: total, limit: limits.folder_bytes });
        }
        match read_at_most(&path, limits.bytes) {
            Ok(data) => {
                seen(&name, &data);
                board.add(&name, &data);
            }
            Err(e) => board.unread.push((name, e)),
        }
    }
    Ok(board)
}

/// Reads a file, and stops at the limit even when the file grew after its size was asked.
fn read_at_most(path: &Path, limit: usize) -> Result<Vec<u8>, Error> {
    use std::io::Read;
    let file = std::fs::File::open(path).map_err(|e| Error::Disk(e.to_string()))?;
    let mut data = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut data).map_err(|e| Error::Disk(e.to_string()))?;
    if data.len() > limit {
        return Err(Error::TooBig { bytes: data.len() as u64, limit: limit as u64 });
    }
    Ok(data)
}
