//! The state service, which keeps users' documents for their other machines.

use std::sync::Arc;
use std::sync::mpsc::SyncSender;

use qordia_auth::AccessToken;
use qordia_types::state_v1::Capabilities;
use qordia_workspace::{PlatformId, StateStore, StoreError};

/// How the desk syncs with its state service.
pub struct StateSync {
    /// The service.
    pub service: Arc<dyn StateService>,
    /// Hears when a sync is due. [`Runtime::keep_synced`](crate::Runtime::keep_synced) has the other end.
    pub due: SyncSender<()>,
}

/// The `StateService` port: the state service of the desk.
pub trait StateService: Send + Sync {
    /// The service as a store, for the user of `token`, and what it says of itself. This and the
    /// store's calls block.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the service cannot be reached, or refuses the token.
    fn open(&self, token: AccessToken) -> Result<(Box<dyn StateStore>, Capabilities), StoreError>;

    /// Tells `changed` when the service hears of a change to the documents of `desk`, until the
    /// next call with another token, or [`Self::stop`]. Does nothing if it listens with this one
    /// already.
    fn watch(&self, desk: &PlatformId, token: &AccessToken, changed: SyncSender<()>);

    /// Stops listening, and forgets the token.
    fn stop(&self);
}
