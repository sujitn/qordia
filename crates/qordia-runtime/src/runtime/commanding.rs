//! The commands and dock items that modules contribute: listing them, the page of its module that
//! handles each command, and running one.

use std::collections::BTreeMap;
use std::sync::MutexGuard;

use qordia_core::{InstanceId, lock};
use qordia_modules::Contributed;
use qordia_permissions::{Command, Principal};
use qordia_types::command_run_v1::{CommandRun, CommandRunType};
use qordia_types::{CommandInfo, DockItemInfo};

use super::Runtime;
use super::answers::Answer;
use super::calls::need;
use crate::error::RuntimeError;
use crate::events::Event;

/// The page that handles each command, by the command's id. Only contributed ids are keys.
pub(super) type Handling = BTreeMap<String, InstanceId>;

impl Runtime {
    /// The calls about commands and dock items, from the page `me` of `who`. `command` names
    /// the command run or handled, and `listening` says whether `me` handles it from now on.
    pub(super) fn run_commands(
        &self,
        me: &InstanceId,
        who: Principal<'_>,
        call: Command,
        command: Option<String>,
        listening: Option<bool>,
    ) -> Result<Answer, RuntimeError> {
        let named = || need(command, "command");
        match (call, who) {
            (Command::ListCommands, _) => return Ok(Answer::Commands(self.commands())),
            (Command::ListDockItems, _) => return Ok(Answer::DockItems(self.dock_items())),
            (Command::RunCommand, _) => self.run_command(&named()?)?,
            (Command::ListenCommand, Principal::Module(loaded)) => {
                let listening = need(listening, "listening")?;
                let id = named()?;
                let command = self.command(&id)?;
                if command.module != loaded.module.id {
                    let owner = command.module.clone();
                    return Err(RuntimeError::NotOwnCommand { command: id, owner });
                }
                self.handle_command(me, id, listening);
            }
            (other, _) => return Err(RuntimeError::NotAnApp(other)),
        }
        Ok(Answer::Passed)
    }

    /// The user runs the command `id` from the desk itself, such as from its tray menu. While
    /// nobody may use the desk, the sign-in page shows instead.
    pub fn run_for_user(&self, id: &str) {
        self.for_user(Some(id));
    }

    /// Shows the desk's home, as for a click on the tray icon or a second start of the desk: the
    /// sign-in page while nobody may use the desk, otherwise the first command of the tray menu,
    /// such as the launcher's.
    pub fn show_home(&self) {
        self.for_user(self.tray().next().map(|c| c.item.id.as_str()));
    }

    /// Runs the command `id` for the user, and tells them if it does not run.
    fn for_user(&self, id: Option<&str>) {
        if self.user().is_err() {
            return self.ports.host.raise_sign_in();
        }
        let Some(id) = id else {
            return;
        };
        if let Err(error) = self.run_command(id) {
            tracing::warn!(%error, command = id, "the user's command did not run");
            let title = self.command(id).map_or(id, |command| &command.item.title);
            let body = format!("It did not run: {error}");
            self.ports.notifier.notify(title, &body);
        }
    }

    /// The commands the desk's tray menu lists, in the desk's order.
    #[must_use]
    pub fn tray_commands(&self) -> Vec<CommandInfo> {
        self.tray().map(info).collect()
    }

    fn tray(&self) -> impl Iterator<Item = &Contributed<qordia_modules::Command>> {
        self.modules.commands().iter().filter(|c| c.item.tray)
    }

    /// Runs the command `id`: tells the page of its module that handles it. Nothing runs while
    /// nobody may use the desk.
    fn run_command(&self, id: &str) -> Result<(), RuntimeError> {
        self.user()?;
        let command = self.command(id)?;
        let Some(page) = self.handling().get(id).cloned() else {
            return Err(RuntimeError::NotHandled {
                module: command.module.clone(),
                command: id.to_owned(),
            });
        };
        let event = Event::CommandRun(CommandRun {
            type_: CommandRunType::CommandRun,
            command: id.to_owned(),
        });
        self.ports
            .events
            .publish(&event, core::slice::from_ref(&page));
        Ok(())
    }

    /// The page `instance` has gone, so it handles no command.
    pub(super) fn commands_left(&self, instance: &InstanceId) {
        self.handling().retain(|_, page| page != instance);
    }

    /// Every module's commands, in the desk's order.
    fn commands(&self) -> Vec<CommandInfo> {
        self.modules.commands().iter().map(info).collect()
    }

    /// The dock items, in the order a dock shows them, each with the icon the desk read, if any.
    fn dock_items(&self) -> Vec<DockItemInfo> {
        let items = self.modules.dock_items().iter();
        let info = items.map(|Contributed { module, item }| DockItemInfo {
            id: item.id.clone(),
            title: item.title.clone(),
            icon: self.modules.icon(&item.id).map(ToString::to_string),
            command: item.command.clone(),
            module: module.to_string(),
        });
        info.collect()
    }

    fn command(&self, id: &str) -> Result<&Contributed<qordia_modules::Command>, RuntimeError> {
        let command = self.modules.command(id);
        command.ok_or_else(|| RuntimeError::NoCommand(id.to_owned()))
    }

    /// The page `me` starts or stops handling the command `id`, which is its module's.
    fn handle_command(&self, me: &InstanceId, id: String, listening: bool) {
        let mut handling = self.handling();
        if listening {
            handling.insert(id, me.clone());
        } else if handling.get(&id) == Some(me) {
            handling.remove(&id);
        }
    }

    fn handling(&self) -> MutexGuard<'_, Handling> {
        lock(&self.handling)
    }
}

/// What pages are told of `command`.
fn info(command: &Contributed<qordia_modules::Command>) -> CommandInfo {
    let Contributed { module, item } = command;
    CommandInfo {
        id: item.id.clone(),
        title: item.title.clone(),
        hotkey: item.hotkey.as_ref().map(ToString::to_string),
        module: module.to_string(),
    }
}
