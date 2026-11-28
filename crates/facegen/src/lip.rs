//! Fallout: New Vegas voice curves. The installed greeting confirms byte-level
//! zero runs and a 33-float row at 30 Hz, with the signed first frame accounting
//! for anticipation before the audio starts.

/// New Vegas FaceGen phonemes in curve order. The head TRI calls the
/// console's Eee phoneme "Ee".
pub const PHONEMES: [&str; 16] = [
    "Aah", "BigAah", "BMP", "ChJSh", "DST", "Ee", "Eh", "FV",
    "I", "K", "N", "Oh", "OohQ", "R", "Th", "W",
];

const ROW_BYTES: usize = 33 * size_of::<f32>();
const HEADER_BYTES: usize = 20;
const SIZE_BIAS: usize = 24;
const FRAMES_PER_SECOND: f64 = 30.0;

/// Sampled phoneme curves from the compressed New Vegas LIP layout.
pub struct FnvLip {
    first_frame: i32,
    frames: Vec<[f32; PHONEMES.len()]>,
}

impl FnvLip {
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let [version, size, flags, timing, first] = std::array::from_fn(|i| {
            bytes.get(i * 4..i * 4 + 4)
                .and_then(|word| word.try_into().ok())
                .map(u32::from_le_bytes)
                .unwrap_or_default()
        });
        let count = (timing & 0xffff) as usize;
        if version != 1 || flags != 1 || timing >> 16 != 3 || count == 0
            || size as usize != SIZE_BIAS + count * ROW_BYTES
        {
            return None;
        }
        let first_frame = first as i32;
        let mut input = bytes.get(HEADER_BYTES..)?;
        let mut decoded = Vec::new();
        let expected = count * ROW_BYTES;
        // A zero byte is an escape followed by the number of zero *bytes*.
        // Runs can cross float boundaries or encode a single zero byte.
        while let Some((&byte, rest)) = input.split_first() {
            if decoded.len() == expected {
                return None;
            }
            input = rest;
            if byte == 0 {
                let run = u16::from_le_bytes(input.first_chunk().copied()?) as usize;
                if run == 0 || run > expected - decoded.len() {
                    return None;
                }
                decoded.resize(decoded.len() + run, 0);
                input = &input[2..];
            } else {
                decoded.push(byte);
            }
        }
        if decoded.len() != expected {
            return None;
        }
        let mut frames = Vec::with_capacity(count);
        for row in decoded.as_chunks::<ROW_BYTES>().0 {
            let weights = std::array::from_fn(|i| {
                f32::from_le_bytes(row[i * 4..i * 4 + 4].try_into().expect("fixed row"))
            });
            if weights.iter().any(|weight| !weight.is_finite()) {
                return None;
            }
            frames.push(weights.map(|weight| weight.clamp(0.0, 1.0)));
        }
        Some(Self { first_frame, frames })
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
