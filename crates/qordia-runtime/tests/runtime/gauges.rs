//! What the desk reads of itself for metrics.

use qordia_audit::{Attribute, Measure, Metric, Value};
use qordia_core::{Limit, Timestamp};

use crate::support::{app, desk};

/// The reading of `measure` about `of` among `metrics`.
fn reading(metrics: &[Metric], measure: Measure, of: &Attribute) -> Option<Value> {
    let found = metrics
        .iter()
        .find(|metric| metric.measure == measure && metric.attributes == [of.clone()]);
    found.map(|metric| metric.value)
}

#[test]
fn the_desk_reads_the_windows_of_each_app_and_its_queues_beside_their_limits() {
    let desk = desk();
    desk.joined("blotter");
    desk.joined("chart");
    desk.joined("chart");
    let at = Timestamp::from_millis(1_000);
    let metrics = desk.runtime.gauges(at);
    let chart = Attribute::app(&app("chart"));
    assert_eq!(
        reading(&metrics, Measure::Windows, &chart),
        Some(Value::Whole(2))
    );
    let windows = Attribute::queue("windows");
    assert_eq!(
        reading(&metrics, Measure::Queued, &windows),
        Some(Value::Whole(3))
    );
    let most = u64::try_from(Limit::Windows.max()).unwrap();
    assert_eq!(
        reading(&metrics, Measure::Limit, &windows),
        Some(Value::Whole(most))
    );
    let ladder = Attribute::app(&app("ladder"));
    assert_eq!(
        reading(&metrics, Measure::Windows, &ladder),
        Some(Value::Whole(0)),
        "none open"
    );
    let results = Attribute::queue("fdc3.results");
    assert_eq!(
        reading(&metrics, Measure::Queued, &results),
        Some(Value::Whole(0))
    );
    assert!(metrics.iter().all(|metric| metric.at == at));
}
