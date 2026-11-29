//! Input to an elevated window is refused with a clear error instead of vanishing.
//!
//! Needs a probe running as administrator (started, for example, by a scheduled task with
//! the highest run level), while this test runs without administrator rights. The probe
//! is left running; whoever started it ends it.

use crate::platform::windows::{WindowsDesktop, process};
use crate::platform::{
    AppTarget, Desktop, Modifiers, MouseButton, PlatformError, PointerAction, TreeLimits, UiTarget,
};

#[test]
#[ignore = "needs a probe running as administrator; see the module docs"]
fn uipi_refuses_input_to_an_elevated_window() {
    let mut desktop = WindowsDesktop::new();
    let windows = desktop.windows().unwrap();
    let probe = windows
        .iter()
        .find(|info| info.title == "cm-hostctl probe")
        .expect("an elevated probe is running");
    assert!(
        process::is_more_privileged(probe.pid),
        "the probe is not elevated"
    );
    let mut failures = Vec::new();
    let mut check = |name: &str, outcome: Result<(), PlatformError>| {
        let refused = matches!(&outcome, Err(PlatformError::Failed(message)) if message.contains("administrator"));
        if refused {
            println!("PASS {name}: {outcome:?}");
        } else {
            println!("FAIL {name}: {outcome:?}");
            failures.push(name.to_owned());
        }
    };

    let click = PointerAction::Click {
        at: probe.bounds.center(),
        button: MouseButton::Left,
        count: 1,
        modifiers: Modifiers::default(),
    };
    check("click refused", desktop.pointer(&click));
    let activated = desktop.activate(&AppTarget::Pid(probe.pid));
    println!("INFO activate: {activated:?}");
    let in_front = desktop
        .windows()
        .unwrap()
        .iter()
        .any(|info| info.id == probe.id && info.is_focused);
    // Typing is only meaningful (and harmless) with the elevated probe in front.
    if in_front {
        check("typing refused", desktop.type_text("x"));
        let enter = crate::platform::parse_key_combo("enter").unwrap();
        check("keys refused", desktop.press_keys(&enter, 1));
    } else {
        println!("SKIP typing: the elevated probe did not come to the front");
    }
    let limits = TreeLimits {
        max_depth: 3,
        max_nodes: 50,
    };
    let tree = desktop.ui_tree(&UiTarget::Window(probe.id), limits);
    check("interface refused", tree.map(|_| ()));
    assert!(failures.is_empty(), "failed: {failures:?}");
}
