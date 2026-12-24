//! A conversation's controls as a phone shows them: every model with a name a person reads, the
//! one it runs on among them. The CLI names that one by its full name, which its list may not.
//! And only modes phones know.

use cm_chat_proto::{ChatControls, PermissionModeId};

use super::super::model_names::shown;

/// `given` as a phone is told of it. No phone knows `dontAsk`, and each takes a mode it does not
/// know for one that needs full access: it hears `default`, which asks the same of its switches.
/// The computer's own checks go by the mode itself (`gate.rs`).
pub(crate) fn mode(given: PermissionModeId) -> PermissionModeId {
    match given {
        PermissionModeId::DontAsk => PermissionModeId::Default,
        other => other,
    }
}

/// The mode a conversation goes on in, and the one it `last` ran in where that is another to a
/// phone.
pub(crate) fn mode_and_previous(
    now: PermissionModeId,
    last: Option<PermissionModeId>,
) -> (PermissionModeId, Option<PermissionModeId>) {
    let now = mode(now);
    (now, last.map(mode).filter(|last| *last != now))
}

pub(crate) fn controls(mut given: ChatControls) -> ChatControls {
    given.mode = given.mode.map(mode);
    given.modes.retain(|each| mode(*each) == *each);
    if let Some(switching) = &mut given.switching {
        switching.mode = switching.mode.map(mode);
    }
    let (models, model) = shown(given.models, given.model);
    ChatControls {
        models,
        model,
        ..given
    }
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::{ModelChoice, Switching};

    use super::*;

    #[test]
    fn where_claude_does_not_ask_a_phone_hears_the_default() {
        let given = ChatControls {
            mode: Some(PermissionModeId::DontAsk),
            modes: vec![
                PermissionModeId::Default,
                PermissionModeId::DontAsk,
                PermissionModeId::Plan,
            ],
            switching: Some(Switching {
                mode: Some(PermissionModeId::DontAsk),
                effort: Some("low".to_owned()),
                ..Switching::default()
            }),
            ..ChatControls::default()
        };
        let told = controls(given);
        assert_eq!(told.mode, Some(PermissionModeId::Default));
        assert_eq!(
            told.modes,
            [PermissionModeId::Default, PermissionModeId::Plan]
        );
        let switching = told.switching.unwrap();
        assert_eq!(switching.mode, Some(PermissionModeId::Default));
        assert_eq!(switching.effort.as_deref(), Some("low"));
    }

    #[test]
    fn a_mode_is_told_as_the_one_before_only_where_a_phone_hears_another() {
        use PermissionModeId::{Auto, Default, DontAsk};
        for (now, last, told) in [
            (DontAsk, Some(DontAsk), (Default, None)),
            (Default, Some(DontAsk), (Default, None)),
            (Default, Some(Auto), (Default, Some(Auto))),
            (Auto, Some(DontAsk), (Auto, Some(Default))),
            (DontAsk, None, (Default, None)),
        ] {
            assert_eq!(mode_and_previous(now, last), told, "{now:?} {last:?}");
        }
    }

    #[test]
    fn the_model_a_conversation_runs_on_comes_with_its_name() {
        let given = |model: &str| ChatControls {
            model: Some(model.to_owned()),
            models: vec![ModelChoice {
                id: "sonnet".to_owned(),
                label: "sonnet".to_owned(),
                ..ModelChoice::default()
            }],
            efforts: vec!["low".to_owned()],
            ..ChatControls::default()
        };
        let shown = controls(given("claude-opus-5-5"));
        let named: Vec<(&str, &str)> = shown
            .models
            .iter()
            .map(|choice| (choice.id.as_str(), choice.label.as_str()))
            .collect();
        assert_eq!(
            named,
            vec![("sonnet", "Sonnet"), ("claude-opus-5-5", "Opus 5.5")]
        );
        assert_eq!(shown.efforts, ["low"], "the rest is as it was");
        let unknown = controls(given("gateway-x"));
        assert_eq!(unknown.models.len(), 1, "nothing to name it by");
        assert_eq!(unknown.model.as_deref(), Some("gateway-x"));
    }
}
