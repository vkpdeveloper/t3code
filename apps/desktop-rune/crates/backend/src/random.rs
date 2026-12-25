//! Secrets and the proofs made from them.

use std::fmt::Write;
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

/// `N` random bytes as hex.
pub fn hex<const N: usize>() -> String {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("the system has no random source");
    to_hex(&bytes)
}

/// Between 0 and 1.
pub fn unit() -> f64 {
    let mut bytes = [0; 4];
    // Only jitter depends on it, so a failure may read as zero.
    let _ = getrandom::fill(&mut bytes);
    f64::from(u32::from_le_bytes(bytes)) / f64::from(u32::MAX)
}

pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

pub fn sha256_hex(text: &str) -> String {
    to_hex(&Sha256::digest(text.as_bytes()))
}

/// The bootstrap credential the server accepts now. It changes every twelve hours, so derive it
/// again for each sign-in. Mirrors `packages/shared/src/desktopBootstrapToken.ts`.
pub fn bootstrap_token(secret: &str) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
    bootstrap_token_at(secret, now)
}

fn bootstrap_token_at(secret: &str, now_ms: u128) -> String {
    hmac_hex(secret, &format!("t3-desktop-bootstrap:{}", now_ms / 43_200_000))
}

/// What a server that knows `secret` answers to a readiness challenge.
pub fn readiness_proof(secret: &str, challenge: &str) -> String {
    hmac_hex(secret, &format!("t3-desktop-readiness:{challenge}"))
}

fn hmac_hex(key: &str, message: &str) -> String {
    let mut block = [0u8; 64];
    let key = key.as_bytes();
    if key.len() > block.len() {
        block[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let pad = |byte: u8| block.map(|b| b ^ byte);
    let inner = Sha256::new().chain_update(pad(0x36)).chain_update(message).finalize();
    to_hex(&Sha256::new().chain_update(pad(0x5c)).chain_update(inner).finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hmac_matches_rfc_4231() {
        let expected = "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843";
        assert_eq!(hmac_hex("Jefe", "what do ya want for nothing?"), expected);
    }
}
