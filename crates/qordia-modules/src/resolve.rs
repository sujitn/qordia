//! How [`crate::Registry::build`] merges what the desk's modules contribute: which modules it
//! runs, which key runs each command, and the order of dock items and interceptors.

use qordia_core::{AppId, Limit, without_directory};
use qordia_manifest::{ModuleEntry, ModuleSource, Permission};
use qordia_types::module_manifest_v1::InterceptionPoint;
use semver::{Version, VersionReq};

use crate::chain::Stop;
use crate::contributions::{Command, DockItem};
use crate::id::ModuleId;
use crate::module::Module;
use crate::registry::{Contributed, Listed, Loaded, Problem};
use crate::settings::check_value;
use qordia_manifest::Hotkey;

pub(crate) fn accept(
    listed: Vec<Listed>,
    apps: &[AppId],
    runtime: &Version,
    problems: &mut Vec<Problem>,
) -> Vec<Loaded> {
    let mut modules: Vec<Loaded> = Vec::with_capacity(listed.len());
    for Listed { entry, module } in listed {
        if let Some(refusal) = refusal(&module, &entry.source, &modules, apps, runtime) {
            problems.push(refusal);
            continue;
        }
        let granted = match &entry.permissions {
            Some(ceiling) => module.permissions.intersection(ceiling).copied().collect(),
            None => module.permissions.clone(),
        };
        desk_settings(&module, &entry, problems);
        modules.push(Loaded {
            module,
            entry,
            granted,
        });
    }
    modules
}

/// Whether `range` admits the runtime `version`. Ranges leave out pre-releases, so a pre-release
/// runtime is matched as its release.
#[must_use]
pub fn admits(range: &VersionReq, version: &Version) -> bool {
    range.matches(&Version::new(version.major, version.minor, version.patch))
}

/// Why the desk cannot run `module`, listed at `from`, if it cannot: its `engine` leaves out the
/// runtime, or its id clashes with an accepted module's or an app's.
fn refusal(
    module: &Module,
    from: &ModuleSource,
    accepted: &[Loaded],
    apps: &[AppId],
    runtime: &Version,
) -> Option<Problem> {
    let id = &module.id;
    if !admits(&module.engine, runtime) {
        let problem = format!(
            "it needs Qordia {}, and this runtime is {runtime}",
            module.engine
        );
        return Some(Problem::leaving_out(
            id,
            from,
            problem,
            "use a version of the module made for this runtime",
        ));
    }
    if let Some(other) = accepted
        .iter()
        .map(|m| &m.module.id)
        .find(|other| id.clashes(other))
    {
        let problem = format!(
            "its id clashes with module `{other}`'s: they share a key, or one starts the other"
        );
        return Some(Problem::leaving_out(
            id,
            from,
            problem,
            "list only one of them, or rename one",
        ));
    }
    // FDC3 finds `chart@acme.example` as `chart` too, so a module named so would hide it.
    let named = |app: &&AppId| without_directory(app.as_str()) == id.as_str();
    if let Some(app) = apps.iter().find(named) {
        return Some(Problem::leaving_out(
            id,
            from,
            format!("the app `{app}` has the same id, or the same id before its `@`"),
            "rename the module or the app",
        ));
    }
    None
}

/// Reports each of the desk's values for the module's settings that the module does not
/// declare or allow. [`crate::Registry::setting`] leaves those out.
fn desk_settings(module: &Module, entry: &ModuleEntry, problems: &mut Vec<Problem>) {
    for (name, value) in &entry.settings {
        let checked = module.contributes.settings.get(name).map_or_else(
            || Err(format!("it has no setting `{name}`")),
            |setting| check_value(setting, value).map_err(|p| format!("setting `{name}`: {p}")),
        );
        if let Err(problem) = checked {
            let fix = "change or remove the value in the desk's `settings` for the module";
            problems.push(Problem::new(&module.id, problem, fix));
        }
    }
}

/// Every command with the key that runs it: the desk's for it, else its own. A key an earlier
/// command has is left off.
pub(crate) fn commands(
    modules: &[Loaded],
    problems: &mut Vec<Problem>,
) -> Vec<Contributed<Command>> {
    let mut commands: Vec<Contributed<Command>> = Vec::new();
    for loaded in modules {
        let (id, own) = (&loaded.module.id, &loaded.module.contributes.commands);
        let hotkeys = &loaded.entry.hotkeys;
        for name in hotkeys
            .keys()
            .filter(|name| !own.iter().any(|c| c.id == **name))
        {
            let problem = format!("it has no command `{name}` for the desk's hotkey");
            problems.push(Problem::new(
                id,
                problem,
                "use the id of one of its commands",
            ));
        }
        for command in own {
            // The desk's key for the command, else its own.
            let hotkey = hotkeys
                .get(&command.id)
                .or(command.hotkey.as_ref())
                .cloned();
            let hotkey = hotkey.filter(|h| free(h, command, &commands, id, problems));
            let item = Command {
                hotkey,
                ..command.clone()
            };
            commands.push(Contributed {
                module: id.clone(),
                item,
            });
        }
    }
    commands
}

/// Whether no earlier command has `hotkey`; reports the clash when one has.
fn free(
    hotkey: &Hotkey,
    command: &Command,
    earlier: &[Contributed<Command>],
    module: &ModuleId,
    problems: &mut Vec<Problem>,
) -> bool {
    let taken = earlier
        .iter()
        .find(|c| c.item.hotkey.as_ref().is_some_and(|h| h.overlaps(hotkey)));
    let Some(taken) = taken else {
        return true;
    };
    let problem = format!(
        "`{hotkey}` for `{}` is already the key of `{}`",
        command.id, taken.item.id
    );
    let fix = format!(
        "set another key for `{}` in the desk's `hotkeys` for the module",
        command.id
    );
    problems.push(Problem::new(module, problem, fix));
    false
}

pub(crate) fn dock_items(
    modules: &[Loaded],
    commands: &[Contributed<Command>],
    problems: &mut Vec<Problem>,
) -> Vec<Contributed<DockItem>> {
    let mut items = Vec::new();
    for loaded in modules {
        let id = &loaded.module.id;
        for item in &loaded.module.contributes.dock_items {
            if commands.iter().any(|c| c.item.id == item.command) {
                items.push(Contributed {
                    module: id.clone(),
                    item: item.clone(),
                });
                continue;
            }
            let problem = format!(
                "dock item `{}` runs `{}`, which no module of the desk contributes",
                item.id, item.command
            );
            problems.push(Problem::new(
                id,
                problem,
                "list the module that contributes the command",
            ));
        }
    }
    // Stable, so equal orders keep the desk's order.
    items.sort_by_key(|c| c.item.order);
    items
}

/// The interceptors at `point` of the modules granted `broadcasts.intercept`: the first
/// [`Limit::InterceptorsPerChain`] in the desk's order, then by `order`.
pub(crate) fn interceptors(
    modules: &[Loaded],
    point: InterceptionPoint,
    problems: &mut Vec<Problem>,
) -> Vec<Stop> {
    let mut stops: Vec<(i64, Stop)> = Vec::new();
    let max = Limit::InterceptorsPerChain.max();
    for loaded in modules {
        let module = &loaded.module.id;
        let interceptors = loaded
            .module
            .contributes
            .interceptors
            .iter()
            .filter(|i| i.on == point);
        let mut interceptors = interceptors.peekable();
        if interceptors.peek().is_some()
            && !loaded.granted.contains(&Permission::BroadcastsIntercept)
        {
            let problem =
                "its interceptors do not run without the `broadcasts.intercept` permission";
            let fix = "ask for it in the module's manifest, and grant it in the desk's";
            problems.push(Problem::new(module, problem, fix));
            continue;
        }
        for interceptor in interceptors {
            let stop = Stop {
                module: module.clone(),
                interceptor: interceptor.id.clone(),
            };
            if stops.len() == max {
                let problem = format!(
                    "interceptor `{}` does not run: {max} others already see each message",
                    stop.interceptor
                );
                problems.push(Problem::new(
                    module,
                    problem,
                    "list fewer modules with interceptors",
                ));
                continue;
            }
            stops.push((interceptor.order.unwrap_or(0), stop));
        }
    }
    // Stable, so equal orders keep the desk's order.
    stops.sort_by_key(|(order, _)| *order);
    stops.into_iter().map(|(_, stop)| stop).collect()
}

/// Reports each module granted `permission` after the first, which alone uses it.
pub(crate) fn one_holder(modules: &[Loaded], permission: Permission, problems: &mut Vec<Problem>) {
    let mut holders = modules
        .iter()
        .filter(|m| m.granted.contains(&permission))
        .map(|m| &m.module.id);
    let Some(first) = holders.next() else {
        return;
    };
    for later in holders {
        let problem = format!(
            "`{first}` has `{permission}` too, and only the first module granted it uses it"
        );
        problems.push(Problem::new(
            later,
            problem,
            format!("grant `{permission}` to one module only"),
        ));
    }
}
