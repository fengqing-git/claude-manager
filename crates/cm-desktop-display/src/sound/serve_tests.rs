use std::path::PathBuf;
use std::sync::{Arc, mpsc};

use pulseaudio::protocol::{ChannelMap, Command};

use super::super::testing::*;
use super::*;

struct Served {
    _folder: tempfile::TempDir,
    path: PathBuf,
    heard: Arc<Listener>,
    blocks: mpsc::Receiver<Block>,
}

fn served(is_ours: bool) -> Served {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("s");
    let socket = UnixListener::bind(&path).unwrap();
    let heard = Arc::new(Listener::default());
    let (sender, blocks) = mpsc::channel();
    let listening = Arc::clone(&heard);
    std::thread::spawn(move || {
        let send = move |block| drop(sender.send(block));
        serve(&socket, &listening, |_| is_ours, send)
    });
    Served {
        _folder: folder,
        path,
        heard,
        blocks,
    }
}

/// An app that plays as its sound library would: as much as it is asked for.
struct Player {
    stream: UnixStream,
    channel: u32,
}

impl Player {
    fn connect(served: &Served) -> Self {
        let stream = UnixStream::connect(&served.path).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        let mut player = Self { stream, channel: 0 };
        player.say(&auth());
        let params = params(ChannelMap::stereo());
        player.say(&command(9, &Command::CreatePlaybackStream(params)));
        player.next();
        player.channel = created(&[player.next()]).channel;
        player
    }

    fn say(&mut self, bytes: &[u8]) {
        self.stream.write_all(bytes).unwrap();
    }

    fn next(&mut self) -> Said {
        let mut packet = vec![0; 20];
        self.stream.read_exact(&mut packet).unwrap();
        let length = u32::from_be_bytes(*packet.first_chunk().unwrap());
        packet.resize(20 + length as usize, 0);
        self.stream.read_exact(&mut packet[20..]).unwrap();
        read_all(&packet).remove(0)
    }

    fn play(&mut self, sound: &[u8]) {
        self.play_held_up(sound, Duration::ZERO);
    }

    /// Held up for `pause` halfway, as an app is on a busy computer.
    fn play_held_up(&mut self, sound: &[u8], pause: Duration) {
        let mut pause = Some(pause);
        let mut sent = 3072 * 8;
        self.say(&samples(self.channel, &sound[..sent]));
        self.say(&cork(10, self.channel, false));
        while sent < sound.len() {
            if sent >= sound.len() / 2
                && let Some(pause) = pause.take()
            {
                std::thread::sleep(pause);
            }
            if let Said::Command(Command::Request(request)) = self.next() {
                let end = (sent + request.length as usize).min(sound.len());
                self.say(&samples(self.channel, &sound[sent..end]));
                sent = end;
            }
        }
        self.say(&command(11, &Command::DrainPlaybackStream(self.channel)));
        while !matches!(self.next(), Said::Reply(11, _)) {}
    }
}

const HALF_SECOND: usize = 24_000;

/// Every piece of `expected` was sent, once and in order. The server plays on by the clock, so
/// there may be silence between them, within a block too: what plays here comes too late now and
/// then on a busy computer.
fn assert_heard(blocks: &[Block], expected: &[u8]) {
    let received: Vec<u8> = blocks
        .iter()
        .flat_map(|block| block.samples.iter().copied())
        .collect();
    let (received, expected) = (without_silence(&received), without_silence(expected));
    let same = received.iter().zip(&expected).take_while(|(a, b)| a == b);
    assert!(
        received == expected,
        "{} bytes for {}, the first {} the same",
        received.len(),
        expected.len(),
        same.count()
    );
}

fn without_silence(sound: &[u8]) -> Vec<u8> {
    let (frames, _) = sound.as_chunks::<4>();
    let heard = frames.iter().filter(|frame| **frame != [0; 4]);
    heard.flatten().copied().collect()
}

#[test]
fn a_known_sound_arrives_whole_and_in_real_time() {
    let served = served(true);
    served.heard.tell(true, 80);
    let (sound, expected) = known_sound(0, HALF_SECOND);
    let began = Instant::now();
    Player::connect(&served).play(&sound);
    let took = began.elapsed();
    let blocks: Vec<Block> = served.blocks.try_iter().collect();
    assert_heard(&blocks, &expected);
    assert!(blocks.is_sorted_by(|a, b| a.position + 960 <= b.position));
    assert!(took >= Duration::from_millis(475), "{took:?}");
}

#[test]
fn an_app_that_was_held_up_is_heard_whole_with_silence_in_between() {
    let served = served(true);
    served.heard.tell(true, 80);
    let (sound, expected) = known_sound(0, HALF_SECOND);
    Player::connect(&served).play_held_up(&sound, Duration::from_millis(200));
    let blocks: Vec<Block> = served.blocks.try_iter().collect();
    assert_heard(&blocks, &expected);
    let has_gap = blocks
        .windows(2)
        .any(|pair| pair[0].position + 960 < pair[1].position);
    assert!(has_gap, "nothing was missing, so this proves nothing");
}

#[test]
fn without_a_listener_apps_play_on_and_nothing_is_sent() {
    let served = served(true);
    let (sound, _) = known_sound(0, HALF_SECOND);
    let began = Instant::now();
    Player::connect(&served).play(&sound);
    assert!(began.elapsed() >= Duration::from_millis(475));
    assert!(served.blocks.try_iter().next().is_none());
}

#[test]
fn a_broken_or_vanished_client_does_not_disturb_another() {
    let served = served(true);
    served.heard.tell(true, 80);
    let (sound, expected) = known_sound(0, HALF_SECOND);
    let mut player = Player::connect(&served);
    let path = served.path.clone();
    let disturbing = std::thread::spawn(move || {
        for bytes in [
            &b"GET / HTTP/1.1\r\n\r\n    "[..],
            &packet_header(u32::MAX, u32::MAX, 0),
        ] {
            let mut stream = UnixStream::connect(&path).unwrap();
            stream.write_all(bytes).unwrap();
            let mut answer = Vec::new();
            stream.read_to_end(&mut answer).unwrap();
            assert!(answer.is_empty());
        }
        let mut leaving = UnixStream::connect(&path).unwrap();
        leaving.write_all(&auth()).unwrap();
        drop(leaving);
    });
    player.play(&sound);
    disturbing.join().unwrap();
    let blocks: Vec<Block> = served.blocks.try_iter().collect();
    assert_heard(&blocks, &expected);
}

#[test]
fn somebody_elses_program_is_turned_away() {
    let served = served(false);
    let mut stream = UnixStream::connect(&served.path).unwrap();
    // It may be gone before the bytes are written.
    let _ = stream.write_all(&auth());
    assert_eq!(stream.read(&mut [0; 64]).unwrap_or(0), 0);
}
