use super::*;

#[test]
fn a_launch_that_started_reaches_its_service() {
    assert!(LaunchGate(None).refuse_if_blocked().is_ok());
}

#[test]
fn the_window_learns_what_moving_stops() {
    let json = |service| serde_json::to_value(service).unwrap();
    assert_eq!(
        json(GateService::None),
        serde_json::json!({"state": "none"})
    );
    assert_eq!(
        json(GateService::Running { accounts: Some(2) }),
        serde_json::json!({"state": "running", "accounts": 2})
    );
    assert_eq!(
        json(GateService::Running { accounts: None }),
        serde_json::json!({"state": "running", "accounts": null})
    );
    assert_eq!(
        json(GateService::Unreachable),
        serde_json::json!({"state": "unreachable"})
    );
}

#[cfg(target_os = "macos")]
mod macos {
    use std::path::{Path, PathBuf};

    use cm_proto::ErrorCode;

    use super::super::super::location::Location;
    use super::super::super::relocate::Plan;
    use super::super::super::test_bundles::bundle;
    use super::*;

    const IDENTIFIER: &str = "dev.zoe.claude-manager.gate-test";

    fn refused() -> LaunchGate {
        let location = Location {
            running: PathBuf::from("/Users/someone/Downloads/Claude Manager.app"),
            bundle: PathBuf::from("/Users/someone/Downloads/Claude Manager.app"),
            is_translocated: false,
        };
        LaunchGate(Some(location.view(&Plan::Manual("test"))))
    }

    #[test]
    fn a_refused_launch_reaches_no_service() {
        let error = refused().refuse_if_blocked().unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
        assert!(refused().is_blocked());
    }

    fn program(bundle: &Path) -> String {
        bundle
            .join("Contents/MacOS/claude-manager")
            .to_string_lossy()
            .into_owned()
    }

    #[test]
    fn makes_way_only_for_this_app_in_an_applications_folder() {
        let home = tempfile::tempdir().unwrap();
        let downloads = home.path().join("Downloads");
        let applications = home.path().join("Applications/Tools");
        let elsewhere = home.path().join("Desktop");
        for folder in [&downloads, &applications, &elsewhere] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let ours = bundle(&downloads, IDENTIFIER, "0.2.0");
        let ours = std::fs::canonicalize(ours).unwrap();
        let settled = bundle(&applications, IDENTIFIER, "0.2.0");
        let elsewhere = bundle(&elsewhere, IDENTIFIER, "0.2.0");
        let launch = |args: &[String], cwd: &Path| {
            launch_in_applications(args, cwd, Some(home.path()), &ours)
        };

        assert_eq!(
            launch(&[program(&settled)], Path::new("/")),
            Some(std::fs::canonicalize(&settled).unwrap())
        );
        let relative = "Tools/Claude Manager.app/Contents/MacOS/claude-manager".to_owned();
        assert_eq!(
            launch(&[relative], &home.path().join("Applications")),
            Some(std::fs::canonicalize(&settled).unwrap())
        );
        assert_eq!(launch(&[program(&elsewhere)], Path::new("/")), None);
        assert_eq!(launch(&[program(&ours)], Path::new("/")), None);
        assert_eq!(launch(&[], Path::new("/")), None);

        let other = home.path().join("Applications/Other");
        std::fs::create_dir_all(&other).unwrap();
        let other = bundle(&other, "com.example.other", "9.0.0");
        assert_eq!(launch(&[program(&other)], Path::new("/")), None);
    }

    #[test]
    fn finds_its_own_program_where_it_is_now() {
        let now = program_now().unwrap();
        let started = std::fs::canonicalize(std::env::current_exe().unwrap()).unwrap();
        assert_eq!(std::fs::canonicalize(now).unwrap(), started);
    }
}
