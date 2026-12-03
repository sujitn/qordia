//! Access tokens kept for reuse.

use core::time::Duration;
use std::collections::VecDeque;

use qordia_core::{Limit, Timestamp};

use crate::scopes::AppScopes;
use crate::secret::AccessToken;

/// How long a token lasts when the provider does not say.
const LASTS: Duration = Duration::from_mins(5);

/// How long before its end a token is replaced, so an app has time to use it.
const MARGIN: Duration = Duration::from_mins(5);

#[derive(Debug)]
struct Kept {
    scopes: AppScopes,
    token: AccessToken,
    until: Timestamp,
}

/// The latest access token for each set of scopes, up to [`Limit::CachedTokens`] of them.
#[derive(Debug, Default)]
pub(crate) struct Tokens(VecDeque<Kept>);

impl Tokens {
    /// A token good for exactly `scopes`, with time left to use it.
    pub(crate) fn get(&self, scopes: &AppScopes, now: Timestamp) -> Option<&AccessToken> {
        let mut kept = self.0.iter();
        let found = kept.find(|kept| kept.scopes == *scopes && kept.until > now);
        found.map(|kept| &kept.token)
    }

    /// Keeps `token`, which `lasts` from `now`, in place of any for the same scopes. The oldest
    /// makes room.
    pub(crate) fn put(
        &mut self,
        scopes: AppScopes,
        token: AccessToken,
        lasts: Option<Duration>,
        now: Timestamp,
    ) {
        self.0
            .retain(|kept| kept.scopes != scopes && kept.until > now);
        if self.0.len() >= Limit::CachedTokens.max() {
            self.0.pop_front();
        }
        let until = now.saturating_add(usable(lasts.unwrap_or(LASTS)));
        self.0.push_back(Kept {
            scopes,
            token,
            until,
        });
    }
}

/// How long a token that `lasts` is handed out: until [`MARGIN`] before its end, or half its
/// time if that is longer.
fn usable(lasts: Duration) -> Duration {
    lasts.saturating_sub(MARGIN).max(lasts / 2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use qordia_core::Scope;
    use std::collections::BTreeSet;

    fn scopes(name: &str) -> AppScopes {
        AppScopes(BTreeSet::from([Scope::parse(name).unwrap()]))
    }

    #[test]
    fn the_oldest_token_makes_room_at_the_cap() {
        let now = Timestamp::from_millis(1);
        let mut tokens = Tokens::default();
        let max = Limit::CachedTokens.max();
        for n in 0..=max {
            let token = AccessToken::new(n.to_string());
            tokens.put(scopes(&format!("s{n}")), token, None, now);
        }
        assert_eq!(tokens.0.len(), max);
        assert!(tokens.get(&scopes("s0"), now).is_none());
        assert_eq!(tokens.get(&scopes("s1"), now).unwrap().expose(), "1");
    }

    #[test]
    fn a_new_token_replaces_the_one_for_the_same_scopes() {
        let now = Timestamp::EPOCH;
        let mut tokens = Tokens::default();
        for token in ["old", "new"] {
            tokens.put(scopes("s"), AccessToken::new(token.to_owned()), None, now);
        }
        assert_eq!(tokens.0.len(), 1);
        assert_eq!(tokens.get(&scopes("s"), now).unwrap().expose(), "new");
    }

    proptest! {
        #[test]
        fn a_token_is_replaced_before_it_ends(seconds in 0u64..1_000_000) {
            let lasts = Duration::from_secs(seconds);
            prop_assert!(usable(lasts) <= lasts);
            prop_assert!(usable(lasts) >= lasts / 2);
        }
    }
}
