//! State that apps keep and share.

use qordia_core::{InstanceId, lock};
use qordia_manifest::App;
use qordia_permissions::check_state;
use qordia_types::state_event_v1::{StateEvent, StateEventType, StateScope};
use qordia_windows::WindowError;
use qordia_workspace::{Owner, StateKey};
use serde::Deserialize;
use serde_json::Value;

use super::Runtime;
use super::answers::Answer;
use super::calls::read;
use crate::error::RuntimeError;
use crate::events::Event;

#[derive(Deserialize)]
struct Named {
    scope: Option<StateScope>,
    key: String,
}

#[derive(Deserialize)]
struct NewValue {
    value: Value,
    #[serde(default)]
    sensitive: bool,
}

impl Runtime {
    /// `get_state`, for `me`, an instance of `app`.
    pub(super) fn get_state(
        &self,
        me: &InstanceId,
        app: &App,
        args: &Value,
    ) -> Result<Answer, RuntimeError> {
        let at = self.state_key(me, app, args)?;
        Ok(Answer::Value(self.documents.state(&at)?))
    }

    /// `set_state`, for `me`, an instance of `app`.
    pub(super) fn set_state(
        &self,
        me: &InstanceId,
        app: &App,
        args: &Value,
    ) -> Result<Answer, RuntimeError> {
        let at = self.state_key(me, app, args)?;
        let NewValue { value, sensitive } = read(args)?;
        let now = self.ports.clock.now();
        self.documents.set_state(&at, value, sensitive, now)?;
        self.state_changed(&at);
        Ok(Answer::Passed)
    }

    /// `delete_state`, for `me`, an instance of `app`.
    pub(super) fn delete_state(
        &self,
        me: &InstanceId,
        app: &App,
        args: &Value,
    ) -> Result<Answer, RuntimeError> {
        let at = self.state_key(me, app, args)?;
        self.documents.remove_state(&at)?;
        self.state_changed(&at);
        Ok(Answer::Passed)
    }

    /// The state that `args` names. It belongs to the user whose window `me` is, even once that user
    /// has signed out, so apps can save their work before they close.
    fn state_key(
        &self,
        me: &InstanceId,
        app: &App,
        args: &Value,
    ) -> Result<StateKey, RuntimeError> {
        let Named { scope, key } = read(args)?;
        let scope = scope.unwrap_or(StateScope::App);
        check_state(app.into(), scope)?;
        let user = lock(&self.owned).get(me).map(|owned| owned.user.clone());
        let user = user.ok_or_else(|| WindowError::UnknownInstance(me.clone()))?;
        let desk = self.manifest.platform().id.clone();
        Ok(StateKey::new(desk, user, &app.key, scope, &key)?)
    }

    /// Tells the windows that may use `at` what it has become.
    pub(super) fn state_changed(&self, at: &StateKey) {
        let (scope, name, own) = at.name();
        let may = |app: &App| match own {
            Some(own) => app.key.as_str() == own,
            None => check_state(app.into(), scope).is_ok(),
        };
        let audience = match at.owner() {
            Owner::User(user) => self.windows_of(user, may),
            Owner::Team | Owner::Machine => self.instances_of(may),
        };
        // Each event reads the value in its turn, so the last one has the value that stays.
        let _turn = lock(&self.telling);
        let value = match self.documents.state(at) {
            Ok(value) => value,
            Err(error) => return tracing::warn!(%error, "cannot read state that changed"),
        };
        let event = StateEvent {
            type_: StateEventType::StateChanged,
            scope,
            key: name.to_owned(),
            value,
        };
        self.ports.events.publish(&Event::State(event), &audience);
    }
}
