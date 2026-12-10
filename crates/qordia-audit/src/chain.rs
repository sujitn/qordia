//! The hash chain of a run's records. Each line is `{"hash":"<hash>",` and then its body, which
//! starts `"prev":"<hash>","seq":<n>,` and holds the rest of the record. `hash` is the SHA-256 of
//! the body's bytes, and `prev` the hash of the line before, or [`FIRST`] for a run's first, so a
//! line changed, removed, added or moved breaks the chain where it is.

use qordia_core::hex;
use qordia_types::audit_event_v1::AuditRecord;
use sha2::{Digest, Sha256};

/// What the first record of a run follows.
pub const FIRST: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// A record in its chain: the line every sink writes, and the record it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sealed {
    /// One line of JSON, without its line break.
    pub line: String,
    /// The record, with its `hash`, `prev` and `seq`.
    pub record: AuditRecord,
}

/// The chain of one run.
#[derive(Debug)]
pub(crate) struct Chain {
    seq: u64,
    prev: String,
}

impl Default for Chain {
    fn default() -> Self {
        Self {
            seq: 0,
            prev: FIRST.to_owned(),
        }
    }
}

impl Chain {
    /// Seals `record`, which has no `hash`, `prev` or `seq` yet, as the next in the chain: `None`
    /// only if it cannot be written as JSON, which a record of these types always can.
    pub(crate) fn seal(&mut self, mut record: AuditRecord) -> Option<Sealed> {
        let json = serde_json::to_string(&record).ok()?;
        // A record has required fields, so its JSON is `{` then at least one of them.
        let fields = json.strip_prefix('{')?;
        let start = format!("\"prev\":\"{}\",\"seq\":{},", self.prev, self.seq);
        let digest = Sha256::new().chain_update(&start).chain_update(fields);
        let hash = hex(&digest.finalize());
        let line = ["{\"hash\":\"", &hash, "\",", &start, fields].concat();
        record.prev = Some(std::mem::replace(&mut self.prev, hash.clone()));
        record.hash = Some(hash);
        record.seq = Some(self.seq);
        self.seq = self.seq.saturating_add(1);
        Some(Sealed { line, record })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::record_at;

    #[test]
    fn each_line_hashes_its_body_and_names_the_hash_before() {
        let mut chain = Chain::default();
        let first = chain.seal(record_at(0)).unwrap();
        let second = chain.seal(record_at(1)).unwrap();
        for sealed in [&first, &second] {
            let hash = sealed.record.hash.as_deref().unwrap();
            let body = sealed
                .line
                .strip_prefix(&format!("{{\"hash\":\"{hash}\","))
                .unwrap();
            assert_eq!(hex(&Sha256::digest(body)), hash);
            let parsed: AuditRecord = serde_json::from_str(&sealed.line).unwrap();
            assert_eq!(parsed, sealed.record);
        }
        assert_eq!(first.record.prev.as_deref(), Some(FIRST));
        assert_eq!(second.record.prev, first.record.hash);
        assert_eq!((first.record.seq, second.record.seq), (Some(0), Some(1)));
    }
}
