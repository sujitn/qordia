//! The context types a listener takes.

use qordia_core::{CoreError, Limit};

/// The context types a listener takes: any of these, or every type when there are none.
#[derive(Clone, Debug)]
pub(crate) struct ContextTypes(Vec<String>);

impl ContextTypes {
    /// # Errors
    ///
    /// [`CoreError::LimitExceeded`] for more than [`Limit::ContextTypesPerListener`].
    pub(crate) fn new(types: Vec<String>) -> Result<Self, CoreError> {
        Limit::ContextTypesPerListener.check(types.len())?;
        Ok(Self(types))
    }

    pub(crate) fn as_slice(&self) -> &[String] {
        &self.0
    }

    /// Whether a context of `context_type` is among them.
    pub(crate) fn take(&self, context_type: &str) -> bool {
        self.0.is_empty() || self.0.iter().any(|t| t == context_type)
    }

    /// Whether a context could be among both these and `others`.
    pub(crate) fn overlap(&self, others: &Self) -> bool {
        self.0.is_empty() || self.0.iter().any(|t| others.take(t))
    }
}
