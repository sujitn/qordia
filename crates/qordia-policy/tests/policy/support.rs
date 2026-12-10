//! What the tests share.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use qordia_modules::ModuleId;
use qordia_policy::{Policies, PolicyError, Read, Refusal};
use serde_json::Value;
use url::Url;
use x509_cert::der::oid::ObjectIdentifier;

pub(crate) const MANIFEST: &[u8] = b"{\"platform\":{\"id\":\"fx\"}}";
/// A CA's certificate as `CustomCAs` takes it: the base64 of its DER.
pub(crate) fn ca() -> String {
    STANDARD.encode(ca_der())
}

/// A CA's certificate, with no real key or signature: reading policy checks neither.
pub(crate) fn ca_der() -> Vec<u8> {
    let name = seq(&[set(&[seq(&[oid("2.5.4.3"), tlv(0x0c, b"Qordia Test CA")])])]);
    let ecdsa_sha256 = seq(&[oid("1.2.840.10045.4.3.2")]);
    let p256 = seq(&[oid("1.2.840.10045.2.1"), oid("1.2.840.10045.3.1.7")]);
    let validity = seq(&[tlv(0x17, b"250101000000Z"), tlv(0x17, b"350101000000Z")]);
    let tbs = seq(&[
        tlv(0xa0, &tlv(0x02, &[2])),
        tlv(0x02, &[1]),
        ecdsa_sha256.clone(),
        name.clone(),
        validity,
        name,
        seq(&[p256, tlv(0x03, &[0; 66])]),
    ]);
    seq(&[tbs, ecdsa_sha256, tlv(0x03, &[0; 9])])
}

/// A DER value: `tag`, the length of `content`, and `content`.
fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let length = content.len().to_be_bytes();
    let length: Vec<u8> = length.into_iter().skip_while(|byte| *byte == 0).collect();
    let mut value = vec![tag];
    match length.as_slice() {
        [short] if *short < 0x80 => value.push(*short),
        [] => value.push(0),
        long => {
            value.push(0x80 | u8::try_from(long.len()).unwrap());
            value.extend_from_slice(long);
        }
    }
    value.extend_from_slice(content);
    value
}

fn seq(parts: &[Vec<u8>]) -> Vec<u8> {
    tlv(0x30, &parts.concat())
}

fn set(parts: &[Vec<u8>]) -> Vec<u8> {
    tlv(0x31, &parts.concat())
}

fn oid(dotted: &str) -> Vec<u8> {
    tlv(0x06, ObjectIdentifier::new(dotted).unwrap().as_bytes())
}

pub(crate) fn levels(machine: Option<Value>, user: Option<Value>) -> Policies {
    Policies::parse(&Read { machine, user }).unwrap()
}

pub(crate) fn machine(policy: Value) -> Policies {
    levels(Some(policy), None)
}

pub(crate) fn url(text: &str) -> Url {
    Url::parse(text).unwrap()
}

pub(crate) fn module(id: &str) -> ModuleId {
    ModuleId::parse(id).unwrap()
}

pub(crate) fn refusal<T: core::fmt::Debug>(result: Result<T, PolicyError>) -> Refusal {
    match result {
        Err(PolicyError::Refused(refusal)) => refusal,
        other => panic!("not refused: {other:?}"),
    }
}
