//! The roles a desk grants its user, from a claim of the provider's ID token.

use core::fmt;
use std::collections::{BTreeMap, BTreeSet};

/// Why the user has no roles: the ID token did not have the claim that grants them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missing {
    /// The provider is not set up to send it.
    Absent,
    /// The token points to it elsewhere: a distributed claim.
    Elsewhere,
}

impl fmt::Display for Missing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Absent => {
                "the provider's ID token does not have the claim that grants roles, so the user \
                 has none: set the provider up to put it in the ID token"
            }
            Self::Elsewhere => {
                "the provider's ID token points elsewhere for the claim that grants roles, which \
                 the desk does not follow, so the user has none. Entra ID does so for a user in \
                 more than 200 groups: grant roles from app roles, with `\"claim\": \"roles\"`, \
                 or have it send only the groups assigned to the desk"
            }
        })
    }
}

/// The roles `grants` gives a user whose claim holds `values`: each role that one of them grants.
pub(crate) fn grant(
    grants: &BTreeMap<String, BTreeSet<String>>,
    values: &[&str],
) -> BTreeSet<String> {
    let granted = grants
        .iter()
        .filter(|(_, granting)| values.iter().any(|value| granting.contains(*value)));
    granted.map(|(role, _)| role.clone()).collect()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    proptest! {
        /// A user has a role exactly when one of their values grants it.
        #[test]
        fn a_role_is_granted_by_any_of_its_values_and_only_them(
            grants in prop::collection::btree_map(
                "[a-c]{1,2}",
                prop::collection::btree_set("[a-e]{1,2}", 0..4),
                0..6,
            ),
            values in prop::collection::vec("[a-e]{1,2}", 0..6),
        ) {
            let values: Vec<&str> = values.iter().map(String::as_str).collect();
            let granted = grant(&grants, &values);
            for (role, granting) in &grants {
                let held = granting.iter().any(|value| values.contains(&value.as_str()));
                prop_assert_eq!(granted.contains(role), held, "{}", role);
            }
            prop_assert!(granted.iter().all(|role| grants.contains_key(role)));
        }
    }
}
