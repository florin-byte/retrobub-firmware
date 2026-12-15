//! What the worker hands to the UI for the in-game Cheats page (plain data, so that `core/cheats.rs` can be
//! tested on a PC).

/// A cell of the Cheats page; its id is its place in `CheatsPage::cells`.
pub struct CheatsPageCell {
    pub text: String,
    /// The description shown for the selected cell.
    pub detail: String,
    pub on: bool,
}

/// The Cheats page: its cells in the order they are shown. Empty: the game's cheats could not be read.
pub struct CheatsPage {
    pub cells: Vec<CheatsPageCell>,
}
