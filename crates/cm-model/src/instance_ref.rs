use crate::id::InstanceId;
use crate::instance::Slot;

const COMMAND_PREFIX: &str = "claude";

/// How a user or client refers to an account.
///
/// Text is resolved in this order: UUID, slot number (`2`), command name (`claude2`), then
/// name (case-insensitive). Name rules forbid the first three shapes, so at most one account
/// can match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstanceRef {
    Id(InstanceId),
    Slot(Slot),
    Name(String),
}

impl InstanceRef {
    pub fn parse(input: &str) -> Self {
        let text = input.trim();
        if let Ok(id) = text.parse::<InstanceId>() {
            return Self::Id(id);
        }
        if let Some(slot) = parse_slot(text).or_else(|| command_slot(text)) {
            return Self::Slot(slot);
        }
        Self::Name(text.to_owned())
    }
}

/// Parses `claudeN` (case-insensitive) into its slot.
pub fn command_slot(text: &str) -> Option<Slot> {
    command_digits(text).and_then(parse_slot)
}

/// Whether `text` has the shape of a `claudeN` command, even with an impossible slot.
pub(crate) fn is_command_name(text: &str) -> bool {
    command_digits(text).is_some()
}

fn command_digits(text: &str) -> Option<&str> {
    let prefix = text.get(..COMMAND_PREFIX.len())?;
    let digits = &text[COMMAND_PREFIX.len()..];
    let is_digits = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
    (prefix.eq_ignore_ascii_case(COMMAND_PREFIX) && is_digits).then_some(digits)
}

/// Accepts plain ASCII digits only; `u32::from_str` would also take a leading `+`.
fn parse_slot(text: &str) -> Option<Slot> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse::<u32>().ok().and_then(Slot::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_each_reference_shape() {
        let id = InstanceId::generate();
        assert_eq!(InstanceRef::parse(&id.to_string()), InstanceRef::Id(id));
        assert_eq!(
            InstanceRef::parse("2"),
            InstanceRef::Slot(Slot::new(2).unwrap())
        );
        assert_eq!(
            InstanceRef::parse("Claude12"),
            InstanceRef::Slot(Slot::new(12).unwrap())
        );
        assert_eq!(
            InstanceRef::parse(" Work "),
            InstanceRef::Name("Work".into())
        );
        assert_eq!(InstanceRef::parse("+2"), InstanceRef::Name("+2".into()));
        assert_eq!(InstanceRef::parse("0"), InstanceRef::Name("0".into()));
        assert_eq!(
            InstanceRef::parse("claude"),
            InstanceRef::Name("claude".into())
        );
    }

    #[test]
    fn command_slot_requires_digits_after_the_prefix() {
        assert_eq!(command_slot("claude3"), Slot::new(3));
        assert_eq!(command_slot("claude"), None);
        assert_eq!(command_slot("claude-3"), None);
        assert_eq!(command_slot("claude0"), None);
        assert_eq!(command_slot("cläude3"), None);
        assert!(is_command_name("claude0"));
    }
}
