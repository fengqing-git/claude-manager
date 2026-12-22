//! Packets on a client's connection: `[length][channel][offset][flags]`, five big-endian words,
//! then `length` bytes: a command, or samples of the stream `channel` names.

use pulseaudio::protocol::{Command, CommandTag, DESCRIPTOR_SIZE, ProtocolError, PulseError};

/// Commands: what PulseAudio itself accepts of a tagged structure.
const MAX_COMMAND: usize = 64 << 10;
/// Samples in one packet; PulseAudio's own library cuts them at 64 KiB.
const MAX_SAMPLES: usize = 256 << 10;
/// Packets that carry no stream's samples.
const NO_CHANNEL: u32 = u32::MAX;
/// A flag that says the bytes are elsewhere, in shared memory, which this server never agrees to.
const SHARED_MEMORY: u32 = 0xFF00_0000;

/// Why a client's connection is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum Refused {
    #[error("a packet too large")]
    TooLarge,
    #[error("samples in shared memory")]
    SharedMemory,
    #[error("something that is not PulseAudio's protocol")]
    Malformed,
    #[error("a command before it said who it is")]
    NotGreeted,
    #[error("too many replies left unread")]
    Unread,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Packet {
    Command(Vec<u8>),
    Samples {
        channel: u32,
        offset: i64,
        seek: u8,
        bytes: Vec<u8>,
    },
}

/// Cuts a client's bytes into packets. Holds at most one packet that is not whole yet.
#[derive(Debug, Default)]
pub(super) struct Inbox {
    bytes: Vec<u8>,
    /// Bytes of packets already handed out.
    taken: usize,
}

impl Inbox {
    pub fn push(&mut self, bytes: &[u8]) {
        self.bytes.drain(..self.taken);
        self.taken = 0;
        self.bytes.extend_from_slice(bytes);
    }

    pub fn next(&mut self) -> Result<Option<Packet>, Refused> {
        let waiting = &self.bytes[self.taken..];
        let Some(header) = waiting.first_chunk::<DESCRIPTOR_SIZE>() else {
            return Ok(None);
        };
        let word = |index: usize| {
            u32::from_be_bytes([
                header[index * 4],
                header[index * 4 + 1],
                header[index * 4 + 2],
                header[index * 4 + 3],
            ])
        };
        let (length, channel, flags) = (word(0) as usize, word(1), word(4));
        let offset = (i64::from(word(2)) << 32) | i64::from(word(3));
        if flags & SHARED_MEMORY != 0 {
            return Err(Refused::SharedMemory);
        }
        let most = if channel == NO_CHANNEL {
            MAX_COMMAND
        } else {
            MAX_SAMPLES
        };
        if length > most {
            return Err(Refused::TooLarge);
        }
        let end = DESCRIPTOR_SIZE + length;
        let Some(bytes) = waiting.get(DESCRIPTOR_SIZE..end).map(<[u8]>::to_vec) else {
            return Ok(None);
        };
        self.taken += end;
        Ok(Some(if channel == NO_CHANNEL {
            Packet::Command(bytes)
        } else {
            Packet::Samples {
                channel,
                offset,
                seek: (flags & 0xFF) as u8,
                bytes,
            }
        }))
    }
}

/// A command's number and the command, or `None` for one this server does not know or do. Only
/// those it answers are parsed at all, and only when whole: the parser reserves as much memory as
/// a value says it has before it looks for the bytes.
pub(super) fn read_command(bytes: &[u8], version: u16) -> Result<(u32, Option<Command>), Refused> {
    let (tag, seq) = match bytes {
        [b'L', a, b, c, d, b'L', e, f, g, h, ..] => (
            u32::from_be_bytes([*a, *b, *c, *d]),
            u32::from_be_bytes([*e, *f, *g, *h]),
        ),
        _ => return Err(Refused::Malformed),
    };
    if !is_answered(tag) {
        return Ok((seq, None));
    }
    if !is_whole(bytes) {
        return Err(Refused::Malformed);
    }
    match Command::read_tag_prefixed(&mut &bytes[..], version) {
        Ok((seq, command)) => Ok((seq, Some(command))),
        Err(ProtocolError::Unimplemented(seq, _)) => Ok((seq, None)),
        Err(_) => Err(Refused::Malformed),
    }
}

/// Whether each value of a tagged structure ends within it.
fn is_whole(mut bytes: &[u8]) -> bool {
    while let Some((tag, value)) = bytes.split_first() {
        let length = match tag {
            // Nothing, false, true, and the marks before a property list and a format.
            b'N' | b'0' | b'1' | b'P' | b'f' => Some(0),
            b'B' => Some(1),
            b'L' | b'V' => Some(4),
            b'a' => Some(6),
            b'R' | b'r' | b'T' | b'U' => Some(8),
            b't' => value.iter().position(|byte| *byte == 0).map(|end| end + 1),
            b'm' => value.first().map(|count| 1 + usize::from(*count)),
            b'v' => value.first().map(|count| 1 + 4 * usize::from(*count)),
            b'x' => value
                .first_chunk()
                .map(|length| 4 + u32::from_be_bytes(*length) as usize),
            _ => None,
        };
        match length.and_then(|length| value.get(length..)) {
            Some(rest) => bytes = rest,
            None => return false,
        }
    }
    true
}

fn is_answered(tag: u32) -> bool {
    use CommandTag as T;
    [
        T::Auth,
        T::SetClientName,
        T::UpdateClientProplist,
        T::Subscribe,
        T::GetServerInfo,
        T::GetSinkInfo,
        T::GetSinkInfoList,
        T::GetSourceInfo,
        T::GetSourceInfoList,
        T::GetCardInfoList,
        T::GetModuleInfoList,
        T::GetClientInfoList,
        T::GetSinkInputInfoList,
        T::GetSourceOutputInfoList,
        T::GetSampleInfoList,
        T::LookupSink,
        T::LookupSource,
        T::CreatePlaybackStream,
        T::DeletePlaybackStream,
        T::CorkPlaybackStream,
        T::FlushPlaybackStream,
        T::PrebufPlaybackStream,
        T::TriggerPlaybackStream,
        T::DrainPlaybackStream,
        T::GetPlaybackLatency,
        T::SetPlaybackStreamBufferAttr,
        T::SetPlaybackStreamName,
        T::UpdatePlaybackStreamProplist,
    ]
    .iter()
    .any(|answered| *answered as u32 == tag)
}

/// The header of a command to a client, and its error reply.
pub(super) fn write_error(out: &mut Vec<u8>, seq: u32, error: PulseError) {
    let mut body = Vec::with_capacity(15);
    for word in [CommandTag::Error as u32, seq, error as u32] {
        body.push(b'L');
        body.extend_from_slice(&word.to_be_bytes());
    }
    for word in [body.len() as u32, NO_CHANNEL, 0, 0, 0] {
        out.extend_from_slice(&word.to_be_bytes());
    }
    out.extend_from_slice(&body);
}
