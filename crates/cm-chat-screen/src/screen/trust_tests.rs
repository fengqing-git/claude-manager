//! `is_tail_redrawn` and `fresh_tail` across resizes.

use super::*;

fn screen(cols: u16, rows: u16, bytes: &[u8]) -> Screen {
    let mut screen = Screen::new(cols, rows).unwrap();
    screen.feed(bytes);
    screen
}

#[test]
fn trusts_every_tail_before_any_resize() {
    let mut screen = screen(10, 3, b"text");
    assert!(screen.is_tail_redrawn(3));
    screen.resize(10, 3).unwrap();
    assert!(
        screen.is_tail_redrawn(3),
        "a resize to the same size changes nothing"
    );
}

#[test]
fn distrusts_text_from_before_a_resize_until_the_program_draws_over_it() {
    let mut screen = screen(30, 5, b"history line\r\n> box\r\nfooter");
    screen.resize(20, 5).unwrap();
    assert!(!screen.is_tail_redrawn(1));
    // The program redraws its footer only, as Ink redraws its live area.
    screen.feed(b"\r\x1b[2Kfooter");
    assert_eq!(screen.tail(1), "footer");
    assert!(screen.is_tail_redrawn(1));
    assert!(
        !screen.is_tail_redrawn(2),
        "the box above is still the old one"
    );
    screen.feed(b"\x1b[1A\r\x1b[2K> box\r\n");
    assert!(screen.is_tail_redrawn(2));
    assert!(!screen.is_tail_redrawn(3));
}

#[test]
fn distrusts_a_row_the_program_only_partly_drew_over() {
    let mut screen = screen(20, 2, b"Ultracode needs x");
    screen.resize(10, 2).unwrap();
    screen.feed(b"\rUltra");
    assert_eq!(screen.tail(1), "Ultracode ");
    assert!(!screen.is_tail_redrawn(1));
}

#[test]
fn trusts_the_screen_once_old_text_has_scrolled_away_or_been_erased() {
    let mut scrolled = screen(20, 3, b"old 1\r\nold 2\r\nold 3");
    scrolled.resize(10, 3).unwrap();
    scrolled.feed(b"\r\nnew 1\r\nnew 2");
    assert!(!scrolled.is_tail_redrawn(3));
    scrolled.feed(b"\r\nnew 3");
    assert!(scrolled.is_tail_redrawn(3));

    let mut erased = screen(20, 3, b"old 1\r\nold 2\r\nold 3");
    erased.resize(10, 3).unwrap();
    erased.feed(b"\x1b[2J\x1b[3J\x1b[Hnew");
    assert!(erased.is_tail_redrawn(3));
    assert_eq!(erased.tail(3), "new");
}

#[test]
fn distrusts_rows_a_taller_screen_pulls_back_from_scrollback() {
    let mut screen = screen(10, 2, b"one\r\ntwo\r\nthree\r\nfour");
    screen.resize(10, 4).unwrap();
    assert_eq!(screen.tail(4), "one\ntwo\nthree\nfour");
    assert!(!screen.is_tail_redrawn(4));
    screen.feed(b"\x1b[1;1H\x1b[J");
    assert!(screen.is_tail_redrawn(4));
}

#[test]
fn counts_output_after_a_resize_that_split_an_escape_sequence_as_old_until_redrawn() {
    let mut screen = screen(20, 2, b"before\r\n\x1b[3");
    screen.resize(10, 2).unwrap();
    screen.feed(b"1mred");
    assert_eq!(screen.tail(2), "before\nred");
    assert!(!screen.is_tail_redrawn(1));
    screen.feed(b"\r\x1b[2Kred");
    assert!(screen.is_tail_redrawn(1));
    assert!(!screen.is_tail_redrawn(2));
}

#[test]
fn starts_over_after_a_cursor_saved_before_the_resize_comes_back() {
    let mut screen = screen(20, 3, b"saved\x1b7\r\nlower");
    screen.resize(10, 3).unwrap();
    screen.feed(b"\x1b[3;1H\x1b[2Knew\x1b8!");
    assert_eq!(screen.tail(3), "saved!\nlower\nnew");
    assert!(
        !screen.is_tail_redrawn(1),
        "drawn before the copy started over"
    );
    screen.feed(b"\x1b[3;1H\x1b[2Knew");
    assert!(screen.is_tail_redrawn(1));
    assert!(!screen.is_tail_redrawn(2));
}

#[test]
fn waits_while_the_cursor_waits_to_wrap() {
    let mut screen = screen(8, 2, b"old\r\n\x1b[");
    screen.resize(4, 2).unwrap();
    screen.feed(b"mabcd");
    screen.feed(b"\r\n");
    assert!(!screen.is_tail_redrawn(2));
    screen.feed(b"\x1b[2J\x1b[Hfresh");
    assert_eq!(screen.tail(2), "fres\nh");
    assert!(screen.is_tail_redrawn(2));
}

#[test]
fn starts_over_when_a_vs16_widens_a_character_from_before_the_resize() {
    let mut screen = screen(20, 2, "❤".as_bytes());
    screen.resize(10, 2).unwrap();
    screen.feed(b"\x1b[2;1H\x1b[2Knew\x1b[1;2H\xef\xb8\x8f");
    assert!(
        !screen.is_tail_redrawn(1),
        "drawn before the copy started over"
    );
    screen.feed(b"\x1b[2;1H\x1b[2Knew");
    assert!(screen.is_tail_redrawn(1));
}

#[test]
fn trusts_what_a_full_screen_program_draws_again_after_a_resize() {
    let mut screen = screen(20, 3, b"normal\x1b[?1049h\x1b[Hold\r\nbox\r\nfooter");
    screen.resize(10, 3).unwrap();
    assert_eq!(screen.fresh_tail(3), None);
    screen.feed(b"\x1b[3;1H\x1b[2Kfooter");
    assert_eq!(screen.fresh_tail(3).as_deref(), Some("footer"));
    screen.feed(b"\x1b[2J\x1b[Hdrawn");
    assert!(screen.is_tail_redrawn(3));
    // The screen behind is as the program left it before the resize.
    screen.feed(b"\x1b[?1049l");
    assert_eq!(screen.tail(3), "normal");
    assert!(!screen.is_tail_redrawn(3));
    screen.feed(b"\x1b[2J\x1b[Hnew");
    assert!(screen.is_tail_redrawn(3));
}

#[test]
fn distrusts_the_screen_behind_an_alternate_one_entered_after_a_resize() {
    let mut screen = screen(20, 2, b"old");
    screen.resize(10, 2).unwrap();
    screen.feed(b"\x1b[?1049h");
    assert!(screen.is_tail_redrawn(2));
    screen.feed(b"\x1b[?1049l");
    assert_eq!(screen.tail(2), "old");
    assert!(!screen.is_tail_redrawn(2));
}

#[test]
fn trusts_a_rebuilt_alternate_screen_once_drawn_again() {
    let mut screen = screen(10, 2, b"\x1b[?1049hbox\r\nfoot");
    screen.distrust();
    assert_eq!(screen.fresh_tail(2), None);
    screen.feed(b"\x1b[2J\x1b[Hbox\r\nfoot");
    assert!(screen.is_tail_redrawn(2));
}

#[test]
fn a_second_resize_makes_everything_old_again() {
    let mut screen = screen(20, 2, b"old");
    screen.resize(10, 2).unwrap();
    screen.feed(b"\x1b[2J\x1b[Hnew");
    assert!(screen.is_tail_redrawn(2));
    screen.resize(5, 2).unwrap();
    assert!(!screen.is_tail_redrawn(2));
    assert_eq!(screen.fresh_tail(2), None);
}

#[test]
fn gives_the_whole_tail_as_fresh_before_any_resize() {
    let screen = screen(10, 3, b"a\r\nb\r\nc");
    assert_eq!(screen.fresh_tail(2).as_deref(), Some("b\nc"));
    assert_eq!(screen.fresh_tail(0).as_deref(), Some(""));
}

#[test]
fn gives_the_rows_redrawn_at_the_bottom_and_leaves_out_the_old_ones_above() {
    let mut screen = screen(30, 5, b"history line\r\n> box\r\nfooter");
    screen.resize(20, 5).unwrap();
    assert_eq!(screen.fresh_tail(3), None, "the bottom row is old");
    screen.feed(b"\r\x1b[2Kfooter");
    assert_eq!(screen.fresh_tail(3).as_deref(), Some("footer"));
    screen.feed(b"\x1b[1A\r\x1b[2K> box\r\n");
    assert_eq!(screen.fresh_tail(3).as_deref(), Some("> box\nfooter"));
    assert_eq!(screen.tail(3), "history line\n> box\nfooter");
    assert_eq!(screen.fresh_tail(2), Some(screen.tail(2)));
    assert!(screen.is_tail_redrawn(2));
}

#[test]
fn stops_at_a_row_drawn_over_only_in_part() {
    let mut screen = screen(20, 2, b"Ultracode needs x\r\nend");
    screen.resize(10, 2).unwrap();
    screen.feed(b"\x1b[1;1HUltra\x1b[2;1H\x1b[2Kend");
    assert_eq!(screen.fresh_tail(2).as_deref(), Some("end"));
}

#[test]
fn counts_a_blank_row_as_drawn_only_once_the_program_erased_it() {
    // xterm may have reflowed old text into a row vt100 left blank.
    let mut untouched = screen(20, 4, b"old\r\n\r\nbox\r\nfoot");
    untouched.resize(10, 4).unwrap();
    untouched.feed(b"\x1b[3;1H\x1b[Jbox\r\nfoot");
    assert_eq!(untouched.fresh_tail(4).as_deref(), Some("box\nfoot"));
    let mut erased = screen(20, 4, b"old\r\n\r\nbox\r\nfoot");
    erased.resize(10, 4).unwrap();
    erased.feed(b"\x1b[2;1H\x1b[J\r\nbox\r\nfoot");
    assert_eq!(erased.fresh_tail(4).as_deref(), Some("\nbox\nfoot"));
}

#[test]
fn counts_a_row_as_drawn_only_when_the_program_reached_all_of_it() {
    let mut screen = screen(20, 2, b"top\r\n");
    screen.resize(10, 2).unwrap();
    // Written without erasing the rest: what xterm holds there is unknown.
    screen.feed(b"\x1b[2;1Hlast");
    assert_eq!(screen.fresh_tail(2), None);
    screen.feed(b"\x1b[K");
    assert_eq!(screen.fresh_tail(2).as_deref(), Some("last"));
}

#[test]
fn compares_each_row_in_place_not_the_text_of_the_two_tails() {
    // An old footer below a fresh copy of it reads like the copy's tail, yet it is old.
    let mut screen = screen(20, 3, b"a\r\nfoot\r\nfoot");
    screen.resize(10, 3).unwrap();
    screen.feed(b"\x1b[2;1H\x1b[2Kfoot");
    assert_eq!(screen.tail(1), "foot");
    assert!(!screen.is_tail_redrawn(1));
    assert_eq!(screen.fresh_tail(1), None);
}

#[test]
fn distrusts_a_rebuilt_screen_until_its_program_draws_again() {
    let mut screen = screen(10, 2, b"box\r\nfoot");
    screen.distrust();
    assert_eq!(screen.fresh_tail(2), None);
    screen.feed(b"\r\x1b[2Kfoot");
    assert_eq!(screen.fresh_tail(2).as_deref(), Some("foot"));
    let mut blank = Screen::new(10, 2).unwrap();
    blank.distrust();
    assert!(blank.is_tail_redrawn(2));
}
