//! A `frame` message: the changed rectangles of a window, one LZ4 block each.

use cm_desktop_wire::{
    FrameRect, MAX_BUFFER_SIDE, SCALE_DENOMINATOR, ToHost, WindowId, WireError, encode_header,
};

use crate::geometry::Rect;
use crate::scale::{Scale, Told};

#[derive(Debug, Clone)]
pub(crate) struct FramePlan {
    pub id: WindowId,
    pub serial: u64,
    /// Whole, the next one up from `scale_120`.
    pub scale: u32,
    /// Exact, when this computer's hello gave a fractional scale.
    pub scale_120: Option<u32>,
    pub width: u32,
    pub height: u32,
    /// Inside `width` × `height`, none empty.
    pub rects: Vec<Rect>,
}

impl FramePlan {
    pub fn scale_120(&self) -> u32 {
        self.scale_120
            .unwrap_or(self.scale.saturating_mul(SCALE_DENOMINATOR))
    }

    /// `2`, `1.25`.
    pub fn scale_shown(&self) -> Scale {
        Scale::from_120(self.scale_120())
    }
}

/// The buffer pixels of a window of `logical` pixels drawn at `scale`, or `None` when no frame
/// may go out: nothing to draw, more than the wire carries, or a scale above every one told.
/// The host ends the session over that last one (a Mac as well as Windows), so a window whose
/// app draws above them all on its own shows nothing instead; any scale told since the start,
/// whole or exact, goes out.
pub(crate) fn frame_size(logical: (i32, i32), scale: Scale, told: &Told) -> Option<(i32, i32)> {
    let (width, height) = (scale.ceil(logical.0), scale.ceil(logical.1));
    let fits = |side: i32| side > 0 && side <= MAX_BUFFER_SIDE as i32;
    (fits(width) && fits(height) && scale <= told.highest()).then_some((width, height))
}

/// Rectangles whose areas add up to more than the buffer (they overlap) become their bounding
/// box: the host refuses frames that would unpack into more pixels than they hold.
pub(crate) fn fit_rects(rects: Vec<Rect>, width: i32, height: i32) -> Vec<Rect> {
    let area: i64 = rects.iter().map(Rect::area).sum();
    if area <= i64::from(width) * i64::from(height) {
        return rects;
    }
    let bounds = rects
        .iter()
        .fold(Rect::default(), |bounds, rect| bounds.bounds(rect));
    vec![bounds]
}

/// The rectangles, in order, that fit in `max_bytes` of pixels, a rectangle cut between rows
/// where they stop fitting, and the rest. The first part is never empty: it takes at least one
/// row.
pub(crate) fn take_up_to(rects: Vec<Rect>, max_bytes: usize) -> (Vec<Rect>, Vec<Rect>) {
    let (mut now, mut later) = (Vec::new(), Vec::new());
    let mut room = max_bytes;
    for rect in rects {
        let row = rect.width.max(0) as usize * 4;
        let bytes = row * rect.height.max(0) as usize;
        if later.is_empty() && bytes <= room {
            room -= bytes;
            now.push(rect);
            continue;
        }
        let mut rows = if later.is_empty() {
            (room / row.max(1)).min(rect.height.max(0) as usize) as i32
        } else {
            0
        };
        if now.is_empty() {
            rows = rows.max(1);
        }
        if rows > 0 {
            now.push(Rect::new(rect.x, rect.y, rect.width, rows));
        }
        if rows < rect.height {
            later.push(Rect::new(
                rect.x,
                rect.y + rows,
                rect.width,
                rect.height - rows,
            ));
        }
        room = 0;
    }
    (now, later)
}

/// The message up to its payload: `lens` are the rectangles' blocks, which follow in order
/// (`Packer::pack`) and add up to `payload_len`.
pub(crate) fn encode_frame_header(
    plan: &FramePlan,
    lens: &[u32],
    payload_len: usize,
) -> Result<Vec<u8>, WireError> {
    if lens.len() != plan.rects.len() {
        return Err(WireError::Invalid("frame rectangles and blocks differ"));
    }
    let rects = plan
        .rects
        .iter()
        .zip(lens)
        .map(|(rect, len)| FrameRect {
            x: rect.x as u32,
            y: rect.y as u32,
            width: rect.width as u32,
            height: rect.height as u32,
            len: *len,
        })
        .collect();
    let message = ToHost::Frame {
        id: plan.id,
        serial: plan.serial,
        scale: plan.scale,
        scale_120: plan.scale_120,
        width: plan.width,
        height: plan.height,
        rects,
    };
    message.validate(payload_len)?;
    encode_header(&message, payload_len)
}

#[cfg(test)]
mod tests {
    use cm_desktop_wire::{Decoder, unpack_rect};

    use super::*;
    use crate::canvas::{Alpha, Canvas, Layer, Source};
    use crate::pack::{Limits, Packer};

    fn canvas(width: i32, height: i32) -> Canvas {
        let mut canvas = Canvas::default();
        canvas.resize(width, height);
        let bytes: Vec<u8> = (0..width * height * 4)
            .map(|index| (index / 4 % 251) as u8)
            .collect();
        canvas.copy_from(
            &Source {
                bytes: &bytes,
                stride: width as usize * 4,
                alpha: Alpha::Opaque,
            },
            canvas.bounds(),
        );
        canvas
    }

    #[test]
    fn round_trips_through_the_host_decoder() {
        let window = canvas(20, 10);
        let layers = [Layer::new(&window, 0, 0)];
        let plan = FramePlan {
            id: 3,
            serial: 9,
            scale: 2,
            scale_120: None,
            width: 20,
            height: 10,
            rects: vec![Rect::new(0, 0, 4, 2), Rect::new(10, 5, 10, 5)],
        };
        let mut packer = Packer::new(Limits::for_this_machine());
        let mut payload = Vec::new();
        let lens = packer
            .pack(&plan.rects, &layers, &mut payload, false)
            .lens
            .to_vec();
        let mut bytes = encode_frame_header(&plan, &lens, payload.len()).unwrap();
        bytes.extend_from_slice(&payload);
        let mut decoder = Decoder::new();
        decoder.push(&bytes);
        let (message, payload) = decoder.next::<ToHost>().unwrap().unwrap();
        message.validate(payload.len()).unwrap();
        let ToHost::Frame { rects, .. } = message else {
            panic!("not a frame");
        };
        let second = rects[1];
        let block = &payload[rects[0].len as usize..];
        let pixels = unpack_rect(block, second.width, second.height).unwrap();
        let mut row = Vec::new();
        for x in 10..20 {
            row.extend_from_slice(&[
                (5 * 20 + x) as u8,
                (5 * 20 + x) as u8,
                (5 * 20 + x) as u8,
                0xFF,
            ]);
        }
        assert_eq!(&pixels[..40], &row[..]);
    }

    #[test]
    fn a_fractional_frame_carries_its_exact_scale_and_a_whole_one_does_not() {
        let window = canvas(2560, 2);
        let layers = [Layer::new(&window, 0, 0)];
        for (scale, scale_120, shown) in
            [(2, Some(150), "1.25"), (2, None, "2"), (1, Some(120), "1")]
        {
            let plan = FramePlan {
                id: 1,
                serial: 1,
                scale,
                scale_120,
                width: 2560,
                height: 2,
                rects: vec![Rect::new(0, 0, 2560, 2)],
            };
            assert_eq!(plan.scale_shown().to_string(), shown);
            let mut packer = Packer::new(Limits::for_this_machine());
            let mut payload = Vec::new();
            let lens = packer
                .pack(&plan.rects, &layers, &mut payload, false)
                .lens
                .to_vec();
            let mut bytes = encode_frame_header(&plan, &lens, payload.len()).unwrap();
            bytes.extend_from_slice(&payload);
            let mut decoder = Decoder::new();
            decoder.push(&bytes);
            let (message, _) = decoder.next::<ToHost>().unwrap().unwrap();
            let ToHost::Frame {
                scale: sent,
                scale_120: sent_120,
                ..
            } = message
            else {
                panic!("not a frame");
            };
            assert_eq!((sent, sent_120), (scale, scale_120));
        }
    }

    #[test]
    fn a_frame_goes_out_at_any_scale_told_since_the_start_and_none_above() {
        // A Mac whose window went from a Retina screen to one at 1: an app still at 2 goes on.
        let mut told = Told::new();
        told.tell(Scale::whole(2), false);
        told.tell(Scale::ONE, false);
        assert_eq!(
            frame_size((800, 600), Scale::whole(2), &told),
            Some((1600, 1200))
        );
        assert_eq!(frame_size((800, 600), Scale::ONE, &told), Some((800, 600)));
        // Its own buffer scale of 3, never told: the host would end the session over it.
        assert_eq!(frame_size((800, 600), Scale::whole(3), &told), None);

        // Windows at 125 %: exact, or the whole scale of apps without fractional scales.
        let mut told = Told::new();
        told.tell(Scale::from_120(150), true);
        assert_eq!(
            frame_size((1001, 600), Scale::from_120(150), &told),
            Some((1252, 750))
        );
        assert_eq!(
            frame_size((1001, 600), Scale::whole(2), &told),
            Some((2002, 1200))
        );
        assert_eq!(frame_size((1001, 600), Scale::from_120(300), &told), None);

        let side = MAX_BUFFER_SIDE as i32;
        assert_eq!(frame_size((0, 600), Scale::ONE, &told), None);
        assert_eq!(frame_size((side, 1), Scale::ONE, &told), Some((side, 1)));
        assert_eq!(frame_size((side, 1), Scale::whole(2), &told), None);
    }

    #[test]
    fn overlapping_rectangles_that_cover_more_than_the_buffer_become_one() {
        let overlapping = vec![
            Rect::new(0, 0, 10, 8),
            Rect::new(0, 2, 10, 8),
            Rect::new(1, 1, 3, 3),
        ];
        let fitted = fit_rects(overlapping, 10, 10);
        assert_eq!(fitted, vec![Rect::new(0, 0, 10, 10)]);
        let plan = FramePlan {
            id: 1,
            serial: 1,
            scale: 1,
            scale_120: None,
            width: 10,
            height: 10,
            rects: fitted,
        };
        assert!(encode_frame_header(&plan, &[12], 12).is_ok());

        let apart = vec![Rect::new(0, 0, 2, 2), Rect::new(5, 5, 2, 2)];
        assert_eq!(fit_rects(apart.clone(), 10, 10), apart);
    }

    #[test]
    fn takes_whole_rows_up_to_a_size_and_leaves_the_rest() {
        let rects = vec![
            Rect::new(0, 0, 10, 4),
            Rect::new(0, 10, 10, 6),
            Rect::new(0, 20, 5, 5),
        ];
        // 10 × 4 pixels fit, then 2 of the next rectangle's 6 rows.
        let (now, later) = take_up_to(rects.clone(), 60 * 4);
        assert_eq!(now, vec![Rect::new(0, 0, 10, 4), Rect::new(0, 10, 10, 2)]);
        assert_eq!(later, vec![Rect::new(0, 12, 10, 4), Rect::new(0, 20, 5, 5)]);
        // Everything fits.
        let (now, later) = take_up_to(rects.clone(), usize::MAX);
        assert_eq!(now, rects);
        assert!(later.is_empty());
        // Less than a row still sends one row.
        let (now, later) = take_up_to(rects, 1);
        assert_eq!(now, vec![Rect::new(0, 0, 10, 1)]);
        assert_eq!(later.len(), 3);
        assert_eq!(later[0], Rect::new(0, 1, 10, 3));
    }

    #[test]
    fn refuses_a_rectangle_outside_the_frame_or_blocks_that_do_not_add_up() {
        let plan = FramePlan {
            id: 1,
            serial: 1,
            scale: 1,
            scale_120: None,
            width: 10,
            height: 10,
            rects: vec![Rect::new(5, 5, 10, 10)],
        };
        assert!(encode_frame_header(&plan, &[12], 12).is_err());
        assert!(encode_frame_header(&plan, &[], 0).is_err());
        let plan = FramePlan {
            rects: vec![Rect::new(0, 0, 10, 10)],
            ..plan
        };
        assert!(encode_frame_header(&plan, &[12], 13).is_err());
    }
}
