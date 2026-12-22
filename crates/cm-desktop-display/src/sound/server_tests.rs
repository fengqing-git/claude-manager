use pulseaudio::protocol::{
    ChannelMap, ChannelPosition, CommandTag, GetSinkInfo, PlaybackLatency, SampleFormat,
    SampleSpec, ServerInfo, SetStreamNameParams, SinkInfo, SinkInfoList,
};

use super::super::testing::*;
use super::*;

const BLOCK: Duration = Duration::from_millis(20);

struct Desk {
    server: Server,
    start: Instant,
    now: Instant,
}

impl Desk {
    fn new() -> Self {
        let start = Instant::now();
        Self {
            server: Server::new(start),
            start,
            now: start,
        }
    }

    fn try_say(&mut self, client: ClientId, bytes: &[u8]) -> Result<Vec<Said>, Refused> {
        self.server
            .receive(client, bytes, (self.now, SystemTime::now()))?;
        Ok(self.heard(client))
    }

    fn say(&mut self, client: ClientId, bytes: &[u8]) -> Vec<Said> {
        self.try_say(client, bytes).unwrap()
    }

    fn heard(&mut self, client: ClientId) -> Vec<Said> {
        read_all(&std::mem::take(self.server.unread(client).unwrap()))
    }

    fn greeted(&mut self) -> ClientId {
        let client = self.server.connect().unwrap();
        assert_eq!(self.say(client, &auth()).len(), 1);
        client
    }

    fn create(&mut self, client: ClientId, params: PlaybackStreamParams) -> Vec<Said> {
        self.say(client, &command(9, &Command::CreatePlaybackStream(params)))
    }

    fn stream(&mut self, client: ClientId) -> u32 {
        let said = self.create(client, params(ChannelMap::stereo()));
        created(&said).channel
    }

    /// Lets time go on to the end of the next block and gives what was played in it.
    fn play(&mut self) -> Option<Block> {
        let block = self.server.play(self.now);
        self.now += BLOCK;
        block
    }
}

fn requested(said: &[Said]) -> usize {
    said.iter()
        .map(|said| match said {
            Said::Command(Command::Request(request)) => request.length as usize,
            _ => 0,
        })
        .sum()
}

#[test]
fn there_is_one_neutral_speaker_and_no_microphone() {
    let mut desk = Desk::new();
    let client = desk.greeted();
    let said = desk.say(
        client,
        &command(2, &Command::SetClientName(Default::default())),
    );
    assert!(matches!(said[..], [Said::Reply(2, _)]));

    let said = desk.say(client, &command(3, &Command::GetServerInfo));
    let info: ServerInfo = reply(&said[0]);
    let said = desk.say(client, &command(4, &Command::GetSinkInfoList));
    let speakers: SinkInfoList = reply(&said[0]);
    assert_eq!(speakers.len(), 1);
    assert_eq!(info.default_sink_name.as_ref(), Some(&speakers[0].name));
    assert_eq!(info.default_source_name, None);
    assert_eq!(speakers[0].sample_spec.sample_rate, 48_000);
    let by_name = GetSinkInfo {
        index: None,
        name: info.default_sink_name.clone(),
    };
    let said = desk.say(client, &command(5, &Command::GetSinkInfo(by_name)));
    assert_eq!(reply::<SinkInfo>(&said[0]), speakers[0]);

    let told = format!("{info:?} {speakers:?}").to_lowercase();
    for name in [
        "claude", "chrom", "manager", "virtual", "null", "monitor.", "apple",
    ] {
        assert!(!told.contains(name), "{name} in {told}");
    }
    // Lists without anything in them are replies without anything in them.
    for (seq, list) in [
        (6, Command::GetSourceInfoList),
        (7, Command::GetCardInfoList),
        (8, Command::GetSinkInputInfoList),
    ] {
        match &desk.say(client, &command(seq, &list))[..] {
            [Said::Reply(to, packet)] => assert_eq!((*to, packet.len()), (seq, 30)),
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn a_known_sound_comes_out_bit_by_bit_at_the_pace_of_the_clock() {
    let mut desk = Desk::new();
    let client = desk.greeted();
    desk.now += Duration::from_millis(1500);
    let made = {
        let said = desk.create(client, params(ChannelMap::stereo()));
        created(&said)
    };
    let channel = made.channel;
    assert_eq!(made.requested_bytes, 3072 * 8);
    let (sound, expected) = known_sound(0, 48_000);
    let mut sent = made.requested_bytes as usize;
    // While paused, it only fills up.
    let said = desk.say(client, &samples(channel, &sound[..sent]));
    assert!(said.is_empty(), "{said:?}");
    assert_eq!(desk.server.due(), None);

    let said = desk.say(client, &cork(10, channel, false));
    assert!(matches!(
        said[..],
        [Said::Reply(10, _), Said::Command(Command::Started(_))]
    ));
    let mut played = Vec::new();
    let mut next = 72_000;
    while played.len() < expected.len() {
        assert_eq!(desk.server.due(), Some(desk.now));
        let block = desk.play().expect("the sound goes on");
        assert_eq!(block.position, next);
        assert_eq!(block.samples.len(), 3840);
        next += 960;
        played.extend(block.samples);
        assert!(desk.server.play(desk.now - BLOCK / 2).is_none());
        let asked = requested(&desk.heard(client)).min(sound.len() - sent);
        if asked > 0 {
            desk.say(client, &samples(channel, &sound[sent..sent + asked]));
            sent += asked;
        }
    }
    assert_eq!(played, expected);
}

/// Chromium sends whole buffers, more than it was asked for, and like PulseAudio's library goes
/// on only once it was asked for all of that.
#[test]
fn an_app_that_sends_more_than_it_was_asked_for_is_never_forgotten() {
    const PACKET: usize = 20 * 1024;
    let mut desk = Desk::new();
    let client = desk.greeted();
    let made = {
        let said = desk.create(client, params(ChannelMap::stereo()));
        created(&said)
    };
    desk.say(client, &cork(10, made.channel, false));
    let (sound, expected) = known_sound(0, 144_000);
    let mut credit = i64::from(made.requested_bytes);
    let mut sent = 0;
    let mut played = Vec::new();
    for _ in 0..140 {
        while credit > 0 {
            let packet = samples(made.channel, &sound[sent..sent + PACKET]);
            credit += requested(&desk.say(client, &packet)) as i64 - PACKET as i64;
            sent += PACKET;
        }
        played.extend(desk.play().expect("the sound goes on").samples);
        credit += requested(&desk.heard(client)) as i64;
    }
    assert_eq!(played, expected[..played.len()]);
}

#[test]
fn a_stream_that_runs_dry_waits_until_it_is_filled_again() {
    let mut desk = Desk::new();
    let client = desk.greeted();
    let channel = desk.stream(client);
    let (sound, expected) = known_sound(0, 3072);
    desk.say(client, &cork(10, channel, false));
    desk.say(client, &samples(channel, &sound));
    for _ in 0..3 {
        assert!(desk.play().is_some());
    }
    desk.heard(client);
    let last = desk.play().unwrap();
    assert_eq!(last.samples[..192 * 4], expected[2880 * 4..]);
    assert!(last.samples[192 * 4..].iter().all(|byte| *byte == 0));
    let said = desk.heard(client);
    assert!(said.iter().any(|said| matches!(
        said,
        Said::Command(Command::Underflow(underflow)) if underflow.offset == 3072 * 8
    )));
    // Nothing plays: the server sleeps, and the clock goes on.
    assert_eq!(desk.server.due(), None);
    desk.now += Duration::from_secs(5);
    let (more, _) = known_sound(3072, 3072);
    let said = desk.say(client, &samples(channel, &more[..512 * 8]));
    assert!(said.is_empty(), "a little is not enough to start: {said:?}");
    let said = desk.say(client, &samples(channel, &more[512 * 8..]));
    assert_eq!(said[0], Said::Command(Command::Started(channel)));
    let elapsed = desk.now - desk.start;
    let block = desk.play().unwrap();
    assert_eq!(block.position, elapsed.as_millis() as u64 * 48);
}

#[test]
fn an_app_that_was_late_may_have_more_waiting() {
    // Which of twenty hold-ups were heard, and the most the app was asked for at once.
    let held_up_for = |blocks: usize| {
        let mut desk = Desk::new();
        let client = desk.greeted();
        let channel = desk.stream(client);
        desk.say(client, &cork(10, channel, false));
        let mut heard = Vec::new();
        let mut owed = 3072 * 8;
        let mut most = 0usize;
        for _ in 0..20 {
            let mut is_heard = false;
            for block in 0..10 + blocks {
                while block < 10 && owed > 0 {
                    owed = requested(&desk.say(client, &samples(channel, &vec![1; owed])));
                }
                desk.play();
                let said = desk.heard(client);
                owed += requested(&said);
                most = most.max(owed);
                is_heard |= said
                    .iter()
                    .any(|said| matches!(said, Said::Command(Command::Underflow(_))));
            }
            heard.push(is_heard);
        }
        (heard, most)
    };
    let (heard, _) = held_up_for(5);
    assert!(heard[0]);
    assert!(!heard[2..].contains(&true), "{heard:?}");
    let (heard, most) = held_up_for(50);
    assert!(!heard.contains(&false), "{heard:?}");
    assert_eq!(most, 14_400 * 8);
}

#[test]
fn a_paused_flushed_or_deleted_stream_is_silent_at_once() {
    let mut desk = Desk::new();
    let client = desk.greeted();
    let channel = desk.stream(client);
    let (sound, expected) = known_sound(0, 3072);
    desk.say(client, &cork(10, channel, false));
    desk.say(client, &samples(channel, &sound));
    assert_eq!(desk.play().unwrap().samples, expected[..3840]);
    desk.say(client, &cork(11, channel, true));
    assert!(desk.play().is_none());
    assert_eq!(desk.server.due(), None);
    // What it still had goes on where it was.
    desk.say(client, &cork(12, channel, false));
    assert_eq!(desk.play().unwrap().samples, expected[3840..7680]);

    desk.heard(client);
    let said = desk.say(client, &command(13, &Command::FlushPlaybackStream(channel)));
    assert!(matches!(
        said[..],
        [Said::Reply(13, _), Said::Command(Command::Request(_))]
    ));
    assert!(desk.play().is_none());
    desk.say(client, &samples(channel, &sound));
    assert_eq!(desk.play().unwrap().samples, expected[..3840]);
    desk.say(
        client,
        &command(14, &Command::DeletePlaybackStream(channel)),
    );
    assert!(desk.play().is_none());
    let said = desk.say(client, &cork(15, channel, false));
    assert_eq!(said, [Said::Error(15, PulseError::NoEntity as u32)]);
}

#[test]
fn apps_are_mixed_and_one_that_leaves_takes_only_its_own_sound() {
    let mut desk = Desk::new();
    let (first, second) = (desk.greeted(), desk.greeted());
    let quiet: Vec<u8> = std::iter::repeat_n(0.25f32.to_le_bytes(), 6144)
        .flatten()
        .collect();
    for client in [first, second] {
        let channel = desk.stream(client);
        desk.say(client, &cork(10, channel, false));
        desk.say(client, &samples(channel, &quiet));
    }
    let level = |block: Block| i16::from_le_bytes([block.samples[0], block.samples[1]]);
    assert_eq!(level(desk.play().unwrap()), 16_384);
    desk.server.disconnect(second);
    assert_eq!(level(desk.play().unwrap()), 8192);
}

#[test]
fn silence_is_played_but_not_given_out() {
    let mut desk = Desk::new();
    let client = desk.greeted();
    let channel = desk.stream(client);
    desk.say(client, &cork(10, channel, false));
    desk.say(client, &samples(channel, &[0; 3072 * 8]));
    assert!(desk.play().is_none());
    assert_eq!(requested(&desk.heard(client)), 960 * 8);
    assert!(desk.server.due().is_some());
}

#[test]
fn an_app_learns_when_its_sound_is_heard() {
    let mut desk = Desk::new();
    desk.server.set_delay(Duration::from_millis(80));
    let client = desk.greeted();
    let channel = desk.stream(client);
    desk.say(client, &cork(10, channel, false));
    desk.say(client, &samples(channel, &[0; 3072 * 8]));
    desk.play();
    desk.heard(client);
    // 5 ms into the next block, which is not mixed yet.
    desk.now -= Duration::from_millis(15);
    let said = desk.say(client, &latency(11, channel));
    let timing: PlaybackLatency = reply(&said[0]);
    assert_eq!(timing.sink_usec, 95_000);
    assert!(timing.playing);
    assert_eq!(
        (timing.write_offset, timing.read_offset),
        (3072 * 8, 960 * 8)
    );
    assert_eq!((timing.playing_for, timing.underrun_for), (960 * 8, 0));
}

#[test]
fn drain_is_answered_once_all_was_played() {
    let mut desk = Desk::new();
    let client = desk.greeted();
    let channel = desk.stream(client);
    let (sound, _) = known_sound(0, 1000);
    desk.say(client, &cork(10, channel, false));
    desk.say(client, &samples(channel, &sound));
    let said = desk.say(client, &command(11, &Command::DrainPlaybackStream(channel)));
    assert_eq!(said, [Said::Command(Command::Started(channel))]);
    desk.play();
    assert!(
        !desk
            .heard(client)
            .iter()
            .any(|said| matches!(said, Said::Reply(..)))
    );
    desk.play();
    assert!(
        desk.heard(client)
            .iter()
            .any(|said| matches!(said, Said::Reply(11, _)))
    );
}

#[test]
fn what_it_does_not_do_is_refused_and_the_connection_goes_on() {
    let mut desk = Desk::new();
    let client = desk.greeted();
    let not_supported = |seq| Said::Error(seq, PulseError::NotSupported as u32);
    for tag in [
        CommandTag::CreateRecordStream as u32,
        CommandTag::LoadModule as u32,
        104,
        9999,
    ] {
        let mut body = Vec::new();
        for word in [tag, 20] {
            body.push(b'L');
            body.extend_from_slice(&word.to_be_bytes());
        }
        body.extend_from_slice(b"whatever comes with it");
        assert_eq!(
            desk.say(client, &samples(u32::MAX, &body)),
            [not_supported(20)]
        );
    }
    let mut wrong_rate = params(ChannelMap::stereo());
    wrong_rate.sample_spec.sample_rate = 44_100;
    let mut wrong_format = params(ChannelMap::stereo());
    wrong_format.sample_spec.format = SampleFormat::S32Le;
    for params in [wrong_rate, wrong_format] {
        assert_eq!(desk.create(client, params), [not_supported(9)]);
    }
    let mut other_speaker = params(ChannelMap::stereo());
    other_speaker.sink_name = Some(c"somewhere-else".to_owned());
    let mut mismatched = params(ChannelMap::stereo());
    mismatched.sample_spec = SampleSpec {
        channels: 6,
        ..mismatched.sample_spec
    };
    assert_eq!(
        desk.create(client, other_speaker),
        [Said::Error(9, PulseError::NoEntity as u32)]
    );
    assert_eq!(
        desk.create(client, mismatched),
        [Said::Error(9, PulseError::Invalid as u32)]
    );
    let renamed = Command::SetPlaybackStreamName(SetStreamNameParams {
        index: 0,
        name: c"a title nobody keeps".to_owned(),
    });
    assert!(matches!(
        desk.say(client, &command(21, &renamed))[..],
        [Said::Reply(21, _)]
    ));
    desk.stream(client);
}

#[test]
fn whoever_breaks_the_protocol_loses_its_own_connection() {
    let whole = params(ChannelMap::stereo());
    let whole = command(9, &Command::CreatePlaybackStream(whole));
    let mut cut = whole.clone();
    cut[..4].copy_from_slice(&40u32.to_be_bytes());
    cut.truncate(60);
    let mut endless_cookie = auth();
    endless_cookie[36..40].copy_from_slice(&u32::MAX.to_be_bytes());
    let mut endless_name = command(2, &Command::SetClientName(params(ChannelMap::mono()).props));
    let value = endless_name.iter().rposition(|byte| *byte == b'x').unwrap();
    endless_name[value + 1..value + 5].copy_from_slice(&u32::MAX.to_be_bytes());
    for (is_greeted, bytes, refused) in [
        (
            false,
            command(2, &Command::GetServerInfo),
            Refused::NotGreeted,
        ),
        (false, endless_cookie, Refused::Malformed),
        (true, endless_name, Refused::Malformed),
        (true, cut, Refused::Malformed),
        (
            true,
            samples(u32::MAX, b"GET / HTTP/1.1"),
            Refused::Malformed,
        ),
        (
            true,
            packet_header(u32::MAX, u32::MAX, 0),
            Refused::TooLarge,
        ),
        (true, packet_header(u32::MAX, 0, 0), Refused::TooLarge),
        (
            true,
            packet_header(16, 0, 0x8000_0000),
            Refused::SharedMemory,
        ),
    ] {
        let mut desk = Desk::new();
        let (good, bad) = (desk.greeted(), desk.server.connect().unwrap());
        if is_greeted {
            desk.say(bad, &auth());
        }
        assert_eq!(desk.try_say(bad, &bytes), Err(refused));
        desk.server.disconnect(bad);
        desk.stream(good);
    }
}

#[test]
fn what_one_app_can_take_is_bounded() {
    let mut desk = Desk::new();
    let client = desk.greeted();
    let mut greedy = params(ChannelMap::stereo());
    greedy.buffer_attr.target_length = u32::MAX - 1;
    greedy.buffer_attr.minimum_request_length = u32::MAX - 1;
    let made = {
        let said = desk.create(client, greedy);
        created(&said)
    };
    assert!(made.buffer_attr.max_length <= 1 << 20);
    assert!(made.buffer_attr.target_length <= made.buffer_attr.max_length);
    let mut overflows = 0;
    for _ in 0..40 {
        let said = desk.say(client, &samples(made.channel, &[1; 64 << 10]));
        overflows += said
            .iter()
            .filter(|said| matches!(said, Said::Command(Command::Overflow(_))))
            .count();
    }
    assert_eq!(overflows, 40 - 16);

    // It never reads: its connection ends instead of piling up answers.
    let mut asked = 0;
    let ended = loop {
        asked += 1;
        let bytes = command(3, &Command::GetSinkInfoList);
        let received = desk
            .server
            .receive(client, &bytes, (desk.now, SystemTime::now()));
        if let Err(refused) = received {
            break refused;
        }
        assert!(asked < 10_000);
    };
    assert_eq!(ended, Refused::Unread);
    desk.server.disconnect(client);

    let other = desk.greeted();
    for _ in 0..MAX_STREAMS {
        desk.stream(other);
    }
    let said = desk.create(other, params(ChannelMap::stereo()));
    assert_eq!(said, [Said::Error(9, PulseError::TooLarge as u32)]);
    for _ in 1..MAX_CLIENTS {
        assert!(desk.server.connect().is_some());
    }
    assert!(desk.server.connect().is_none());
}

#[test]
fn bytes_may_come_in_any_pieces() {
    let mut desk = Desk::new();
    let client = desk.server.connect().unwrap();
    let mut bytes = auth();
    let surround = ChannelMap::new([
        ChannelPosition::FrontLeft,
        ChannelPosition::FrontRight,
        ChannelPosition::FrontCenter,
        ChannelPosition::Lfe,
        ChannelPosition::SideLeft,
        ChannelPosition::SideRight,
    ]);
    bytes.extend(command(9, &Command::CreatePlaybackStream(params(surround))));
    bytes.extend(cork(10, 0, false));
    bytes.extend(samples(0, &[1; 24 * 3072]));
    let mut said = Vec::new();
    for piece in bytes.chunks(7) {
        said.extend(desk.say(client, piece));
    }
    assert!(matches!(
        said[..],
        [
            Said::Reply(1, _),
            Said::Reply(9, _),
            Said::Reply(10, _),
            Said::Command(Command::Started(0))
        ]
    ));
}
