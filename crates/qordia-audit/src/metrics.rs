//! Metrics: what the desk reads of itself every round, and the heartbeat that says it runs. Each
//! measures one of a closed set of things, with the attributes spans have, and names its desk.

use core::time::Duration;

use qordia_core::Timestamp;

use crate::Attribute;

/// The time between rounds.
pub const ROUND: Duration = Duration::from_secs(60);

/// The rounds from one heartbeat to the next: 15 minutes.
const HEARTBEAT_ROUNDS: u64 = 15;

/// What a metric measures. Each is a gauge: a reading at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Measure {
    /// That the desk runs, with its versions: always 1.
    Heartbeat,
    /// The windows of one app, opening or open.
    Windows,
    /// What waits in one of the desk's queues.
    Queued,
    /// The most a queue holds, or the most windows the desk opens.
    Limit,
    /// The memory a group of processes uses, in bytes.
    Memory,
    /// The processor time a group of processes used since the last round, in percent of one
    /// core.
    Processor,
    /// The processes in a group.
    Processes,
}

impl Measure {
    /// Its name in OpenTelemetry.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Heartbeat => "qordia.heartbeat",
            Self::Windows => "qordia.windows",
            Self::Queued => "qordia.queue.depth",
            Self::Limit => "qordia.queue.limit",
            Self::Memory => "qordia.process.memory",
            Self::Processor => "qordia.process.cpu",
            Self::Processes => "qordia.process.count",
        }
    }

    /// Its unit, as OpenTelemetry writes units.
    #[must_use]
    pub const fn unit(self) -> &'static str {
        match self {
            Self::Heartbeat => "1",
            Self::Windows => "{window}",
            Self::Queued | Self::Limit => "{item}",
            Self::Memory => "By",
            Self::Processor => "%",
            Self::Processes => "{process}",
        }
    }
}

/// A reading: a count or an amount.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    /// A whole number, such as windows or bytes.
    Whole(u64),
    /// A real number, such as a percentage.
    Real(f64),
}

/// One reading of what `measure` measures.
#[derive(Clone, Debug, PartialEq)]
pub struct Metric {
    /// What it measures.
    pub measure: Measure,
    /// What it read.
    pub value: Value,
    /// When.
    pub at: Timestamp,
    /// What it is of, such as an app or a queue.
    pub attributes: Vec<Attribute>,
}

impl Metric {
    /// A reading of `measure`, of `of`.
    #[must_use]
    pub fn new(measure: Measure, value: Value, at: Timestamp, of: Attribute) -> Self {
        Self {
            measure,
            value,
            at,
            attributes: vec![of],
        }
    }

    /// A count of what `measure` measures, of `of`.
    #[must_use]
    pub fn count(measure: Measure, count: usize, at: Timestamp, of: Attribute) -> Self {
        let count = u64::try_from(count).unwrap_or(u64::MAX);
        Self::new(measure, Value::Whole(count), at, of)
    }
}

/// What the heartbeat says beside its desk: the versions of the runtime and its webview, and the
/// operating system. Never the computer's name, which often names its user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heartbeat {
    /// The runtime's version.
    pub version: String,
    /// The webview's version, such as WebView2's, if the runtime can tell.
    pub webview: Option<String>,
    /// The operating system, as it names itself.
    pub os: Option<String>,
}

/// What the desk reads of itself at a time.
pub type Sample = Box<dyn FnMut(Timestamp) -> Vec<Metric> + Send>;

/// What a desk sends round after round: the heartbeat in the first round and every 15th, and its
/// readings in every round, if it has any to send. Each metric names the desk.
pub struct Rounds {
    desk: Attribute,
    heartbeat: Heartbeat,
    sample: Option<Sample>,
    next: u64,
}

impl Rounds {
    /// The rounds of the desk `desk`, which beats with `heartbeat` and reads itself with
    /// `sample`, if it sends metrics.
    #[must_use]
    pub fn new(desk: &str, heartbeat: Heartbeat, sample: Option<Sample>) -> Self {
        Self {
            desk: Attribute::desk(desk),
            heartbeat,
            sample,
            next: 0,
        }
    }

    /// The metrics of the next round, `at`.
    pub fn next(&mut self, at: Timestamp) -> Vec<Metric> {
        let mut metrics = Vec::new();
        if self.next.is_multiple_of(HEARTBEAT_ROUNDS) {
            let Heartbeat {
                version,
                webview,
                os,
            } = &self.heartbeat;
            let mut beat = Metric::new(
                Measure::Heartbeat,
                Value::Whole(1),
                at,
                Attribute::version(version),
            );
            beat.attributes
                .extend(webview.as_deref().map(Attribute::webview));
            beat.attributes.extend(os.as_deref().map(Attribute::os));
            metrics.push(beat);
        }
        if let Some(sample) = &mut self.sample {
            metrics.extend(sample(at));
        }
        for metric in &mut metrics {
            metric.attributes.push(self.desk.clone());
        }
        self.next = self.next.wrapping_add(1);
        metrics
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heartbeat() -> Heartbeat {
        Heartbeat {
            version: "0.4.0".to_owned(),
            webview: Some("143.0.3650.75".to_owned()),
            os: None,
        }
    }

    #[test]
    fn the_heartbeat_comes_first_and_every_fifteenth_round_with_the_desk_and_its_versions() {
        let mut rounds = Rounds::new("acme-trading", heartbeat(), None);
        let at = Timestamp::from_millis(1_000);
        let beats: Vec<usize> = (0..31).map(|_| rounds.next(at).len()).collect();
        let beating: Vec<usize> = (0..31).filter(|round| beats[*round] == 1).collect();
        assert_eq!(beating, [0, 15, 30]);
        let beat = Rounds::new("acme-trading", heartbeat(), None).next(at);
        let said = [
            Attribute::version("0.4.0"),
            Attribute::webview("143.0.3650.75"),
            Attribute::desk("acme-trading"),
        ];
        assert_eq!(beat[0].attributes, said);
        assert_eq!(
            (beat[0].measure, beat[0].value),
            (Measure::Heartbeat, Value::Whole(1))
        );
    }

    #[test]
    fn a_desk_that_sends_metrics_is_read_every_round() {
        let sample: Sample = Box::new(|at| {
            let of = Attribute::queue("saves");
            vec![Metric::count(Measure::Queued, 2, at, of)]
        });
        let mut rounds = Rounds::new("acme-trading", heartbeat(), Some(sample));
        let at = Timestamp::from_millis(1_000);
        assert_eq!(rounds.next(at).len(), 2, "the heartbeat and a reading");
        let second = rounds.next(at);
        let of = [Attribute::queue("saves"), Attribute::desk("acme-trading")];
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].attributes, of);
    }
}
