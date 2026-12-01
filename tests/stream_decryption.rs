//! Stream decryption (`BF_CBC_STRIPE`) on synthetic vectors encrypted with a
//! test key, never with Deezer's.
//!
//! `striped_3135556.bin` was made with OpenSSL, independently of this
//! crate: the plaintext is byte `i % 251` for `i` in `0..8292`; chunks 0 and
//! 3 (2048 bytes each) were each encrypted with
//! `openssl enc -bf-cbc -nopad -iv 0001020304050607 -K 643c6d2a783b28207834667f283a643e`,
//! that key being the Track key of Track 3135556 under `TEST_KEY`; chunks 1
//! and 2 and the 100-byte tail were left as they were.

use std::path::PathBuf;

use odn::deezer::{KeyFingerprint, StreamKey, TrackId, decrypt_stream};

const TEST_KEY: &[u8] = b"odn-test-key-016";
/// SHA-256 of `TEST_KEY`.
const TEST_KEY_FINGERPRINT: &str =
    "4f2cbfad4aa3300574b4ac0468973aaa958d0911abefe652e8b1e5132aea215b";
const TRACK_ID: u64 = 3135556;

fn test_key() -> StreamKey {
    let fingerprint = KeyFingerprint::from_hex(TEST_KEY_FINGERPRINT).expect("a valid fingerprint");
    StreamKey::verified(TEST_KEY, &fingerprint).expect("the test key matches its fingerprint")
}

fn plaintext() -> Vec<u8> {
    (0..8292_u32).map(|index| (index % 251) as u8).collect()
}

fn encrypted() -> Vec<u8> {
    let path: PathBuf = [
        env!("CARGO_MANIFEST_DIR"),
        "tests",
        "fixtures",
        "stream",
        "striped_3135556.bin",
    ]
    .iter()
    .collect();
    std::fs::read(path).expect("the encrypted vector is readable")
}

#[test]
fn a_stream_encrypted_with_the_test_key_decrypts_to_the_original_bytes() {
    assert_eq!(
        decrypt_stream(TrackId::new(TRACK_ID), &test_key(), encrypted()),
        plaintext()
    );
}

#[test]
fn only_every_third_full_chunk_is_encrypted() {
    let encrypted = encrypted();
    let plaintext = plaintext();
    assert_ne!(encrypted[..2048], plaintext[..2048]);
    assert_eq!(encrypted[2048..6144], plaintext[2048..6144]);
    assert_ne!(encrypted[6144..8192], plaintext[6144..8192]);
    assert_eq!(encrypted[8192..], plaintext[8192..]);
}

#[test]
fn a_trailing_partial_chunk_is_left_as_it_is_even_at_an_encrypted_position() {
    let short: Vec<u8> = plaintext()[..1000].to_vec();

    assert_eq!(
        decrypt_stream(TrackId::new(TRACK_ID), &test_key(), short.clone()),
        short
    );
}

#[test]
fn each_track_has_its_own_key() {
    let decrypted = decrypt_stream(TrackId::new(TRACK_ID + 1), &test_key(), encrypted());

    assert_ne!(decrypted[..2048], plaintext()[..2048]);
}

#[test]
fn a_key_that_does_not_match_the_fingerprint_is_refused() {
    let fingerprint = KeyFingerprint::from_hex(TEST_KEY_FINGERPRINT).expect("a valid fingerprint");

    assert!(StreamKey::verified(b"odn-test-key-017", &fingerprint).is_none());
    assert!(StreamKey::verified(b"odn-test-key", &fingerprint).is_none());
}

#[test]
fn a_fingerprint_must_be_64_hex_digits() {
    assert!(KeyFingerprint::from_hex("4f2c").is_none());
    assert!(KeyFingerprint::from_hex(&"g".repeat(64)).is_none());
}

#[test]
fn the_production_fingerprint_is_well_formed() {
    let production = KeyFingerprint::production();

    assert!(StreamKey::verified(TEST_KEY, &production).is_none());
}
