//! The one error type of xtask: a message for the person running the check.

use std::fmt;

/// Why an xtask command or check step failed.
pub(crate) struct Failure(String);

impl Failure {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// `Failure` deliberately does not implement `std::error::Error`, so any error converts.
impl<E: std::error::Error> From<E> for Failure {
    fn from(error: E) -> Self {
        Self(error.to_string())
    }
}

pub(crate) type Result<T = ()> = std::result::Result<T, Failure>;

/// Adds what was being attempted to an error.
pub(crate) trait Context<T> {
    fn context(self, what: impl fmt::Display) -> Result<T>;
}

impl<T, E: fmt::Display> Context<T> for std::result::Result<T, E> {
    fn context(self, what: impl fmt::Display) -> Result<T> {
        self.map_err(|error| Failure(format!("{what}: {error}")))
    }
}

/// Turns a list of rule violations into a step result, printing each one.
pub(crate) fn from_violations(step: &str, violations: &[String]) -> Result {
    if violations.is_empty() {
        return Ok(());
    }
    for violation in violations {
        eprintln!("  - {violation}");
    }
    Err(Failure(format!(
        "{step}: {} violation(s)",
        violations.len()
    )))
}
