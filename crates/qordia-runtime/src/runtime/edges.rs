//! Strips along an edge of the screen that module windows keep while they show (ADR 0010).
//!
//! The `edges` lock holds what each page asked for while the desk decides, from whether the
//! window shows now, and asks the host to keep or give back the strip. That call waits on no
//! thread of ours, so a window that hides as the desk locks, while its module asks for a strip,
//! cannot be left keeping one. Showing and hiding wait for the window's own thread, which takes
//! the lock as a page leaves, so they happen before the lock is taken.

use std::collections::BTreeMap;

use qordia_core::{InstanceId, lock};
use qordia_types::reserved_edge_v1::ReservedEdge;
use qordia_windows::{HostError, Strip};

use super::Runtime;
use crate::error::RuntimeError;

/// The strip each module window's page asked to keep, while it shows.
pub(super) type Edges = BTreeMap<InstanceId, Strip>;

impl Runtime {
    /// `reserve_edge`: the page of the module window `me` asks to keep `reserved` while the
    /// window shows, or on `None` gives it back. Answers whether the host keeps strips at all.
    pub(super) fn reserve_edge(
        &self,
        me: &InstanceId,
        reserved: Option<ReservedEdge>,
    ) -> Result<bool, RuntimeError> {
        let strip = reserved.map(Strip::try_from).transpose()?;
        let asked = self.note_strip(me, strip);
        if asked {
            // So the module places its window in the work area the strip has changed.
            self.relook_monitors();
        }
        Ok(self.ports.host.keeps_edges())
    }

    /// Shows or hides the module window `me`, and then has it keep its strip or give it back,
    /// even if that failed.
    pub(super) fn show_module(&self, me: &InstanceId, shown: bool) -> Result<(), HostError> {
        let showing = self.ports.host.show(me, shown);
        self.recheck_strip(me);
        showing
    }

    /// Has the window `me` keep the strip its page asked for if it shows now, or give it back.
    fn recheck_strip(&self, me: &InstanceId) {
        let edges = lock(&self.edges);
        if let Some(strip) = edges.get(me) {
            self.keep_strip(me, self.module_showing(me).then_some(*strip));
        }
    }

    /// Has each module window that shows keep its strip again, as the monitors have changed: the
    /// shell may have forgotten the strips, as when Explorer restarts, or would grant them
    /// elsewhere, as when the screen or the taskbar changes. Keeping a strip changes the work
    /// area only while the shell grants it elsewhere, so this asks again at most once more.
    pub(super) fn keep_strips_again(&self) {
        let edges = lock(&self.edges);
        for (me, strip) in edges.iter() {
            if self.module_showing(me) {
                self.keep_strip(me, Some(*strip));
            }
        }
    }

    /// Forgets the strip the page of `me` asked for, as the page has gone, and gives it back.
    pub(super) fn edge_left(&self, me: &InstanceId) {
        self.note_strip(me, None);
    }

    /// Notes that the page of `me` wants `strip`, or none, and has its window keep or give back
    /// its strip if it shows and that changes. Answers whether it asked the host.
    fn note_strip(&self, me: &InstanceId, strip: Option<Strip>) -> bool {
        let mut edges = lock(&self.edges);
        let held = match strip {
            Some(strip) => edges.insert(me.clone(), strip),
            None => edges.remove(me),
        };
        let asked = (strip.is_some() || held.is_some()) && self.module_showing(me);
        if asked {
            self.keep_strip(me, strip);
        }
        asked
    }

    /// Forgets the strips of the module windows in `gone`, which the host gave back with them.
    pub(super) fn edges_gone<'a>(&self, gone: impl IntoIterator<Item = &'a InstanceId>) {
        let mut edges = lock(&self.edges);
        for instance in gone {
            edges.remove(instance);
        }
    }

    /// Has the window `me` keep `strip`, or give its strip back. A window still shows or hides
    /// when that fails.
    fn keep_strip(&self, me: &InstanceId, strip: Option<Strip>) {
        if let Err(error) = self.ports.host.reserve(me, strip) {
            tracing::warn!(%me, %error, "cannot keep or give back an edge of the screen");
        }
    }

    /// Whether the module window `me` shows now: its module wants it shown and someone may use
    /// the desk.
    fn module_showing(&self, me: &InstanceId) -> bool {
        self.module_shows(me) && self.user().is_ok()
    }
}
