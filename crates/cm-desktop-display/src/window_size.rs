//! The size of the app's main window, kept between launches. Claude Desktop (Electron) saves
//! window bounds that include its frame insets and restores them as the window size, so each
//! launch grew the window by the insets; the size the person last had is kept here instead and
//! asked for in the main window's first configure.

/// Smallest and largest remembered side, logical pixels.
const MIN_SIDE: i32 = 200;
const MAX_SIDE: i32 = 8192;

pub(crate) fn parse(text: &str) -> Option<(i32, i32)> {
    let mut numbers = text.split_whitespace().map(str::parse::<i32>);
    let width = numbers.next()?.ok()?;
    let height = numbers.next()?.ok()?;
    if numbers.next().is_some() {
        return None;
    }
    let is_sane = |side: i32| (MIN_SIDE..=MAX_SIDE).contains(&side);
    (is_sane(width) && is_sane(height)).then_some((width, height))
}

pub(crate) fn format(size: (i32, i32)) -> String {
    format!("{} {}\n", size.0, size.1)
}

/// Kept inside the work area of the screen the window opens on.
pub(crate) fn fit(size: (i32, i32), work_area: (i32, i32)) -> (i32, i32) {
    (
        size.0.min(work_area.0.max(MIN_SIDE)),
        size.1.min(work_area.1.max(MIN_SIDE)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_a_size() {
        assert_eq!(parse(&format((1224, 844))), Some((1224, 844)));
    }

    #[test]
    fn refuses_junk_and_absurd_sizes() {
        assert_eq!(parse(""), None);
        assert_eq!(parse("12 844"), None);
        assert_eq!(parse("1224 844 3"), None);
        assert_eq!(parse("wide tall"), None);
        assert_eq!(parse("99999 844"), None);
    }

    #[test]
    fn fits_the_work_area() {
        assert_eq!(fit((2000, 1500), (1440, 794)), (1440, 794));
        assert_eq!(fit((1224, 700), (1440, 794)), (1224, 700));
        assert_eq!(fit((1224, 700), (1, 1)), (MIN_SIDE, MIN_SIDE));
    }
}
