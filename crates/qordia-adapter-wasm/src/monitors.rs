//! Monitors a test gives the desk, as `@qordia/protocol` describes them, in physical pixels.

use qordia_types::monitor_v1::{Monitor as Wire, Rect};
use qordia_windows::{Area, Monitor};

/// The monitors of `json`, a list of at least one monitor as the system has them. None would be
/// a host that cannot tell, which changes nothing.
pub(crate) fn monitors(json: &str) -> Result<Vec<Monitor>, String> {
    let monitors: Vec<Wire> = serde_json::from_str(json).map_err(|error| error.to_string())?;
    if monitors.is_empty() {
        return Err("a desk has at least one monitor".to_owned());
    }
    monitors.into_iter().map(monitor).collect()
}

fn monitor(monitor: Wire) -> Result<Monitor, String> {
    let dpi = u32::try_from(monitor.dpi)
        .ok()
        .filter(|dpi| *dpi > 0)
        .ok_or_else(|| format!("a monitor's dpi is out of range: {}", monitor.dpi))?;
    Ok(Monitor {
        area: area(&monitor.area)?,
        work: area(&monitor.work)?,
        name: monitor.name,
        dpi,
    })
}

fn area(rect: &Rect) -> Result<Area, String> {
    let out = |_| format!("a monitor's area is out of range: {rect:?}");
    Ok(Area {
        x: i32::try_from(rect.x).map_err(out)?,
        y: i32::try_from(rect.y).map_err(out)?,
        width: u32::try_from(rect.width).map_err(out)?,
        height: u32::try_from(rect.height).map_err(out)?,
    })
}
