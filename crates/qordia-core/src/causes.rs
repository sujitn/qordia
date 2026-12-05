//! Errors with their causes.

use std::error::Error;

/// How many causes of an error are spelled out.
const MAX_CAUSES: usize = 8;

/// The causes of `error`, such as a TLS failure behind a failed request, nearest first.
pub fn causes<'a>(
    error: &'a (dyn Error + 'static),
) -> impl Iterator<Item = &'a (dyn Error + 'static)> {
    core::iter::successors(error.source(), |&cause| cause.source()).take(MAX_CAUSES)
}

/// `error` with its causes.
#[must_use]
pub fn describe(error: &(dyn Error + 'static)) -> String {
    causes(error).fold(error.to_string(), |text, cause| format!("{text}: {cause}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, thiserror::Error)]
    #[error("level {0}")]
    struct Level(usize, #[source] Option<Box<Level>>);

    #[test]
    fn an_error_comes_with_its_causes() {
        let error = (1..20)
            .rev()
            .fold(Level(20, None), |cause, n| Level(n, Some(Box::new(cause))));
        assert!(describe(&error).starts_with("level 1: level 2: level 3"));
        assert_eq!(causes(&error).count(), MAX_CAUSES);
        assert_eq!(describe(&Level(1, None)), "level 1");
    }
}
