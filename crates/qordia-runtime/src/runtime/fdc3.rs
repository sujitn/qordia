//! The desktop agent's use cases: the page in an app window joins the agent and posts it FDC3
//! messages, and time passes for its timeouts. An instance the agent launches opens like any
//! app's window, under the id the agent chose, and one it closes closes like any other.

use std::sync::MutexGuard;

use qordia_core::{InstanceId, lock};
use qordia_fdc3::{Agent, Input, Launch, Outbox, Rejection, Ticket};

use super::Runtime;
use super::windows::Start;
use crate::error::RuntimeError;

impl Runtime {
    /// `fdc3_connect`: the page in the window of `instance` joins the desktop agent, or joins
    /// it again after a reload, as the module or app whose window it is. It may connect before
    /// the host reports the window open.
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
        let agent = self.agent();
        let app = self.fdc3_app_of(instance)?;
        let connected = Input::Connected {
            instance: instance.clone(),
            app,
        };
        let outbox = self.feed(agent, connected, attach)?;
        self.fdc3_act(&outbox);
        self.trace_launch(instance);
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

    /// `join_channel`: puts the app in the window of `target`, open or opening, on the user
    /// channel `channel`, or on none, as a channel picker does for the user. The window is
    /// checked with the agent held, so one that closes meanwhile has gone already or leaves
    /// after, and no pick outlives it.
    pub(super) fn join_channel(
        &self,
        target: &InstanceId,
        channel: Option<&str>,
    ) -> Result<(), RuntimeError> {
        self.user()?;
        let agent = self.agent();
        self.app_of(target)?;
        let instance = target;
        let picked = Input::SetUserChannel { instance, channel };
        let outbox = self.feed(agent, picked, || {})?;
        self.fdc3_act(&outbox);
        Ok(())
    }

    /// Lets time pass for the desktop agent, which fails what has waited too long.
    pub(super) fn fdc3_tick(&self) {
        let ticked = self.fdc3_input(Input::Tick);
        debug_assert!(ticked.is_ok(), "the agent takes every tick");
    }

    /// Tells the desktop agent that the window of `instance` has gone, or never opened, and
    /// ends the intent choices it had a part in.
    pub(super) fn fdc3_gone(&self, instance: &InstanceId) {
        self.report(Input::Disconnected { instance });
        self.page_left(instance);
    }

    fn fdc3_input(&self, input: Input<'_>) -> Result<(), RuntimeError> {
        let outbox = self.feed(self.agent(), input, || {})?;
        self.fdc3_act(&outbox);
        Ok(())
    }

    /// Tells the agent what came of something it asked for, or that a window went. It asks for
    /// nothing in return.
    fn report(&self, input: Input<'_>) {
        let outbox = self.feed(self.agent(), input, || {});
        debug_assert!(
            outbox.is_ok_and(|o| {
                o.launches().is_empty() && o.closes().is_empty() && o.holds().is_empty()
            }),
            "a report makes the agent launch, close or hold something"
        );
    }

    /// Releases the broadcast held as `ticket`: delivers it, or refuses it. Then acts on what
    /// the agent asks for, as the app's requests that waited behind it are answered.
    pub(super) fn fdc3_release(&self, ticket: Ticket, deliver: bool) {
        let released = self.feed(self.agent(), Input::Release { ticket, deliver }, || {});
        debug_assert!(released.is_ok(), "the agent takes every release");
        if let Ok(outbox) = released {
            self.intercept(outbox.holds());
            self.launch_and_close(&outbox);
        }
    }

    /// Acts on what the agent asks for, once it is free: the interceptors see the broadcasts it
    /// holds, windows open and close, and the broadcasts whose chains are over are released.
    fn fdc3_act(&self, outbox: &Outbox) {
        self.intercept(outbox.holds());
        self.launch_and_close(outbox);
        self.release_due();
    }

    /// Opens the windows of the instances the agent launched, and closes those it wants closed.
    /// One that cannot open leaves the agent, which fails what waited on it.
    fn launch_and_close(&self, outbox: &Outbox) {
        for launch in outbox.launches() {
            if self.start_instance(launch).is_err() {
                // Its window never opened, so it had no page to leave.
                let instance = &launch.instance;
                self.report(Input::Disconnected { instance });
            }
        }
        for close in outbox.closes() {
            if self.ports.host.close(&close.instance).is_err() {
                self.report(Input::CloseFailed(close));
            }
        }
    }

    /// Opens the window of an instance the agent launched, under the id the agent chose.
    fn start_instance(&self, launch: &Launch) -> Result<(), RuntimeError> {
        let app = self.app(&launch.app)?;
        let instance = launch.instance.clone();
        self.registry().reserve_as(&app.id, instance)?;
        self.open_window(app, &launch.instance, Start::default())
    }

    /// Gives the held agent one input, runs `attach`, then delivers what the agent sends. The agent
    /// holds broadcasts while an interceptor listens. Once it lets the agent go, it keeps the spans
    /// of what the agent took and sent, and tells of the windows now on another user channel.
    /// Returns what the agent asks for.
    fn feed(
        &self,
        mut agent: MutexGuard<'_, Agent>,
        input: Input<'_>,
        attach: impl FnOnce(),
    ) -> Result<Outbox, Rejection> {
        let (noted, traced) = (self.noted_input(&agent, &input), self.traced(&input));
        agent.hold_broadcasts(self.holds_broadcasts());
        let start = self.ports.clock.now();
        let handled = agent.handle(start, &*self.ports.ids, input);
        self.record_input(noted, handled.as_ref().err());
        let outbox = handled?;
        attach();
        outbox.deliver(&*self.ports.transport);
        drop(agent);
        self.trace(traced, start, &outbox);
        self.channels_changed(outbox.channels_changed());
        Ok(outbox)
    }

    /// The agent, held while it takes one input and its messages go to the transport, so each
    /// instance gets them in the order the agent sent them. `Transport::send` never blocks or
    /// calls back. The registry may be read while it is held, but it is never taken while the
    /// registry or the broker is, nor held across a call to any other port.
    pub(super) fn agent(&self) -> MutexGuard<'_, Agent> {
        lock(&self.agent)
    }
}
