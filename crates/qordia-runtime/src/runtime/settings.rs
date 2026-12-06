//! The settings modules declare: the value each has for the user, the user's own values, and
//! telling a module's page when one changes.

use qordia_core::lock;
use qordia_modules::Loaded;
use qordia_permissions::Command;
use qordia_types::setting_changed_v1::{SettingChanged, SettingChangedType};
use qordia_workspace::{Owner, SettingKey};
use serde::Deserialize;
use serde_json::Value;

use super::Runtime;
use super::answers::Answer;
use super::calls::read;
use crate::error::RuntimeError;
use crate::events::Event;

impl Runtime {
    /// `get_setting` and `set_setting`, from a page of `loaded`, with `args`. A `value` of null
    /// takes the user's value back, so the desk's applies again. Setting the value the user has
    /// changes nothing, so nothing syncs and no page hears of it.
    pub(super) fn run_settings(
        &self,
        loaded: &Loaded,
        call: Command,
        args: &Value,
    ) -> Result<Answer, RuntimeError> {
        #[derive(Deserialize)]
        struct SettingCall {
            setting: String,
            /// The user's new value; none takes theirs back.
            value: Option<Value>,
        }
        let SettingCall {
            setting: name,
            value,
        } = read(args)?;
        let at = self.setting_key(loaded, &name)?;
        let id = &loaded.module.id;
        let user = self.documents.setting(&at)?;
        match call {
            Command::GetSetting => {
                let value = self.modules.setting(id, &name, user.as_ref());
                Ok(Answer::Value(value))
            }
            Command::SetSetting => {
                if let Some(value) = &value {
                    let checked = self.modules.check_setting(id, &name, value);
                    checked.map_err(RuntimeError::BadCall)?;
                }
                if user == value {
                    return Ok(Answer::Passed);
                }
                let now = self.ports.clock.now();
                self.documents.set_setting(&at, value, now)?;
                self.setting_changed(&at);
                Ok(Answer::Passed)
            }
            other => Err(RuntimeError::NotAnApp(other)),
        }
    }

    /// Tells the pages of the module whose setting `at` is what its value has become, when it is
    /// the signed-in user's.
    pub(super) fn setting_changed(&self, at: &SettingKey) {
        if !self
            .user()
            .is_ok_and(|user| *at.owner() == Owner::User(user))
        {
            return;
        }
        let (module, name) = at.name();
        let mut modules = self.modules.modules().iter();
        let Some(loaded) = modules.find(|l| l.module.id.key().as_str() == module) else {
            return;
        };
        let audience = self.module_instances(|l| l.module.id == loaded.module.id);
        // Each event reads the value in its turn, so the last one has the value that stays.
        let _turn = lock(&self.telling);
        let user = match self.documents.setting(at) {
            Ok(user) => user,
            Err(error) => return tracing::warn!(%error, "cannot read a setting that changed"),
        };
        let Some(value) = self.modules.setting(&loaded.module.id, name, user.as_ref()) else {
            return;
        };
        let event = SettingChanged {
            type_: SettingChangedType::SettingChanged,
            setting: name.to_owned(),
            value,
        };
        self.ports
            .events
            .publish(&Event::SettingChanged(event), &audience);
    }

    /// Where the signed-in user's value of the setting `name` of `loaded` is, which the module
    /// must declare.
    fn setting_key(&self, loaded: &Loaded, name: &str) -> Result<SettingKey, RuntimeError> {
        let id = &loaded.module.id;
        if !loaded.module.contributes.settings.contains_key(name) {
            let (module, setting) = (id.clone(), name.to_owned());
            return Err(RuntimeError::NoSetting { module, setting });
        }
        let desk = self.manifest.platform().id.clone();
        Ok(SettingKey::new(desk, self.user()?, id.key(), name)?)
    }
}
