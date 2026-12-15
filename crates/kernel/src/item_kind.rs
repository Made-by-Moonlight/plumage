/// What an item on the board asks a plume to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ItemKind {
    /// Build something.
    Work,
    /// Check that a piece of work does what its decision asked. Never claimable by whoever built it.
    Verification,
}
