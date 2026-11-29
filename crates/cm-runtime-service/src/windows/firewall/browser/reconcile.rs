use std::collections::HashSet;
use std::io;

pub(super) const LAYER_COUNT: usize = 6;
pub(super) const MAX_OWNED_RULES: usize = 4096;

pub(super) struct Rule {
    pub(super) key: u128,
    pub(super) layer: usize,
    pub(super) owned: bool,
    pub(super) exact: bool,
}

#[derive(Debug)]
pub(super) struct Plan {
    pub(super) keep: [bool; LAYER_COUNT],
    pub(super) remove: Vec<u128>,
}

pub(super) fn plan(rules: &[Rule], current: [u128; LAYER_COUNT]) -> io::Result<Plan> {
    if rules.len() > MAX_OWNED_RULES {
        return Err(io::Error::other(
            "browser rule inventory exceeded its bound",
        ));
    }
    let mut result = Plan {
        keep: [false; LAYER_COUNT],
        remove: Vec::new(),
    };
    let mut keys = HashSet::new();
    for rule in rules {
        if !rule.owned || rule.layer >= LAYER_COUNT || !keys.insert(rule.key) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "browser rule inventory is outside its owned scope",
            ));
        }
        if rule.key == current[rule.layer] && rule.exact {
            result.keep[rule.layer] = true;
        } else {
            result.remove.push(rule.key);
        }
    }
    Ok(result)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const CURRENT: [u128; LAYER_COUNT] = [10, 11, 12, 13, 14, 15];

    fn rules(keys: [u128; LAYER_COUNT], exact: bool) -> Vec<Rule> {
        keys.into_iter()
            .enumerate()
            .map(|(layer, key)| Rule {
                key,
                layer,
                owned: true,
                exact,
            })
            .collect()
    }

    #[test]
    fn an_empty_inventory_requires_all_six_current_blocks() {
        let result = plan(&[], CURRENT).unwrap();
        assert_eq!(result.keep, [false; LAYER_COUNT]);
        assert!(result.remove.is_empty());
    }

    #[test]
    fn stale_and_current_rules_reduce_to_exactly_the_current_six() {
        let stale = [1, 2, 3, 4, 5, 6];
        let mut both = rules(stale, false);
        both.extend(rules(CURRENT, true));
        let result = plan(&both, CURRENT).unwrap();
        assert_eq!(result.keep, [true; LAYER_COUNT]);
        assert_eq!(result.remove, stale);
        let again = plan(&rules(CURRENT, true), CURRENT).unwrap();
        assert_eq!(again.keep, [true; LAYER_COUNT]);
        assert!(again.remove.is_empty());
    }

    #[test]
    fn a_changed_appid_replaces_every_stale_block() {
        let stale = [1, 2, 3, 4, 5, 6];
        let result = plan(&rules(stale, false), CURRENT).unwrap();
        assert_eq!(result.keep, [false; LAYER_COUNT]);
        assert_eq!(result.remove, stale);
    }

    #[test]
    fn a_disabled_or_malformed_current_block_must_be_replaced() {
        let mut inventory = rules(CURRENT, true);
        inventory[2].exact = false;
        let result = plan(&inventory, CURRENT).unwrap();
        assert_eq!(result.keep, [true, true, false, true, true, true]);
        assert_eq!(result.remove, [CURRENT[2]]);
    }

    #[test]
    fn foreign_ownership_unknown_layers_and_duplicate_keys_are_refused() {
        let mut foreign = rules(CURRENT, true);
        foreign[0].owned = false;
        assert!(plan(&foreign, CURRENT).is_err());
        let mut wrong_layer = rules(CURRENT, true);
        wrong_layer[0].layer = LAYER_COUNT;
        assert!(plan(&wrong_layer, CURRENT).is_err());
        let mut duplicate = rules(CURRENT, true);
        duplicate[1].key = CURRENT[0];
        assert!(plan(&duplicate, CURRENT).is_err());
    }

    #[test]
    fn an_excessive_inventory_cannot_produce_a_partial_cleanup_plan() {
        let inventory: Vec<_> = (0..=MAX_OWNED_RULES)
            .map(|key| Rule {
                key: key as u128,
                layer: 0,
                owned: true,
                exact: false,
            })
            .collect();
        assert!(plan(&inventory, CURRENT).is_err());
    }
}
