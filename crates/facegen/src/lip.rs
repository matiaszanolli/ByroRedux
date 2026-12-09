//! Fallout 3, New Vegas and Skyrim voice curves. Byte-level zero runs compress
//! 33-float rows at 30 Hz. The signed first frame accounts for anticipation
//! before the audio starts.

/// The 16 FaceGen phonemes in curve order. Classic Fallout names the Eee
/// target "Ee".
pub const PHONEMES: [&str; 16] = [
    "Aah", "BigAah", "BMP", "ChJSh", "DST", "Ee", "Eh", "FV",
    "I", "K", "N", "Oh", "OohQ", "R", "Th", "W",
];

use crate::SpeechRefusal;

const ROW_BYTES: usize = 33 * size_of::<f32>();
const HEADER_BYTES: usize = 12;
const TIMING_BYTES: usize = 8;
// The size word includes 16 bytes in addition to the decoded payload.
const SIZE_BIAS: usize = 16;
const FRAMES_PER_SECOND: f64 = 30.0;

/// Sampled phoneme curves from a compressed FaceGen voice clip.
pub struct LipClip {
    first_frame: i32,
    frames: Vec<[f32; PHONEMES.len()]>,
}

/// Original name for the New Vegas reader.
pub type FnvLip = LipClip;
/// Original name for the shared Fallout reader.
pub type FalloutLip = LipClip;

impl LipClip {
    /// Decode a clip. A `(version, flags)` pair other than Fallout's `(1, 1)` and Skyrim's
    /// `(1, 13)` is [`SpeechRefusal::Unsupported`] (Skyrim's creature voices ship `(1, 9)`, #7890);
    /// bytes inconsistent with the accepted layout are [`SpeechRefusal::Defective`].
    pub fn parse(bytes: &[u8]) -> Result<Self, SpeechRefusal> {
        const TRUNCATED: SpeechRefusal = SpeechRefusal::Defective("truncated");
        let (header, mut input) = bytes.split_at_checked(HEADER_BYTES).ok_or(TRUNCATED)?;
        let [version, size, flags] = std::array::from_fn(|i| {
            u32::from_le_bytes(header[i * 4..i * 4 + 4].try_into().expect("fixed header"))
        });
        let timing_bytes = match (version, flags) {
            (1, 1) => TIMING_BYTES,
            // Skyrim adds a compressed u32 phoneme count after the first frame.
            (1, 13) => TIMING_BYTES + 4,
            _ => return Err(SpeechRefusal::Unsupported),
        };
        let frame_bytes = (size as usize)
            .checked_sub(SIZE_BIAS + timing_bytes)
            .ok_or(SpeechRefusal::Defective("the size word is smaller than the timing block"))?;
        let count = frame_bytes / ROW_BYTES;
        if count == 0 || count > u16::MAX as usize || frame_bytes % ROW_BYTES != 0 {
            return Err(SpeechRefusal::Defective("the size word is not a whole number of frames"));
        }
        let mut decoded = Vec::new();
        let expected = timing_bytes + frame_bytes;
        // A zero byte is an escape followed by the number of zero *bytes*.
        // The first runs occur in the frame count, before the float rows.
        while let Some((&byte, rest)) = input.split_first() {
            if decoded.len() == expected {
                return Err(SpeechRefusal::Defective("bytes past the declared size"));
            }
            input = rest;
            if byte == 0 {
                let run = u16::from_le_bytes(input.first_chunk().copied().ok_or(TRUNCATED)?) as usize;
                if run == 0 || run > expected - decoded.len() {
                    return Err(SpeechRefusal::Defective("a zero run is empty or overruns the size"));
                }
                decoded.resize(decoded.len() + run, 0);
                input = &input[2..];
            } else {
                decoded.push(byte);
            }
        }
        if decoded.len() != expected {
            return Err(TRUNCATED);
        }
        let declared = u32::from_le_bytes(decoded[..4].try_into().expect("decoded frame count"));
        if declared as usize != count {
            return Err(SpeechRefusal::Defective("the frame count disagrees with the size word"));
        }
        if timing_bytes > TIMING_BYTES
            && decoded[TIMING_BYTES..timing_bytes] != (PHONEMES.len() as u32).to_le_bytes()
        {
            return Err(SpeechRefusal::Defective("the phoneme count is not 16"));
        }
        let first_frame = i32::from_le_bytes(
            decoded[4..TIMING_BYTES].try_into().expect("decoded first frame"),
        );
        let mut frames = Vec::with_capacity(count);
        for row in decoded[timing_bytes..].as_chunks::<ROW_BYTES>().0 {
            let weights = std::array::from_fn(|i| {
                f32::from_le_bytes(row[i * 4..i * 4 + 4].try_into().expect("fixed row"))
            });
            if weights.iter().any(|weight| !weight.is_finite()) {
                return Err(SpeechRefusal::Defective("a weight is not finite"));
            }
            frames.push(weights.map(|weight| weight.clamp(0.0, 1.0)));
        }
        Ok(Self { first_frame, frames })
    }

    /// Interpolate at the segment's actual playback position.
    pub fn sample(&self, seconds: f64) -> [f32; PHONEMES.len()] {
        let frame = seconds * FRAMES_PER_SECOND - f64::from(self.first_frame);
        let neutral = [0.0; PHONEMES.len()];
        if !frame.is_finite() || frame < 0.0 || frame >= self.frames.len() as f64 {
            return neutral;
        }
        let index = frame as usize;
        let fraction = frame.fract() as f32;
        let here = &self.frames[index];
        let next = self.frames.get(index + 1).unwrap_or(&neutral);
        std::array::from_fn(|i| here[i] + (next[i] - here[i]) * fraction)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_runs_cover_timing_and_sample_bytes() {
        let frame_bytes = 256 * ROW_BYTES;
        let size = (SIZE_BIAS + TIMING_BYTES + frame_bytes) as u32;
        let mut bytes = [1_u32, size, 1].map(u32::to_le_bytes).concat();
        // The frame count is 256 and the first frame is zero. The second run
        // crosses into the low two bytes of the first Aah weight (1.0).
        bytes.extend([0, 1, 0, 1, 0, 8, 0, 0x80, 0x3f, 0]);
        bytes.extend(((frame_bytes - 4) as u16).to_le_bytes());

        let clip = FalloutLip::parse(&bytes).expect("compressed timing and sample rows");
        let mut onset = [0.0; PHONEMES.len()];
        onset[0] = 1.0;
        assert_eq!(clip.sample(0.0), onset);
        assert_eq!(clip.sample(1.0 / FRAMES_PER_SECOND), [0.0; PHONEMES.len()]);
    }

    /// #7889 — an unaccepted `(version, flags)` pair is another layout (Skyrim's creature voices
    /// ship `(1, 9)`, #7890); a truncated clip in an accepted one is defective.
    #[test]
    fn refusals_tell_another_layout_from_a_defective_clip() {
        let size = (SIZE_BIAS + TIMING_BYTES + ROW_BYTES) as u32;
        let creature = [1_u32, size, 9].map(u32::to_le_bytes).concat();
        assert_eq!(LipClip::parse(&creature).err(), Some(SpeechRefusal::Unsupported));

        let mut truncated = [1_u32, size, 1].map(u32::to_le_bytes).concat();
        truncated.extend([1, 0, 0]);
        assert!(matches!(LipClip::parse(&truncated), Err(SpeechRefusal::Defective(_))));
    }
}
