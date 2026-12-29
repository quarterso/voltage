//! Files that a scope or a logger writes in a form of its own that Voltage does not read. One of them in a folder of captures
//! is a capture that nobody judged, so it is never passed over in silence: it is not read, with what to do about it.
//!
//! They are told by the ending of their name, and two makers' files also by their first bytes, since a file is easily renamed.

/// The ending, and whose file it is as far as a user knows it.
const ENDINGS: &[(&str, &str)] = &[
    ("wfm", "a waveform file as a scope saves it"),
    ("trc", "a trace file as a scope saves it"),
    ("tss", "a session of a scope with its waveforms inside"),
    ("wvf", "a waveform file as a scope saves it"),
    ("wdf", "a waveform file as a scope saves it"),
    ("psdata", "a file of a PC scope with its waveforms inside"),
    ("tdms", "a file of a data logger"),
    ("h5", "a data file that a scope or a program saved"),
    ("hdf5", "a data file that a scope or a program saved"),
    ("mat", "a data file that a scope or a program saved"),
    ("sal", "a session of a logic analyzer"),
    ("logicdata", "a session of a logic analyzer"),
];

/// What to do with a file that is not read.
pub const SAVE: &str = "Open it in the scope or in the program that wrote it, save each waveform as .csv, and put those files here in its place";

fn words(what: &str) -> String {
    format!("it is {what}, and Voltage does not read this kind. {SAVE}")
}

/// Why a file of this name is not read, None for every other name. Of a .wfm only the bytes say whether it is: see [`why`].
pub fn by_name(name: &str) -> Option<String> {
    let low = name.to_lowercase();
    ENDINGS.iter().find(|(e, _)| low.strip_suffix(e).is_some_and(|n| n.ends_with('.'))).map(|(_, what)| words(what))
}

/// How many bytes at the start of a file are looked at.
const HEAD: usize = 64;

/// Whether these are the first bytes of a scope's own file: `:WFM#` behind the two bytes of the byte order, or the block
/// name `WAVEDESC`.
pub fn marked(head: &[u8]) -> bool {
    let head = &head[..head.len().min(HEAD)];
    head.get(2..7) == Some(&b":WFM#"[..]) || head.windows(8).any(|w| w == b"WAVEDESC")
}

/// Whether a file of any name begins as a scope's own file does. One that cannot be opened does not say so.
pub fn marked_file(path: &std::path::Path) -> bool {
    use std::io::Read;
    let mut head = vec![];
    std::fs::File::open(path).and_then(|f| f.take(HEAD as u64).read_to_end(&mut head)).is_ok() && marked(&head)
}

/// Why a file is not read, by its name or by its first bytes. One kind of .wfm is read: see `wfm`.
pub fn why(name: &str, bytes: &[u8]) -> Option<String> {
    if crate::wfm::is_wfm(bytes) {
        return None;
    }
    by_name(name).or_else(|| marked(bytes).then(|| words("a waveform file as a scope saves it, under another name")))
}
