use super::*;

fn ask(request: u32) -> ToHost {
    ToHost::ChooseFolders {
        request,
        title: "Choose\na folder".to_owned(),
        accept_label: Some("Open".to_owned()),
        multiple: false,
        current_folder: Some("/home/ann/projects".to_owned()),
        home: "/home/ann".to_owned(),
    }
}

fn picks(effects: &[Effect]) -> Vec<(WindowId, u32)> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Pick(toplevel, chooser) => Some((*toplevel, chooser.request)),
            _ => None,
        })
        .collect()
}

fn answers(effects: &[Effect]) -> Vec<(u32, Vec<String>)> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Guest(ToGuest::Chosen { request, folders }) => {
                Some((*request, folders.clone()))
            }
            _ => None,
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn shows_the_picker_in_the_focused_window_and_answers_once() {
    let mut linux = Linux::new();
    linux.open(1);
    linux.open(2);
    linux.attach(1);
    linux.attach(2);
    linux.engine.focus(2, true);
    linux.effects();
    linux.send(&ask(7)).unwrap();
    let effects = linux.effects();
    assert_eq!(picks(&effects), [(2, 7)]);
    let Some(Effect::Pick(_, chooser)) = effects.iter().find(|e| matches!(e, Effect::Pick(..)))
    else {
        unreachable!()
    };
    assert_eq!(chooser.title, "Choose a folder", "control characters go");
    assert!(
        !effects.contains(&Effect::Native(2, Native::Attention)),
        "a focused window needs no attention"
    );
    assert!(
        linux.engine.chooser_of(1, 7).is_none(),
        "only its own window"
    );
    assert!(
        linux.engine.chooser_of(2, 8).is_none(),
        "only its own request"
    );
    assert!(linux.engine.chosen(1, 7, Vec::new()).is_err());
    linux
        .engine
        .chosen(2, 7, vec!["/Users/me/project".to_owned()])
        .unwrap();
    let effects = linux.effects();
    assert_eq!(
        answers(&effects),
        [(7, vec!["/Users/me/project".to_owned()])]
    );
    assert!(effects.contains(&Effect::Page(2, PageMessage::PickerClosed { request: 7 })));
    assert!(
        linux.engine.chosen(2, 7, Vec::new()).is_err(),
        "answered once"
    );
}

#[tokio::test(start_paused = true)]
async fn asks_for_attention_when_the_person_is_elsewhere_and_waits_for_a_page() {
    let mut linux = Linux::new();
    linux.open(1);
    linux.send(&ask(1)).unwrap();
    assert!(picks(&linux.effects()).is_empty(), "no page listens yet");
    let effects = linux.attach(1);
    assert_eq!(picks(&effects), [(1, 1)]);
    assert!(effects.contains(&Effect::Native(1, Native::Attention)));
    // The page reloads: it shows the picker again.
    linux.engine.detach(1);
    assert_eq!(picks(&linux.attach(1)), [(1, 1)]);
}

#[tokio::test(start_paused = true)]
async fn refuses_a_second_picker_and_a_flood() {
    let mut linux = Linux::new();
    linux.open(1);
    linux.attach(1);
    linux.send(&ask(1)).unwrap();
    linux.effects();
    linux.send(&ask(2)).unwrap();
    assert_eq!(
        answers(&linux.effects()),
        [(2, Vec::new())],
        "one at a time"
    );
    linux.engine.chosen(1, 1, Vec::new()).unwrap();
    linux.effects();
    for request in 3..5 {
        linux.send(&ask(request)).unwrap();
        linux.effects();
        linux.engine.chosen(1, request, Vec::new()).unwrap();
        linux.effects();
    }
    linux.send(&ask(5)).unwrap();
    assert_eq!(
        answers(&linux.effects()),
        [(5, Vec::new())],
        "over the budget"
    );
}

#[tokio::test(start_paused = true)]
async fn closes_when_linux_withdraws_or_the_window_goes() {
    let mut linux = Linux::new();
    linux.open(1);
    linux.attach(1);
    linux.send(&ask(1)).unwrap();
    linux.effects();
    linux.send(&ToHost::ChooseClosed { request: 9 }).unwrap();
    assert!(linux.effects().is_empty(), "another request's withdrawal");
    linux.send(&ToHost::ChooseClosed { request: 1 }).unwrap();
    assert_eq!(
        linux.effects(),
        [Effect::Page(1, PageMessage::PickerClosed { request: 1 })]
    );
    assert!(linux.engine.chooser_of(1, 1).is_none());

    linux.send(&ask(2)).unwrap();
    linux.effects();
    linux.send(&ToHost::Closed { id: 1 }).unwrap();
    assert_eq!(answers(&linux.effects()), [(2, Vec::new())]);
}

#[tokio::test(start_paused = true)]
async fn lists_linux_folders_only_while_a_picker_is_open() {
    let mut linux = Linux::new();
    linux.open(1);
    linux.attach(1);
    assert!(!linux.engine.list_folders(1, "/home/ann".to_owned()));
    linux.send(&ask(1)).unwrap();
    linux.effects();
    assert!(linux.engine.list_folders(4, "/home/ann".to_owned()));
    assert_eq!(
        linux.guest(),
        [ToGuest::ListFolders {
            listing: 4,
            path: "/home/ann".to_owned()
        }]
    );
    let listed = ToHost::Folders {
        listing: 4,
        path: "/home/ann".to_owned(),
        entries: vec!["a".to_owned()],
        truncated: false,
        error: None,
    };
    linux.send(&listed).unwrap();
    assert!(matches!(
        linux.effects().as_slice(),
        [Effect::Folders(4, listing)] if listing.entries == ["a"]
    ));
    let bad = ToHost::Folders {
        listing: 5,
        path: "/home/ann".to_owned(),
        entries: vec!["../etc".to_owned()],
        truncated: false,
        error: None,
    };
    assert!(
        linux.send(&bad).is_err(),
        "a name with a separator ends the session"
    );
}
