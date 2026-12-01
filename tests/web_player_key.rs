//! Finding the stream key in the web player's script, on a synthetic script
//! holding a made-up key.

use odn::deezer::key_from_bundle;

/// `abcdefgh` and `12345678`, URL-encoded the way the script holds them.
const FIRST: &str = "%5B0x61%2C0x62%2C0x63%2C0x64%2C0x65%2C0x66%2C0x67%2C0x68%5D";
const SECOND: &str = "%5B0x31%2C0x32%2C0x33%2C0x34%2C0x35%2C0x36%2C0x37%2C0x38%5D";

#[test]
fn the_key_is_both_arrays_reversed_then_interleaved() {
    let bundle =
        format!("var a=decodeURIComponent(\"{FIRST}\"),b=decodeURIComponent(\"{SECOND}\");");

    assert_eq!(key_from_bundle(&bundle), Some(*b"h8g7f6e5d4c3b2a1"));
}

#[test]
fn arrays_that_are_not_eight_bytes_long_are_not_the_key() {
    let bundle = format!("{FIRST} %5B0x01%2C0x02%5D {SECOND} %5Bnot%2Cbytes%5D");

    assert_eq!(key_from_bundle(&bundle), Some(*b"h8g7f6e5d4c3b2a1"));
}

#[test]
fn without_exactly_two_arrays_there_is_no_key() {
    assert_eq!(key_from_bundle(FIRST), None);
    assert_eq!(key_from_bundle(&format!("{FIRST}{SECOND}{FIRST}")), None);
}
