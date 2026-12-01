//! `BF_CBC_STRIPE`, the encryption of Deezer's media streams. Decrypted in
//! memory only (ADR 0001).

use blowfish::Blowfish;
use cbc::cipher::block_padding::NoPadding;
use cbc::cipher::{BlockModeDecrypt, KeyIvInit};
use md5::{Digest, Md5};

use super::{StreamKey, TrackId};

/// The stream is cut into chunks of this size.
pub const CHUNK: usize = 2048;
/// Every chunk whose index is a multiple of this is encrypted.
const ENCRYPTED_EVERY: u64 = 3;
/// Reset for every encrypted chunk.
const IV: [u8; 8] = [0, 1, 2, 3, 4, 5, 6, 7];

/// Decrypts the media stream of Track `track_id`, in place.
pub fn decrypt_stream(track_id: TrackId, key: &StreamKey, mut stream: Vec<u8>) -> Vec<u8> {
    let cipher = TrackCipher::new(track_id, key);
    for (index, chunk) in stream.chunks_mut(CHUNK).enumerate() {
        cipher.decrypt_chunk(index as u64, chunk);
    }
    stream
}

/// Decrypts one Track's stream a chunk at a time, as it arrives.
pub struct TrackCipher {
    key: [u8; 16],
}

impl TrackCipher {
    pub fn new(track_id: TrackId, key: &StreamKey) -> Self {
        Self {
            key: track_key(track_id, key),
        }
    }

    /// Decrypts `chunk`, the one at `index` in the stream, in place.
    pub fn decrypt_chunk(&self, index: u64, chunk: &mut [u8]) {
        // A trailing partial chunk is never encrypted, whatever its index.
        if index.is_multiple_of(ENCRYPTED_EVERY) && chunk.len() == CHUNK {
            cbc::Decryptor::<Blowfish>::new_from_slices(&self.key, &IV)
                .expect("a 16-byte Blowfish key and an 8-byte IV are valid")
                .decrypt_padded::<NoPadding>(chunk)
                .expect("a full chunk is a whole number of Blowfish blocks");
        }
    }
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
