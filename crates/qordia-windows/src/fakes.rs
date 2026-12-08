//! A recording fake of the `WindowHost` port, for tests in any crate.
//!
//! Enable with `qordia-windows = { workspace = true, features = ["fakes"] }`.

use std::sync::Mutex;

use qordia_core::{InstanceId, lock};

use crate::edge::Strip;
use crate::geometry::{Corner, Position, Size};
use crate::host::{HostError, HostEvent, Spot, WindowHost, WindowSpec, WindowState};
use crate::monitor::{Area, Monitor};

/// A request the fake host received.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// `WindowHost::open`.
    Open(WindowSpec),
    /// `WindowHost::close`.
    Close(InstanceId),
    /// `WindowHost::move_to`.
    Move(InstanceId, Spot),
    /// `WindowHost::resize`.
    Resize(InstanceId, Size),
    /// `WindowHost::focus`.
    Focus(InstanceId),
    /// `WindowHost::show`.
    Show(InstanceId, bool),
    /// `WindowHost::reload`.
    Reload(InstanceId),
    /// `WindowHost::reserve`.
    Reserve(InstanceId, Option<Strip>),
    /// `WindowHost::show_apps`.
    ShowApps(bool),
    /// `WindowHost::show_sign_in`.
    ShowSignIn(bool),
    /// `WindowHost::raise_sign_in`.
    RaiseSignIn,
    /// `WindowHost::quit`.
    Quit,
}

impl Request {
    /// What a window system reports once it has done what this asks of a window. One that opens
    /// without a spot goes to the top left.
    #[must_use]
    pub fn report(&self) -> Option<HostEvent> {
        Some(match self.clone() {
            Self::Open(spec) => {
                let spot = spec.spot.unwrap_or(Spot::Position(Position { x: 0, y: 0 }));
                let state = WindowState {
                    corner: corner(spot),
                    size: spec.size,
                    maximised: false,
                    focused: true,
                };
                let instance = spec.instance;
                HostEvent::Opened { instance, state }
            }
            Self::Close(instance) => HostEvent::Closed(instance),
            Self::Move(instance, spot) => HostEvent::Moved {
                instance,
                corner: corner(spot),
            },
            Self::Resize(instance, size) => HostEvent::Resized {
                instance,
                size,
                maximised: false,
            },
            Self::Focus(instance) => HostEvent::Focused {
                instance,
                focused: true,
            },
            Self::Show(..)
            | Self::Reload(_)
            | Self::Reserve(..)
            | Self::ShowApps(_)
            | Self::ShowSignIn(_)
            | Self::RaiseSignIn
            | Self::Quit => return None,
        })
    }
}

/// Where a window is that went to `spot` on a monitor without scaling.
fn corner(spot: Spot) -> Corner {
    match spot {
        Spot::Position(Position { x, y }) => Corner { x, y, dpi: 96 },
        Spot::Corner(corner) => corner,
    }
}

/// Records every request. Reports nothing by itself: tests feed `HostEvent`s to the code
/// under test, the way the real host would later.
#[derive(Debug)]
pub struct FakeWindowHost {
    requests: Mutex<Vec<Request>>,
    refuse: Mutex<Option<HostError>>,
    monitors: Mutex<Vec<Monitor>>,
}

/// A monitor of 1920 by 1080 pixels with nothing on it.
#[must_use]
pub fn monitor() -> Monitor {
    let area = Area {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };
    Monitor {
        name: Some("main".to_owned()),
        area,
        work: area,
        dpi: 96,
    }
}

impl Default for FakeWindowHost {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeWindowHost {
    /// A host with one [`monitor`] that accepts every request.
    #[must_use]
    pub fn new() -> Self {
        Self {
            requests: Mutex::default(),
            refuse: Mutex::default(),
            monitors: Mutex::new(vec![monitor()]),
        }
    }

    /// Makes every later request fail with `error`.
    pub fn refuse_with(&self, error: HostError) {
        *lock(&self.refuse) = Some(error);
    }

    /// Makes `monitors` the only ones.
    pub fn plug(&self, monitors: Vec<Monitor>) {
        *lock(&self.monitors) = monitors;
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

    fn move_to(&self, instance: &InstanceId, spot: Spot) -> Result<(), HostError> {
        self.record(Request::Move(instance.clone(), spot))
    }

    fn monitors(&self) -> Vec<Monitor> {
        lock(&self.monitors).clone()
    }

    fn resize(&self, instance: &InstanceId, size: Size) -> Result<(), HostError> {
        self.record(Request::Resize(instance.clone(), size))
    }

    fn focus(&self, instance: &InstanceId) -> Result<(), HostError> {
        self.record(Request::Focus(instance.clone()))
    }

    fn show(&self, instance: &InstanceId, shown: bool) -> Result<(), HostError> {
        self.record(Request::Show(instance.clone(), shown))
    }

    fn reload(&self, instance: &InstanceId) -> Result<(), HostError> {
        self.record(Request::Reload(instance.clone()))
    }

    fn reserve(&self, instance: &InstanceId, strip: Option<Strip>) -> Result<(), HostError> {
        self.record(Request::Reserve(instance.clone(), strip))
    }

    /// Keeps none, as a host off Windows.
    fn keeps_edges(&self) -> bool {
        false
    }

    fn show_apps(&self, shown: bool) {
        lock(&self.requests).push(Request::ShowApps(shown));
    }

    fn show_sign_in(&self, shown: bool) {
        lock(&self.requests).push(Request::ShowSignIn(shown));
    }

    fn raise_sign_in(&self) {
        lock(&self.requests).push(Request::RaiseSignIn);
    }

    fn quit(&self) {
        lock(&self.requests).push(Request::Quit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Content, Kind, Style};
    use qordia_core::fakes::SequentialIdGen;
    use qordia_core::{AppId, AppKey};

    #[test]
    fn records_requests_until_told_to_refuse() {
        let host = FakeWindowHost::new();
        let instance = InstanceId::generate(&SequentialIdGen::new());
        let app = AppId::parse("blotter").unwrap();
        let spec = WindowSpec {
            kind: Kind::App,
            key: AppKey::of(&app).unwrap(),
            app,
            instance: instance.clone(),
            title: "Blotter".to_owned(),
            content: Content::Bundle {
                path: "/index.html".to_owned(),
            },
            spot: None,
            size: Size::DEFAULT,
            resizable: true,
            focusable: true,
            style: Style::NORMAL,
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
