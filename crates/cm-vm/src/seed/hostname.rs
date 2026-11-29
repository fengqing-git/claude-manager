//! Host names for the guest.
//!
//! A fleet of accounts called `cm-claude2`, `cm-claude3`, … is one grep away from being one
//! fleet. These are the names a normal Linux install ends up with: what the installer would
//! have proposed, or what someone types when they set up their own machine.

use cm_model::HardwareProfile;

/// RFC 1123 host labels; 63 is the DNS limit for one label.
const MAX_LEN: usize = 63;

/// What a Debian install ends up called when the person keeps the default, or names the box
/// after what it is. Names that would claim another distribution are left out on purpose:
/// `/etc/os-release` says Debian, and a host name that disagrees is its own tell.
const GENERIC: [&str; 8] = [
    "debian",
    "linux",
    "workstation",
    "desktop",
    "devbox",
    "dev-box",
    "linux-box",
    "dev",
];

/// Whether `name` is a host name the guest may keep.
pub fn is_valid(name: &str) -> bool {
    (1..=MAX_LEN).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && !name.starts_with('-')
        && !name.ends_with('-')
}

/// The name this account's Linux gets: a machine of that class, owned by that user, skipping
/// names other accounts already use.
pub fn generate(
    profile: &HardwareProfile,
    user: &str,
    seed: &[u8; 32],
    taken: &[String],
) -> String {
    let candidates = candidates(profile, user);
    let start = (fnv1a(seed) % candidates.len() as u64) as usize;
    for offset in 0..candidates.len() {
        let name = &candidates[(start + offset) % candidates.len()];
        if !taken.iter().any(|taken| taken == name) {
            return name.clone();
        }
    }
    // Every usual name is in use. Keep the shape and number them, which is what someone with
    // several machines at home would do.
    for suffix in 2..=9u8 {
        let name = format!("{}-{suffix}", candidates[0]);
        if is_valid(&name) && !taken.iter().any(|taken| taken == &name) {
            return name;
        }
    }
    format!("{}-{start:x}", candidates[0])
}

/// The names this machine could have: the ones a person sets from the hardware it is, then
/// the plain defaults. The personal ones appear twice so they are picked more often, which is
/// also how real machines look.
fn candidates(profile: &HardwareProfile, user: &str) -> Vec<String> {
    let user = sanitize(user);
    let class = class_word(profile);
    let mut personal = Vec::with_capacity(4);
    if let Some(model) = model_token(profile) {
        personal.push(format!("{user}-{model}"));
    }
    personal.push(format!("{user}-{class}"));
    personal.push(format!("{user}-linux"));
    personal.push(format!("{user}-pc"));
    personal.retain(|name| is_valid(name));
    personal.dedup();

    let mut names = Vec::with_capacity(personal.len() * 2 + GENERIC.len() + 1);
    names.extend(personal.iter().cloned());
    names.extend(personal.iter().cloned());
    names.extend(GENERIC.iter().map(|name| (*name).to_owned()));
    names.push(class.to_owned());
    names.retain(|name| is_valid(name));
    if names.is_empty() {
        names.push("linux".to_owned());
    }
    names
}

/// How the machine would be described at a glance: what a person names a box after.
fn class_word(profile: &HardwareProfile) -> &'static str {
    match profile.chassis.kind {
        8..=11 | 14 => "laptop",
        28..=34 => "server",
        35..=36 => "mini",
        _ => "desktop",
    }
}

/// A short, readable token for the model, or `None` when the firmware only says
/// "To Be Filled By O.E.M." or "Default string".
fn model_token(profile: &HardwareProfile) -> Option<String> {
    const PLACEHOLDERS: [&str; 6] = [
        "default string",
        "system version",
        "system product name",
        "to be filled by o.e.m.",
        "not specified",
        "unknown",
    ];
    let family = profile.system.family.trim().to_ascii_lowercase();
    let source = if family.is_empty() || PLACEHOLDERS.contains(&family.as_str()) {
        profile.system.product.trim().to_ascii_lowercase()
    } else {
        family
    };
    if source.is_empty() || PLACEHOLDERS.contains(&source.as_str()) {
        return None;
    }
    let token = sanitize(&source);
    let token = token.trim_matches('-').to_owned();
    let token: String = token.chars().take(20).collect();
    let token = token.trim_end_matches('-').to_owned();
    (!token.is_empty() && token.chars().any(|c| c.is_ascii_alphabetic())).then_some(token)
}

/// Lower-case, letters, digits and single dashes.
fn sanitize(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut last_dash = true;
    for byte in text.bytes() {
        let mapped = match byte {
            b'A'..=b'Z' => byte.to_ascii_lowercase(),
            b'a'..=b'z' | b'0'..=b'9' => byte,
            _ => b'-',
        };
        if mapped == b'-' {
            if last_dash {
                continue;
            }
            last_dash = true;
            result.push('-');
        } else {
            last_dash = false;
            result.push(char::from(mapped));
        }
    }
    while result.ends_with('-') {
        result.pop();
    }
    result
}

pub(super) fn fnv1a(seed: &[u8; 32]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in seed {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use cm_model::HardwareArch;

    use super::*;

    fn profile(arch: HardwareArch, seed: u8) -> HardwareProfile {
        HardwareProfile::generate(arch, [seed; 32], &[]).unwrap()
    }

    #[test]
    fn every_name_a_linux_machine_could_have() {
        for arch in [HardwareArch::X86_64, HardwareArch::Aarch64] {
            for seed in 0..8u8 {
                let machine = profile(arch, seed);
                for user in ["zoe", "Zoe Smith", "_svc"] {
                    let name = generate(&machine, user, &[seed; 32], &[]);
                    assert!(is_valid(&name), "{name}");
                    assert!(!name.starts_with("cm-"), "{name}");
                    assert!(!name.contains("claude"), "{name}");
                    assert!(name.len() <= MAX_LEN, "{name}");
                }
            }
        }
    }

    #[test]
    fn a_name_it_already_knows_is_skipped() {
        let machine = profile(HardwareArch::X86_64, 3);
        let first = generate(&machine, "zoe", &[7; 32], &[]);
        let second = generate(&machine, "zoe", &[7; 32], std::slice::from_ref(&first));
        assert_ne!(first, second);
        let third = generate(&machine, "zoe", &[7; 32], &[first.clone(), second.clone()]);
        assert_ne!(third, first);
        assert_ne!(third, second);
    }

    #[test]
    fn the_machine_class_shows_up_in_the_choices() {
        let mut laptop = profile(HardwareArch::X86_64, 13);
        laptop.chassis.kind = 10;
        assert_eq!(class_word(&laptop), "laptop");
        let names = candidates(&laptop, "zoe");
        assert!(names.iter().any(|name| name == "zoe-laptop"), "{names:?}");
        assert!(names.iter().any(|name| name == "laptop"), "{names:?}");
        assert!(
            !names
                .iter()
                .any(|name| name == "ubuntu" || name == "fedora"),
            "{names:?}"
        );
    }

    #[test]
    fn placeholders_never_become_a_host_name() {
        let mut machine = profile(HardwareArch::X86_64, 5);
        machine.system.family = "To Be Filled By O.E.M.".into();
        machine.system.product = "Default string".into();
        assert!(model_token(&machine).is_none());
        let name = generate(&machine, "zoe", &[1; 32], &[]);
        assert!(is_valid(&name), "{name}");
    }

    #[test]
    fn a_user_name_can_hold_anything() {
        assert_eq!(sanitize("Zoe Smith"), "zoe-smith");
        assert_eq!(sanitize("__svc--01!!"), "svc-01");
        assert_eq!(sanitize("É"), "");
        assert!(is_valid(&generate(
            &profile(HardwareArch::X86_64, 2),
            "É 使用者",
            &[2; 32],
            &[]
        )));
    }
}
