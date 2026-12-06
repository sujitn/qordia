//! Module settings: what a module declares, and the values the desk and its users set.

use std::collections::BTreeMap;

use qordia_core::Limit;
use qordia_manifest::{Issue, Issues, within};
use qordia_types::module_manifest_v1::{Setting, SettingType};
use serde_json::Value;

const NAME_FIX: &str = "start with a letter or digit, and use only letters, digits, `.`, `-` and `_`, such as `durationSeconds`";

/// The settings a module declares, by name, each checked: a short name with no spaces, a default the
/// setting allows, allowed values of its type, and bounds only on numbers.
pub(crate) fn declared(
    settings: &BTreeMap<String, Setting>,
    path: &str,
    issues: &mut Issues,
) -> BTreeMap<String, Setting> {
    let limit = Limit::ContributionsPerModule;
    let fix = format!("declare at most {} settings", limit.max());
    if !within(path, settings.len(), limit, &fix, issues) {
        return BTreeMap::new();
    }
    for (name, setting) in settings {
        let at = format!("{path}[{}]", Value::from(name.as_str()));
        if !is_name(name) {
            let problem = format!("`{name}` is not a setting name");
            issues.push(Issue::new(at.clone(), problem, NAME_FIX));
        }
        declaration(setting, &at, issues);
    }
    settings.clone()
}

fn declaration(setting: &Setting, at: &str, issues: &mut Issues) {
    let limit = Limit::ContributionsPerModule;
    let path = format!("{at}.enum");
    if within(
        &path,
        setting.enum_.len(),
        limit,
        "allow fewer values",
        issues,
    ) {
        for (j, value) in setting.enum_.iter().enumerate() {
            if !of_type(setting.type_, value) {
                let problem = format!("the value is not {}", noun(setting.type_));
                let fix = "list only values of the setting's type";
                issues.push(Issue::new(format!("{path}[{j}]"), problem, fix));
            }
        }
    }
    let numeric = matches!(setting.type_, SettingType::Number | SettingType::Integer);
    for (field, value) in [("minimum", setting.minimum), ("maximum", setting.maximum)] {
        let Some(value) = value else {
            continue;
        };
        let path = format!("{at}.{field}");
        if !numeric {
            let fix = format!("remove `{field}`");
            issues.push(Issue::new(
                path,
                "only number and integer settings have bounds",
                fix,
            ));
        } else if bound(value).is_none() {
            let fix = "use a bound between -2147483648 and 2147483647";
            issues.push(Issue::new(path, format!("{value} is out of range"), fix));
        }
    }
    if let (Some(min), Some(max)) = (setting.minimum, setting.maximum)
        && min > max
    {
        let problem = format!("the minimum, {min}, is above the maximum, {max}");
        issues.push(Issue::new(at, problem, "swap them"));
    }
    if let Err(problem) = check_value(setting, &setting.default) {
        let fix = "change the default to a value the setting allows";
        issues.push(Issue::new(format!("{at}.default"), problem, fix));
    }
}

/// Checks `value` against `setting`: its type, the values it allows, and its bounds.
pub(crate) fn check_value(setting: &Setting, value: &Value) -> Result<(), String> {
    if !of_type(setting.type_, value) {
        return Err(format!("the value is not {}", noun(setting.type_)));
    }
    if !setting.enum_.is_empty() && !setting.enum_.contains(value) {
        return Err("the value is not one of those the setting allows".to_owned());
    }
    let Some(number) = value.as_f64() else {
        return Ok(());
    };
    if let Some(min) = setting
        .minimum
        .filter(|&min| bound(min).is_some_and(|m| number < m))
    {
        return Err(format!("the value is below the minimum of {min}"));
    }
    if let Some(max) = setting
        .maximum
        .filter(|&max| bound(max).is_some_and(|m| number > m))
    {
        return Err(format!("the value is above the maximum of {max}"));
    }
    Ok(())
}

fn of_type(kind: SettingType, value: &Value) -> bool {
    match kind {
        SettingType::String => value.is_string(),
        SettingType::Number => value.is_number(),
        SettingType::Integer => value.is_i64() || value.is_u64(),
        SettingType::Boolean => value.is_boolean(),
    }
}

const fn noun(kind: SettingType) -> &'static str {
    match kind {
        SettingType::String => "a string",
        SettingType::Number => "a number",
        SettingType::Integer => "an integer",
        SettingType::Boolean => "true or false",
    }
}

/// A bound as a number to compare with, when it is in the range every bound must be in.
fn bound(value: i64) -> Option<f64> {
    i32::try_from(value).ok().map(f64::from)
}

fn is_name(name: &str) -> bool {
    let allowed = |b: u8| b.is_ascii_alphanumeric() || b"._-".contains(&b);
    let first = name
        .bytes()
        .next()
        .is_some_and(|b| b.is_ascii_alphanumeric());
    first && Limit::SettingNameLength.check(name.len()).is_ok() && name.bytes().all(allowed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn setting(declaration: Value) -> Setting {
        serde_json::from_value(declaration).unwrap()
    }

    fn problems(declaration: Value) -> Vec<String> {
        let settings = BTreeMap::from([("s".to_owned(), setting(declaration))]);
        let mut issues = Issues::default();
        declared(&settings, "contributes.settings", &mut issues);
        issues.finish(Some(())).err().map_or_else(Vec::new, |e| {
            e.issues()
                .iter()
                .map(|i| format!("{}: {}", i.path, i.problem))
                .collect()
        })
    }

    #[test]
    fn values_must_match_the_declaration() {
        let duration =
            setting(json!({"type": "integer", "default": 5, "minimum": 1, "maximum": 60}));
        assert_eq!(check_value(&duration, &json!(30)), Ok(()));
        assert_eq!(
            check_value(&duration, &json!(0)),
            Err("the value is below the minimum of 1".to_owned())
        );
        assert_eq!(
            check_value(&duration, &json!(61)),
            Err("the value is above the maximum of 60".to_owned())
        );
        assert_eq!(
            check_value(&duration, &json!(2.5)),
            Err("the value is not an integer".to_owned())
        );
        let position =
            setting(json!({"type": "string", "default": "top", "enum": ["top", "left"]}));
        assert_eq!(check_value(&position, &json!("left")), Ok(()));
        assert!(check_value(&position, &json!("bottom")).is_err());
        let ratio = setting(json!({"type": "number", "default": 0.5, "maximum": 1}));
        assert_eq!(check_value(&ratio, &json!(1)), Ok(()));
        assert!(check_value(&ratio, &json!(1.01)).is_err());
        let flag = setting(json!({"type": "boolean", "default": false}));
        assert!(check_value(&flag, &json!("false")).is_err());
    }

    #[test]
    fn declarations_are_consistent() {
        assert_eq!(
            problems(json!({"type": "integer", "default": 5})),
            Vec::<String>::new()
        );
        assert_eq!(
            problems(json!({"type": "string", "default": 1, "minimum": 0, "enum": ["a", 2]})),
            [
                "contributes.settings[\"s\"].enum[1]: the value is not a string",
                "contributes.settings[\"s\"].minimum: only number and integer settings have bounds",
                "contributes.settings[\"s\"].default: the value is not a string",
            ]
        );
        assert_eq!(
            problems(json!({"type": "integer", "default": 5, "minimum": 9, "maximum": 3})),
            [
                "contributes.settings[\"s\"]: the minimum, 9, is above the maximum, 3",
                "contributes.settings[\"s\"].default: the value is below the minimum of 9",
            ]
        );
        assert_eq!(
            problems(json!({"type": "integer", "default": 5, "maximum": 3_000_000_000_i64})),
            ["contributes.settings[\"s\"].maximum: 3000000000 is out of range"]
        );
    }

    #[test]
    fn names_and_counts_are_checked() {
        let mut issues = Issues::default();
        let one = setting(json!({"type": "boolean", "default": true}));
        let long = "s".repeat(Limit::SettingNameLength.max() + 1);
        let names = ["has space", "..", ".hidden", "", &long];
        let settings = names.map(|name| (name.to_owned(), one.clone()));
        declared(&BTreeMap::from(settings), "p", &mut issues);
        let error = issues.finish(Some(())).unwrap_err();
        assert_eq!(error.issues().len(), names.len());
        assert_eq!(error.issues()[0].problem, "`` is not a setting name");

        let max = Limit::ContributionsPerModule.max();
        let many: BTreeMap<String, Setting> =
            (0..=max).map(|n| (format!("s{n}"), one.clone())).collect();
        let mut issues = Issues::default();
        assert!(declared(&many, "p", &mut issues).is_empty());
        assert!(issues.finish(Some(())).is_err());
        let mut issues = Issues::default();
        assert_eq!(
            declared(&many.into_iter().take(max).collect(), "p", &mut issues).len(),
            max
        );
        assert!(issues.finish(Some(())).is_ok());
    }
}
