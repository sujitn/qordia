//! The user's personal certificate store on Windows, whose keys sign in CNG, so a key that cannot
//! be exported, as in a TPM, still signs.

use std::cmp::Reverse;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use qordia_core::Limit;
use rustls::SignatureScheme;
use rustls::client::ResolvesClientCert;
use rustls::pki_types::CertificateDer;
use rustls::sign::CertifiedKey;
use rustls_cng::cert::CertContext;
use rustls_cng::signer::CngSigningKey;
use rustls_cng::store::{CertStore, CertStoreType};
use x509_cert::Certificate;
use x509_cert::der::Decode;
use x509_cert::der::oid::db::rfc5280::{ANY_EXTENDED_KEY_USAGE, ID_KP_CLIENT_AUTH};
use x509_cert::ext::pkix::{BasicConstraints, ExtendedKeyUsage, KeyUsage};

/// Presents the user's certificate from one of `issuers`, parts of issuers' names.
#[derive(Debug)]
pub(super) struct Store {
    pub(super) issuers: Vec<String>,
}

impl ResolvesClientCert for Store {
    fn resolve(&self, _hints: &[&[u8]], schemes: &[SignatureScheme]) -> Option<Arc<CertifiedKey>> {
        match self.find(schemes) {
            Ok(Some(key)) => Some(key),
            Ok(None) => {
                tracing::warn!("a server asks for a client certificate, and none qualifies");
                None
            }
            Err(error) => {
                tracing::warn!(%error, "cannot read the user's certificates");
                None
            }
        }
    }

    fn has_certs(&self) -> bool {
        true
    }
}

impl Store {
    /// The usable certificate that expires last, with its chain, whose key signs one of `schemes`
    /// without asking the user.
    fn find(&self, schemes: &[SignatureScheme]) -> rustls_cng::Result<Option<Arc<CertifiedKey>>> {
        let store = CertStore::open(CertStoreType::CurrentUser, "my")?;
        let mut usable = self.usable(&store)?.into_iter();
        let chosen =
            usable.find_map(|certificate| Some((signer(&certificate, schemes)?, certificate)));
        let Some((signer, certificate)) = chosen else {
            return Ok(None);
        };
        let chain = certificate
            .as_chain_der()?
            .into_iter()
            .map(CertificateDer::from);
        let key = CertifiedKey::new(chain.collect(), Arc::new(signer));
        Ok(Some(Arc::new(key)))
    }

    /// The certificates from the issuers that may authenticate a client now, the one that expires
    /// last first.
    fn usable(&self, store: &CertStore) -> rustls_cng::Result<Vec<CertContext>> {
        let now = SystemTime::now();
        let max = Limit::ClientCertificates.max();
        let mut usable = Vec::new();
        for issuer in &self.issuers {
            let found = store.find_by_issuer_str(issuer)?;
            let found = found.into_iter().take(max.saturating_sub(usable.len()));
            usable.extend(found.filter_map(|c| Some((expiry_if_usable(c.as_der(), now)?, c))));
        }
        usable.sort_by_key(|(expires, _)| Reverse(*expires));
        Ok(usable
            .into_iter()
            .map(|(_, certificate)| certificate)
            .collect())
    }
}

/// The key of `certificate`, if it has one that signs one of `schemes` without asking the user.
fn signer(certificate: &CertContext, schemes: &[SignatureScheme]) -> Option<CngSigningKey> {
    let signer = CngSigningKey::new(certificate.acquire_key(true).ok()?).ok()?;
    let signs = signer
        .supported_schemes()
        .iter()
        .any(|s| schemes.contains(s));
    signs.then_some(signer)
}

/// When the certificate `der` expires, in seconds since 1970, if it may authenticate a client
/// `now`: it is valid, it is not a CA's, its key may sign if it says what for, and it either allows
/// client authentication or names no usage.
fn expiry_if_usable(der: &[u8], now: SystemTime) -> Option<u64> {
    let certificate = Certificate::from_der(der).ok()?;
    let tbs = certificate.tbs_certificate();
    let validity = tbs.validity();
    let now = now.duration_since(UNIX_EPOCH).ok()?;
    let (from, until) = (
        validity.not_before.to_unix_duration(),
        validity.not_after.to_unix_duration(),
    );
    if now < from || now > until {
        return None;
    }
    let constraints = tbs.get_extension::<BasicConstraints>().ok()?;
    let ca = constraints.is_some_and(|(_, constraints)| constraints.ca);
    let usage = tbs.get_extension::<KeyUsage>().ok()?;
    let signs = usage.is_none_or(|(_, usage)| usage.digital_signature());
    let usage = tbs.get_extension::<ExtendedKeyUsage>().ok()?;
    let for_clients = usage.is_none_or(|(_, usage)| {
        let allows = [ID_KP_CLIENT_AUTH, ANY_EXTENDED_KEY_USAGE];
        usage.0.iter().any(|oid| allows.contains(oid))
    });
    (!ca && signs && for_clients).then_some(until.as_secs())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use rcgen::{
        BasicConstraints as Constraints, CertificateParams, ExtendedKeyUsagePurpose, IsCa, KeyPair,
        KeyUsagePurpose,
    };

    use super::*;

    const DAY: u64 = 24 * 60 * 60;

    /// A certificate valid from day 20,000 to day 21,000 after 1970, which `change` adjusts.
    fn certificate(change: impl FnOnce(&mut CertificateParams)) -> Vec<u8> {
        let mut params = CertificateParams::new(Vec::<String>::new()).unwrap();
        params.not_before = at(20_000).into();
        params.not_after = at(21_000).into();
        change(&mut params);
        let key = KeyPair::generate().unwrap();
        params.self_signed(&key).unwrap().der().to_vec()
    }

    fn at(days: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(days * DAY)
    }

    #[test]
    fn a_certificate_is_usable_while_valid() {
        let plain = certificate(|_| ());
        assert_eq!(expiry_if_usable(&plain, at(20_500)), Some(21_000 * DAY));
        assert_eq!(expiry_if_usable(&plain, at(19_999)), None);
        assert_eq!(expiry_if_usable(&plain, at(21_001)), None);
        assert_eq!(expiry_if_usable(b"not a certificate", at(20_500)), None);
    }

    #[test]
    fn a_certificate_is_usable_for_clients_and_signatures_only() {
        use ExtendedKeyUsagePurpose::{Any, ClientAuth, ServerAuth};
        let usable = |change: fn(&mut CertificateParams)| {
            expiry_if_usable(&certificate(change), at(20_500)).is_some()
        };
        assert!(usable(
            |p| p.extended_key_usages = vec![ServerAuth, ClientAuth]
        ));
        assert!(usable(|p| p.extended_key_usages = vec![Any]));
        assert!(!usable(|p| p.extended_key_usages = vec![ServerAuth]));
        assert!(usable(
            |p| p.key_usages = vec![KeyUsagePurpose::DigitalSignature]
        ));
        assert!(!usable(
            |p| p.key_usages = vec![KeyUsagePurpose::KeyEncipherment]
        ));
        assert!(!usable(|p| p.is_ca = IsCa::Ca(Constraints::Unconstrained)));
    }
}
