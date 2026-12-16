mod age;
mod board;
mod detail;

pub use age::age_label;
pub use board::{BoardView, Card, CardState, Column, ColumnKind, Pausing};
pub use detail::{Brief, CheckRun, Checked, ItemDetail, Links, ProgressEntry, WorkResult};
