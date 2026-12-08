//! What a rejected manifest reports: each problem, where it is, and how to fix it.

use core::fmt;

use qordia_core::{Classify, ErrorCode, Limit};

/// One problem in a manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    /// JSON path of the field, such as `apps[1].details.url`, or `.` for the whole file.
    pub path: String,
    /// What is wrong.
    pub problem: String,
    /// How to fix it.
    pub fix: String,
}

impl Issue {
    /// An issue at `path`.
    pub fn new(
        path: impl Into<String>,
        problem: impl Into<String>,
        fix: impl Into<String>,
    ) -> Self {
        Self {
            path: path.into(),
            problem: problem.into(),
            fix: fix.into(),
        }
    }
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "at {}: {}\n  fix: {}", self.path, self.problem, self.fix)
    }
}

/// Why a platform or module manifest was rejected: between 1 and [`Limit::ManifestIssues`]
/// issues, mostly in file order (an app's intents come by name). Later ones are dropped, so a badly
/// broken file cannot produce an unbounded report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestError {
    issues: Vec<Issue>,
}

impl ManifestError {
    /// The issues, in the order they were found.
    #[must_use]
    pub fn issues(&self) -> &[Issue] {
        &self.issues
    }
}

impl From<Issue> for ManifestError {
    fn from(issue: Issue) -> Self {
        Self {
            issues: vec![issue],
        }
    }
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count = self.issues.len();
        let plural = if count == 1 { "" } else { "s" };
        write!(f, "the manifest has {count} problem{plural}")?;
        for issue in &self.issues {
            write!(f, "\n{issue}")?;
        }
        Ok(())
    }
}

impl std::error::Error for ManifestError {}

impl Classify for ManifestError {
    fn code(&self) -> ErrorCode {
        ErrorCode::InvalidInput
    }
}

/// Collects issues up to [`Limit::ManifestIssues`].
#[derive(Debug, Default)]
pub struct Issues(Vec<Issue>);

impl Issues {
    /// Records `issue`, unless the report is full.
    pub fn push(&mut self, issue: Issue) {
        if self.0.len() < Limit::ManifestIssues.max() {
            self.0.push(issue);
        }
    }

    /// The issues recorded, for a caller that goes on despite them.
    #[must_use]
    pub fn into_vec(self) -> Vec<Issue> {
        self.0
    }

    /// The value, or `None` after recording the issue.
    pub fn keep<T>(&mut self, result: Result<T, Issue>) -> Option<T> {
        result.map_err(|issue| self.push(issue)).ok()
    }

    /// `value` when no issue was found. There is a value then.
    ///
    /// # Errors
    ///
    /// [`ManifestError`] with the issues found, or when there is no value.
    pub fn finish<T>(self, value: Option<T>) -> Result<T, ManifestError> {
        match value {
            Some(value) if self.0.is_empty() => Ok(value),
            _ => {
                debug_assert!((1..=Limit::ManifestIssues.max()).contains(&self.0.len()));
                Err(ManifestError { issues: self.0 })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_name_the_path_and_the_fix() {
        let one = ManifestError::from(Issue::new("apps[0].title", "it is empty", "add a title"));
        assert_eq!(
            one.to_string(),
            "the manifest has 1 problem\nat apps[0].title: it is empty\n  fix: add a title"
        );
        assert_eq!(one.code(), ErrorCode::InvalidInput);
    }

    #[test]
    fn issues_are_capped() {
        let mut issues = Issues::default();
        let max = Limit::ManifestIssues.max();
        for n in 0..max + 5 {
            issues.push(Issue::new(format!("apps[{n}]"), "bad", "fix"));
        }
        let error = issues.finish(Some(())).unwrap_err();
        assert_eq!(error.issues().len(), max);
        assert!(
            error
                .to_string()
                .starts_with("the manifest has 20 problems\n")
        );
        assert_eq!(Issues::default().finish(Some(7)), Ok(7));
    }
}
