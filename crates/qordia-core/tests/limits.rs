//! Every limit: its cap holds, and its name is stable.
#![cfg(test)]

use qordia_core::{CoreError, Limit};

#[test]
fn every_limit_allows_its_max_and_rejects_one_more() {
    for limit in Limit::ALL {
        let max = limit.max();
        assert_eq!(limit.check(max), Ok(()), "{limit} at max");
        assert_eq!(
            limit.check(max + 1),
            Err(CoreError::LimitExceeded {
                limit,
                max,
                actual: max + 1
            }),
            "{limit} above max"
        );
    }
}

#[test]
fn every_limit_has_a_cap() {
    for limit in Limit::ALL {
        assert!(limit.max() > 0, "{limit}");
    }
}

#[test]
fn context_payload_is_one_mebibyte() {
    assert_eq!(Limit::ContextPayloadBytes.max(), 1_048_576);
}

#[test]
fn a_module_key_fits_a_dns_label_after_its_prefix() {
    assert_eq!("module-".len() + Limit::ModuleIdLength.max(), 63);
}

#[test]
fn a_message_fits_a_full_context() {
    assert!(Limit::MessageBytes.max() > Limit::ContextPayloadBytes.max());
}

#[test]
fn names_are_snake_case_and_unique() {
    assert_eq!(Limit::QueueDepth.to_string(), "queue_depth");
    assert_eq!(Limit::Apps.to_string(), "apps");
    let mut names: Vec<String> = Limit::ALL.iter().map(ToString::to_string).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), Limit::ALL.len());
}
