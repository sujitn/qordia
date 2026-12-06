//! The user's choices of the app or window to handle a raised intent. The first module granted
//! `intents.resolve` asks the user, once its page listens. Each app or module window waits for
//! at most one choice: a newer raise from it, or its page going, cancels the older one.

use std::collections::BTreeMap;
use std::sync::MutexGuard;

use core::num::NonZeroU64;
use core::time::Duration;
use qordia_core::{InstanceId, Limit, Timestamp, lock};
use qordia_permissions::Principal;
use qordia_types::choice_cancelled_v1::{ChoiceCancelled, ChoiceCancelledType};
use qordia_types::choice_requested_v1::{
    Choice, ChoiceApp, ChoiceRequested, ChoiceRequestedType, ChoiceWindow,
};
use qordia_types::fdc3::{AppIdentifier, AppIntent};
use serde::Serialize;
use serde_json::{Map, Value};

use super::Runtime;
use super::calls::{Answer, Reply};
use super::choices::IntentChoice;
use crate::error::{RuntimeError, to_platform_error};
use crate::events::Event;

/// How long a choice waits for the resolver's page to listen, as the desk starts or someone
/// signs in, before it is cancelled.
const LISTEN_WAIT: Duration = Duration::from_secs(10);

/// The user's pick, as FDC3's `IntentResolutionChoice`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Chosen {
    /// The intent to raise.
    pub intent: String,
    /// The app, or its instance, to raise it at.
    pub app_id: AppIdentifier,
}

impl From<&Choice> for Chosen {
    fn from(choice: &Choice) -> Self {
        Self {
            intent: choice.intent.clone(),
            app_id: AppIdentifier {
                app_id: choice.app.app_id.clone(),
                desktop_agent: None,
                instance_id: choice.window.as_ref().map(|w| w.instance_id.clone()),
            },
        }
    }
}

/// The choices waiting for the user, and the resolver's page that asks for them. While a page
/// listens, it has been asked every choice waiting; until one does, none has been asked.
#[derive(Default)]
pub(super) struct Choosing {
    /// The number of the last choice begun.
    begun: u64,
    /// The resolver's page, once it listens.
    listener: Option<InstanceId>,
    /// The choices waiting, by the window that raised the intent.
    pending: BTreeMap<InstanceId, Pending>,
}

struct Pending {
    request: ChoiceRequested,
    reply: Reply,
    /// When the intent was raised.
    since: Timestamp,
}

impl Choosing {
    /// Takes every choice waiting if the page `me` listens, as it was asked them all; with
    /// `stop`, it no longer listens.
    fn asked_by(&mut self, me: &InstanceId, stop: bool) -> Vec<Pending> {
        if self.listener.as_ref() != Some(me) {
            return Vec::new();
        }
        if stop {
            self.listener = None;
        }
        core::mem::take(&mut self.pending).into_values().collect()
    }
}

impl Runtime {
    /// `fdc3_choose_intent`: asks the user which of `options`, the ones the desktop agent left to
    /// them for a raise by `me`, should handle it. `reply` gets the pick, or `null` when the
    /// user cancels or nobody can ask them.
    pub(super) fn choose(
        &self,
        me: &InstanceId,
        options: &[AppIntent],
        context: Map<String, Value>,
        reply: Reply,
    ) {
        if self.modules.resolver().is_none() {
            tracing::warn!("no module answers intent choices, so the choice is cancelled");
            return reply(Ok(Answer::Choice(None)));
        }
        let choices = self.intent_choices(options);
        if choices.is_empty() {
            return reply(Ok(Answer::Choice(None)));
        }
        let mut request = match self.choice_request(me, &choices, context) {
            Ok(request) => request,
            Err(error) => return reply(Err(to_platform_error(&error))),
        };
        let since = self.ports.clock.now();
        let mut choosing = self.choosing();
        choosing.begun = choosing.begun.wrapping_add(1);
        request.id = choosing.begun;
        let listener = choosing.listener.clone();
        let asked = listener.clone().map(|listener| (listener, request.clone()));
        let pending = Pending {
            request,
            reply,
            since,
        };
        let replaced = choosing.pending.insert(me.clone(), pending);
        debug_assert!(choosing.pending.len() <= Limit::Windows.max() + Limit::Modules.max());
        drop(choosing);
        if let Some(replaced) = replaced {
            self.cancel(replaced, listener.as_ref());
        }
        if let Some((listener, request)) = asked {
            let event = Event::ChoiceRequested(request);
            self.ports.events.publish(&event, &[listener]);
        }
    }

    /// `listen_choices`: the resolver's page `me` starts or stops asking the user. Once it
    /// starts, it is asked every choice waiting; once it stops, those are cancelled.
    pub(super) fn listen_choices(&self, me: &InstanceId, listening: bool) {
        let mut choosing = self.choosing();
        if !listening {
            let asked = choosing.asked_by(me, true);
            drop(choosing);
            for pending in asked {
                self.cancel(pending, Some(me));
            }
            return;
        }
        if choosing.listener.replace(me.clone()).as_ref() == Some(me) {
            return;
        }
        let waiting = choosing.pending.values().map(|p| p.request.clone());
        let waiting: Vec<ChoiceRequested> = waiting.collect();
        drop(choosing);
        for request in waiting {
            let event = Event::ChoiceRequested(request);
            self.ports.events.publish(&event, core::slice::from_ref(me));
        }
    }

    /// `answer_choice`: the resolver's page `me` gives the user's answer to choice `id`: the
    /// index of their pick among its choices, or `None` when they cancelled. An answer to a
    /// choice no longer waiting, or from a page that does not listen, is dropped.
    pub(super) fn answer_choice(&self, me: &InstanceId, id: u64, index: Option<usize>) {
        let mut choosing = self.choosing();
        if choosing.listener.as_ref() != Some(me) {
            return;
        }
        let answered = choosing
            .pending
            .extract_if(.., |_, p| p.request.id == id)
            .next();
        drop(choosing);
        let Some((_, pending)) = answered else {
            return;
        };
        let picked = index.and_then(|index| pending.request.choices.get(index));
        tracing::info!(id, ?index, "the user answered an intent choice");
        (pending.reply)(Ok(Answer::Choice(picked.map(Chosen::from))));
    }

    /// The page of `instance` has gone: it loads another page, or its window closed. The choice
    /// it waits for is cancelled, and if it asked the user, so is every choice it was asked.
    pub fn page_left(&self, instance: &InstanceId) {
        let mut choosing = self.choosing();
        let own = choosing.pending.remove(instance);
        let asked = choosing.asked_by(instance, true);
        let listener = choosing.listener.clone();
        drop(choosing);
        if let Some(own) = own {
            self.cancel(own, listener.as_ref());
        }
        for pending in asked {
            self.cancel(pending, None);
        }
    }

    /// The user closed the window of `instance`. If it asks the user, each choice it was asked
    /// is cancelled, as if the user had cancelled it.
    pub(super) fn choices_closed(&self, instance: &InstanceId) {
        let asked = self.choosing().asked_by(instance, false);
        for pending in asked {
            self.cancel(pending, Some(instance));
        }
    }

    /// Cancels the choices that have waited [`LISTEN_WAIT`] for the resolver's page to listen.
    pub(super) fn choices_tick(&self) {
        let now = self.ports.clock.now();
        let mut choosing = self.choosing();
        if choosing.listener.is_some() {
            return;
        }
        let late = |_: &InstanceId, p: &mut Pending| now.saturating_since(p.since) >= LISTEN_WAIT;
        let late: Vec<(InstanceId, Pending)> = choosing.pending.extract_if(.., late).collect();
        drop(choosing);
        for (_, pending) in late {
            tracing::warn!("the intent resolver did not start in time, so a choice is cancelled");
            self.cancel(pending, None);
        }
    }

    /// Answers `pending` with `null`, and tells `listener`, which was asked it, that it no
    /// longer waits.
    fn cancel(&self, pending: Pending, listener: Option<&InstanceId>) {
        if let Some(listener) = listener {
            let event = Event::ChoiceCancelled(ChoiceCancelled {
                id: pending.request.id,
                type_: ChoiceCancelledType::ChoiceCancelled,
            });
            self.ports
                .events
                .publish(&event, core::slice::from_ref(listener));
        }
        (pending.reply)(Ok(Answer::Choice(None)));
    }

    /// What the resolver's page is asked for a raise by `me`, without its number.
    fn choice_request(
        &self,
        me: &InstanceId,
        choices: &[IntentChoice],
        context: Map<String, Value>,
    ) -> Result<ChoiceRequested, RuntimeError> {
        let requester = match self.owner_of(me)? {
            Principal::App(app) => ChoiceApp {
                app_id: app.id.to_string(),
                title: app.title.clone(),
            },
            Principal::Module(loaded) => ChoiceApp {
                app_id: loaded.module.id.to_string(),
                title: loaded.module.title.clone(),
            },
        };
        let windows = self.choice_windows(choices);
        let choices = choices.iter().zip(windows).map(|(choice, window)| Choice {
            intent: choice.intent.clone(),
            display_name: choice.label.clone(),
            app: ChoiceApp {
                app_id: choice.app.to_string(),
                title: choice.title.clone(),
            },
            window,
        });
        Ok(ChoiceRequested {
            choices: choices.collect(),
            context,
            id: 0,
            requester,
            type_: ChoiceRequestedType::ChoiceRequested,
        })
    }

    /// The open window of each of `choices`, told apart from its app's others.
    fn choice_windows(&self, choices: &[IntentChoice]) -> Vec<Option<ChoiceWindow>> {
        let registry = self.registry();
        let mut windows: Vec<Option<ChoiceWindow>> = choices
            .iter()
            .map(|choice| {
                let instance = choice.instance.as_ref()?;
                let place = u64::try_from(registry.place(instance)?).ok()?;
                let focused = registry.window(instance).is_ok_and(|w| w.state.focused);
                Some(ChoiceWindow {
                    channel: None,
                    focused,
                    instance_id: instance.to_string(),
                    ordinal: NonZeroU64::new(place)?,
                })
            })
            .collect();
        drop(registry);
        let agent = self.agent();
        for (window, choice) in windows.iter_mut().zip(choices) {
            if let (Some(window), Some(instance)) = (window, &choice.instance) {
                window.channel = agent.user_channel(instance).map(str::to_owned);
            }
        }
        windows
    }

    fn choosing(&self) -> MutexGuard<'_, Choosing> {
        lock(&self.choosing)
    }
}
