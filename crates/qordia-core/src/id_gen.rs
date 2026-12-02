//! The `IdGen` port: where fresh ids come from.

/// Source of unique 128-bit values for new ids. Production uses a random generator in an
/// outer layer; tests use `fakes::SequentialIdGen` for deterministic ids.
pub trait IdGen: Send + Sync {
    /// The next unique value.
    fn next_u128(&self) -> u128;
}
