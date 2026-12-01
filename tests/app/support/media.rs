//! Synthetic media: a short FLAC encrypted with a test key, never with
//! Deezer's, and the web player's key source standing in for Deezer's.

use std::future::Future;
use std::pin::Pin;

use blowfish::Blowfish;
use cbc::cipher::block_padding::NoPadding;
use cbc::cipher::{BlockModeEncrypt, KeyIvInit};
use md5::{Digest, Md5};
use odn::deezer::{KeySource, KeySourceError};

/// The key the synthetic media is encrypted with.
pub const TEST_KEY: &str = "odn-test-key-016";
/// SHA-256 of [`TEST_KEY`].
pub const TEST_KEY_FINGERPRINT: &str =
    "4f2cbfad4aa3300574b4ac0468973aaa958d0911abefe652e8b1e5132aea215b";

pub const SAMPLE_RATE: u32 = 8000;
pub const CHANNELS: usize = 2;
const FRAMES_PER_BLOCK: usize = 4000;

/// A Track's media as the CDN serves it, and the samples it must decode to.
pub struct SyntheticMedia {
    pub encrypted: Vec<u8>,
    pub samples: Vec<f32>,
}

/// `seconds` of 16-bit stereo FLAC at 8 kHz, encrypted for Track `track_id`
/// with [`TEST_KEY`].
pub fn synthetic_media(track_id: u64, seconds: usize) -> SyntheticMedia {
    synthetic_media_of(track_id, seconds, |frame, channel| {
        ((frame * 7 + channel * 5000) % 20000) as i16 - 10000
    })
}

/// Like [`synthetic_media`], each sample being `sample(frame, channel)`.
pub fn synthetic_media_of(
    track_id: u64,
    seconds: usize,
    sample: impl Fn(usize, usize) -> i16,
) -> SyntheticMedia {
    let frames = seconds * SAMPLE_RATE as usize;
    let values: Vec<i16> = (0..frames * CHANNELS)
        .map(|index| sample(index / CHANNELS, index % CHANNELS))
        .collect();
    let samples = values
        .iter()
        .map(|&value| f32::from(value) / 32768.0)
        .collect();
    SyntheticMedia {
        encrypted: encrypt(track_id, flac(&values, frames)),
        samples,
    }
}

/// MP3 is decoded at this rate, unlike the FLAC media.
pub const MP3_SAMPLE_RATE: u32 = 44100;
/// Samples in one MPEG-1 Layer III frame.
const MP3_FRAME_SAMPLES: usize = 1152;

/// About `seconds` of silent mono MP3, as Deezer serves a Track without
/// lossless media, encrypted for Track `track_id` with [`TEST_KEY`].
pub fn synthetic_mp3(track_id: u64, seconds: usize) -> SyntheticMedia {
    let frames = seconds * MP3_SAMPLE_RATE as usize / MP3_FRAME_SAMPLES;
    // MPEG-1 Layer III, no CRC, 128 kbit/s, 44.1 kHz, no padding, mono.
    let header = [0xff, 0xfb, 0x90, 0xc0];
    let frame_length = 144 * 128_000 / MP3_SAMPLE_RATE as usize;
    // Side information and main data all zero: every granule is silence.
    let mut frame = header.to_vec();
    frame.resize(frame_length, 0);
    SyntheticMedia {
        encrypted: encrypt(track_id, frame.repeat(frames)),
        samples: vec![0.0; frames * MP3_FRAME_SAMPLES],
    }
}

/// A FLAC stream of verbatim subframes: the simplest valid encoding.
fn flac(values: &[i16], frames: usize) -> Vec<u8> {
    let mut stream = b"fLaC".to_vec();
    // The last metadata block, STREAMINFO, 34 bytes long.
    stream.extend([0x80, 0, 0, 34]);
    let block = FRAMES_PER_BLOCK as u16;
    stream.extend(block.to_be_bytes());
    stream.extend(block.to_be_bytes());
    // Minimum and maximum frame sizes: unknown.
    stream.extend([0; 6]);
    let packed =
        (u64::from(SAMPLE_RATE) << 44) | ((CHANNELS as u64 - 1) << 41) | (15 << 36) | frames as u64;
    stream.extend(packed.to_be_bytes());
    // No MD5 of the audio.
    stream.extend([0; 16]);

    for (number, block_values) in values.chunks(FRAMES_PER_BLOCK * CHANNELS).enumerate() {
        let block_frames = block_values.len() / CHANNELS;
        let mut frame = vec![
            0xff,
            0xf8,
            // Block size in 16 bits after the header; 8 kHz.
            0x74,
            // Independent channels; 16 bits per sample.
            ((CHANNELS as u8 - 1) << 4) | 0x08,
            u8::try_from(number).expect("few enough frames for one UTF-8 byte"),
        ];
        frame.extend((block_frames as u16 - 1).to_be_bytes());
        frame.push(crc8(&frame));
        for channel in 0..CHANNELS {
            // A verbatim subframe.
            frame.push(0x02);
            for value in block_values.iter().skip(channel).step_by(CHANNELS) {
                frame.extend(value.to_be_bytes());
            }
        }
        frame.extend(crc16(&frame).to_be_bytes());
        stream.extend(frame);
    }
    stream
}

fn crc8(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |crc, &byte| {
        (0..8).fold(crc ^ byte, |crc, _| {
            if crc & 0x80 != 0 {
                (crc << 1) ^ 0x07
            } else {
                crc << 1
            }
        })
    })
}

fn crc16(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0, |crc, &byte| {
        (0..8).fold(crc ^ (u16::from(byte) << 8), |crc, _| {
            if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x8005
            } else {
                crc << 1
            }
        })
    })
}

/// `BF_CBC_STRIPE` the other way round, written here independently of the
/// player's decryption.
fn encrypt(track_id: u64, mut stream: Vec<u8>) -> Vec<u8> {
    let hex: Vec<u8> = Md5::digest(track_id.to_string())
        .iter()
        .flat_map(|byte| format!("{byte:02x}").into_bytes())
        .collect();
    let key: Vec<u8> = (0..16)
        .map(|index| hex[index] ^ hex[index + 16] ^ TEST_KEY.as_bytes()[index])
        .collect();
    for chunk in stream.chunks_mut(2048).step_by(3) {
        if chunk.len() == 2048 {
            let length = chunk.len();
            cbc::Encryptor::<Blowfish>::new_from_slices(&key, &[0, 1, 2, 3, 4, 5, 6, 7])
                .expect("valid key and IV")
                .encrypt_padded::<NoPadding>(chunk, length)
                .expect("whole blocks");
        }
    }
    stream
}

/// A web player script holding [`TEST_KEY`] the way Deezer's holds its key:
/// two URL-encoded arrays of eight bytes, each reversed, then interleaved.
pub fn web_player_script() -> String {
    let key = TEST_KEY.as_bytes();
    let array = |parity: usize| {
        let bytes: Vec<String> = (0..8)
            .rev()
            .map(|index| format!("0x{:02x}", key[index * 2 + parity]))
            .collect();
        format!("%5B{}%5D", bytes.join("%2C"))
    };
    format!(
        "var a=decodeURIComponent(\"{}\"),b=decodeURIComponent(\"{}\");",
        array(0),
        array(1)
    )
}

/// What the web player hands out when the player asks it for the key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebPlayerKey {
    /// [`TEST_KEY`].
    Test,
    /// A key that does not match the fingerprint, as when Deezer changes it.
    Changed,
    /// Nothing: the key could not be found in the web player.
    Missing,
}

impl KeySource for WebPlayerKey {
    fn fetch(&self) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, KeySourceError>> + Send>> {
        let result = match self {
            Self::Test => Ok(TEST_KEY.as_bytes().to_vec()),
            Self::Changed => Ok(b"not-the-test-key".to_vec()),
            Self::Missing => Err(KeySourceError::new("no key in the web player")),
        };
        Box::pin(async move { result })
    }
}
