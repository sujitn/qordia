//! Module ids, and the ids of what modules contribute.

use core::fmt;

use qordia_core::Limit;

/// A module's id, such as `acme.audit-log`: lowercase ASCII letters and digits, with `.` and `-`
/// inside, at most [`Limit::ModuleIdLength`] bytes.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ModuleId(Box<str>);

impl ModuleId {
    /// Checks a raw id.
    ///
    /// # Errors
    ///
    /// Why `raw` is not a module id, for people.
    pub fn parse(raw: &str) -> Result<Self, String> {
        if !is_dotted(raw) {
            return Err(format!(
                "`{raw}` is not lowercase letters and digits with `.` and `-` inside"
            ));
        }
        // ASCII only by now, so bytes are characters.
        if Limit::ModuleIdLength.check(raw.len()).is_err() {
            let max = Limit::ModuleIdLength.max();
            return Err(format!("`{raw}` is longer than {max} characters"));
        }
        Ok(Self(raw.into()))
    }

    /// The id as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The id with each `.` as `-`: a DNS label once prefixed with `module-`. Two ids can share
    /// a key, such as `a.b` and `a-b`, so a desk loads only the first of them.
    #[must_use]
    pub fn key(&self) -> String {
        self.0.replace('.', "-")
    }

    /// Whether `id` is the id of a contribution of this module: the module's id, a `.`, then
    /// lowercase letters and digits with `.` and `-` inside, at most [`Limit::IdLength`] bytes.
    #[must_use]
    pub fn owns(&self, id: &str) -> bool {
        let name = id
            .strip_prefix(self.as_str())
            .and_then(|n| n.strip_prefix('.'));
        Limit::IdLength.check(id.len()).is_ok() && name.is_some_and(is_dotted)
    }
}

impl fmt::Display for ModuleId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Lowercase ASCII letters and digits, with `.` and `-` inside: not first or last.
pub(crate) fn is_dotted(text: &str) -> bool {
    qordia_manifest::is_lowercase_name(text, b".-")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_lowercase_with_dots_and_hyphens_inside() {
        for good in ["a", "acme.audit-log", "qordia.dock", "x1.2-y"] {
            assert_eq!(
                ModuleId::parse(good).map(|id| id.to_string()),
                Ok(good.to_owned())
            );
        }
        for bad in ["", "Acme", ".a", "a.", "-a", "a-", "a b", "a_b", "a/b", "é"] {
            assert!(ModuleId::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn ids_fit_their_limit() {
        let max = "a".repeat(Limit::ModuleIdLength.max());
        assert!(ModuleId::parse(&max).is_ok());
        let over = ModuleId::parse(&format!("{max}a")).unwrap_err();
        assert!(over.ends_with("is longer than 56 characters"), "{over}");
    }

    #[test]
    fn keys_replace_dots() {
        assert_eq!(
            ModuleId::parse("acme.audit-log").unwrap().key(),
            "acme-audit-log"
        );
    }

    #[test]
    fn contributions_start_with_the_module_id() {
        let id = ModuleId::parse("acme.audit").unwrap();
        assert!(id.owns("acme.audit.show"));
        assert!(id.owns("acme.audit.show.all"));
        for other in [
            "acme.audit",
            "acme.audit.",
            "acme.auditx.show",
            "acme.show",
            "acme.audit.Show",
        ] {
            assert!(!id.owns(other), "{other}");
        }
        let long = format!("acme.audit.{}", "a".repeat(Limit::IdLength.max()));
        assert!(!id.owns(&long));
    }
}
