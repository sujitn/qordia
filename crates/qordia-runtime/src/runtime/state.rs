//! State that apps keep and share.

use qordia_core::{InstanceId, lock};
use qordia_manifest::App;
use qordia_permissions::check_state;
use qordia_types::state_event_v1::{StateEvent, StateEventType, StateScope};
use qordia_windows::WindowError;
use qordia_workspace::{StateKey, UserKey};
use serde::Deserialize;
use serde_json::Value;

use super::Runtime;
use super::calls::{Answer, read};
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

/// The state that a call is about.
struct Subject {
    user: UserKey,
    scope: StateScope,
    name: String,
    key: StateKey,
}

impl Runtime {
    /// `get_state`, for `me`, an instance of `app`.
    pub(super) fn get_state(
        &self,
        me: &InstanceId,
        app: &App,
        args: &Value,
    ) -> Result<Answer, RuntimeError> {
        let subject = self.subject(me, app, args)?;
        Ok(Answer::Value(self.documents.state(&subject.key)?))
    }

    /// `set_state`, for `me`, an instance of `app`.
    pub(super) fn set_state(
        &self,
        me: &InstanceId,
        app: &App,
        args: &Value,
    ) -> Result<Answer, RuntimeError> {
        let subject = self.subject(me, app, args)?;
        let NewValue { value, sensitive } = read(args)?;
        let now = self.ports.clock.now();
        let documents = &self.documents;
        documents.set_state(&subject.key, value.clone(), sensitive, now)?;
        self.state_changed(app, subject, Some(value));
        Ok(Answer::Passed)
    }

    /// `delete_state`, for `me`, an instance of `app`.
    pub(super) fn delete_state(
        &self,
        me: &InstanceId,
        app: &App,
        args: &Value,
    ) -> Result<Answer, RuntimeError> {
        let subject = self.subject(me, app, args)?;
        self.documents.remove_state(&subject.key)?;
        self.state_changed(app, subject, None);
        Ok(Answer::Passed)
    }

    /// What `args` names. It belongs to the user whose window `me` is, even once that user has
    /// signed out, so apps can save their work before they close.
    fn subject(&self, me: &InstanceId, app: &App, args: &Value) -> Result<Subject, RuntimeError> {
        let Named { scope, key: name } = read(args)?;
        let scope = scope.unwrap_or(StateScope::App);
        check_state(app, scope)?;
        let user = lock(&self.users).get(me).cloned();
        let user = user.ok_or_else(|| WindowError::UnknownInstance(me.clone()))?;
        let desk = self.manifest.platform().id.clone();
        let key = StateKey::new(desk, user.clone(), &app.key, scope, &name)?;
        Ok(Subject {
            user,
            scope,
            name,
            key,
        })
    }

    /// Tells the user's windows that may use `subject`, which is `app`'s if it is no shared state.
    fn state_changed(&self, app: &App, subject: Subject, value: Option<Value>) {
        let Subject {
            user, scope, name, ..
        } = subject;
        let mut audience = self.instances_of(|other| match scope {
            StateScope::App => other.id == app.id,
            _ => check_state(other, scope).is_ok(),
        });
        let users = lock(&self.users);
        audience.retain(|instance| users.get(instance) == Some(&user));
        drop(users);
        let event = StateEvent {
            type_: StateEventType::StateChanged,
            scope,
            key: name,
            value,
        };
        self.ports.events.publish(&Event::State(event), &audience);
    }
}
