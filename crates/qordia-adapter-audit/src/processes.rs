//! The memory and processor time of the runtime's processes, for metrics: its own, and its
//! webviews'. Only those figures are refreshed. A webview's process is known by its name and its
//! parents, never by its command line, path or environment.

use core::time::Duration;
use std::collections::BTreeMap;
use std::time::Instant;

use qordia_audit::{Attribute, Measure, Metric, Value};
use qordia_core::Timestamp;
use sysinfo::{Pid, Process, ProcessRefreshKind, ProcessesToUpdate, System};

/// The names webview processes start with: WebView2's on Windows, and `WebKitGTK`'s on Linux. On
/// macOS, the webviews' processes are not the runtime's children.
const WEBVIEWS: [&str; 2] = ["msedgewebview2", "webkit"];

/// How far up a webview's process may be from the runtime: WebView2's browser process is its
/// child, and the renderers are the browser's.
const GENERATIONS: usize = 3;

/// Reads the runtime's processes, a round apart.
pub struct Processes {
    system: System,
    me: Pid,
    /// The processor time each process had used at the last reading, in milliseconds.
    used: BTreeMap<Pid, u64>,
    /// When that was, by a clock that does not move with the computer's.
    read_at: Option<Instant>,
}

#[derive(Default)]
struct Totals {
    memory: u64,
    /// Processor time used since the last reading, in milliseconds.
    processor: u64,
    count: usize,
}

impl Processes {
    /// A reader that has not read yet. `None` when the operating system does not say.
    #[must_use]
    pub fn new() -> Option<Self> {
        let me = sysinfo::get_current_pid().ok()?;
        let system = System::new()
            .inspect_err(|error| tracing::warn!(%error, "cannot read the runtime's processes"))
            .ok()?;
        Some(Self {
            system,
            me,
            used: BTreeMap::new(),
            read_at: None,
        })
    }

    /// The memory and number of each group of processes, `at`, and the processor time they
    /// used since the last sample, except in the first. A process started since then counts all
    /// the time it used.
    pub fn sample(&mut self, at: Timestamp) -> Vec<Metric> {
        let since = self.read_at.map(|read_at| read_at.elapsed());
        let [runtime, webview] = self.refresh();
        let groups = [("runtime", runtime), ("webview", webview)];
        let metrics = groups.map(|(group, totals)| totals.metrics(group, since, at));
        metrics.into_iter().flatten().collect()
    }

    /// The totals of the runtime's process and its webviews' since the last reading.
    fn refresh(&mut self) -> [Totals; 2] {
        let kind = ProcessRefreshKind::nothing()
            .with_memory()
            .with_cpu()
            .without_tasks();
        self.system
            .refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
        let (mut runtime, mut webview) = (Totals::default(), Totals::default());
        let mut used = BTreeMap::new();
        for (pid, process) in self.system.processes() {
            let totals = if *pid == self.me {
                &mut runtime
            } else if self.is_webview(process) {
                &mut webview
            } else {
                continue;
            };
            let total = process.accumulated_cpu_time();
            let before = self.used.get(pid).copied().unwrap_or(0);
            totals.memory = totals.memory.saturating_add(process.memory());
            totals.processor = totals
                .processor
                .saturating_add(total.saturating_sub(before));
            totals.count += 1;
            used.insert(*pid, total);
        }
        (self.used, self.read_at) = (used, Some(Instant::now()));
        [runtime, webview]
    }

    /// Whether `process` is one of the runtime's webviews.
    fn is_webview(&self, process: &Process) -> bool {
        let name = process.name().to_string_lossy().to_ascii_lowercase();
        if !WEBVIEWS.iter().any(|webview| name.starts_with(webview)) {
            return false;
        }
        let mut parent = process.parent();
        for _ in 0..GENERATIONS {
            match parent {
                Some(pid) if pid == self.me => return true,
                Some(pid) => parent = self.system.process(pid).and_then(Process::parent),
                None => return false,
            }
        }
        false
    }
}

impl Totals {
    /// Its metrics, of `group`, `at`, with the processor time it used `since` the last reading
    /// in percent of one core.
    fn metrics(self, group: &'static str, since: Option<Duration>, at: Timestamp) -> Vec<Metric> {
        let of = Attribute::processes(group);
        let mut metrics = vec![
            Metric::new(Measure::Memory, Value::Whole(self.memory), at, of.clone()),
            Metric::count(Measure::Processes, self.count, at, of.clone()),
        ];
        if let Some(since) = since {
            let used = Duration::from_millis(self.processor).as_secs_f64();
            let percent = 100.0 * used / since.as_secs_f64().max(0.001);
            metrics.push(Metric::new(
                Measure::Processor,
                Value::Real(percent),
                at,
                of,
            ));
        }
        metrics
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The readings of `group` among `metrics`.
    fn of(metrics: &[Metric], group: &'static str) -> Vec<(Measure, Value)> {
        let group = [Attribute::processes(group)];
        let found = metrics.iter().filter(|metric| metric.attributes == group);
        found.map(|metric| (metric.measure, metric.value)).collect()
    }

    #[test]
    fn the_runtime_is_one_process_whose_work_is_counted_from_the_second_sample() {
        let mut processes = Processes::new().unwrap();
        let at = Timestamp::from_millis(1_000);
        let first = processes.sample(at);
        let runtime = of(&first, "runtime");
        assert!(matches!(runtime[0], (Measure::Memory, Value::Whole(bytes)) if bytes > 0));
        assert_eq!(runtime[1], (Measure::Processes, Value::Whole(1)));
        assert_eq!(
            runtime.len(),
            2,
            "no processor time without a reading before"
        );
        assert_eq!(
            of(&first, "webview")[1],
            (Measure::Processes, Value::Whole(0))
        );

        let busy = Instant::now();
        while busy.elapsed() < Duration::from_millis(300) {
            core::hint::black_box(busy.elapsed());
        }
        let second = processes.sample(at);
        let (Measure::Processor, Value::Real(percent)) = of(&second, "runtime")[2] else {
            panic!("{second:?}")
        };
        assert!(
            percent > 20.0,
            "300 ms of work is {percent}% of the time since"
        );
    }
}
