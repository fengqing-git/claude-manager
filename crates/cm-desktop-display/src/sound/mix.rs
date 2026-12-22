//! From an app's samples to the speaker's: any channel layout to stereo, several apps into one.

use pulseaudio::protocol::{ChannelMap, ChannelPosition, ChannelVolume, SampleFormat, Volume};

use super::{BLOCK_FRAMES, CHANNELS};

/// What the apps play in one block, before it is cut to 16 bits.
pub(super) struct Mix {
    samples: Box<[f32]>,
}

impl Mix {
    pub fn new() -> Self {
        Self {
            samples: vec![0.0; BLOCK_FRAMES * CHANNELS].into_boxed_slice(),
        }
    }

    pub fn clear(&mut self) {
        self.samples.fill(0.0);
    }

    pub fn samples(&mut self) -> &mut [f32] {
        &mut self.samples
    }

    /// 16-bit little-endian samples; `None` when all of them are silent.
    pub fn finish(&self) -> Option<Vec<u8>> {
        let mut is_silent = true;
        let mut bytes = Vec::with_capacity(self.samples.len() * 2);
        for sample in &self.samples {
            // `as` keeps to the range of 16 bits, and makes 0 of what is not a number.
            let value = (sample * 32768.0).round() as i16;
            is_silent &= value == 0;
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        (!is_silent).then_some(bytes)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Format {
    F32,
    S16,
}

impl Format {
    /// Those Chromium uses; an app asking for another is told it is not supported.
    pub fn of(format: SampleFormat) -> Option<Self> {
        match format {
            SampleFormat::Float32Le => Some(Self::F32),
            SampleFormat::S16Le => Some(Self::S16),
            _ => None,
        }
    }

    pub fn bytes(self) -> usize {
        match self {
            Self::F32 => 4,
            Self::S16 => 2,
        }
    }
}

/// How loud each of an app's channels is on the left and on the right.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Gains(Vec<[f32; CHANNELS]>);

impl Gains {
    /// Every channel at its volume; turned down together when one side could otherwise exceed
    /// full scale, as PulseAudio does.
    pub fn new(map: &ChannelMap, volume: Option<&ChannelVolume>, is_muted: bool) -> Self {
        let mut gains: Vec<[f32; CHANNELS]> = map.into_iter().map(position_gains).collect();
        let loudest = (0..CHANNELS)
            .map(|side| gains.iter().map(|gain| gain[side]).sum::<f32>())
            .fold(1.0, f32::max);
        for (channel, gain) in gains.iter_mut().enumerate() {
            let volume = volume
                .and_then(|volume| volume.channels().get(channel))
                .map_or(1.0, Volume::to_linear);
            let volume = if is_muted { 0.0 } else { volume.min(1.0) };
            for side in gain {
                *side *= volume / loudest;
            }
        }
        Self(gains)
    }

    pub fn channels(&self) -> usize {
        self.0.len()
    }

    /// Adds interleaved `bytes` of whole frames to `mix`, from its first frame on.
    pub fn add(&self, format: Format, mut bytes: impl Iterator<Item = u8>, mix: &mut [f32]) {
        for frame in mix.as_chunks_mut::<CHANNELS>().0 {
            for gain in &self.0 {
                let Some(sample) = next_sample(format, &mut bytes) else {
                    return;
                };
                for (out, gain) in frame.iter_mut().zip(gain) {
                    *out += sample * gain;
                }
            }
        }
    }
}

fn next_sample(format: Format, bytes: &mut impl Iterator<Item = u8>) -> Option<f32> {
    let sample = match format {
        Format::F32 => {
            f32::from_le_bytes([bytes.next()?, bytes.next()?, bytes.next()?, bytes.next()?])
        }
        Format::S16 => f32::from(i16::from_le_bytes([bytes.next()?, bytes.next()?])) / 32768.0,
    };
    Some(if sample.is_finite() { sample } else { 0.0 })
}

/// Left and right of one speaker position. The low-frequency channel is left out, as usual.
fn position_gains(position: ChannelPosition) -> [f32; CHANNELS] {
    use ChannelPosition as P;
    const SIDE: f32 = std::f32::consts::FRAC_1_SQRT_2;
    match position {
        P::Mono => [1.0, 1.0],
        P::FrontLeft => [1.0, 0.0],
        P::FrontRight => [0.0, 1.0],
        P::FrontLeftOfCenter | P::SideLeft | P::RearLeft | P::TopFrontLeft | P::TopRearLeft => {
            [SIDE, 0.0]
        }
        P::FrontRightOfCenter
        | P::SideRight
        | P::RearRight
        | P::TopFrontRight
        | P::TopRearRight => [0.0, SIDE],
        P::Lfe => [0.0, 0.0],
        _ => [SIDE, SIDE],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f32s(samples: &[f32]) -> Vec<u8> {
        samples.iter().flat_map(|s| s.to_le_bytes()).collect()
    }

    fn s16s(bytes: &[u8]) -> Vec<i16> {
        let (samples, _) = bytes.as_chunks::<2>();
        samples.iter().map(|b| i16::from_le_bytes(*b)).collect()
    }

    fn mixed(gains: &Gains, format: Format, bytes: Vec<u8>) -> Vec<i16> {
        let mut mix = Mix::new();
        gains.add(format, bytes.into_iter(), mix.samples());
        mix.finish().map(|bytes| s16s(&bytes)).unwrap_or_default()
    }

    #[test]
    fn stereo_comes_through_bit_by_bit() {
        let gains = Gains::new(&ChannelMap::stereo(), None, false);
        let samples = [1i16, -1, 12_345, -12_345, i16::MAX, i16::MIN];
        let bytes = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        assert_eq!(mixed(&gains, Format::S16, bytes)[..6], samples);
        let as_floats: Vec<f32> = samples.iter().map(|s| f32::from(*s) / 32768.0).collect();
        assert_eq!(mixed(&gains, Format::F32, f32s(&as_floats))[..6], samples);
    }

    #[test]
    fn mono_is_heard_on_both_sides_and_surround_never_clips() {
        let mono = Gains::new(&ChannelMap::mono(), None, false);
        assert_eq!(
            mixed(&mono, Format::F32, f32s(&[0.5, -0.25]))[..4],
            [16_384, 16_384, -8192, -8192]
        );
        use ChannelPosition as P;
        let map = ChannelMap::new([
            P::FrontLeft,
            P::FrontRight,
            P::FrontCenter,
            P::Lfe,
            P::SideLeft,
            P::SideRight,
        ]);
        let surround = Gains::new(&map, None, false);
        let all_full = mixed(&surround, Format::F32, f32s(&[1.0; 6]));
        assert!(all_full[0] >= 32_766 && all_full[1] >= 32_766);
        let bass = mixed(
            &surround,
            Format::F32,
            f32s(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0]),
        );
        assert!(
            bass.is_empty(),
            "nothing of the low-frequency channel alone"
        );
        let left = mixed(
            &surround,
            Format::F32,
            f32s(&[1.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
        );
        assert!(left[0] > 10_000 && left[1] == 0);
    }

    #[test]
    fn silence_volume_and_broken_samples() {
        let stereo = ChannelMap::stereo();
        let plain = Gains::new(&stereo, None, false);
        assert!(mixed(&plain, Format::F32, f32s(&[0.0; 64])).is_empty());
        let odd = f32s(&[f32::NAN, 0.5, f32::INFINITY, 4.0]);
        assert_eq!(mixed(&plain, Format::F32, odd)[..4], [0, 16_384, 0, 32_767]);
        let muted = Gains::new(&stereo, None, true);
        assert!(mixed(&muted, Format::F32, f32s(&[0.5; 4])).is_empty());
        let mut half = ChannelVolume::empty();
        half.push(Volume::from_u32_clamped(0x8000));
        half.push(Volume::NORM);
        let half = Gains::new(&stereo, Some(&half), false);
        assert_eq!(
            mixed(&half, Format::F32, f32s(&[0.5, 0.5]))[..2],
            [2048, 16_384]
        );
    }

    #[test]
    fn two_apps_are_heard_together() {
        let gains = Gains::new(&ChannelMap::stereo(), None, false);
        let mut mix = Mix::new();
        gains.add(Format::F32, f32s(&[0.25, 0.75]).into_iter(), mix.samples());
        gains.add(Format::F32, f32s(&[0.25, 0.75]).into_iter(), mix.samples());
        let bytes = mix.finish().unwrap();
        assert_eq!(s16s(&bytes)[..3], [16_384, 32_767, 0]);
        mix.clear();
        assert!(mix.finish().is_none());
    }
}
