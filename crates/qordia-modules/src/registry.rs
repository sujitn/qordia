//! The desk's modules once loaded: which run, what each may do, and what they contribute, merged
//! across all of them in the desk's order.

use core::fmt;
use std::collections::{BTreeMap, BTreeSet};

use qordia_core::{AppId, Limit};
use qordia_manifest::{ModuleEntry, ModuleSource, Permission};
use qordia_types::module_manifest_v1::{InterceptionPoint, NotificationAction, Setting};
use semver::Version;
use serde_json::Value;
use url::Url;

use crate::chain::Stop;
use crate::contributions::{Command, DockItem};
use crate::id::ModuleId;
use crate::module::Module;
use crate::resolve;
use crate::settings::check_value;

/// A module the desk lists, with its manifest loaded.
#[derive(Clone, Debug)]
pub struct Listed {
    /// The desk's entry for it.
    pub entry: ModuleEntry,
    /// Its manifest.
    pub module: Module,
}

/// A module the desk runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loaded {
    /// Its manifest.
    pub module: Module,
    /// The desk's entry for it.
    pub entry: ModuleEntry,
    /// What it may do: what it asks for, within the desk's ceiling.
    pub granted: BTreeSet<Permission>,
}

/// The permissions only the first module granted each uses.
const ROLES: [Permission; 2] = [Permission::IntentsResolve, Permission::NotificationsManage];

/// Something one module contributes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contributed<T> {
    /// The module.
    pub module: ModuleId,
    /// What it contributes.
    pub item: T,
}

/// Why the desk does without a module, or without one of its contributions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// The module.
    pub module: ModuleId,
    /// What is wrong.
    pub problem: String,
    /// How to fix it.
    pub fix: String,
    /// Where the desk lists the module, when it does without the module itself, not only without a
    /// contribution.
    pub left_out: Option<ModuleSource>,
}

impl Problem {
    /// A problem with one of `module`'s contributions, which the desk does without.
    pub(crate) fn new(
        module: &ModuleId,
        problem: impl Into<String>,
        fix: impl Into<String>,
    ) -> Self {
        Self {
            module: module.clone(),
            problem: problem.into(),
            fix: fix.into(),
            left_out: None,
        }
    }

    /// A problem that leaves `module`, listed at `from`, out of the desk.
    pub(crate) fn leaving_out(
        module: &ModuleId,
        from: &ModuleSource,
        problem: impl Into<String>,
        fix: impl Into<String>,
    ) -> Self {
        Self {
            left_out: Some(from.clone()),
            ..Self::new(module, problem, fix)
        }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            module,
            problem,
            fix,
            ..
        } = self;
        write!(f, "module `{module}`: {problem}\n  fix: {fix}")
    }
}

/// The desk's modules and what they contribute.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Registry {
    modules: Vec<Loaded>,
    commands: Vec<Contributed<Command>>,
    dock_items: Vec<Contributed<DockItem>>,
    /// The dock items' icons the runtime has read, as `data:` URLs, by item id.
    icons: BTreeMap<String, Url>,
    broadcast: Vec<Stop>,
}

impl Registry {
    /// The registry of `listed`, in the desk's order, for runtime version `runtime` and a desk
    /// whose apps are `apps`, with every problem found. A module is refused when its `engine`
    /// leaves out the runtime, or when its id, or its key, is taken by an earlier module or an
    /// app. A contribution that clashes with an earlier one is dropped, and so is a dock item
    /// whose command no module contributes, or an interceptor past a full chain.
    #[must_use]
    pub fn build(listed: Vec<Listed>, apps: &[AppId], runtime: &Version) -> (Self, Vec<Problem>) {
        debug_assert!(listed.len() <= Limit::Modules.max());
        let mut problems = Vec::new();
        let modules = resolve::accept(listed, apps, runtime, &mut problems);
        let commands = resolve::commands(&modules, &mut problems);
        let dock_items = resolve::dock_items(&modules, &commands, &mut problems);
        let point = InterceptionPoint::Fdc3Broadcast;
        let broadcast = resolve::interceptors(&modules, point, &mut problems);
        for role in ROLES {
            resolve::one_holder(&modules, role, &mut problems);
        }
        let registry = Self {
            modules,
            commands,
            dock_items,
            icons: BTreeMap::new(),
            broadcast,
        };
        (registry, problems)
    }

    /// The modules the desk runs, in its order.
    #[must_use]
    pub fn modules(&self) -> &[Loaded] {
        &self.modules
    }

    /// The module with this id.
    #[must_use]
    pub fn module(&self, id: &ModuleId) -> Option<&Loaded> {
        self.modules.iter().find(|m| m.module.id == *id)
    }

    /// Every module's commands, in the desk's order, each with the key that runs it.
    #[must_use]
    pub fn commands(&self) -> &[Contributed<Command>] {
        &self.commands
    }

    /// The command with this id.
    #[must_use]
    pub fn command(&self, id: &str) -> Option<&Contributed<Command>> {
        self.commands.iter().find(|c| c.item.id == id)
    }

    /// The dock items whose command a module contributes, by `order`, then in the desk's order.
    #[must_use]
    pub fn dock_items(&self) -> &[Contributed<DockItem>] {
        &self.dock_items
    }

    /// The icon of the dock item `id`, once the runtime has read it into a `data:` URL.
    #[must_use]
    pub fn icon(&self, id: &str) -> Option<&Url> {
        self.icons.get(id)
    }

    /// Keeps the dock items' icons the runtime has read, as `data:` URLs, by item id. Only the
    /// icons of the registry's dock items are kept.
    pub fn set_icons(&mut self, mut icons: BTreeMap<String, Url>) {
        icons.retain(|id, _| self.dock_items.iter().any(|d| d.item.id == *id));
        self.icons = icons;
    }

    /// The notification actions for a context of type `context_type`, in the desk's order.
    pub fn notification_actions<'a>(
        &'a self,
        context_type: &'a str,
    ) -> impl Iterator<Item = (&'a ModuleId, &'a NotificationAction)> + 'a {
        self.modules.iter().flat_map(move |loaded| {
            let actions = loaded.module.contributes.notification_actions.iter();
            let matching = actions.filter(move |a| a.contexts.iter().any(|c| c == context_type));
            matching.map(move |action| (&loaded.module.id, action))
        })
    }

    /// The interceptors at `point`, in the order they run, at most
    /// [`Limit::InterceptorsPerChain`].
    #[must_use]
    pub fn interceptors(&self, point: InterceptionPoint) -> &[Stop] {
        match point {
            InterceptionPoint::Fdc3Broadcast => &self.broadcast,
        }
    }

    /// The module that asks the user which app should handle an intent: the first granted
    /// `intents.resolve`.
    #[must_use]
    pub fn resolver(&self) -> Option<&ModuleId> {
        self.first_granted(Permission::IntentsResolve)
    }

    /// The module that receives every notification: the first granted `notifications.manage`.
    #[must_use]
    pub fn notification_center(&self) -> Option<&ModuleId> {
        self.first_granted(Permission::NotificationsManage)
    }

    /// The module that alone uses `permission`, when it is a role, such as `intents.resolve`,
    /// and a module has it.
    #[must_use]
    pub fn holder(&self, permission: Permission) -> Option<&ModuleId> {
        ROLES
            .contains(&permission)
            .then(|| self.first_granted(permission))
            .flatten()
    }

    fn first_granted(&self, permission: Permission) -> Option<&ModuleId> {
        let holder = self
            .modules
            .iter()
            .find(|m| m.granted.contains(&permission));
        holder.map(|m| &m.module.id)
    }

    /// The value of a module's setting: the user's value when it is one the setting allows,
    /// else the desk's when it is, else the default. `None` when the module declares no such
    /// setting.
    #[must_use]
    pub fn setting(&self, module: &ModuleId, name: &str, user: Option<&Value>) -> Option<Value> {
        let (loaded, setting) = self.declared(module, name)?;
        let allowed = |value: &&Value| check_value(setting, value).is_ok();
        let desk = || loaded.entry.settings.get(name).filter(allowed);
        let value = user
            .filter(allowed)
            .or_else(desk)
            .unwrap_or(&setting.default);
        Some(value.clone())
    }

    /// Checks a value a user gives a module's setting.
    ///
    /// # Errors
    ///
    /// Why the setting does not allow it, for people.
    pub fn check_setting(
        &self,
        module: &ModuleId,
        name: &str,
        value: &Value,
    ) -> Result<(), String> {
        let (_, setting) = self
            .declared(module, name)
            .ok_or_else(|| format!("module `{module}` has no setting `{name}`"))?;
        check_value(setting, value)
    }

    /// The module, and its setting `name`, when it declares one.
    fn declared(&self, module: &ModuleId, name: &str) -> Option<(&Loaded, &Setting)> {
        let loaded = self.module(module)?;
        let setting = loaded.module.contributes.settings.get(name)?;
        Some((loaded, setting))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_icons_of_its_dock_items_are_kept() {
        let item = DockItem {
            id: "acme.audit.dock".to_owned(),
            title: "Audit".to_owned(),
            icon: None,
            command: "acme.audit.show".to_owned(),
            order: 0,
        };
        let module = ModuleId::parse("acme.audit").unwrap();
        let dock_items = vec![Contributed { module, item }];
        let mut registry = Registry {
            dock_items,
            ..Registry::default()
        };
        let data = Url::parse("data:image/svg+xml;base64,PHN2Zy8+").unwrap();
        let read = ["acme.audit.dock", "acme.audit.lost"].map(|id| (id.to_owned(), data.clone()));
        registry.set_icons(read.into());
        assert_eq!(registry.icon("acme.audit.dock"), Some(&data));
        assert_eq!(registry.icon("acme.audit.lost"), None);
    }
}
