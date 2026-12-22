//! The one speaker, as an ordinary Linux computer describes its own: no brand, and nothing that
//! says where the sound really goes. There is no microphone.

use std::ffi::CString;

use cm_desktop_wire::SOUND_RATE;
use pulseaudio::protocol::{
    ChannelMap, ChannelVolume, DEFAULT_SINK, FormatEncoding, FormatInfo, Prop, Props, SampleFormat,
    SampleSpec, ServerInfo, SinkFlags, SinkInfo, SinkState, Volume,
};

use super::CHANNELS;

pub(super) const SPEAKER_INDEX: u32 = 0;
const SPEAKER_NAME: &std::ffi::CStr = c"alsa_output.platform-sound.analog-stereo";
const SPEAKER_DESCRIPTION: &std::ffi::CStr = c"Built-in Audio Analog Stereo";

pub(super) fn speaker_name() -> CString {
    SPEAKER_NAME.to_owned()
}

/// Whether a client that names a speaker, or none, means this one.
pub(super) fn is_speaker(index: Option<u32>, name: Option<&CString>) -> bool {
    match (index, name) {
        (Some(index), _) => index == SPEAKER_INDEX,
        (None, Some(name)) => {
            name.as_c_str() == SPEAKER_NAME || name.as_c_str() == DEFAULT_SINK || name.is_empty()
        }
        (None, None) => true,
    }
}

fn sample_spec() -> SampleSpec {
    SampleSpec {
        format: SampleFormat::Float32Le,
        channels: CHANNELS as u8,
        sample_rate: SOUND_RATE,
    }
}

pub(super) fn server_info() -> ServerInfo {
    ServerInfo {
        server_name: Some(c"pulseaudio".to_owned()),
        server_version: Some(c"17.0".to_owned()),
        sample_spec: sample_spec(),
        default_sink_name: Some(speaker_name()),
        channel_map: ChannelMap::stereo(),
        ..ServerInfo::default()
    }
}

pub(super) fn speaker_info(is_running: bool, latency_micros: u64) -> SinkInfo {
    let mut props = Props::new();
    props.set(Prop::DeviceDescription, SPEAKER_DESCRIPTION);
    props.set(Prop::DeviceClass, c"sound");
    props.set(Prop::DeviceIconName, c"audio-card");
    SinkInfo {
        index: SPEAKER_INDEX,
        name: speaker_name(),
        description: Some(SPEAKER_DESCRIPTION.to_owned()),
        props,
        state: if is_running {
            SinkState::Running
        } else {
            SinkState::Idle
        },
        sample_spec: sample_spec(),
        channel_map: ChannelMap::stereo(),
        cvolume: ChannelVolume::norm(CHANNELS as u8),
        flags: SinkFlags::LATENCY | SinkFlags::DECIBEL_VOLUME,
        actual_latency: latency_micros,
        configured_latency: latency_micros,
        base_volume: Volume::NORM,
        formats: vec![FormatInfo::new(FormatEncoding::Pcm)],
        ..SinkInfo::default()
    }
}
