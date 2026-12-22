use super::*;

const PIECE_FRAMES: u64 = 960;

/// 20 ms of sound, the `index`th since Linux's clock started.
fn piece(index: u64) -> Piece {
    let pcm = [7; PIECE_FRAMES as usize * SOUND_FRAME_BYTES];
    Piece::new(index * PIECE_FRAMES, &pcm)
}

fn ms(millis: u64) -> Duration {
    Duration::from_millis(millis)
}

/// Window 1 plays, and Linux knows.
fn playing(now: Instant) -> Sound<&'static str> {
    let mut sound = Sound::new(false);
    sound.attach(1, "one");
    assert!(sound.news(now).is_some());
    sound
}

fn wish(wanted: bool, delay_ms: u32) -> Option<Wish> {
    Some(Wish { wanted, delay_ms })
}

#[test]
fn a_piece_carries_its_position_before_its_samples() {
    let piece = Piece::new(0x0102, &[1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!((piece.frames, piece.end), (2, 0x0104));
    assert_eq!(
        piece.into_bytes(),
        [2, 1, 0, 0, 0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]
    );
}

#[test]
fn one_page_plays_until_it_is_gone_and_the_window_last_used_takes_over() {
    let now = Instant::now();
    let mut sound = playing(now);
    sound.attach(2, "two");
    sound.attach(3, "three");
    assert_eq!(sound.route(&piece(0), now), Some(&"one"));
    sound.detach(2, Some(3));
    assert_eq!(sound.route(&piece(1), now), Some(&"one"));
    sound.attach(2, "two");
    sound.detach(1, Some(3));
    assert_eq!(sound.route(&piece(2), now), Some(&"three"));
    // A window without a page that plays is not the one, however last it was used.
    sound.detach(3, Some(9));
    assert_eq!(sound.route(&piece(3), now), Some(&"two"));
    assert_eq!(sound.news(now), None, "it is played all the while");
}

#[test]
fn after_a_silence_the_window_last_used_plays() {
    let now = Instant::now();
    let mut sound = playing(now);
    sound.attach(2, "two");
    assert_eq!(sound.route(&piece(0), now), Some(&"one"));
    sound.prefer(Some(2));
    assert_eq!(sound.route(&piece(1), now), Some(&"one"), "not midway");
    sound.settle();
    sound.prefer(Some(9));
    assert_eq!(sound.route(&piece(2), now), Some(&"one"), "it has no page");
    sound.settle();
    sound.prefer(Some(2));
    assert_eq!(sound.route(&piece(3), now), Some(&"two"));
}

#[test]
fn is_not_wanted_without_a_window_and_wanted_again_with_the_next() {
    let now = Instant::now();
    let mut sound = playing(now);
    sound.detach(1, Some(1));
    assert_eq!(sound.news(now), wish(false, USUAL_DELAY_MS));
    assert_eq!(sound.route(&piece(0), now), None);
    assert!(!sound.is_audible());
    sound.attach(4, "four");
    assert_eq!(sound.news(now), wish(true, USUAL_DELAY_MS));
    assert_eq!(sound.route(&piece(1), now), Some(&"four"));
}

#[test]
fn a_page_that_loaded_again_starts_afresh() {
    let now = Instant::now();
    let mut sound = playing(now);
    while sound.route(&piece(0), now).is_some() {}
    sound.attach(1, "one again");
    assert_eq!(sound.route(&piece(1), now), Some(&"one again"));
}

#[test]
fn drops_what_is_half_a_second_beyond_the_last_report() {
    let now = Instant::now();
    let mut sound = playing(now);
    let sent = |sound: &mut Sound<&'static str>, from: u64| {
        (from..from + 100)
            .take_while(|index| sound.route(&piece(*index), now).is_some())
            .count()
    };
    assert_eq!(sent(&mut sound, 0), 25);
    assert!(sound.is_audible(), "the app sounds all the same");
    // Ten of them are in the page; a report of another window's page says nothing.
    sound.reported(2, 25 * PIECE_FRAMES, 80);
    assert_eq!(sent(&mut sound, 25), 0);
    sound.reported(1, 10 * PIECE_FRAMES, 80);
    assert_eq!(sent(&mut sound, 25), 10);
    // Silence, which Linux's clock counts and nobody is sent, is not sound on its way.
    sound.reported(1, 35 * PIECE_FRAMES, 80);
    assert_eq!(sent(&mut sound, 90_000), 25);
}

#[test]
fn does_not_pile_up_tiny_pieces() {
    let now = Instant::now();
    let mut sound = playing(now);
    let sent = (0..1_000)
        .map(|index| Piece::new(index, &[7; SOUND_FRAME_BYTES]))
        .take_while(|piece| sound.route(piece, now).is_some())
        .count();
    assert_eq!(sent, MAX_PIECES);
}

#[test]
fn tries_a_page_that_stopped_reporting_ever_later() {
    let start = Instant::now();
    let mut sound = playing(start);
    let mut index = 0;
    let mut goes = |sound: &mut Sound<&'static str>, at: Instant| {
        index += 1;
        sound.route(&piece(index), at).is_some()
    };
    while goes(&mut sound, start) {}
    assert!(!goes(&mut sound, start + ms(499)));
    assert!(goes(&mut sound, start + ms(500)));
    assert!(!goes(&mut sound, start + ms(1_499)));
    assert!(goes(&mut sound, start + ms(1_500)));
    assert!(!goes(&mut sound, start + ms(3_499)));
    // It is back.
    sound.reported(1, u64::MAX, 80);
    assert!(goes(&mut sound, start + ms(3_500)));
    assert!(goes(&mut sound, start + ms(3_500)));
}

#[test]
fn a_muted_app_is_neither_heard_nor_wanted() {
    let now = Instant::now();
    let mut sound = playing(now);
    assert!(sound.route(&piece(0), now).is_some());
    assert!(sound.mute(true));
    assert!(sound.is_muted() && !sound.is_audible());
    assert_eq!(sound.news(now), wish(false, USUAL_DELAY_MS));
    // What was on its way when the person pressed the button.
    assert_eq!(sound.route(&piece(1), now), None);
    assert!(!sound.is_audible());
    assert!(!sound.mute(true), "so already");
    assert!(sound.mute(false));
    assert_eq!(sound.news(now), wish(true, USUAL_DELAY_MS));
    assert_eq!(sound.route(&piece(2), now), Some(&"one"));

    let mut kept = Sound::new(true);
    kept.attach(1, "one");
    assert_eq!(kept.news(now), None, "muted since the last time");
}

#[test]
fn is_audible_from_its_first_piece_until_a_while_after_the_last() {
    let start = Instant::now();
    let mut sound = playing(start);
    assert!(!sound.is_audible());
    sound.route(&piece(0), start);
    assert!(sound.is_audible());
    sound.route(&piece(1), start + ms(20));
    assert_eq!(sound.quiet_at(), Some(start + ms(620)));
    sound.settle();
    assert!(!sound.is_audible());
    assert_eq!(sound.quiet_at(), None);
}

#[test]
fn tells_linux_only_what_is_news() {
    let start = Instant::now();
    let mut sound = Sound::new(false);
    assert_eq!(sound.news(start), None, "it sends nothing by itself");
    sound.attach(1, "one");
    assert_eq!(sound.news(start), wish(true, USUAL_DELAY_MS));
    assert_eq!(sound.news(start), None);

    let later = start + ms(5_000);
    sound.reported(1, 0, USUAL_DELAY_MS + 9);
    assert_eq!(sound.news(later), None, "too little to matter");
    sound.reported(1, 0, 180);
    assert_eq!(sound.news(start + ms(999)), None, "too soon");
    assert_eq!(sound.news(later), wish(true, 180));
    sound.reported(1, 0, u32::MAX);
    assert_eq!(
        sound.news(later + ms(1_000)),
        wish(true, MAX_SOUND_DELAY_MS)
    );
}
