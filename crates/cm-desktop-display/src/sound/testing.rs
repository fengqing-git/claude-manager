//! The other end of the server for its tests: what an app's sound library sends, made with the
//! protocol crate's own client side, and what it reads of the answers.

use std::time::SystemTime;

use pulseaudio::protocol::stream::{BufferAttr, StreamFlags};
use pulseaudio::protocol::{
    AuthParams, ChannelMap, Command, CommandReply, CorkStreamParams, CreatePlaybackStreamReply,
    LatencyParams, PlaybackStreamParams, Prop, Props, SampleFormat, SampleSpec,
    read_command_message, read_reply_message, write_command_message,
};

pub(super) const VERSION: u16 = 35;
/// What Chromium writes at once, in frames.
pub(super) const BUFFER: usize = 512;

pub(super) fn command(seq: u32, command: &Command) -> Vec<u8> {
    let mut bytes = Vec::new();
    write_command_message(&mut bytes, seq, command, VERSION).unwrap();
    bytes
}

pub(super) fn samples(channel: u32, samples: &[u8]) -> Vec<u8> {
    let mut packet = packet_header(samples.len() as u32, channel, 0);
    packet.extend_from_slice(samples);
    packet
}

pub(super) fn packet_header(length: u32, channel: u32, flags: u32) -> Vec<u8> {
    [length, channel, 0, 0, flags]
        .iter()
        .flat_map(|word| word.to_be_bytes())
        .collect()
}

pub(super) fn auth() -> Vec<u8> {
    let params = AuthParams {
        version: VERSION,
        supports_shm: true,
        supports_memfd: true,
        cookie: vec![7; 256],
    };
    command(1, &Command::Auth(params))
}

/// A paused stream as Chromium asks for it: floats, three buffers ahead.
pub(super) fn params(channel_map: ChannelMap) -> PlaybackStreamParams {
    let channels = channel_map.num_channels();
    let buffer = (BUFFER * 4 * usize::from(channels)) as u32;
    let mut props = Props::new();
    props.set(Prop::MediaName, c"Playback");
    PlaybackStreamParams {
        sample_spec: SampleSpec {
            format: SampleFormat::Float32Le,
            channels,
            sample_rate: 48_000,
        },
        channel_map,
        buffer_attr: BufferAttr {
            max_length: u32::MAX,
            target_length: buffer * 6,
            pre_buffering: u32::MAX,
            minimum_request_length: buffer,
            fragment_size: 0,
        },
        props,
        flags: StreamFlags {
            start_corked: true,
            adjust_latency: true,
            ..StreamFlags::default()
        },
        ..PlaybackStreamParams::default()
    }
}

pub(super) fn cork(seq: u32, channel: u32, cork: bool) -> Vec<u8> {
    command(
        seq,
        &Command::CorkPlaybackStream(CorkStreamParams { channel, cork }),
    )
}

pub(super) fn latency(seq: u32, channel: u32) -> Vec<u8> {
    let now = SystemTime::UNIX_EPOCH;
    command(
        seq,
        &Command::GetPlaybackLatency(LatencyParams { channel, now }),
    )
}

/// What the server said, in order.
#[derive(Debug, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub(super) enum Said {
    /// A reply to this request; its bytes are read with [`reply`].
    Reply(u32, Vec<u8>),
    Error(u32, u32),
    Command(Command),
}

pub(super) fn read_all(mut bytes: &[u8]) -> Vec<Said> {
    let mut said = Vec::new();
    while let Some(length) = bytes.first_chunk::<4>() {
        let (packet, rest) = bytes.split_at(20 + u32::from_be_bytes(*length) as usize);
        bytes = rest;
        let word = |at: usize| u32::from_be_bytes(packet[at..at + 4].try_into().unwrap());
        assert_eq!(word(4), u32::MAX, "the server only sends commands");
        said.push(match word(21) {
            0 => Said::Error(word(26), word(31)),
            2 => Said::Reply(word(26), packet.to_vec()),
            _ => Said::Command(read_command_message(&mut &*packet, VERSION).unwrap().1),
        });
    }
    said
}

pub(super) fn reply<R: CommandReply>(said: &Said) -> R {
    match said {
        Said::Reply(_, packet) => read_reply_message(&mut &packet[..], VERSION).unwrap().1,
        other => panic!("not a reply: {other:?}"),
    }
}

pub(super) fn created(said: &[Said]) -> CreatePlaybackStreamReply {
    let [answer] = said else {
        panic!("one answer was expected: {said:?}");
    };
    reply(answer)
}

/// `frames` stereo frames from the `from`th on, each unlike its neighbours, and the same as the
/// 16-bit samples this computer gets.
pub(super) fn known_sound(from: usize, frames: usize) -> (Vec<u8>, Vec<u8>) {
    let mut floats = Vec::new();
    let mut shorts = Vec::new();
    for frame in from..from + frames {
        let left = (frame * 37 % 60_000) as i32 - 30_000;
        let right = (frame * 101 % 50_000) as i32 - 25_000;
        for sample in [left, right] {
            floats.extend_from_slice(&(sample as f32 / 32768.0).to_le_bytes());
            shorts.extend_from_slice(&(sample as i16).to_le_bytes());
        }
    }
    (floats, shorts)
}
