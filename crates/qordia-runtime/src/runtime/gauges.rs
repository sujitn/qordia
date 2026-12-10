//! What the desk reads of itself for metrics, when policy wants them (`TelemetryMode` `metrics`
//! or more): the windows of each app, and how full its queues are beside their limits.

use std::collections::BTreeMap;

use qordia_audit::{Attribute, Measure, Metric};
use qordia_core::{AppId, Limit, Timestamp, lock};

use super::Runtime;

impl Runtime {
    /// The desk's readings `at`, with the windows of every app in the manifest, none or more.
    /// Each lock is held for one reading, and never two at once.
    #[must_use]
    pub fn gauges(&self, at: Timestamp) -> Vec<Metric> {
        let apps = self.manifest.apps().iter().map(|app| (&app.id, 0));
        let mut windows: BTreeMap<&AppId, usize> = apps.collect();
        let registry = self.registry();
        for (_, app) in registry.instances() {
            if let Some(count) = windows.get_mut(app) {
                *count += 1;
            }
        }
        let open = registry.len();
        drop(registry);
        let agent = self.agent();
        let (deliveries, results) = (agent.deliveries_waiting(), agent.results_owed());
        drop(agent);
        let notifications = lock(&self.notifying).waiting();
        let saves = lock(&self.layout).saves.len();
        let queues = [
            ("windows", open, Limit::Windows),
            ("fdc3.deliveries", deliveries, Limit::PendingDeliveries),
            ("fdc3.results", results, Limit::PendingResults),
            ("notifications", notifications, Limit::PendingNotifications),
            ("saves", saves, Limit::PendingSaves),
        ];
        let mut metrics: Vec<Metric> = windows
            .iter()
            .map(|(app, count)| Metric::count(Measure::Windows, *count, at, Attribute::app(app)))
            .collect();
        for (queue, depth, limit) in queues {
            let of = Attribute::queue(queue);
            metrics.push(Metric::count(Measure::Queued, depth, at, of.clone()));
            metrics.push(Metric::count(Measure::Limit, limit.max(), at, of));
        }
        metrics
    }
}
