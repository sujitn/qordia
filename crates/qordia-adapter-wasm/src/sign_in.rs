//! Signing in to a test desk: one user has, through a provider that says yes to everything.

use std::sync::Arc;

use qordia_auth::fakes::{FakeBrowser, FakeIdp, reports};
use qordia_core::{Limit, Timestamp};
use qordia_runtime::Runtime;

#[derive(Default)]
pub(crate) struct Provider {
    pub(crate) idp: Arc<FakeIdp>,
    pub(crate) browser: Arc<FakeBrowser>,
}

impl Provider {
    /// Does at once what `runtime` asked of the provider.
    pub(crate) fn answer(&self, runtime: &Runtime, now: Timestamp) {
        let Some(auth) = runtime.manifest().auth() else {
            return;
        };
        // A sign-in asks three times, and each call that waits for a token once.
        for _ in 0..=Limit::PendingTokens.max() {
            for report in reports(auth, "alice", &self.idp, &self.browser, now) {
                runtime.on_auth_report(report);
            }
        }
    }
}
