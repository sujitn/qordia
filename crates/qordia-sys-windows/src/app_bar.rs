//! App bars: windows that keep an edge of a monitor, which the shell then leaves out of every
//! program's work area.

use core::ptr;

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::UI::Shell::{
    ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS,
    APPBARDATA, SHAppBarMessage,
};

/// The edge of a monitor an app bar keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    /// The left edge.
    Left,
    /// The top edge.
    Top,
    /// The right edge.
    Right,
    /// The bottom edge.
    Bottom,
}

/// A rectangle in physical pixels of the virtual screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    /// The left side.
    pub left: i32,
    /// The top side.
    pub top: i32,
    /// The right side, just past the last column.
    pub right: i32,
    /// The bottom side, just past the last row.
    pub bottom: i32,
}

/// A window registered with the shell as an app bar. It gives its edge back when dropped.
#[derive(Debug)]
pub struct AppBar {
    window: usize,
}

impl AppBar {
    /// Registers the window whose handle is `window`, or `None` if the shell refuses, as it does
    /// a window that is an app bar already. The shell is never told of changes (ADR 0010).
    #[must_use]
    pub fn new(window: usize) -> Option<Self> {
        register(window).then_some(Self { window })
    }

    /// Registers the window again if the shell has forgotten it, as it does when Explorer
    /// restarts, and answers whether it had. The shell refuses a window it knows, so this changes
    /// nothing otherwise.
    #[must_use]
    pub fn renew(&self) -> bool {
        register(self.window)
    }

    /// Where the shell would put a bar that asks for `wanted` along `edge`: off the taskbar and the
    /// other app bars there. `None` when the shell does not answer.
    #[must_use]
    pub fn query(&self, edge: Edge, wanted: Rect) -> Option<Rect> {
        self.position(ABM_QUERYPOS, edge, wanted)
    }

    /// Keeps `wanted` along `edge`, as the shell adjusts it, and answers what it keeps, or `None`
    /// when the shell does not answer.
    #[must_use]
    pub fn set(&self, edge: Edge, wanted: Rect) -> Option<Rect> {
        self.position(ABM_SETPOS, edge, wanted)
    }

    fn position(&self, message: u32, edge: Edge, wanted: Rect) -> Option<Rect> {
        let mut asked = data(self.window, edge, wanted);
        (send(message, &mut asked) != 0).then(|| rect(asked.rc))
    }
}

impl Drop for AppBar {
    fn drop(&mut self) {
        send(
            ABM_REMOVE,
            &mut data(self.window, Edge::Left, Rect::default()),
        );
    }
}

/// Registers `window` with the shell: false if it refuses, as it does a window it knows.
fn register(window: usize) -> bool {
    send(ABM_NEW, &mut data(window, Edge::Left, Rect::default())) != 0
}

/// The message for `window` along `edge` with `rc`. Its callback message is `WM_NULL`, which every
/// window ignores.
fn data(window: usize, edge: Edge, rc: Rect) -> APPBARDATA {
    let size = u32::try_from(size_of::<APPBARDATA>()).unwrap_or(u32::MAX);
    let edge = match edge {
        Edge::Left => ABE_LEFT,
        Edge::Top => ABE_TOP,
        Edge::Right => ABE_RIGHT,
        Edge::Bottom => ABE_BOTTOM,
    };
    APPBARDATA {
        cbSize: size,
        hWnd: ptr::without_provenance_mut(window),
        uCallbackMessage: 0,
        uEdge: edge,
        rc: RECT {
            left: rc.left,
            top: rc.top,
            right: rc.right,
            bottom: rc.bottom,
        },
        lParam: 0,
    }
}

const fn rect(rc: RECT) -> Rect {
    Rect {
        left: rc.left,
        top: rc.top,
        right: rc.right,
        bottom: rc.bottom,
    }
}

#[allow(unsafe_code)]
fn send(message: u32, data: &mut APPBARDATA) -> usize {
    // SAFETY: `data` is an initialised `APPBARDATA` whose `cbSize` is its size, borrowed mutably
    // for the call. The shell reads and writes only within it and keeps no pointer to it. A window
    // handle the shell does not know is an error it reports, not undefined behaviour.
    unsafe { SHAppBarMessage(message, data) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_carries_its_edge_rectangle_and_size() {
        let wanted = Rect {
            left: 0,
            top: 0,
            right: 80,
            bottom: 1440,
        };
        // On 32-bit x86 the struct is packed, so its fields are copied out before comparing.
        let APPBARDATA {
            cbSize: size,
            hWnd: window,
            uCallbackMessage: callback,
            uEdge: edge,
            rc,
            ..
        } = data(42, Edge::Right, wanted);
        assert_eq!(edge, ABE_RIGHT);
        assert_eq!(rect(rc), wanted);
        assert_eq!(window.addr(), 42);
        assert_eq!(size as usize, size_of::<APPBARDATA>());
        assert_eq!(callback, 0);
    }
}
