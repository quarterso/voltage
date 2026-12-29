//! Five boards of one 3.3 V rail for somebody who wants to try the handover to Entropy: one folder for each board, with its
//! capture and its limits. Three pass, board-04 runs its rail too high, and board-05 was saved without its unit, so its
//! limits are not checked. Made up: each limits file says so in its first line.

use std::path::{Path, PathBuf};

pub const FOLDER: &str = "five-boards";

/// Each board: its folder, its limits and its capture.
pub const BOARDS: [(&str, &str, &str); 5] = [
    ("board-01", include_str!("../tests/data/units/board-01/limits.txt"), include_str!("../tests/data/units/board-01/rail.csv")),
    ("board-02", include_str!("../tests/data/units/board-02/limits.txt"), include_str!("../tests/data/units/board-02/rail.csv")),
    ("board-03", include_str!("../tests/data/units/board-03/limits.txt"), include_str!("../tests/data/units/board-03/rail.csv")),
    ("board-04", include_str!("../tests/data/units/board-04/limits.txt"), include_str!("../tests/data/units/board-04/rail.csv")),
    ("board-05", include_str!("../tests/data/units/board-05/limits.txt"), include_str!("../tests/data/units/board-05/rail.csv")),
];

/// Writes the five into a folder of their own in `place`: `five-boards/board-01` and so on. One that is there already is
/// left as it is, with what somebody did in it. The folder of the boards.
pub fn put(place: &Path) -> Result<PathBuf, String> {
    let folder = place.join(FOLDER);
    let failed = |e: std::io::Error| format!("The example could not be written into {}: {e}", folder.display());
    for (name, limits, rail) in BOARDS {
        let board = folder.join(name);
        if board.exists() {
            continue;
        }
        std::fs::create_dir_all(&board).map_err(failed)?;
        std::fs::write(board.join("limits.txt"), limits).map_err(failed)?;
        std::fs::write(board.join("rail.csv"), rail).map_err(failed)?;
    }
    Ok(folder)
}
