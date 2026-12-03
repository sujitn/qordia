//! A recording fake of the `WindowHost` port, for tests in any crate.
//!
//! Enable with `qordia-windows = { workspace = true, features = ["fakes"] }`.

use std::sync::Mutex;

use qordia_core::{InstanceId, lock};

use crate::geometry::{Position, Size};
use crate::host::{HostError, WindowHost, WindowSpec};

/// A request the fake host received.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// `WindowHost::open`.
    Open(WindowSpec),
    /// `WindowHost::close`.
    Close(InstanceId),
    /// `WindowHost::move_to`.
    Move(InstanceId, Position),
    /// `WindowHost::resize`.
    Resize(InstanceId, Size),
    /// `WindowHost::focus`.
    Focus(InstanceId),
    /// `WindowHost::show_apps`.
    ShowApps(bool),
    /// `WindowHost::show_launcher`.
    ShowLauncher(bool),
}

/// Records every request. Reports nothing by itself: tests feed `HostEvent`s to the code
/// under test, the way the real host would later.
#[derive(Debug, Default)]
pub struct FakeWindowHost {
    requests: Mutex<Vec<Request>>,
    refuse: Mutex<Option<HostError>>,
}

impl FakeWindowHost {
    /// A host that accepts every request.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Makes every later request fail with `error`.
    pub fn refuse_with(&self, error: HostError) {
        *lock(&self.refuse) = Some(error);
    }

    /// The requests received so far, oldest first.
    #[must_use]
    pub fn requests(&self) -> Vec<Request> {
        lock(&self.requests).clone()
    }

    /// The requests received since the last call, oldest first.
    pub fn take(&self) -> Vec<Request> {
        std::mem::take(&mut *lock(&self.requests))
    }

    fn record(&self, request: Request) -> Result<(), HostError> {
        if let Some(error) = lock(&self.refuse).clone() {
            return Err(error);
        }
        lock(&self.requests).push(request);
        Ok(())
    }
}

impl WindowHost for FakeWindowHost {
    fn open(&self, spec: WindowSpec) -> Result<(), HostError> {
        self.record(Request::Open(spec))
    }

    fn close(&self, instance: &InstanceId) -> Result<(), HostError> {
        self.record(Request::Close(instance.clone()))
    }

    fn move_to(&self, instance: &InstanceId, position: Position) -> Result<(), HostError> {
        self.record(Request::Move(instance.clone(), position))
    }

    fn resize(&self, instance: &InstanceId, size: Size) -> Result<(), HostError> {
        self.record(Request::Resize(instance.clone(), size))
    }

    fn focus(&self, instance: &InstanceId) -> Result<(), HostError> {
        self.record(Request::Focus(instance.clone()))
    }

    fn show_apps(&self, shown: bool) {
        lock(&self.requests).push(Request::ShowApps(shown));
    }

    fn show_launcher(&self, shown: bool) {
        lock(&self.requests).push(Request::ShowLauncher(shown));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Content;
    use qordia_core::fakes::SequentialIdGen;
    use qordia_core::{AppId, AppKey};

    #[test]
    fn records_requests_until_told_to_refuse() {
        let host = FakeWindowHost::new();
        let instance = InstanceId::generate(&SequentialIdGen::new());
        let app = AppId::parse("blotter").unwrap();
        let spec = WindowSpec {
            key: AppKey::of(&app).unwrap(),
            app,
            instance: instance.clone(),
            title: "Blotter".to_owned(),
            content: Content::Bundle {
                path: "/index.html".to_owned(),
            },
            position: None,
            size: Size::DEFAULT,
            resizable: true,
        };
        host.open(spec.clone()).unwrap();
        host.close(&instance).unwrap();
        assert_eq!(
            host.requests(),
            [Request::Open(spec), Request::Close(instance.clone())]
        );
        let refusal = HostError::Failed("closing down".to_owned());
        host.refuse_with(refusal.clone());
        assert_eq!(host.close(&instance), Err(refusal));
        assert_eq!(host.take().len(), 2);
        assert_eq!(host.requests(), []);
    }
}
