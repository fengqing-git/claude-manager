use cm_desktop_wire::unpack_rect;

use super::worker::Need;
use super::*;
use crate::canvas::{Alpha, Canvas, Source, compose};

/// Rows like a conversation: runs of background, "text" of a few colours, and noise.
fn page(width: i32, height: i32, seed: u64) -> Canvas {
    let mut state = seed | 1;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let mut bytes = Vec::with_capacity(width as usize * height as usize * 4);
    for _ in 0..height {
        let kind = next() % 3;
        for x in 0..width {
            let pixel = match kind {
                0 => [250, 249, 245, 255],
                1 if (x / 3) % 4 == 0 => [30, 30, 30, 255],
                1 => [250, 249, 245, 255],
                _ => {
                    let value = next();
                    [value as u8, (value >> 8) as u8, (value >> 16) as u8, 255]
                }
            };
            bytes.extend(pixel);
        }
    }
    let mut canvas = Canvas::default();
    canvas.resize(width, height);
    canvas.copy_from(
        &Source {
            bytes: &bytes,
            stride: width as usize * 4,
            alpha: Alpha::Premultiplied,
        },
        canvas.bounds(),
    );
    canvas
}

fn threaded() -> Limits {
    Limits {
        threads: 4,
        parallel_bytes: 1,
        min_band_bytes: 1,
    }
}

fn one_thread() -> Limits {
    Limits {
        threads: 1,
        ..threaded()
    }
}

/// Packs and unpacks every rectangle as the host does, checking each against `compose`.
fn check(packer: &mut Packer, rects: &[Rect], layers: &[Layer<'_>]) -> Vec<u8> {
    let mut payload = vec![9, 9];
    let packed = packer.pack(rects, layers, &mut payload, true);
    let lens = packed.lens.to_vec();
    assert_eq!(lens.len(), rects.len());
    assert_eq!(
        packed.raw,
        rects.iter().map(rect_bytes).sum::<usize>(),
        "raw size"
    );
    let mut at = 2;
    for (rect, len) in rects.iter().zip(&lens) {
        let block = &payload[at..at + *len as usize];
        at += *len as usize;
        let pixels = unpack_rect(block, rect.width as u32, rect.height as u32).unwrap();
        let mut expected = Vec::new();
        compose(*rect, layers, &mut expected);
        assert!(pixels == expected, "{rect:?} differs");
    }
    assert_eq!(at, payload.len());
    payload.split_off(2)
}

#[test]
fn bands_of_a_large_frame_join_back_into_one_block_per_rectangle() {
    let window = page(300, 200, 1);
    let layers = [Layer {
        canvas: &window,
        x: 0,
        y: 0,
    }];
    let rects = [Rect::new(0, 0, 300, 160), Rect::new(10, 170, 50, 30)];
    let mut packer = Packer::new(Limits {
        min_band_bytes: 20_000,
        ..threaded()
    });
    check(&mut packer, &rects, &layers);
    assert_eq!(packer.spans.len(), 2);
    assert!(packer.spans[0].len() > 4, "the big rectangle was cut");
    assert!(packer.bands.iter().all(|band| band.rect.height > 0));
    let rows: i32 = packer.bands[packer.spans[0].clone()]
        .iter()
        .map(|band| band.rect.height)
        .sum();
    assert_eq!(rows, 160);
}

#[test]
fn threads_and_one_thread_unpack_to_the_same_pixels_for_any_stack() {
    let window = page(120, 90, 2);
    let shadowed = page(140, 110, 3);
    let popup = page(30, 20, 4);
    let stacks: [Vec<Layer<'_>>; 3] = [
        vec![Layer {
            canvas: &window,
            x: 0,
            y: 0,
        }],
        vec![Layer {
            canvas: &shadowed,
            x: -10,
            y: -10,
        }],
        vec![
            Layer {
                canvas: &window,
                x: 0,
                y: 0,
            },
            Layer {
                canvas: &popup,
                x: 40,
                y: 50,
            },
        ],
    ];
    let frames = [
        vec![Rect::new(0, 0, 120, 90)],
        vec![Rect::new(0, 0, 120, 1), Rect::new(0, 1, 120, 89)],
        vec![Rect::new(5, 5, 60, 70), Rect::new(70, 0, 50, 90)],
    ];
    let mut threaded = Packer::new(threaded());
    let mut single = Packer::new(one_thread());
    for layers in &stacks {
        for rects in &frames {
            check(&mut threaded, rects, layers);
            check(&mut single, rects, layers);
        }
    }
}

#[test]
fn small_frames_stay_on_the_calling_thread_in_one_piece() {
    let window = page(64, 64, 5);
    let layers = [Layer {
        canvas: &window,
        x: 0,
        y: 0,
    }];
    let mut packer = Packer::new(Limits::for_this_machine());
    let mut payload = Vec::new();
    let packed = packer.pack(&[Rect::new(0, 0, 64, 64)], &layers, &mut payload, false);
    assert_eq!(packed.times.threads, 1);
    assert_eq!(packed.times.bands, 1);
    assert_eq!(
        payload,
        cm_desktop_wire::pack_rect(&window_bytes(&window, 64, 64))
    );
}

fn window_bytes(canvas: &Canvas, width: i32, height: i32) -> Vec<u8> {
    let mut out = Vec::new();
    compose(
        Rect::from_size(width, height),
        &[Layer { canvas, x: 0, y: 0 }],
        &mut out,
    );
    out
}

#[test]
fn plans_a_few_bands_a_thread_of_whole_rows() {
    let mut packer = Packer::new(Limits {
        threads: 4,
        parallel_bytes: PARALLEL_BYTES,
        min_band_bytes: MIN_BAND_BYTES,
    });
    // A 2x scroll: 2400 × 1293 changed of 2400 × 1600.
    assert_eq!(packer.plan(&[Rect::new(0, 154, 2400, 1293)]), 4);
    assert_eq!(packer.bands.len(), 16);
    assert!(
        packer
            .bands
            .iter()
            .all(|band| band.is_cut && band.rect.width == 2400)
    );
    // Typing: one small rectangle, no threads.
    assert_eq!(packer.plan(&[Rect::new(300, 900, 40, 60)]), 1);
    assert_eq!(packer.bands.len(), 1);
    assert!(!packer.bands[0].is_cut);
    // Around the threshold: bands no smaller than the minimum.
    assert_eq!(packer.plan(&[Rect::new(0, 0, 1024, 255)]), 1);
    assert_eq!(packer.plan(&[Rect::new(0, 0, 1024, 256)]), 4);
    assert_eq!(packer.bands.len(), 8);
}

#[test]
fn buffers_carry_no_pixels_from_one_frame_into_the_next() {
    let big = page(200, 150, 6);
    let small = page(40, 30, 7);
    let mut packer = Packer::new(threaded());
    for (canvas, width, height) in [(&big, 200, 150), (&small, 40, 30), (&big, 200, 150)] {
        let layers = [Layer {
            canvas,
            x: -3,
            y: 0,
        }];
        check(&mut packer, &[Rect::new(0, 0, width - 3, height)], &layers);
        check(
            &mut packer,
            &[Rect::new(0, height / 2, width - 3, 2)],
            &layers,
        );
    }
}

#[test]
fn helpers_wait_for_the_next_frame_and_leave_the_canvases_unshared() {
    let window = page(400, 300, 8);
    let popup = page(60, 40, 9);
    let layers = [
        Layer {
            canvas: &window,
            x: 0,
            y: 0,
        },
        Layer {
            canvas: &popup,
            x: 100,
            y: 100,
        },
    ];
    let mut packer = Packer::new(threaded());
    for round in 0..20 {
        let rects = [Rect::new(0, round, 400, 300 - round)];
        check(&mut packer, &rects, &layers);
        assert_eq!(packer.helpers(), 3, "the same helpers every frame");
        assert!(!window.is_shared() && !popup.is_shared());
    }
}

#[test]
fn a_whole_window_on_one_thread_keeps_its_buffer() {
    // 2400 × 1600 needs more room than `KEEP_BYTES` in the output buffer.
    let window = page(2400, 1600, 10);
    let layers = [Layer {
        canvas: &window,
        x: 0,
        y: 0,
    }];
    let mut packer = Packer::new(one_thread());
    let mut payload = Vec::new();
    let whole = [Rect::new(0, 0, 2400, 1600)];
    packer.pack(&whole, &layers, &mut payload, false);
    let kept = packer.kept();
    assert!(kept.0 > 16 << 20);
    for _ in 0..3 {
        payload.clear();
        packer.pack(&whole, &layers, &mut payload, false);
        assert_eq!(packer.kept(), kept);
    }
}

#[test]
fn a_buffer_shrinks_only_after_frames_long_needing_much_less() {
    let mut need = Need::default();
    let mut buffer = vec![0u8; 20 << 20];
    // Frames are watched in windows of 120.
    for _ in 0..480 {
        need.note(17 << 20);
        need.trim(&mut buffer);
    }
    assert_eq!(buffer.len(), 20 << 20);
    for frame in 1..=120 {
        need.note(1 << 20);
        need.trim(&mut buffer);
        let expected = if frame < 120 { 20 << 20 } else { 1 << 20 };
        assert_eq!(buffer.len(), expected, "frame {frame}");
    }
    // A cleared payload: no length, its room is what counts.
    let mut payload = Vec::<u8>::with_capacity(40 << 20);
    for _ in 0..240 {
        payload.clear();
        need.note(1024);
        need.trim(&mut payload);
    }
    assert!(payload.capacity() < 1 << 20, "{}", payload.capacity());
    // Room reserved past the length while growing counts too.
    let mut grown = vec![0u8; 1 << 20];
    grown.reserve(30 << 20);
    for _ in 0..120 {
        need.note(1 << 20);
        need.trim(&mut grown);
    }
    assert!(grown.capacity() < 2 << 20, "{}", grown.capacity());
    assert_eq!(grown.len(), 1 << 20);
    // Up to 16 MiB stays, whatever frames need.
    let mut small = vec![0u8; 16 << 20];
    for _ in 0..240 {
        need.note(10);
        need.trim(&mut small);
    }
    assert_eq!(small.capacity(), 16 << 20);
}

/// Random stacks, rectangles and band sizes against `compose`, on one to four threads.
#[test]
fn random_frames_unpack_to_the_composed_pixels() {
    let mut state = 0x1234_5678_9ABC_DEF1_u64;
    let mut below = |limit: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % limit.max(1) as u64) as usize
    };
    let mut packers: Vec<Packer> = (1..=4)
        .map(|threads| {
            Packer::new(Limits {
                threads,
                ..threaded()
            })
        })
        .collect();
    for round in 0..300 {
        let (width, height) = (1 + below(260) as i32, 1 + below(180) as i32);
        let canvases: Vec<Canvas> = (0..below(4))
            .map(|_| {
                page(
                    1 + below(300) as i32,
                    1 + below(200) as i32,
                    below(1000) as u64,
                )
            })
            .collect();
        let layers: Vec<Layer<'_>> = canvases
            .iter()
            .map(|canvas| Layer {
                canvas,
                x: below(80) as i32 - 40,
                y: below(80) as i32 - 40,
            })
            .collect();
        let rects: Vec<Rect> = (0..1 + below(4))
            .map(|_| {
                let (x, y) = (below(width as usize) as i32, below(height as usize) as i32);
                let w = 1 + below((width - x) as usize) as i32;
                let h = 1 + below((height - y) as usize) as i32;
                Rect::new(x, y, w, h)
            })
            .collect();
        let packer = &mut packers[round % 4];
        packer.set_min_band(1 + below(6000));
        check(packer, &rects, &layers);
    }
}
