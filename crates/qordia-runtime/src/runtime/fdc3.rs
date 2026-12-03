//! The desktop agent's use cases: the page in an app window joins the agent and posts it FDC3
//! messages, and time passes for its timeouts. An instance the agent launches opens like any
//! app's window, under the id the agent chose.

use std::sync::MutexGuard;

use qordia_core::{InstanceId, lock};
use qordia_fdc3::{Agent, Input, Launch, Rejection};

use super::Runtime;
use super::windows::Placement;
use crate::error::RuntimeError;

impl Runtime {
    /// `fdc3_connect`: the page in the window of `instance` joins the desktop agent, or joins
    /// it again after a reload, as the app the window registry says the window is. It may
    /// connect before the host reports the window open.
    ///
    /// `attach` runs once the agent has taken the page, before anything is sent to it: there
    /// the host routes the instance's messages to the new page. It runs with the agent held,
    /// so no message for the page before a reload reaches the new one, and a window that
    /// closes meanwhile has either not joined yet or leaves after.
    ///
    /// # Errors
    ///
    /// [`RuntimeError::Window`] for an instance with no window, and [`RuntimeError::Agent`]
    /// when the agent refuses it, such as at its window cap. `attach` does not run then.
    pub fn fdc3_connect(
        &self,
        instance: &InstanceId,
        attach: impl FnOnce(),
    ) -> Result<(), RuntimeError> {
        let mut agent = self.agent();
        let app = self.app_of(instance)?.id.clone();
        let instance = instance.clone();
        let launches = self.feed(&mut agent, Input::Connected { instance, app }, attach)?;
        drop(agent);
        self.start_all(launches);
        Ok(())
    }

    /// `fdc3_post`: one FDC3 message, as JSON, from the page in the window of `instance`.
    ///
    /// # Errors
    ///
    /// [`RuntimeError::Agent`] for a message the agent cannot take, such as a malformed one
    /// or one from a page that has not connected. Nothing is sent back for it.
    pub fn fdc3_post(&self, instance: &InstanceId, json: &str) -> Result<(), RuntimeError> {
        self.fdc3_input(Input::Message {
            from: instance,
            json,
        })
    }

    /// Lets time pass for the desktop agent, which fails what has waited too long.
    pub(super) fn fdc3_tick(&self) {
        let ticked = self.fdc3_input(Input::Tick);
        debug_assert!(ticked.is_ok(), "the agent takes every tick");
    }

    /// Tells the desktop agent that the window of `instance` has gone, or never opened.
    pub(super) fn fdc3_gone(&self, instance: &InstanceId) {
        let input = Input::Disconnected { instance };
        let launches = self.feed(&mut self.agent(), input, || {});
        debug_assert!(
            launches.is_ok_and(|l| l.is_empty()),
            "an instance leaving launches nothing"
        );
    }

    fn fdc3_input(&self, input: Input<'_>) -> Result<(), RuntimeError> {
        let launches = self.feed(&mut self.agent(), input, || {})?;
        self.start_all(launches);
        Ok(())
    }

    /// Opens the windows of the instances the agent launched, once it is free. One that
    /// cannot open leaves the agent, which fails what waited on it.
    fn start_all(&self, launches: Vec<Launch>) {
        for launch in launches {
            if self.start_instance(&launch).is_err() {
                self.fdc3_gone(&launch.instance);
            }
        }
    }

    /// Opens the window of an instance the agent launched, under the id the agent chose.
    fn start_instance(&self, launch: &Launch) -> Result<(), RuntimeError> {
        let app = self.app(&launch.app)?;
        let instance = launch.instance.clone();
        self.registry().reserve_as(&app.id, instance)?;
        self.open_window(app, &launch.instance, Placement::default())
    }

    /// Gives the held agent one input, runs `attach`, then delivers what the agent sends.
    /// Returns the instances it launched.
    fn feed(
        &self,
        agent: &mut Agent,
        input: Input<'_>,
        attach: impl FnOnce(),
    ) -> Result<Vec<Launch>, Rejection> {
        let outbox = agent.handle(self.ports.clock.now(), &*self.ports.ids, input)?;
        attach();
        outbox.deliver(&*self.ports.transport);
        Ok(outbox.into_launches())
    }

    /// The agent, held while it takes one input and its messages go to the transport, so each
    /// instance gets them in the order the agent sent them. It is the one lock held across a
    /// port call, as `Transport::send` never blocks or calls back. The registry may be read
    /// while it is held, but it is never taken while the registry is, nor held across a call
    /// to the window host.
    fn agent(&self) -> MutexGuard<'_, Agent> {
        lock(&self.agent)
    }
}
