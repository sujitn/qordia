//! Calls from pages: one decoder and one set of rules, whichever adapter carries the call.

use qordia_auth::{AppScopes, check_scopes};
use qordia_core::{AppId, InstanceId};
use qordia_manifest::App;
use qordia_permissions::{
    Command, Denied, Principal, check_command, check_sign_in, check_window, listed_permission,
};
use qordia_types::fdc3::AppIntent;
use qordia_types::notification_created_v1::Notification;
use qordia_types::windows_v1 as wire;
use qordia_types::{ModuleInfo, NotificationRequest};
use qordia_windows::{Kind, Position, Size, Spot, WindowError};
use qordia_workspace::Key;
use serde::Deserialize;
use serde_json::{Map, Value};

use super::Runtime;
use super::answers::{Answer, Reply};
use super::windows::Start;
use crate::error::{RuntimeError, to_platform_error};

/// The page that makes a call. The adapter knows which window it is in; nothing in the call says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Caller {
    /// The page of an app instance.
    App(InstanceId),
    /// The page of a module.
    Module(InstanceId),
    /// The runtime's own sign-in page, which only signs the user in or out.
    SignIn,
}

/// The arguments of every call, except what apps keep. Each command needs some of them.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Args {
    app_id: Option<String>,
    instance_id: Option<String>,
    channel_id: Option<String>,
    position: Option<wire::Position>,
    size: Option<wire::Size>,
    message: Option<String>,
    scopes: Option<Vec<String>>,
    name: Option<Key>,
    shown: Option<bool>,
    focus: Option<bool>,
    app_intents: Option<Vec<AppIntent>>,
    context: Option<Map<String, Value>>,
    listening: Option<bool>,
    notification: Option<NotificationRequest>,
    command: Option<String>,
    id: Option<u64>,
    index: Option<usize>,
}

/// The argument of `save_app_state`.
#[derive(Deserialize)]
struct Kept {
    state: Value,
}

/// The argument of `show_on_system`: the notification to show, in the shape the center is given.
#[derive(Deserialize)]
struct Created {
    created: Notification,
}

/// Reads what a call has in `args`.
pub(super) fn read<'a, T: Deserialize<'a>>(args: &'a Value) -> Result<T, RuntimeError> {
    T::deserialize(args).map_err(|error| RuntimeError::BadCall(error.to_string()))
}

/// What is left of a call once it has run.
enum Next {
    Answer(Answer),
    /// Answer with this instance's window, once it is open.
    Describe(InstanceId),
    /// Answer with an access token, once the provider gives one.
    Token(AppScopes),
    /// Answer once the user has signed in.
    SignIn,
    /// Answer once the desk is saved as this workspace.
    Save(Key),
    /// Answer once the user has picked from these options for a raise by this instance, with
    /// this context.
    Choose(InstanceId, Vec<AppIntent>, Map<String, Value>),
}

impl Runtime {
    /// Runs `command` with `args` for `caller`, and gives `reply` the answer: at once, or when
    /// the window it describes has opened.
    pub fn call(&self, caller: &Caller, command: Command, args: &Value, reply: Reply) {
        match self.run(caller, command, args) {
            Ok(Next::Answer(answer)) => reply(Ok(answer)),
            Ok(Next::Describe(instance)) => self.describe(instance, reply),
            Ok(Next::Token(scopes)) => {
                self.get_token(scopes, reply);
            }
            Ok(Next::SignIn) => self.sign_in(reply),
            Ok(Next::Save(name)) => self.save_workspace(name, reply),
            Ok(Next::Choose(me, options, context)) => self.choose(&me, &options, context, reply),
            Err(error) => reply(Err(to_platform_error(&error))),
        }
    }

    fn run(&self, caller: &Caller, command: Command, args: &Value) -> Result<Next, RuntimeError> {
        let (me, who) = match caller {
            Caller::App(me) => (me, self.app_of(me)?.into()),
            Caller::Module(me) => {
                let loaded = self.module_of(me);
                let loaded = loaded.ok_or_else(|| WindowError::UnknownInstance(me.clone()))?;
                (me, Principal::Module(loaded))
            }
            Caller::SignIn => return self.run_session(command),
        };
        check_command(who, command)?;
        self.check_role(who, command)?;
        let all = args;
        let args: Args = read(all)?;
        match command {
            Command::ListApps => {
                let apps = self.manifest.apps().iter().map(qordia_fdc3::app_metadata);
                Ok(Next::Answer(Answer::Apps(apps.collect())))
            }
            Command::LaunchApp => {
                let app = AppId::parse(&need(args.app_id, "appId")?)?;
                let position = args.position.map(Position::try_from).transpose()?;
                let start = Start {
                    spot: position.map(Spot::Position),
                    size: args.size.map(Size::try_from).transpose()?,
                    state: None,
                };
                Ok(Next::Describe(self.launch(&app, start)?))
            }
            // The other session calls are for the sign-in page only.
            Command::SignOut => self.run_session(command),
            command => self.run_as(me, who, command, args, all),
        }
    }

    /// The calls about the user's session, the only ones the sign-in page may make.
    fn run_session(&self, command: Command) -> Result<Next, RuntimeError> {
        check_sign_in(command)?;
        match command {
            Command::GetSession => Ok(Next::Answer(Answer::Session(self.session()))),
            Command::SignIn => Ok(Next::SignIn),
            Command::CancelSignIn => {
                self.cancel_sign_in();
                Ok(Next::Answer(Answer::Passed))
            }
            Command::SignOut => {
                self.sign_out();
                Ok(Next::Answer(Answer::Passed))
            }
            command => Err(Denied::NotForSignIn(command).into()),
        }
    }

    /// The calls that only the page of an app or a module makes.
    fn run_as(
        &self,
        me: &InstanceId,
        who: Principal<'_>,
        command: Command,
        args: Args,
        all: &Value,
    ) -> Result<Next, RuntimeError> {
        match (command, who) {
            (Command::GetToken, Principal::App(app)) => {
                let scopes = need(args.scopes, "scopes")?;
                Ok(Next::Token(check_scopes(app, &scopes)?))
            }
            (Command::GetUser, Principal::App(app)) => {
                Ok(Next::Answer(Answer::User(self.broker()?.user(app)?)))
            }
            (Command::GetManifest, Principal::App(app)) => {
                Ok(Next::Answer(Answer::Manifest(Box::new(app.record.clone()))))
            }
            (Command::SaveWorkspace, _) => Ok(Next::Save(need(args.name, "name")?)),
            (Command::CurrentWindow, Principal::App(_)) => Ok(Next::Describe(me.clone())),
            (Command::CurrentModule, Principal::Module(loaded)) => {
                let module = &loaded.module;
                Ok(Next::Answer(Answer::Module(Some(ModuleInfo {
                    id: module.id.to_string(),
                    version: module.version.to_string(),
                    title: module.title.clone(),
                }))))
            }
            (Command::CurrentModule, Principal::App(_)) => Ok(Next::Answer(Answer::Module(None))),
            // A module's window hides rather than closes, so its module goes on.
            (Command::CloseWindow, Principal::Module(_)) if args.instance_id.is_none() => {
                self.show_window(me, false, false)?;
                Ok(Next::Answer(Answer::Passed))
            }
            (Command::ShowWindow, Principal::Module(_)) => {
                let (shown, focus) = (need(args.shown, "shown")?, args.focus.unwrap_or(false));
                self.show_window(me, shown, focus)?;
                Ok(Next::Answer(Answer::Passed))
            }
            (Command::Fdc3ChooseIntent | Command::ListenChoices | Command::AnswerChoice, _) => {
                self.run_choices(me, who, command, args)
            }
            (
                Command::CreateNotification | Command::ListenNotifications | Command::ShowOnSystem,
                _,
            ) => self.run_notifications(me, who, command, args, all),
            (
                Command::ListCommands
                | Command::ListenCommand
                | Command::RunCommand
                | Command::ListDockItems,
                _,
            ) => self
                .run_commands(me, who, command, args.command, args.listening)
                .map(Next::Answer),
            (Command::GetSetting | Command::SetSetting, Principal::Module(loaded)) => {
                self.run_settings(loaded, command, all).map(Next::Answer)
            }
            _ => self.run_for(me, who, command, args, all).map(Next::Answer),
        }
    }

    /// The calls about the user's intent choices: raising one, and asking the user as the desk's
    /// resolver module.
    fn run_choices(
        &self,
        me: &InstanceId,
        who: Principal<'_>,
        command: Command,
        args: Args,
    ) -> Result<Next, RuntimeError> {
        match (command, who) {
            (Command::Fdc3ChooseIntent, _) => {
                let options = need(args.app_intents, "appIntents")?;
                let context = args.context.unwrap_or_default();
                return Ok(Next::Choose(me.clone(), options, context));
            }
            (Command::ListenChoices, Principal::Module(_)) => {
                self.listen_choices(me, need(args.listening, "listening")?);
            }
            (Command::AnswerChoice, Principal::Module(_)) => {
                self.answer_choice(me, need(args.id, "id")?, args.index);
            }
            (other, _) => return Err(RuntimeError::NotAnApp(other)),
        }
        Ok(Next::Answer(Answer::Passed))
    }

    /// The calls about notifications: creating one, and hearing of them as the desk's
    /// notification center.
    fn run_notifications(
        &self,
        me: &InstanceId,
        who: Principal<'_>,
        command: Command,
        args: Args,
        all: &Value,
    ) -> Result<Next, RuntimeError> {
        match (command, who) {
            (Command::CreateNotification, _) => {
                let id = self.notify(who, need(args.notification, "notification")?)?;
                return Ok(Next::Answer(Answer::Notification(id)));
            }
            (Command::ShowOnSystem, Principal::Module(_)) => {
                let shown = self.show_created(&read::<Created>(all)?.created)?;
                return Ok(Next::Answer(Answer::Shown(shown)));
            }
            (Command::ListenNotifications, Principal::Module(_)) => {
                self.listen_notifications(me, need(args.listening, "listening")?);
            }
            (other, _) => return Err(RuntimeError::NotAnApp(other)),
        }
        Ok(Next::Answer(Answer::Passed))
    }

    /// The calls of `me`, a window of `who`, about app windows, FDC3, workspaces and what apps
    /// keep.
    fn run_for(
        &self,
        me: &InstanceId,
        who: Principal<'_>,
        command: Command,
        args: Args,
        all: &Value,
    ) -> Result<Answer, RuntimeError> {
        let host = &self.ports.host;
        match command {
            Command::ListWindows => return Ok(Answer::Windows(self.windows_for(who)?)),
            Command::ListMonitors => return Ok(Answer::Monitors(self.monitors_seen_by(me))),
            Command::Fdc3Post => self.fdc3_post(me, &need(args.message, "message")?)?,
            Command::CloseWindow if args.instance_id.is_none() => host.close(me)?,
            Command::CloseWindow => host.close(&self.target(me, who, args.instance_id)?)?,
            Command::FocusWindow => host.focus(&self.target(me, who, args.instance_id)?)?,
            Command::JoinChannel => {
                let target = InstanceId::parse(&need(args.instance_id, "instanceId")?)?;
                self.join_channel(&target, args.channel_id.as_deref())?;
            }
            Command::MoveWindow => {
                let position = need(args.position, "position")?.try_into()?;
                host.move_to(
                    &self.target(me, who, args.instance_id)?,
                    Spot::Position(position),
                )?;
            }
            Command::ResizeWindow => {
                let target = self.target(me, who, args.instance_id)?;
                let kind = match self.module_of(&target) {
                    Some(_) => Kind::Module,
                    None => Kind::App,
                };
                let size = need(args.size, "size")?;
                host.resize(&target, Size::of(kind, size.width, size.height)?)?;
            }
            other => {
                return match who {
                    Principal::App(app) => self.run_kept(me, app, other, args.name, all),
                    Principal::Module(_) => self.run_workspaces(other, args.name),
                };
            }
        }
        Ok(Answer::Passed)
    }

    /// The calls of `me` about what apps keep.
    fn run_kept(
        &self,
        me: &InstanceId,
        app: &App,
        command: Command,
        name: Option<Key>,
        args: &Value,
    ) -> Result<Answer, RuntimeError> {
        match command {
            Command::GetState => self.get_state(me, app, args),
            Command::SetState => self.set_state(me, app, args),
            Command::DeleteState => self.delete_state(me, app, args),
            Command::SaveAppState => self.save_app_state(me, read::<Kept>(args)?.state),
            Command::GetSavedState => Ok(self.saved_state(me)),
            other => self.run_workspaces(other, name),
        }
    }

    /// The calls about workspaces, most of them about `name`.
    fn run_workspaces(&self, command: Command, name: Option<Key>) -> Result<Answer, RuntimeError> {
        match command {
            Command::ListWorkspaces => {
                return Ok(Answer::Workspaces(self.layouts(self.user()?).list()?));
            }
            Command::RestoreWorkspace => self.restore_workspace(&need(name, "name")?)?,
            Command::DeleteWorkspace => self.layouts(self.user()?).remove(&need(name, "name")?)?,
            Command::SetDefaultWorkspace => self.set_default_workspace(name.as_ref())?,
            other => {
                let why = format!("`{}` is not a call", other.name());
                return Err(RuntimeError::BadCall(why));
            }
        }
        Ok(Answer::Passed)
    }

    /// Whether `who` may use the permission `command` needs, when only one module uses it: the
    /// first module granted it.
    fn check_role(&self, who: Principal<'_>, command: Command) -> Result<(), RuntimeError> {
        let (Principal::Module(loaded), Some(permission)) = (who, listed_permission(command))
        else {
            return Ok(());
        };
        match self.modules.holder(permission) {
            Some(holder) if *holder != loaded.module.id => Err(RuntimeError::NotTheHolder {
                holder: holder.clone(),
                permission,
            }),
            _ => Ok(()),
        }
    }

    /// The app instance `id` names, whose window `who` must be allowed to control, or with no
    /// `id` a module's own window, `me`. Nobody controls the windows of a locked desk, so no app
    /// can bring one back. No page learns an id before the native window exists, so the host has
    /// it even if it is yet to say so.
    fn target(
        &self,
        me: &InstanceId,
        who: Principal<'_>,
        id: Option<String>,
    ) -> Result<InstanceId, RuntimeError> {
        self.user()?;
        if let (Principal::Module(_), None) = (who, &id) {
            return Ok(me.clone());
        }
        let id = need(id, "instanceId")?;
        let target = InstanceId::parse(&id)?;
        check_window(who, &self.app_of(&target)?.id)?;
        Ok(target)
    }
}

pub(super) fn need<T>(value: Option<T>, field: &str) -> Result<T, RuntimeError> {
    value.ok_or_else(|| RuntimeError::BadCall(format!("missing field `{field}`")))
}
