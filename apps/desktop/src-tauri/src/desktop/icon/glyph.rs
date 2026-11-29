//! The account's initial on its badge, drawn by the platform's own text system so every script
//! looks as it does in the app's avatar (and on macOS, an emoji keeps its colours). Elsewhere
//! the badge shows its colour alone.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "macos")]
use self::macos::draw;
#[cfg(windows)]
use self::windows::draw;
use super::canvas::Paint;

/// The initial's em size against the badge's side, as the avatar sets it.
const FONT_SHARE: f64 = 0.58;
/// The most of the badge the initial's ink may span; wide characters are drawn smaller.
const MAX_INK_WIDTH: f64 = 0.70;
const MAX_INK_HEIGHT: f64 = 0.64;
/// Coverage under this is anti-aliasing haze, not ink.
const INK_THRESHOLD: f32 = 0.02;
/// Text systems place glyphs on whole pixels; drawing this many times larger and averaging
/// down centres the initial to a quarter pixel and smooths GDI's edges.
const SUPERSAMPLING: u32 = 4;
const ZERO_WIDTH_JOINER: char = '\u{200D}';

/// The first visible character of a name, uppercased, so 「工作」 shows 工 and "work" shows W;
/// "?" for a name without one. Matches the avatar's `initialOf`, with grapheme clusters
/// approximated by the joiners, marks and modifiers names actually use.
pub(super) fn initial_of(name: &str) -> String {
    let first = first_grapheme(name.trim());
    if first.is_empty() {
        "?".to_owned()
    } else {
        first.to_uppercase()
    }
}

fn first_grapheme(text: &str) -> &str {
    let mut characters = text.char_indices();
    let Some((_, first)) = characters.next() else {
        return "";
    };
    let mut end = first.len_utf8();
    let mut previous = first;
    let mut regional_indicators = usize::from(is_regional_indicator(first));
    for (index, character) in characters {
        let continues = is_extending(character)
            || previous == ZERO_WIDTH_JOINER
            || (is_regional_indicator(character) && regional_indicators == 1);
        if !continues {
            break;
        }
        regional_indicators += usize::from(is_regional_indicator(character));
        end = index + character.len_utf8();
        previous = character;
    }
    &text[..end]
}

fn is_regional_indicator(character: char) -> bool {
    ('\u{1F1E6}'..='\u{1F1FF}').contains(&character)
}

/// Characters that attach to the one before: combining marks, variation selectors, the joiner,
/// skin tones, emoji tags and the dependent signs of the Brahmic scripts.
fn is_extending(character: char) -> bool {
    let code = u32::from(character);
    let brahmic = (0x0900..=0x0DFF).contains(&code) && {
        let offset = code & 0x7F;
        offset <= 0x03 || (0x3A..=0x4F).contains(&offset) || (0x51..=0x57).contains(&offset)
    };
    brahmic
        || matches!(
            code,
            0x0300..=0x036F
                | 0x0E31
                | 0x0E34..=0x0E3A
                | 0x0E47..=0x0E4E
                | 0x1AB0..=0x1AFF
                | 0x1DC0..=0x1DFF
                | 0x200D
                | 0x20D0..=0x20FF
                | 0xFE00..=0xFE0F
                | 0xFE20..=0xFE2F
                | 0x1F3FB..=0x1F3FF
                | 0xE0020..=0xE007F
                | 0xE0100..=0xE01EF
        )
}

/// The initial drawn white (or in its own colours), centred on its ink, on a clear square.
pub(super) struct Glyph {
    side: u32,
    pixels: Vec<Paint>,
}

impl Glyph {
    pub(super) fn get(&self, x: u32, y: u32) -> Paint {
        if x >= self.side || y >= self.side {
            return Paint::CLEAR;
        }
        self.pixels[y as usize * self.side as usize + x as usize]
    }
}

/// `text` for a badge of `side` pixels, or `None` where the platform cannot draw it or it
/// leaves no ink.
pub(super) fn render(text: &str, side: u32) -> Option<Glyph> {
    if side == 0 {
        return None;
    }
    // Room around the badge's square, so ink the line box puts off-centre is measured whole.
    let pad = (side / 4).max(2);
    let canvas = side + 2 * pad;
    let target = f64::from(side);
    let mut font_size = target * FONT_SHARE;
    let mut ink = Ink::measure(&draw_smooth(text, canvas, font_size, (0.0, 0.0))?, canvas)?;
    let fit = (MAX_INK_WIDTH * target / ink.width()).min(MAX_INK_HEIGHT * target / ink.height());
    if fit < 1.0 {
        font_size *= fit;
        ink = Ink::measure(&draw_smooth(text, canvas, font_size, (0.0, 0.0))?, canvas)?;
    }
    let centre = f64::from(canvas) / 2.0;
    let offset = (centre - ink.center_x(), centre - ink.center_y());
    let drawn = draw_smooth(text, canvas, font_size, offset)?;
    let pixels = (pad..pad + side)
        .flat_map(|y| (pad..pad + side).map(move |x| (x, y)))
        .map(|(x, y)| drawn[y as usize * canvas as usize + x as usize])
        .collect();
    Some(Glyph { side, pixels })
}

/// The platform's drawing at `SUPERSAMPLING` times the size, averaged back down.
fn draw_smooth(text: &str, canvas: u32, font_size: f64, offset: (f64, f64)) -> Option<Vec<Paint>> {
    let factor = SUPERSAMPLING as usize;
    let scale = f64::from(SUPERSAMPLING);
    let large_side = canvas.checked_mul(SUPERSAMPLING)?;
    let large = draw(
        text,
        large_side,
        font_size * scale,
        (offset.0 * scale, offset.1 * scale),
    )?;
    let (side, large_side) = (canvas as usize, large_side as usize);
    if large.len() != large_side * large_side {
        return None;
    }
    let mut sums = vec![[0u32; 4]; side * side];
    for (row, pixels) in large.chunks_exact(large_side).enumerate() {
        let sums_row = &mut sums[row / factor * side..(row / factor + 1) * side];
        for (column, pixel) in pixels.iter().enumerate() {
            let sum = &mut sums_row[column / factor];
            for channel in 0..4 {
                sum[channel] += u32::from(pixel[channel]);
            }
        }
    }
    let samples = (factor * factor) as u32;
    Some(
        sums.into_iter()
            .map(|sum| Paint::from_premultiplied_average(sum, samples))
            .collect(),
    )
}

/// No text system to draw with: the badge shows its colour alone.
#[cfg(not(any(target_os = "macos", windows)))]
fn draw(_text: &str, _canvas: u32, _font_size: f64, _offset: (f64, f64)) -> Option<Vec<[u8; 4]>> {
    None
}

/// The box around a drawing's ink, to sub-pixel precision from its edge pixels' coverage.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Ink {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

impl Ink {
    fn measure(pixels: &[Paint], side: u32) -> Option<Self> {
        let side = side as usize;
        if pixels.len() != side * side {
            return None;
        }
        let alpha = |x: usize, y: usize| pixels[y * side + x].alpha();
        let inked = |x: usize, y: usize| alpha(x, y) > INK_THRESHOLD;
        let columns: Vec<usize> = (0..side)
            .filter(|&x| (0..side).any(|y| inked(x, y)))
            .collect();
        let rows: Vec<usize> = (0..side)
            .filter(|&y| (0..side).any(|x| inked(x, y)))
            .collect();
        let (&first_column, &last_column) = (columns.first()?, columns.last()?);
        let (&first_row, &last_row) = (rows.first()?, rows.last()?);
        let column_peak = |x: usize| (0..side).map(|y| alpha(x, y)).fold(0.0f32, f32::max);
        let row_peak = |y: usize| (0..side).map(|x| alpha(x, y)).fold(0.0f32, f32::max);
        Some(Self {
            left: first_column as f64 + 1.0 - f64::from(column_peak(first_column)),
            top: first_row as f64 + 1.0 - f64::from(row_peak(first_row)),
            right: last_column as f64 + f64::from(column_peak(last_column)),
            bottom: last_row as f64 + f64::from(row_peak(last_row)),
        })
    }

    fn width(&self) -> f64 {
        (self.right - self.left).max(1.0)
    }

    fn height(&self) -> f64 {
        (self.bottom - self.top).max(1.0)
    }

    fn center_x(&self) -> f64 {
        (self.left + self.right) / 2.0
    }

    fn center_y(&self) -> f64 {
        (self.top + self.bottom) / 2.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_first_visible_character_uppercased() {
        assert_eq!(initial_of("工作"), "工");
        assert_eq!(initial_of("work"), "W");
        assert_eq!(initial_of("  émile"), "É");
        assert_eq!(initial_of("e\u{301}mile"), "E\u{301}");
        assert_eq!(initial_of(""), "?");
        assert_eq!(initial_of("   "), "?");
    }

    #[test]
    fn keeps_emoji_sequences_and_flags_whole() {
        assert_eq!(initial_of("👩‍💻 dev"), "👩‍💻");
        assert_eq!(initial_of("👍🏽ok"), "👍🏽");
        assert_eq!(initial_of("🇹🇼🇯🇵"), "🇹🇼");
        assert_eq!(initial_of("❤️ love"), "❤️");
        assert_eq!(initial_of("कि"), "कि");
    }

    fn square(side: u32, left: u32, top: u32, size: u32) -> Vec<Paint> {
        (0..side * side)
            .map(|index| {
                let (x, y) = (index % side, index / side);
                let inside = (left..left + size).contains(&x) && (top..top + size).contains(&y);
                if inside {
                    Paint::white(1.0)
                } else {
                    Paint::CLEAR
                }
            })
            .collect()
    }

    #[test]
    fn measures_ink_to_its_edges() {
        let ink = Ink::measure(&square(20, 4, 6, 5), 20).unwrap();
        assert_eq!(
            ink,
            Ink {
                left: 4.0,
                top: 6.0,
                right: 9.0,
                bottom: 11.0
            }
        );
        assert!(Ink::measure(&square(20, 0, 0, 0), 20).is_none());
    }

    #[cfg(target_os = "macos")]
    fn assert_centred(text: &str, side: u32) {
        let glyph = render(text, side).unwrap_or_else(|| panic!("{text} draws"));
        let ink = Ink::measure(&glyph.pixels, side).unwrap();
        let middle = f64::from(side) / 2.0;
        assert!(
            (ink.center_x() - middle).abs() < 0.75 && (ink.center_y() - middle).abs() < 0.75,
            "{text} is centred: {ink:?}"
        );
        assert!(
            ink.width() > f64::from(side) * 0.3,
            "{text} is sizable: {ink:?}"
        );
        assert!(ink.width() <= f64::from(side) * MAX_INK_WIDTH + 1.0);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn draws_latin_and_cjk_initials_centred_on_their_ink() {
        assert_centred("W", 64);
        assert_centred("工", 64);
        assert_centred("W", 20);
        let glyph = render("W", 64).unwrap();
        let [red, green, blue, alpha] = glyph.get(32, 32).to_rgba8();
        assert!(
            alpha == 0 || (red > 250 && green > 250 && blue > 250),
            "white ink"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn leaves_no_glyph_for_text_without_ink() {
        assert!(render(" ", 40).is_none());
    }
}
