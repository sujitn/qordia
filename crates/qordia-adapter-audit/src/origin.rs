//! Who and where a desk's records come from: the runtime, the computer and the account.

use qordia_audit::Origin;
use qordia_types::audit_event_v1::{AuditMachine, AuditService, AuditServiceName};

/// The origin of the records of a desk's runtime at `version`.
#[must_use]
pub fn origin(version: &str) -> Origin {
    let name = whoami::hostname().unwrap_or_else(|error| {
        tracing::warn!(%error, "cannot read the computer's name for audit records");
        String::new()
    });
    Origin {
        service: AuditService {
            name: AuditServiceName::QordiaRuntime,
            version: version.to_owned(),
        },
        machine: AuditMachine { name, os: os() },
        account: account()
            .inspect_err(
                |error| tracing::warn!(%error, "cannot name the account for audit records"),
            )
            .ok(),
    }
}

/// The operating system, as it names itself, such as `Windows 11 (10.0.26300) (Workstation)`.
#[must_use]
pub fn os() -> Option<String> {
    whoami::distro().ok()
}

/// The account the runtime runs as, `DOMAIN\name`, from its token: the same whether or not a
/// domain controller can be reached, unlike the user principal name.
#[cfg(windows)]
fn account() -> Result<String, winsafe::co::ERROR> {
    use winsafe::{HACCESSTOKEN, LookupAccountSid, TokenInfo, co};

    let token = HACCESSTOKEN::GetCurrentProcessToken();
    let TokenInfo::User(user) = token.GetTokenInformation(co::TOKEN_INFORMATION_CLASS::User)?
    else {
        return Err(co::ERROR::INVALID_DATA);
    };
    let sid = user.User.Sid().ok_or(co::ERROR::INVALID_SID)?;
    let (name, domain, _) = LookupAccountSid(None, sid)?;
    Ok(format!("{domain}\\{name}"))
}

/// The account the runtime runs as.
#[cfg(not(windows))]
fn account() -> whoami::Result<String> {
    whoami::username()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_account_with_its_domain() {
        let account = account().unwrap();
        #[cfg(windows)]
        assert!(account.contains('\\'), "{account}");
        assert_ne!(account, "");
        let made = origin("1.2.3");
        assert_eq!(made.account, Some(account));
        assert_eq!(made.service.version, "1.2.3");
        assert_ne!(made.machine.name, "");
    }
}
