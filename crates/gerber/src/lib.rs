//! The files a board maker gets, read and checked before the order goes out.
//!
//! A board leaves the layout program as a folder: one Gerber file for each layer and one or two Excellon files for
//! the holes. This crate reads them and says what a person would want to know before paying: is the outline one
//! closed line and how large is it, which drills are in the order, how narrow is the narrowest track and the
//! narrowest gap, and which layers are not in the folder.
//!
//! Every length that leaves this crate is in millimetres and says so in its name (`_mm`), areas are `_mm2`. A file
//! in inches is converted when it is read: one inch is 25.4 mm exactly.
//!
//! ```
//! use quarter_gerber::{Board, Rules, check};
//! let mut board = Board::default();
//! board.add("demo-Edge_Cuts.gbr", b"%FSLAX46Y46*%%MOMM*%%ADD10C,0.1*%D10*X0Y0D02*X20000000Y0D01*X20000000Y10000000D01*X0Y10000000D01*X0Y0D01*M02*");
//! let report = check(&board, &Rules::default());
//! let outline = report.outline.as_ref().unwrap();
//! assert!(outline.closed);
//! assert_eq!((outline.width_mm, outline.height_mm), (20.0, 10.0));
//! ```
//!
//! The readers take bytes and never open a file themselves, so a file cannot name another file to be read.
//! [`folder::read_folder`] is the one place that touches the disk, and it reads plain files that lie directly in
//! the folder it was given.

pub mod areas;
pub mod check;
pub mod copper;
pub mod excellon;
pub mod folder;
pub mod geom;
pub mod gerber;
mod num;

pub use check::{Board, Finding, Level, Report, Role, Rules, Side, check};
pub use geom::P;

/// Millimetres in one inch. Exact since 1959: NIST Special Publication 811, appendix B.8,
/// <https://www.nist.gov/pml/special-publication-811/nist-guide-si-appendix-b-conversion-factors/nist-guide-si-appendix-b8>.
pub const MM_PER_INCH: f64 = 25.4;

/// The unit a file was written in. What this crate gives out is always millimetres.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Mm,
    Inch,
}

impl Unit {
    /// Millimetres for one of this unit.
    pub fn mm(self) -> f64 {
        match self {
            Unit::Mm => 1.0,
            Unit::Inch => MM_PER_INCH,
        }
    }
}

/// How much a file may ask of this computer. A file over a limit is refused with an [`Error`], never half read.
#[derive(Debug, Clone)]
pub struct Limits {
    /// Bytes in one file.
    pub bytes: usize,
    /// Draws, flashes and regions in one Gerber file, or holes in one drill file.
    pub objects: usize,
    /// Apertures or tools defined in one file.
    pub apertures: usize,
    /// Corner points of all regions in one file.
    pub points: usize,
    /// Files in one folder.
    pub files: usize,
    /// Bytes of all files of one folder together.
    pub folder_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { bytes: 64 << 20, objects: 2_000_000, apertures: 20_000, points: 8_000_000, files: 256, folder_bytes: 256 << 20 }
    }
}

/// No point of a board lies further from zero than this, in millimetres: ten metres. A number beyond it is a
/// damaged file or a wrong number format.
pub const FAR_MM: f64 = 10_000.0;

/// Why a file was not read.
#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// More bytes than [`Limits::bytes`].
    TooBig { bytes: u64, limit: u64 },
    /// More objects, apertures or points than the limits allow.
    TooMany(&'static str),
    /// Coordinates came before the file said how its numbers are written (`%FS...*%`).
    NoFormat,
    /// Sizes or coordinates came before the file said its unit (`%MO...*%`).
    NoUnit,
    /// A point further away than [`FAR_MM`].
    TooFar,
    /// Something this reader does not do, and whose result would be wrong if it went on. The word says what.
    NotDone(&'static str),
    /// Nothing in it looks like the format.
    NotThis,
    /// The disk said no. Only from [`folder::read_folder`].
    Disk(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::TooBig { bytes, limit } => write!(f, "{bytes} bytes, and the limit is {limit}"),
            Error::TooMany(what) => write!(f, "too many {what}"),
            Error::NoFormat => write!(f, "coordinates before the number format was given"),
            Error::NoUnit => write!(f, "sizes before the unit was given"),
            Error::TooFar => write!(f, "a point more than {FAR_MM} mm from zero"),
            Error::NotDone(what) => write!(f, "not read: {what}"),
            Error::NotThis => write!(f, "this is not such a file"),
            Error::Disk(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

/// Something in a file that was left out or looked odd. `not_read` means the picture this crate has of the file may
/// differ from what the maker sees, so sizes measured on it are not sure.
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub not_read: bool,
    pub text: String,
    /// How often it came.
    pub times: u32,
}

pub(crate) fn note(notes: &mut Vec<Note>, not_read: bool, text: &str) {
    if let Some(n) = notes.iter_mut().find(|n| n.text == text) {
        n.times = n.times.saturating_add(1);
    } else if notes.len() < 64 {
        notes.push(Note { not_read, text: text.into(), times: 1 });
    }
}
