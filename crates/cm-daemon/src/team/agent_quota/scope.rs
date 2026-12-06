//! Which of an agent's named windows limit its runs: a window of one model or family (Gemini
//! CLI's Flash Lite, Antigravity's Claude/GPT, Claude Code's Opus) only rests the agent when
//! that is the model it runs, the one the user set or else its own default when known. Without
//! a model, only its unnamed windows limit it. Every window is still shown.

use cm_proto::HostAgentKind;

use super::agy::group_name;
use super::vendor::gemini_family;

/// The family of models whose own usage `model` counts against, for a kind of agent whose
/// families each have their own (Antigravity's Gemini and Claude/GPT); `None` for any other.
pub(crate) fn model_family(kind: HostAgentKind, model: &str) -> Option<String> {
    if kind != HostAgentKind::Antigravity || model.trim().is_empty() {
        return None;
    }
    group_name(Some(model))
}

/// What an agent runs, as far as its windows go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::team) struct Scope {
    kind: HostAgentKind,
    model: Option<String>,
}

impl Scope {
    pub(in crate::team) fn new(kind: HostAgentKind, model: Option<String>) -> Self {
        Self {
            kind,
            model: model.filter(|model| !model.trim().is_empty()),
        }
    }

    /// Whether the agent's model families each have their own usage ([`model_family`]).
    pub(in crate::team) fn has_families(&self) -> bool {
        self.kind == HostAgentKind::Antigravity
    }

    /// Whether the window named `name` limits the agent's runs.
    pub(in crate::team) fn limits(&self, name: &str) -> bool {
        let Some(model) = self.model.as_deref() else {
            return false;
        };
        let model = model.to_lowercase();
        let name = name.to_lowercase();
        match self.kind {
            HostAgentKind::Gemini => gemini_family(&model).to_lowercase() == name,
            HostAgentKind::Antigravity => {
                group_name(Some(&model)).is_some_and(|group| group.to_lowercase() == name)
            }
            // `Opus`, `Sonnet only`: the model's family is the scope's first word.
            HostAgentKind::ClaudeCode => name
                .split_whitespace()
                .next()
                .is_some_and(|family| model.contains(family)),
            _ => model.contains(&name),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope(kind: HostAgentKind, model: Option<&str>) -> Scope {
        Scope::new(kind, model.map(str::to_owned))
    }

    #[test]
    fn a_family_window_limits_only_its_own_models() {
        let pro = scope(HostAgentKind::Gemini, Some("gemini-2.5-pro"));
        assert!(pro.limits("Pro"));
        assert!(!pro.limits("Flash Lite"));
        assert!(!pro.limits("imagen-4.0-generate"));
        let lite = scope(HostAgentKind::Gemini, Some("gemini-2.5-flash-lite"));
        assert!(lite.limits("Flash Lite"));
        assert!(!lite.limits("Flash"));

        let agy = scope(HostAgentKind::Antigravity, Some("gemini-3-pro-high"));
        assert!(agy.limits("Gemini"));
        assert!(!agy.limits("Claude/GPT"));
        let sonnet = scope(HostAgentKind::Antigravity, Some("claude-sonnet-4-5"));
        assert!(sonnet.limits("Claude/GPT"));
        assert!(!sonnet.limits("Gemini"));

        let opus = scope(HostAgentKind::ClaudeCode, Some("claude-opus-4-1"));
        assert!(opus.limits("Opus"));
        assert!(!opus.limits("Sonnet only"));
        let droid = scope(HostAgentKind::Cli, Some("core-mini"));
        assert!(droid.limits("Core"));
    }

    #[test]
    fn only_antigravity_models_have_families_of_their_own() {
        let family = |kind, model| model_family(kind, model);
        assert_eq!(
            family(HostAgentKind::Antigravity, "Gemini 4 Neon").as_deref(),
            Some("Gemini")
        );
        assert_eq!(
            family(HostAgentKind::Antigravity, "claude-sonnet-4-5").as_deref(),
            Some("Claude/GPT")
        );
        assert_eq!(family(HostAgentKind::Antigravity, " "), None);
        assert_eq!(family(HostAgentKind::Codex, "gpt-5.5"), None);
    }

    #[test]
    fn without_a_model_no_named_window_limits() {
        for kind in [
            HostAgentKind::Gemini,
            HostAgentKind::Antigravity,
            HostAgentKind::ClaudeCode,
        ] {
            assert!(!scope(kind, None).limits("Pro"));
            assert!(!scope(kind, Some(" ")).limits("Gemini"));
        }
        assert!(
            !scope(HostAgentKind::ClaudeCode, Some("default")).limits("Opus"),
            "Claude Code's own default names no family"
        );
    }
}
