//! The server itself: who is connected, what each plays, and the answers to their commands.

use std::collections::BTreeMap;
use std::time::{Duration, Instant, SystemTime};

use cm_desktop_wire::SOUND_RATE;
use pulseaudio::protocol::{
    AuthReply, Command, CommandReply, CreatePlaybackStreamReply, FormatEncoding, FormatInfo,
    LatencyParams, LookupReply, MAX_VERSION, MIN_VERSION, PlaybackLatency, PlaybackStreamParams,
    PulseError, Request, SetClientNameReply, SetPlaybackStreamBufferAttrReply, Underflow,
    write_ack_message, write_command_message, write_reply_message,
};

use super::clock::Clock;
use super::device;
use super::mix::{Format, Gains, Mix};
use super::packet::{Inbox, Packet, Refused, read_command, write_error};
use super::stream::{Stream, Told};

/// Connections at once. Chromium makes one for each stream, and one more.
const MAX_CLIENTS: usize = 64;
/// Streams at once, of all connections.
const MAX_STREAMS: usize = 64;
/// Replies a client may leave unread, in bytes.
const MAX_UNREAD: usize = 256 << 10;
/// Assumed until this computer says how long sound takes to be heard there.
const FIRST_DELAY: Duration = Duration::from_millis(60);
/// What the server says of its own accord carries no request's number.
const NO_REQUEST: u32 = u32::MAX;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ClientId(u32);

/// 20 ms of what all apps play, as `cm_desktop_wire` carries it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Block {
    pub position: u64,
    pub samples: Vec<u8>,
}

#[derive(Default)]
struct Client {
    inbox: Inbox,
    /// Bytes on their way to it.
    unread: Vec<u8>,
    /// The protocol's version it speaks, once it said so.
    version: Option<u16>,
    /// By the channel that names each on its connection.
    streams: BTreeMap<u32, Stream>,
}

pub(crate) struct Server {
    clients: BTreeMap<ClientId, Client>,
    next_client: u32,
    next_stream: u32,
    clock: Clock,
    delay: Duration,
    mix: Mix,
}

impl Server {
    pub fn new(now: Instant) -> Self {
        Self {
            clients: BTreeMap::new(),
            next_client: 0,
            next_stream: 0,
            clock: Clock::new(now),
            delay: FIRST_DELAY,
            mix: Mix::new(),
        }
    }

    /// How much later than the picture sound is heard once it left here.
    pub fn set_delay(&mut self, delay: Duration) {
        self.delay = delay;
    }

    /// `None` when too many are connected already.
    pub fn connect(&mut self) -> Option<ClientId> {
        if self.clients.len() >= MAX_CLIENTS {
            return None;
        }
        let id = ClientId(self.next_client);
        self.next_client = self.next_client.wrapping_add(1);
        self.clients.insert(id, Client::default());
        Some(id)
    }

    pub fn disconnect(&mut self, id: ClientId) {
        self.clients.remove(&id);
    }

    /// Takes in what a client sent; an error ends its connection.
    pub fn receive(
        &mut self,
        id: ClientId,
        bytes: &[u8],
        (now, wall): (Instant, SystemTime),
    ) -> Result<(), Refused> {
        let Some(client) = self.clients.get_mut(&id) else {
            return Ok(());
        };
        client.inbox.push(bytes);
        while let Some(packet) = self.next_packet(id)? {
            match packet {
                Packet::Command(bytes) => self.command(id, &bytes, (now, wall))?,
                Packet::Samples {
                    channel,
                    offset,
                    seek,
                    bytes,
                } => {
                    self.with_stream(id, channel, |stream, told| {
                        stream.write(&bytes, offset, seek, told);
                    });
                }
            }
        }
        if self.clients.values().any(Client::is_playing) {
            self.clock.start(now);
        }
        self.check_unread(id)
    }

    fn next_packet(&mut self, id: ClientId) -> Result<Option<Packet>, Refused> {
        match self.clients.get_mut(&id) {
            Some(client) => client.inbox.next(),
            None => Ok(None),
        }
    }

    /// The bytes a client is to be sent; whoever sends them takes them off.
    pub fn unread(&mut self, id: ClientId) -> Option<&mut Vec<u8>> {
        self.clients.get_mut(&id).map(|client| &mut client.unread)
    }

    pub fn has_unread(&self, id: ClientId) -> bool {
        self.clients
            .get(&id)
            .is_some_and(|client| !client.unread.is_empty())
    }

    pub fn check_unread(&self, id: ClientId) -> Result<(), Refused> {
        match self.clients.get(&id) {
            Some(client) if client.unread.len() > MAX_UNREAD => Err(Refused::Unread),
            _ => Ok(()),
        }
    }

    /// When [`Self::play`] has something to do; never while nothing plays.
    pub fn due(&self) -> Option<Instant> {
        self.clock.due()
    }

    /// Plays one block that is due by `now`: everybody's samples move on, and what they make
    /// together is the block, unless it is silent.
    pub fn play(&mut self, now: Instant) -> Option<Block> {
        let position = self.clock.take(now)?;
        self.mix.clear();
        let mut told = Vec::new();
        for client in self.clients.values_mut() {
            let version = client.version.unwrap_or(MIN_VERSION);
            for (channel, stream) in &mut client.streams {
                stream.play(self.mix.samples(), &mut told);
                tell(&mut client.unread, version, *channel, told.drain(..));
            }
        }
        if !self.clients.values().any(Client::is_playing) {
            self.clock.rest();
        }
        self.mix.finish().map(|samples| Block { position, samples })
    }

    fn command(
        &mut self,
        id: ClientId,
        bytes: &[u8],
        times: (Instant, SystemTime),
    ) -> Result<(), Refused> {
        let Some(client) = self.clients.get_mut(&id) else {
            return Ok(());
        };
        let version = client.version.unwrap_or(MIN_VERSION);
        let (seq, command) = read_command(bytes, version)?;
        match (command, client.version) {
            (Some(Command::Auth(params)), None) => {
                if params.version < MIN_VERSION {
                    return Err(Refused::Malformed);
                }
                // Neither kind of shared memory: samples come on the connection.
                let reply = AuthReply {
                    version: params.version.min(MAX_VERSION),
                    ..AuthReply::default()
                };
                client.version = Some(reply.version);
                answer(&mut client.unread, reply.version, seq, Ok(&reply));
            }
            (_, None) => return Err(Refused::NotGreeted),
            (Some(command), Some(_)) => self.obey(id, seq, command, times),
            (None, Some(_)) => self.refuse(id, seq, PulseError::NotSupported),
        }
        Ok(())
    }

    fn obey(
        &mut self,
        id: ClientId,
        seq: u32,
        command: Command,
        (now, wall): (Instant, SystemTime),
    ) {
        match command {
            Command::SetClientName(_) => {
                self.reply(id, seq, Ok(&SetClientNameReply { client_id: id.0 }));
            }
            Command::GetServerInfo => self.reply(id, seq, Ok(&device::server_info())),
            Command::GetSinkInfo(which) => {
                let info = device::is_speaker(which.index, which.name.as_ref())
                    .then(|| self.speaker(now))
                    .ok_or(PulseError::NoEntity);
                self.reply(id, seq, info.as_ref().map_err(|error| *error));
            }
            Command::GetSinkInfoList => self.reply(id, seq, Ok(&vec![self.speaker(now)])),
            Command::LookupSink(name) => {
                let index = LookupReply(device::SPEAKER_INDEX);
                let found = device::is_speaker(None, Some(&name)).then_some(&index);
                self.reply(id, seq, found.ok_or(PulseError::NoEntity));
            }
            // An empty list is an empty reply. Names and properties are not kept.
            Command::GetSourceInfoList
            | Command::GetCardInfoList
            | Command::GetModuleInfoList
            | Command::GetClientInfoList
            | Command::GetSinkInputInfoList
            | Command::GetSourceOutputInfoList
            | Command::GetSampleInfoList
            | Command::Subscribe(_)
            | Command::UpdateClientProplist(_)
            | Command::SetPlaybackStreamName(_)
            | Command::UpdatePlaybackStreamProplist(_) => self.ack(id, seq),
            Command::GetSourceInfo(_) | Command::LookupSource(_) => {
                self.refuse(id, seq, PulseError::NoEntity);
            }
            Command::CreatePlaybackStream(params) => match self.create(id, &params) {
                Ok(reply) => self.reply(id, seq, Ok(&reply)),
                Err(error) => self.refuse(id, seq, error),
            },
            Command::DeletePlaybackStream(channel) => {
                let gone = self
                    .clients
                    .get_mut(&id)
                    .and_then(|client| client.streams.remove(&channel));
                self.done(id, seq, gone.is_some());
            }
            Command::GetPlaybackLatency(params) => match self.latency(id, params, now, wall) {
                Some(latency) => self.reply(id, seq, Ok(&latency)),
                None => self.refuse(id, seq, PulseError::NoEntity),
            },
            Command::SetPlaybackStreamBufferAttr(params) => {
                let mut attr = None;
                self.with_stream(id, params.index, |stream, told| {
                    stream.set_attr(&params.buffer_attr, told);
                    attr = Some(stream.attr());
                });
                match attr {
                    Some(buffer_attr) => {
                        let reply = SetPlaybackStreamBufferAttrReply {
                            buffer_attr,
                            configured_sink_latency: micros(self.delay),
                        };
                        self.reply(id, seq, Ok(&reply));
                    }
                    None => self.refuse(id, seq, PulseError::NoEntity),
                }
            }
            Command::DrainPlaybackStream(channel) => {
                if !self.with_stream(id, channel, |stream, told| stream.drain(seq, told)) {
                    self.refuse(id, seq, PulseError::NoEntity);
                }
            }
            Command::CorkPlaybackStream(params) => {
                self.on_stream(id, seq, params.channel, |stream, told| {
                    stream.cork(params.cork, told);
                });
            }
            Command::FlushPlaybackStream(channel) => {
                self.on_stream(id, seq, channel, Stream::flush);
            }
            Command::PrebufPlaybackStream(channel) => {
                self.on_stream(id, seq, channel, |stream, _| stream.fill());
            }
            Command::TriggerPlaybackStream(channel) => {
                self.on_stream(id, seq, channel, Stream::trigger);
            }
            _ => self.refuse(id, seq, PulseError::NotSupported),
        }
    }

    fn create(
        &mut self,
        id: ClientId,
        params: &PlaybackStreamParams,
    ) -> Result<CreatePlaybackStreamReply, PulseError> {
        let spec = params.sample_spec;
        if !device::is_speaker(params.sink_index, params.sink_name.as_ref()) {
            return Err(PulseError::NoEntity);
        }
        if spec.channels == 0 || spec.channels != params.channel_map.num_channels() {
            return Err(PulseError::Invalid);
        }
        let format = Format::of(spec.format).ok_or(PulseError::NotSupported)?;
        if spec.sample_rate != SOUND_RATE || params.flags.passthrough {
            return Err(PulseError::NotSupported);
        }
        let streams: usize = self
            .clients
            .values()
            .map(|client| client.streams.len())
            .sum();
        if streams >= MAX_STREAMS {
            return Err(PulseError::TooLarge);
        }
        let client = self.clients.get_mut(&id).ok_or(PulseError::NoEntity)?;
        let index = self.next_stream;
        self.next_stream = self.next_stream.wrapping_add(1);
        let gains = Gains::new(
            &params.channel_map,
            params.cvolume.as_ref(),
            params.flags.start_muted == Some(true),
        );
        let stream = Stream::new(
            format,
            gains,
            &params.buffer_attr,
            params.flags.start_corked,
        );
        let reply = CreatePlaybackStreamReply {
            channel: index,
            stream_index: index,
            requested_bytes: stream.first_request(),
            buffer_attr: stream.attr(),
            sample_spec: spec,
            channel_map: params.channel_map,
            stream_latency: micros(self.delay),
            sink_index: device::SPEAKER_INDEX,
            sink_name: Some(device::speaker_name()),
            suspended: false,
            format: FormatInfo::new(FormatEncoding::Pcm),
        };
        client.streams.insert(index, stream);
        Ok(reply)
    }

    fn latency(
        &self,
        id: ClientId,
        params: LatencyParams,
        now: Instant,
        wall: SystemTime,
    ) -> Option<PlaybackLatency> {
        let stream = self.clients.get(&id)?.streams.get(&params.channel)?;
        let progress = stream.progress();
        Some(PlaybackLatency {
            sink_usec: micros(self.clock.ahead(now) + self.delay),
            source_usec: 0,
            playing: stream.is_playing(),
            local_time: params.now,
            remote_time: wall.max(SystemTime::UNIX_EPOCH),
            write_offset: progress.written,
            read_offset: progress.played,
            underrun_for: progress.dry_for,
            playing_for: progress.playing_for,
        })
    }

    fn speaker(&self, now: Instant) -> pulseaudio::protocol::SinkInfo {
        let latency = micros(self.clock.ahead(now) + self.delay);
        device::speaker_info(self.clock.is_running(), latency)
    }

    /// Does `act` to a stream and says so, or that there is no such stream.
    fn on_stream(
        &mut self,
        id: ClientId,
        seq: u32,
        channel: u32,
        act: impl FnOnce(&mut Stream, &mut Vec<Told>),
    ) {
        let is_there = self
            .clients
            .get(&id)
            .is_some_and(|client| client.streams.contains_key(&channel));
        // The answer goes first: what the stream does next is news after it.
        self.done(id, seq, is_there);
        self.with_stream(id, channel, act);
    }

    fn with_stream(
        &mut self,
        id: ClientId,
        channel: u32,
        act: impl FnOnce(&mut Stream, &mut Vec<Told>),
    ) -> bool {
        let Some(client) = self.clients.get_mut(&id) else {
            return false;
        };
        let version = client.version.unwrap_or(MIN_VERSION);
        let Some(stream) = client.streams.get_mut(&channel) else {
            return false;
        };
        let mut told = Vec::new();
        act(stream, &mut told);
        tell(&mut client.unread, version, channel, told);
        true
    }

    fn reply<R: CommandReply>(&mut self, id: ClientId, seq: u32, reply: Result<&R, PulseError>) {
        if let Some(client) = self.clients.get_mut(&id) {
            let version = client.version.unwrap_or(MIN_VERSION);
            answer(&mut client.unread, version, seq, reply);
        }
    }

    fn refuse(&mut self, id: ClientId, seq: u32, error: PulseError) {
        if let Some(client) = self.clients.get_mut(&id) {
            write_error(&mut client.unread, seq, error);
        }
    }

    fn ack(&mut self, id: ClientId, seq: u32) {
        if let Some(client) = self.clients.get_mut(&id) {
            // Writing to memory does not fail.
            let _ = write_ack_message(&mut client.unread, seq);
        }
    }

    fn done(&mut self, id: ClientId, seq: u32, is_done: bool) {
        if is_done {
            self.ack(id, seq);
        } else {
            self.refuse(id, seq, PulseError::NoEntity);
        }
    }
}

impl Client {
    fn is_playing(&self) -> bool {
        self.streams.values().any(Stream::is_playing)
    }
}

fn answer<R: CommandReply>(
    out: &mut Vec<u8>,
    version: u16,
    seq: u32,
    reply: Result<&R, PulseError>,
) {
    match reply {
        // Writing to memory does not fail.
        Ok(reply) => {
            let _ = write_reply_message(out, seq, reply, version);
        }
        Err(error) => write_error(out, seq, error),
    }
}

/// News of a stream, for the client it belongs to.
fn tell(out: &mut Vec<u8>, version: u16, channel: u32, told: impl IntoIterator<Item = Told>) {
    for told in told {
        let command = match told {
            Told::Started => Command::Started(channel),
            Told::Underflow(offset) => Command::Underflow(Underflow { channel, offset }),
            Told::Overflow => Command::Overflow(channel),
            Told::Request(length) => Command::Request(Request { channel, length }),
            Told::Drained(seq) => {
                let _ = write_ack_message(out, seq);
                continue;
            }
        };
        let _ = write_command_message(out, NO_REQUEST, &command, version);
    }
}

fn micros(time: Duration) -> u64 {
    u64::try_from(time.as_micros()).unwrap_or(u64::MAX)
}

#[cfg(test)]
#[path = "server_tests.rs"]
mod tests;
