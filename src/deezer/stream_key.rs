//! The key that media streams are encrypted with (ADR 0002, guardrail 1).
//! It is never in the repository: only its fingerprint is.

use std::fmt;

use sha2::{Digest, Sha256};

/// SHA-256 of the key Deezer's web player decrypts streams with.
const PRODUCTION_FINGERPRINT: &str =
    "344c298a78853048c64a104b5265badf0fbe6fdab047670bb5889bf742cbdaf0";

/// The stream key, once it has matched the expected fingerprint. Like the
/// ARL it never reaches the screen or a log: no `Display`, redacted `Debug`.
#[derive(Clone)]
pub struct StreamKey([u8; 16]);

impl StreamKey {
    /// `None` unless `bytes` is the key whose fingerprint is `expected`.
    pub fn verified(bytes: &[u8], expected: &KeyFingerprint) -> Option<Self> {
        let key: [u8; 16] = bytes.try_into().ok()?;
        (Sha256::digest(key).as_slice() == expected.0).then_some(Self(key))
    }

    pub(super) fn bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

impl fmt::Debug for StreamKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("StreamKey(<redacted>)")
    }
}

/// The SHA-256 a stream key must have to be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyFingerprint([u8; 32]);

impl KeyFingerprint {
    /// The fingerprint of Deezer's key.
    pub fn production() -> Self {
        Self::from_hex(PRODUCTION_FINGERPRINT).expect("the production fingerprint is well-formed")
    }

    /// `None` unless `hex` is 64 hexadecimal digits.
    pub fn from_hex(hex: &str) -> Option<Self> {
        if hex.len() != 64 || !hex.is_ascii() {
            return None;
        }
        let mut bytes = [0; 32];
        for (byte, pair) in bytes.iter_mut().zip(hex.as_bytes().chunks(2)) {
            *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
        }
        Some(Self(bytes))
    }
}
