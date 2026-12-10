//! What the tests share.

use qordia_core::{AppId, InstanceId};

/// The blotter, and an instance of it.
pub(crate) fn app() -> (AppId, InstanceId) {
    let app = AppId::parse("blotter").unwrap();
    let instance = InstanceId::parse("6f1c2b1e-8f43-4c1b-9d55-0a1b2c3d4e5f").unwrap();
    (app, instance)
}
