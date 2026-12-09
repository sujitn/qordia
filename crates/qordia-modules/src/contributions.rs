//! What a module contributes to the desk, checked: each list within its cap, each id the module's
//! own and unique in its list, each name one an app could send.

use std::collections::{BTreeMap, BTreeSet};

use qordia_core::Limit;
use qordia_manifest::{
    Base, Hotkey, Issue, Issues, check_contexts, check_intents, not_blank, short_name, within,
};
use qordia_types::manifest_v1::IntentHandler;
use qordia_types::module_manifest_v1::{self as record, Interceptor, NotificationAction, Setting};
use url::Url;

use crate::id::{ModuleId, is_dotted};
use crate::settings;

/// What one module contributes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Contributions {
    /// Actions people run, in the module's order.
    pub commands: Vec<Command>,
    /// Buttons for a dock, in the module's order.
    pub dock_items: Vec<DockItem>,
    /// Settings, by name.
    pub settings: BTreeMap<String, Setting>,
    /// FDC3 intents the module handles, by name.
    pub intents: BTreeMap<String, IntentHandler>,
    /// Buttons for notifications, in the module's order.
    pub notification_actions: Vec<NotificationAction>,
    /// Interceptors, in the module's order.
    pub interceptors: Vec<Interceptor>,
}

/// An action people run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    /// Its id, which starts with the module's.
    pub id: String,
    /// Its name for people.
    pub title: String,
    /// The key that runs it, if any.
    pub hotkey: Option<Hotkey>,
    /// Whether the tray menu lists it.
    pub tray: bool,
}

/// A button a dock shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DockItem {
    /// Its id, which starts with the module's.
    pub id: String,
    /// Its name for people.
    pub title: String,
    /// Its image, one [`image_type`] knows: a `file:` URL in the module's folder, or a network
    /// URL.
    pub icon: Option<Url>,
    /// The id of the command it runs, which any module may contribute.
    pub command: String,
    /// Where it goes: lower first.
    pub order: i64,
}

/// The contributions of `record` to the module `module`, whose manifest is at `base`.
pub(crate) fn check(
    record: Option<&record::Contributions>,
    module: &ModuleId,
    base: &Base,
    issues: &mut Issues,
) -> Contributions {
    let Some(record) = record else {
        return Contributions::default();
    };
    let at = |field: &str| format!("contributes.{field}");
    let interceptors = &record.interceptors;
    // Only their ids need checking: `on` is one of the points, and any order is fine.
    ids(
        &at("interceptors"),
        interceptors.iter().map(|i| i.id.as_str()),
        module,
        issues,
    );
    Contributions {
        commands: commands(&record.commands, &at("commands"), module, issues),
        dock_items: dock_items(&record.dock_items, &at("dockItems"), module, base, issues),
        settings: settings::declared(&record.settings, &at("settings"), issues),
        intents: check_intents(
            &record.intents,
            Limit::ContributionsPerModule,
            &at("intents"),
            issues,
        ),
        notification_actions: actions(
            &record.notification_actions,
            &at("notificationActions"),
            module,
            issues,
        ),
        interceptors: interceptors.clone(),
    }
}

/// Checks the ids of the list at `path`: within the cap, the module's own, and unique. Returns
/// whether the list is within its cap, so its items are worth checking.
fn ids<'a>(
    path: &str,
    ids: impl ExactSizeIterator<Item = &'a str>,
    module: &ModuleId,
    issues: &mut Issues,
) -> bool {
    let limit = Limit::ContributionsPerModule;
    let fix = format!("contribute at most {} of them", limit.max());
    if !within(path, ids.len(), limit, &fix, issues) {
        return false;
    }
    let mut seen = BTreeSet::new();
    for (i, id) in ids.enumerate() {
        let at = format!("{path}[{i}].id");
        if !module.owns(id) {
            let problem = format!("`{id}` is not the module's id, a `.` and a lowercase name");
            issues.push(Issue::new(
                at,
                problem,
                format!("name it like `{module}.show`"),
            ));
        } else if !seen.insert(id) {
            let problem = format!("`{id}` is already the id of another in this list");
            issues.push(Issue::new(at, problem, "give each a unique id"));
        }
    }
    true
}

fn commands(
    records: &[record::CommandContribution],
    path: &str,
    module: &ModuleId,
    issues: &mut Issues,
) -> Vec<Command> {
    if !ids(path, records.iter().map(|c| c.id.as_str()), module, issues) {
        return Vec::new();
    }
    let mut commands = Vec::with_capacity(records.len());
    for (i, record) in records.iter().enumerate() {
        let at = |field: &str| format!("{path}[{i}].{field}");
        let fix = "give the command a title for people";
        not_blank(&record.title, at("title"), fix, issues);
        let hotkey = record
            .hotkey
            .as_deref()
            .and_then(|raw| issues.keep(Hotkey::parse(raw, &at("hotkey"))));
        commands.push(Command {
            id: record.id.clone(),
            title: record.title.clone(),
            hotkey,
            tray: record.tray.unwrap_or(false),
        });
    }
    commands
}

fn dock_items(
    records: &[record::DockItem],
    path: &str,
    module: &ModuleId,
    base: &Base,
    issues: &mut Issues,
) -> Vec<DockItem> {
    if !ids(path, records.iter().map(|d| d.id.as_str()), module, issues) {
        return Vec::new();
    }
    let mut items = Vec::with_capacity(records.len());
    for (i, record) in records.iter().enumerate() {
        let at = |field: &str| format!("{path}[{i}].{field}");
        not_blank(
            &record.title,
            at("title"),
            "give the item a title for people",
            issues,
        );
        if !(is_dotted(&record.command) && record.command.contains('.')) {
            let problem = format!("`{}` is not the id of a command", record.command);
            let fix =
                "use the id of a command a module contributes, such as `qordia.launcher.show`";
            issues.push(Issue::new(at("command"), problem, fix));
        }
        let icon = record.icon.as_deref();
        let icon = icon.and_then(|raw| issues.keep(base.resolve(raw, &at("icon"))));
        let icon = icon.filter(|url| {
            let known = image_type(url).is_some();
            if !known {
                let problem = format!("`{url}` is not an SVG, PNG, WebP or ICO image");
                let fix = "use a file ending in .svg, .png, .webp or .ico";
                issues.push(Issue::new(at("icon"), problem, fix));
            }
            known
        });
        items.push(DockItem {
            id: record.id.clone(),
            title: record.title.clone(),
            icon,
            command: record.command.clone(),
            order: record.order.unwrap_or(0),
        });
    }
    items
}

/// The media type of the dock icon at `url`, by the extension of its path.
#[must_use]
pub fn image_type(url: &Url) -> Option<&'static str> {
    const TYPES: [(&str, &str); 4] = [
        ("svg", "image/svg+xml"),
        ("png", "image/png"),
        ("webp", "image/webp"),
        ("ico", "image/x-icon"),
    ];
    let (_, extension) = url.path().rsplit_once('.')?;
    let known = TYPES
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(extension));
    known.map(|(_, media)| *media)
}

fn actions(
    records: &[NotificationAction],
    path: &str,
    module: &ModuleId,
    issues: &mut Issues,
) -> Vec<NotificationAction> {
    if !ids(path, records.iter().map(|a| a.id.as_str()), module, issues) {
        return Vec::new();
    }
    for (i, record) in records.iter().enumerate() {
        let at = |field: &str| format!("{path}[{i}].{field}");
        not_blank(
            &record.title,
            at("title"),
            "give the button its text",
            issues,
        );
        short_name(
            &record.intent,
            &at("intent"),
            "name an intent, such as `ViewChart`",
            issues,
        );
        let path = at("contexts");
        if record.contexts.is_empty() {
            let fix = "list the context types the action is for, such as `fdc3.instrument`";
            issues.push(Issue::new(path, "it is empty", fix));
        } else {
            check_contexts(&record.contexts, &path, issues);
        }
    }
    records.to_vec()
}
