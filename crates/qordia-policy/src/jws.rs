//! Signed desks: a detached JSON Web Signature over the bytes of a desk's manifest (RFC 7515,
//! appendix F), ES256 only, in `qordia.json.jws` beside it. Its protected header names the key
//! (`kid`) and, in `qordia.url`, where the desk may load from: a signed manifest copied elsewhere
//! is not trusted there, as its relative paths would load what sits beside the copy.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use p256::ecdsa::signature::Verifier;
use p256::ecdsa::{Signature as Es256, VerifyingKey};
use qordia_core::Limit;
use serde_json::{Map, Value};

use crate::prefix::Prefix;

/// The header parameter that names where a signed desk may load from.
pub(crate) const PLACE: &str = "qordia.url";

/// A public key that signs desks: an entry of `ManifestSigningKeys`.
#[derive(Clone, Debug)]
pub(crate) struct SigningKey {
    pub(crate) kid: String,
    key: VerifyingKey,
}

impl SigningKey {
    /// A key from its JSON Web Key: `{"kty":"EC","crv":"P-256","kid":…,"x":…,"y":…}`.
    pub(crate) fn parse(raw: &str) -> Result<Self, String> {
        let jwk: Map<String, Value> =
            serde_json::from_str(raw).map_err(|_| "it is not a JSON object".to_owned())?;
        let text = |name: &str| jwk.get(name).and_then(Value::as_str);
        if jwk.contains_key("d") {
            return Err("it is a private key: give only its public part".to_owned());
        }
        if text("kty") != Some("EC") || text("crv") != Some("P-256") {
            return Err("it is not a P-256 key (kty EC, crv P-256)".to_owned());
        }
        let kid = text("kid").filter(|kid| !kid.is_empty());
        let kid = kid.ok_or("it has no kid")?.to_owned();
        // An uncompressed point: 4, then x and y.
        let mut point = vec![4];
        for name in ["x", "y"] {
            let coordinate = text(name).and_then(|c| URL_SAFE_NO_PAD.decode(c).ok());
            let coordinate = coordinate.filter(|c| c.len() == 32);
            point.extend(coordinate.ok_or_else(|| format!("its {name} is not 32 bytes"))?);
        }
        let key = VerifyingKey::from_sec1_bytes(&point).map_err(|_| "it is not on P-256")?;
        Ok(Self { kid, key })
    }
}

/// The signature of a desk, read but not yet checked.
#[derive(Clone, Debug)]
pub(crate) struct Signature {
    /// The key it says signed it.
    pub(crate) kid: String,
    /// Where it says the desk may load from.
    pub(crate) place: Prefix,
    /// What it says was signed: its header and the manifest's bytes.
    input: Vec<u8>,
    value: Es256,
}

impl Signature {
    /// Reads a `.jws` file, `header..signature` with the payload left out, as a signature of
    /// `manifest`, the bytes of the desk's manifest.
    pub(crate) fn parse(bytes: &[u8], manifest: &[u8]) -> Result<Self, String> {
        Limit::SignatureBytes
            .check(bytes.len())
            .map_err(|_| format!("it is over {} bytes", Limit::SignatureBytes.max()))?;
        let text = std::str::from_utf8(bytes).map_err(|_| "it is not text")?;
        let mut parts = text.trim().split('.');
        let (Some(header), Some(""), Some(signature), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err("it is not a detached JWS, header..signature".to_owned());
        };
        let json = URL_SAFE_NO_PAD.decode(header).ok();
        let fields = json.and_then(|json| serde_json::from_slice::<Map<String, Value>>(&json).ok());
        let (kid, place) = read_header(&fields.ok_or("its header is not JSON in base64url")?)?;
        let bytes = URL_SAFE_NO_PAD.decode(signature).ok();
        let signature = bytes.and_then(|bytes| Es256::from_slice(&bytes).ok());
        Ok(Self {
            kid,
            place,
            value: signature.ok_or("it is not an ES256 signature")?,
            input: signing_input(header, manifest),
        })
    }

    /// Whether `key` signed the manifest.
    pub(crate) fn verify(&self, key: &SigningKey) -> bool {
        key.key.verify(&self.input, &self.value).is_ok()
    }
}

/// The key's id and the place, from a header that is ES256, with a `crit` that names exactly the
/// place, so that a verifier that does not know it refuses the signature.
fn read_header(header: &Map<String, Value>) -> Result<(String, Prefix), String> {
    let text = |name: &str| header.get(name).and_then(Value::as_str);
    if text("alg") != Some("ES256") {
        return Err("its alg is not ES256".to_owned());
    }
    if header.get("crit") != Some(&Value::from(vec![PLACE])) {
        return Err(format!("its crit is not [\"{PLACE}\"]"));
    }
    let kid = text("kid").ok_or("its header has no kid")?;
    let place = text(PLACE).ok_or_else(|| format!("its header has no {PLACE}"))?;
    let place = Prefix::parse(place).map_err(|why| format!("its {PLACE}: {why}"))?;
    Ok((kid.to_owned(), place))
}

/// What ES256 signs: the protected header, a dot, and the payload, both in base64url.
pub(crate) fn signing_input(header: &str, payload: &[u8]) -> Vec<u8> {
    format!("{header}.{}", URL_SAFE_NO_PAD.encode(payload)).into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::Signer;

    const MANIFEST: &[u8] = b"{\"platform\":{}}";
    const PLACE_URL: &str = "https://desks.acme.example/";

    /// RFC 7515, appendix A.3: the example JWS using ECDSA P-256 SHA-256.
    #[test]
    #[cfg_attr(miri, ignore = "elliptic-curve arithmetic is too slow under miri")]
    fn the_rfc_example_verifies() {
        let key = SigningKey::parse(
            r#"{"kty":"EC","crv":"P-256","kid":"rfc","x":"f83OJ3D2xF1Bg8vub9tLe1gHMzV76e8Tus9uPHvRVEU","y":"x_FEzRu9m36HLN_tue659LNpXW6pCyStikYjKIWI5a0"}"#,
        )
        .unwrap();
        let payload = URL_SAFE_NO_PAD
            .decode("eyJpc3MiOiJqb2UiLA0KICJleHAiOjEzMDA4MTkzODAsDQogImh0dHA6Ly9leGFtcGxlLmNvbS9pc19yb290Ijp0cnVlfQ")
            .unwrap();
        let signature = URL_SAFE_NO_PAD
            .decode("DtEhU3ljbEg8L38VWAfUAqOyKAM6-Xx-F4GawxaepmXFCgfTjDxw5djxLa8ISlSApmWQxfKTUJqPP3-Kg6NU1Q")
            .unwrap();
        let signed = |payload: &[u8]| Signature {
            kid: "rfc".to_owned(),
            place: Prefix::parse(PLACE_URL).unwrap(),
            input: signing_input("eyJhbGciOiJFUzI1NiJ9", payload),
            value: Es256::from_slice(&signature).unwrap(),
        };
        assert!(signed(&payload).verify(&key));
        assert!(!signed(b"another payload").verify(&key));
    }

    #[test]
    #[cfg_attr(miri, ignore = "elliptic-curve arithmetic is too slow under miri")]
    fn a_signature_names_its_key_and_place_and_covers_the_bytes() {
        let signer = Signer::new("acme-2026", 7).unwrap();
        let key = SigningKey::parse(&signer.public_key()).unwrap();
        let jws = signer.sign(MANIFEST, PLACE_URL);
        let signature = Signature::parse(&jws, MANIFEST).unwrap();
        assert_eq!(
            (signature.kid.as_str(), signature.place.as_str()),
            ("acme-2026", PLACE_URL)
        );
        assert!(signature.verify(&key));
        let changed = Signature::parse(&jws, b"{\"platform\":{ }}").unwrap();
        assert!(!changed.verify(&key));
        let other = SigningKey::parse(&Signer::new("acme-2026", 8).unwrap().public_key()).unwrap();
        assert!(!signature.verify(&other));
    }

    #[test]
    #[cfg_attr(miri, ignore = "elliptic-curve arithmetic is too slow under miri")]
    fn keys_are_public_p256_keys_with_a_kid() {
        let public: Value =
            serde_json::from_str(&Signer::new("k", 3).unwrap().public_key()).unwrap();
        let with = |name: &str, value: Value| {
            let mut jwk = public.clone();
            jwk[name] = value;
            SigningKey::parse(&jwk.to_string()).unwrap_err()
        };
        assert!(with("d", "AAAA".into()).contains("private key"));
        assert!(with("crv", "P-384".into()).contains("P-256"));
        assert!(with("kid", "".into()).contains("kid"));
        assert!(with("x", "AAAA".into()).contains("32 bytes"));
        let off_curve = URL_SAFE_NO_PAD.encode([1_u8; 32]);
        assert!(with("y", off_curve.into()).contains("P-256"));
        assert!(SigningKey::parse("not json").is_err());
    }

    #[test]
    fn a_signature_file_is_a_detached_es256_jws_with_the_place_critical() {
        let header = |json: &str| URL_SAFE_NO_PAD.encode(json);
        let signature = URL_SAFE_NO_PAD.encode([1_u8; 64]);
        let jws = |header: &str| format!("{header}..{signature}\n").into_bytes();
        let good = header(
            r#"{"alg":"ES256","kid":"k","qordia.url":"https://a.example/","crit":["qordia.url"]}"#,
        );
        assert!(Signature::parse(&jws(&good), MANIFEST).is_ok());
        for (json, why) in [
            (
                r#"{"alg":"RS256","kid":"k","qordia.url":"https://a.example/","crit":["qordia.url"]}"#,
                "ES256",
            ),
            (
                r#"{"alg":"ES256","kid":"k","qordia.url":"https://a.example/"}"#,
                "crit",
            ),
            (
                r#"{"alg":"ES256","kid":"k","qordia.url":"https://a.example/","crit":["qordia.url","b64"]}"#,
                "crit",
            ),
            (
                r#"{"alg":"ES256","qordia.url":"https://a.example/","crit":["qordia.url"]}"#,
                "kid",
            ),
            (
                r#"{"alg":"ES256","kid":"k","crit":["qordia.url"]}"#,
                "qordia.url",
            ),
            (
                r#"{"alg":"ES256","kid":"k","qordia.url":"http://a.example/","crit":["qordia.url"]}"#,
                "qordia.url",
            ),
        ] {
            let error = Signature::parse(&jws(&header(json)), MANIFEST).unwrap_err();
            assert!(error.contains(why), "{json}: {error}");
        }
        let attached = format!("{good}.e30.{signature}");
        assert!(
            Signature::parse(attached.as_bytes(), MANIFEST)
                .unwrap_err()
                .contains("detached")
        );
        let short = format!("{good}..{}", URL_SAFE_NO_PAD.encode([1_u8; 63]));
        assert!(
            Signature::parse(short.as_bytes(), MANIFEST)
                .unwrap_err()
                .contains("ES256")
        );
        assert!(
            Signature::parse(&[0xff, 0xfe], MANIFEST)
                .unwrap_err()
                .contains("text")
        );
    }

    /// Each `"` of the place is escaped in the header, as `\"`.
    #[test]
    #[cfg_attr(miri, ignore = "elliptic-curve arithmetic is too slow under miri")]
    fn a_place_as_long_as_an_entry_of_policy_fits() {
        let base = "https://desks.acme.example/";
        let quotes = "\"".repeat(Limit::PolicyEntryBytes.max() - base.len() - 1);
        let place = format!("{base}{quotes}/");
        let jws = Signer::new("k", 5).unwrap().sign(MANIFEST, &place);
        assert!(Signature::parse(&jws, MANIFEST).is_ok());
    }

    #[test]
    #[cfg_attr(miri, ignore = "elliptic-curve arithmetic is too slow under miri")]
    fn a_signature_file_has_a_size_limit() {
        let max = Limit::SignatureBytes.max();
        let padded = |len: usize| {
            let mut bytes = Signer::new("k", 5).unwrap().sign(MANIFEST, PLACE_URL);
            bytes.resize(len, b' ');
            bytes
        };
        assert!(Signature::parse(&padded(max), MANIFEST).is_ok());
        assert!(
            Signature::parse(&padded(max + 1), MANIFEST)
                .unwrap_err()
                .contains("bytes")
        );
    }
}
