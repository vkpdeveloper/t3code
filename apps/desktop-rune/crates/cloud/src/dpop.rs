//! The key that ties T3 Connect tokens to this device (RFC 9449), and the codes people compare.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::digest::{SHA256, digest};
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
use serde_json::json;

pub struct Key {
    pair: EcdsaKeyPair,
    x: String,
    y: String,
    /// The JWK thumbprint (RFC 7638) other parties know this device by.
    pub thumbprint: String,
}

impl Key {
    /// A new key, and the bytes to keep it by.
    pub fn generate() -> Option<(Self, Vec<u8>)> {
        let rng = SystemRandom::new();
        let saved = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).ok()?;
        Some((Self::restore(saved.as_ref())?, saved.as_ref().to_vec()))
    }

    pub fn restore(saved: &[u8]) -> Option<Self> {
        let rng = SystemRandom::new();
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, saved, &rng).ok()?;
        // An uncompressed point: a 4, then both coordinates.
        let point = pair.public_key().as_ref().get(1..65)?;
        let (x, y) = (base64(&point[..32]), base64(&point[32..]));
        let jwk = format!(r#"{{"crv":"P-256","kty":"EC","x":"{x}","y":"{y}"}}"#);
        Some(Self { thumbprint: hash(jwk.as_bytes()), pair, x, y })
    }

    /// Proves possession for one request. `bound` is the token or ticket sent beside it.
    pub fn proof(&self, method: &str, url: &str, bound: Option<&str>) -> Option<String> {
        let rng = SystemRandom::new();
        let header = json!({
            "typ": "dpop+jwt",
            "alg": "ES256",
            "jwk": { "kty": "EC", "crv": "P-256", "x": self.x, "y": self.y },
        });
        let mut claims = json!({
            "htm": method,
            "htu": url.split(['?', '#']).next(),
            "iat": t3_prefs::now_ms() / 1000,
            "jti": random_id(),
        });
        if let Some(bound) = bound {
            claims["ath"] = hash(bound.as_bytes()).into();
        }
        let signed = [header, claims].map(|part| base64(part.to_string().as_bytes())).join(".");
        let signature = self.pair.sign(&rng, signed.as_bytes()).ok()?;
        Some(format!("{signed}.{}", base64(signature.as_ref())))
    }
}

/// 128 random bits as text.
pub fn random_id() -> String {
    let mut id = [0; 16];
    SystemRandom::new().fill(&mut id).expect("the system has no random source");
    base64(&id)
}

fn base64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// SHA-256 as unpadded base64url.
pub fn hash(bytes: &[u8]) -> String {
    base64(digest(&SHA256, bytes).as_ref())
}

/// The code an environment shows for a device that waits for approval. Mirrors
/// `deviceVerificationCode` in `packages/shared`.
pub fn device_code(thumbprint: &str) -> Option<String> {
    const LETTERS: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
    let index = |byte: u8| match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'-' => Some(62),
        b'_' => Some(63),
        _ => None,
    };
    let code: Option<String> = thumbprint
        .bytes()
        .take(8)
        .map(|byte| Some(char::from(LETTERS[usize::from(index(byte)? % 32)])))
        .collect();
    code.filter(|code| code.len() == 8).map(|code| format!("{}-{}", &code[..4], &code[4..]))
}

/// The code a machine shows while it asks to join the account.
pub fn host_code(request_id: &str, thumbprint: &str) -> String {
    const LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let hash =
        digest(&SHA256, format!("t3-host-request-code-v1:{request_id}:{thumbprint}").as_bytes());
    let bits = hash.as_ref()[..5].iter().fold(0_u64, |bits, byte| bits << 8 | u64::from(*byte));
    let code: String =
        (0..8).rev().map(|at| char::from(LETTERS[(bits >> (at * 5) & 31) as usize])).collect();
    format!("{}-{}", &code[..4], &code[4..])
}

/// Whether a machine's public key (PEM) is the one its thumbprint names.
pub fn key_matches(pem: &str, thumbprint: &str) -> bool {
    let pem = pem.replace("\\n", "\n");
    let body: String =
        pem.lines().filter(|line| !line.starts_with("-----")).flat_map(str::chars).collect();
    let body: String = body.chars().filter(|c| !c.is_whitespace()).collect();
    let der = base64::engine::general_purpose::STANDARD.decode(body);
    der.is_ok_and(|der| !der.is_empty() && hash(&der) == thumbprint)
}

#[cfg(test)]
mod tests {
    use ring::signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey};
    use serde_json::Value;

    use super::*;

    #[test]
    fn a_restored_key_signs_a_proof_its_public_key_verifies() {
        let (key, saved) = Key::generate().unwrap();
        let again = Key::restore(&saved).unwrap();
        assert_eq!(key.thumbprint, again.thumbprint);

        let proof = again.proof("POST", "https://a.b/token?x=1#y", Some("secret")).unwrap();
        let (signed, signature) = proof.rsplit_once('.').unwrap();
        let signature = URL_SAFE_NO_PAD.decode(signature).unwrap();
        let point = key.pair.public_key().as_ref();
        UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, point)
            .verify(signed.as_bytes(), &signature)
            .unwrap();
        let claims = URL_SAFE_NO_PAD.decode(signed.split_once('.').unwrap().1).unwrap();
        let claims: Value = serde_json::from_slice(&claims).unwrap();
        assert_eq!(claims["htu"], "https://a.b/token");
        assert_eq!(claims["ath"], hash(b"secret"));
    }

    #[test]
    fn codes_match_the_ones_other_clients_show() {
        assert_eq!(host_code("hr_aaaaaaaaaaaaaaaa", "k1"), "CYPP-M4EE");
        assert_eq!(device_code("aZ0-_9kQrest").as_deref(), Some("UTNY-ZX6J"));
        assert_eq!(device_code("short"), None);
    }

    #[test]
    fn a_machine_key_must_match_its_thumbprint() {
        let der = b"not really a key";
        let body = base64::engine::general_purpose::STANDARD.encode(der);
        let pem = format!("-----BEGIN PUBLIC KEY-----\\n{body}\\n-----END PUBLIC KEY-----\\n");
        assert!(key_matches(&pem, &hash(der)));
        assert!(!key_matches(&pem, &hash(b"another")));
        assert!(!key_matches("", &hash(b"")));
    }
}
