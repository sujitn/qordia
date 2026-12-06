//! Calls from pages: one decoder and one set of rules, whichever adapter carries the call.

use qordia_auth::{AccessToken, AppScopes, check_scopes};
use qordia_core::{AppId, InstanceId};
use qordia_manifest::App;
use qordia_permissions::{Command, check_command, check_window};
use qordia_types::WorkspaceInfo;
use qordia_types::session_v1::SessionState;
use qordia_types::windows_v1 as wire;
use qordia_types::{PlatformError, User, manifest_v1};
use qordia_windows::{Position, Size, Spot};
use qordia_workspace::Key;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::Value;

use super::Runtime;
use super::windows::Start;
use crate::error::{RuntimeError, to_platform_error};

/// The page that makes a call. The adapter knows which window it is in; nothing in the call says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Caller {
    /// The page of an app instance.
    App(InstanceId),
    /// The built-in launcher, until it becomes a module in M6.
    Launcher,
}

/// What a call answers with, as JSON.
#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
pub enum Answer {
    /// `null`: the runtime has passed it on. What comes of it arrives as a message or an event.
    Passed,
    /// `list_apps`.
    Apps(Vec<AppSummary>),
    /// `get_manifest`.
    Manifest(Box<manifest_v1::App>),
    /// `launch_app` and `current_window`.
    Window(wire::WindowInfo),
    /// `list_windows`.
    Windows(Vec<wire::WindowInfo>),
    /// `get_token`.
    Token(#[serde(serialize_with = "expose")] AccessToken),
    /// `get_user`.
    User(User),
    /// `get_session`.
    Session(SessionState),
    /// `get_state` and `get_saved_state`: `null` when there is none.
    Value(Option<Value>),
    /// `list_workspaces`.
    Workspaces(Vec<WorkspaceInfo>),
}

/// Writes a token, for the app that asked for it.
fn expose<S: Serializer>(token: &AccessToken, out: S) -> Result<S::Ok, S::Error> {
    out.serialize_str(token.expose())
}

/// One of the desk's apps.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSummary {
    /// Its id in the manifest.
    pub app_id: String,
    /// Its title.
    pub title: String,
}

/// Takes the answer to a call.
pub type Reply = Box<dyn FnOnce(Result<Answer, PlatformError>) + Send>;

/// The arguments of every call, except what apps keep. Each command needs some of them.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Args {
    app_id: Option<String>,
    instance_id: Option<String>,
    position: Option<wire::Position>,
    size: Option<wire::Size>,
    message: Option<String>,
    scopes: Option<Vec<String>>,
    name: Option<Key>,
}

/// The argument of `save_app_state`.
#[derive(Deserialize)]
struct Kept {
    state: Value,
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
            Err(error) => reply(Err(to_platform_error(&error))),
        }
    }

    fn run(&self, caller: &Caller, command: Command, args: &Value) -> Result<Next, RuntimeError> {
        let me = match caller {
            Caller::App(me) => Some((me, self.app_of(me)?)),
            Caller::Launcher => None,
        };
        if let Some((_, app)) = me {
            check_command(app.into(), command)?;
        }
        let all = args;
        let args: Args = read(all)?;
        match (command, me) {
            (Command::ListApps, _) => {
                let apps = self.manifest.apps().iter().map(|app| AppSummary {
                    app_id: app.id.to_string(),
                    title: app.title.clone(),
                });
                Ok(Next::Answer(Answer::Apps(apps.collect())))
            }
            (Command::LaunchApp, _) => {
                let app = AppId::parse(&need(args.app_id, "appId")?)?;
                let position = args.position.map(Position::try_from).transpose()?;
                let start = Start {
                    spot: position.map(Spot::Position),
                    size: args.size.map(Size::try_from).transpose()?,
                    state: None,
                };
                Ok(Next::Describe(self.launch(&app, start)?))
            }
            (Command::GetSession, _) => Ok(Next::Answer(Answer::Session(self.session()))),
            (Command::SignIn, _) => Ok(Next::SignIn),
            (Command::CancelSignIn, _) => {
                self.cancel_sign_in();
                Ok(Next::Answer(Answer::Passed))
            }
            (Command::SignOut, _) => {
                self.sign_out();
                Ok(Next::Answer(Answer::Passed))
            }
            (Command::GetToken, Some((_, app))) => {
                let scopes = need(args.scopes, "scopes")?;
                Ok(Next::Token(check_scopes(app, &scopes)?))
            }
            (Command::GetUser, Some((_, app))) => {
                Ok(Next::Answer(Answer::User(self.broker()?.user(app)?)))
            }
            (Command::SaveWorkspace, Some(_)) => Ok(Next::Save(need(args.name, "name")?)),
            (Command::CurrentWindow, Some((me, _))) => Ok(Next::Describe(me.clone())),
            (_, Some((me, app))) => self.run_for(me, app, command, args, all).map(Next::Answer),
            (_, None) => Err(RuntimeError::NotAnApp(command)),
        }
    }

    /// The calls only the page of an app makes: `me`, an instance of `app`.
    fn run_for(
        &self,
        me: &InstanceId,
        app: &App,
        command: Command,
        args: Args,
        all: &Value,
    ) -> Result<Answer, RuntimeError> {
        let host = &self.ports.host;
        match command {
            Command::GetManifest => return Ok(Answer::Manifest(Box::new(app.record.clone()))),
            Command::ListWindows => return Ok(Answer::Windows(self.windows_for(app)?)),
            Command::Fdc3Post => self.fdc3_post(me, &need(args.message, "message")?)?,
            Command::CloseWindow if args.instance_id.is_none() => host.close(me)?,
            Command::CloseWindow => host.close(&self.target(app, args.instance_id)?)?,
            Command::FocusWindow => host.focus(&self.target(app, args.instance_id)?)?,
            Command::MoveWindow => {
                let position = need(args.position, "position")?.try_into()?;
                host.move_to(
                    &self.target(app, args.instance_id)?,
                    Spot::Position(position),
                )?;
            }
            Command::ResizeWindow => {
                let size = need(args.size, "size")?.try_into()?;
                host.resize(&self.target(app, args.instance_id)?, size)?;
            }
            other => return self.run_kept(me, app, other, args.name, all),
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

    /// The instance `id` names, whose window `app` must be allowed to control. Nobody controls the
    /// windows of a locked desk, so no app can bring one back. No page learns an
    /// id before the native window exists, so the host has it even if it is yet to say so.
    fn target(&self, app: &App, id: Option<String>) -> Result<InstanceId, RuntimeError> {
        self.user()?;
        let id = need(id, "instanceId")?;
        let target = InstanceId::parse(&id)?;
        check_window(app.into(), &self.app_of(&target)?.id)?;
        Ok(target)
    }
}

fn need<T>(value: Option<T>, field: &str) -> Result<T, RuntimeError> {
    value.ok_or_else(|| RuntimeError::BadCall(format!("missing field `{field}`")))
}
