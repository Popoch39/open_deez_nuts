//! `BF_CBC_STRIPE`, the encryption of Deezer's media streams. Decrypted in
//! memory only (ADR 0001).

use blowfish::Blowfish;
use cbc::cipher::block_padding::NoPadding;
use cbc::cipher::{BlockModeDecrypt, KeyIvInit};
use md5::{Digest, Md5};

use super::{StreamKey, TrackId};

/// The stream is cut into chunks of this size.
const CHUNK: usize = 2048;
/// Every chunk whose index is a multiple of this is encrypted.
const ENCRYPTED_EVERY: usize = 3;
/// Reset for every encrypted chunk.
const IV: [u8; 8] = [0, 1, 2, 3, 4, 5, 6, 7];

/// Decrypts the media stream of Track `track_id`, in place.
pub fn decrypt_stream(track_id: TrackId, key: &StreamKey, mut stream: Vec<u8>) -> Vec<u8> {
    let track_key = track_key(track_id, key);
    for (index, chunk) in stream.chunks_mut(CHUNK).enumerate() {
        // A trailing partial chunk is never encrypted, whatever its index.
        if index % ENCRYPTED_EVERY == 0 && chunk.len() == CHUNK {
            cbc::Decryptor::<Blowfish>::new_from_slices(&track_key, &IV)
                .expect("a 16-byte Blowfish key and an 8-byte IV are valid")
                .decrypt_padded::<NoPadding>(chunk)
                .expect("a full chunk is a whole number of Blowfish blocks");
        }
    }
    stream
}

/// Each Track has its own key: the hex MD5 of its id, folded in half and
/// mixed with the stream key.
fn track_key(track_id: TrackId, key: &StreamKey) -> [u8; 16] {
    let digest = Md5::digest(track_id.to_string().as_bytes());
    let hex: Vec<u8> = digest
        .iter()
        .flat_map(|byte| format!("{byte:02x}").into_bytes())
        .collect();
    std::array::from_fn(|index| hex[index] ^ hex[index + 16] ^ key.bytes()[index])
}
