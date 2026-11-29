/// `wanted` when free, otherwise `wanted (2)`, `wanted (3)`, …, shortened to `max_chars`.
/// A ` (n)` already ending `wanted` is replaced instead of kept, so copies of copies don't
/// pile up numbers. Returns `None` only when every number is taken.
pub(crate) fn free_name(
    wanted: &str,
    max_chars: usize,
    mut is_taken: impl FnMut(&str) -> bool,
) -> Option<String> {
    if !is_taken(wanted) {
        return Some(wanted.to_owned());
    }
    let base = without_number(wanted);
    // Each number gives a different name, so one is free after at most as many tries as
    // there are names in use.
    (2..=u32::MAX).find_map(|number| {
        let suffix = format!(" ({number})");
        let room = max_chars.saturating_sub(suffix.chars().count());
        let cut: String = base.chars().take(room).collect();
        let candidate = format!("{}{suffix}", cut.trim_end());
        (!is_taken(&candidate)).then_some(candidate)
    })
}

/// `name` without a trailing ` (n)`, where n is a number written without leading zeros.
fn without_number(name: &str) -> &str {
    let Some((base, digits)) = name
        .strip_suffix(')')
        .and_then(|inner| inner.rsplit_once(" ("))
    else {
        return name;
    };
    let is_number = !digits.is_empty()
        && !digits.starts_with('0')
        && digits.bytes().all(|b| b.is_ascii_digit());
    let base = base.trim_end();
    if is_number && !base.is_empty() {
        base
    } else {
        name
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    const MAX_CHARS: usize = 40;

    fn pick(taken: &mut HashSet<String>, wanted: &str) -> String {
        let name = free_name(wanted, MAX_CHARS, |name| taken.contains(name)).unwrap();
        taken.insert(name.clone());
        name
    }

    fn taken(names: &[&str]) -> HashSet<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn copies_of_copies_renumber_instead_of_stacking() {
        let mut names = taken(&["美国"]);
        assert_eq!(pick(&mut names, "美国"), "美国 (2)");
        assert_eq!(pick(&mut names, "美国 (2)"), "美国 (3)");
        assert_eq!(pick(&mut names, "美国 (3)"), "美国 (4)");
        assert_eq!(pick(&mut names, "美国 (4)"), "美国 (5)");
        assert_eq!(pick(&mut names, "美国 (2)"), "美国 (6)");
    }

    #[test]
    fn renumbering_takes_the_lowest_free_number() {
        let mut names = taken(&["美国", "美国 (4)"]);
        assert_eq!(pick(&mut names, "美国 (4)"), "美国 (2)");
        let mut names = taken(&["美国 (4)"]);
        assert_eq!(
            pick(&mut names, "美国 (4)"),
            "美国 (2)",
            "never the bare name"
        );
    }

    #[test]
    fn a_free_name_ending_in_a_number_stays_as_is() {
        let mut names = taken(&["美国", "美国 (2)"]);
        assert_eq!(pick(&mut names, "美国 (4)"), "美国 (4)");
        assert_eq!(pick(&mut names, "Port (443)"), "Port (443)");
    }

    #[test]
    fn only_a_spaced_plain_number_counts_as_a_copy_number() {
        let mut names = taken(&["Port (443)", "Team (A)", "Build (007)", "Room(3)", "(3)"]);
        assert_eq!(pick(&mut names, "Port (443)"), "Port (2)");
        assert_eq!(pick(&mut names, "Team (A)"), "Team (A) (2)");
        assert_eq!(pick(&mut names, "Build (007)"), "Build (007) (2)");
        assert_eq!(pick(&mut names, "Room(3)"), "Room(3) (2)");
        assert_eq!(pick(&mut names, "(3)"), "(3) (2)");
        let mut names = taken(&["Old (2) (2)"]);
        assert_eq!(pick(&mut names, "Old (2) (2)"), "Old (2) (3)");
    }

    #[test]
    fn numbered_names_stay_within_the_length_limit() {
        let long = "y".repeat(MAX_CHARS);
        let mut names = taken(&[&long]);
        let copy = pick(&mut names, &long);
        assert_eq!(copy, format!("{} (2)", "y".repeat(36)));
        let copy_of_copy = pick(&mut names, &copy);
        assert_eq!(copy_of_copy, format!("{} (3)", "y".repeat(36)));
        assert_eq!(copy_of_copy.chars().count(), MAX_CHARS);

        let mut names: HashSet<String> = (2..=9)
            .map(|number| format!("{} ({number})", "y".repeat(36)))
            .collect();
        let tenth = pick(&mut names, &format!("{} (9)", "y".repeat(36)));
        assert_eq!(tenth, format!("{} (10)", "y".repeat(35)));
        assert_eq!(tenth.chars().count(), MAX_CHARS);
    }

    #[test]
    fn a_cut_ending_in_a_space_leaves_one_space_before_the_number() {
        let spaced = format!("{} tail", "x".repeat(MAX_CHARS - 5));
        let mut names = taken(&[&spaced]);
        assert_eq!(pick(&mut names, &spaced), format!("{} (2)", "x".repeat(35)));
    }
}
