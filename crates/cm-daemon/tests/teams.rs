//! `teams.*` for the teams themselves through the protocol (part A of `docs/role-teams.md`):
//! making and changing teams, roles and members with a concurrency per assignment, role
//! pictures, the team memory and its checks, each team's check commands and review policy, the
//! events, deleting a team and an account leaving its roles.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_client::Client;
use cm_proto::{
    ApiError, DeleteInstance, DeleteTeam, ErrorCode, Event, MoveTeamRole, NewTeam, NewTeamRole,
    SetTeamMembers, SetTeamMemory, SetTeamRoleImage, SetTeamsProject, SetTeamsReviewPolicy, Team,
    TeamColor, TeamMemberRef, TeamMemberSetting, TeamRoleAvatar, TeamRoleIcon, TeamRoleRules,
    TeamRoleTarget, TeamRules, TeamTarget, UpdateTeam, UpdateTeamRole, method,
};
use common::{TestDaemon, canonical, create_instance, next_event, project_dir, share};
use image::{ImageFormat, Rgba, RgbaImage};

async fn new_team(client: &Client, name: &str, folders: Vec<String>) -> Result<Team, ApiError> {
    client
        .call::<method::TeamsCreate>(NewTeam {
            name: name.into(),
            folders,
            with_presets: true,
        })
        .await
}

fn target(team: &str) -> TeamTarget {
    TeamTarget { team: team.into() }
}

fn role_target(team: &str, role: &str) -> TeamRoleTarget {
    TeamRoleTarget {
        team: team.into(),
        role: role.into(),
    }
}

async fn set_members(
    client: &Client,
    team: &str,
    role: &str,
    members: &[(TeamMemberRef, u32)],
) -> Result<Team, ApiError> {
    client
        .call::<method::TeamsSetMembers>(SetTeamMembers {
            team: team.into(),
            role: role.into(),
            members: members
                .iter()
                .map(|(worker, concurrency)| TeamMemberSetting {
                    worker: worker.clone(),
                    concurrency: *concurrency,
                    model: None,
                    effort: None,
                })
                .collect(),
        })
        .await
}

fn concurrency(team: &Team, role: &str, worker: &TeamMemberRef) -> Option<u32> {
    team.roles
        .iter()
        .find(|found| found.id == role)?
        .members
        .iter()
        .find(|member| &member.worker == worker)
        .map(|member| member.concurrency)
}

fn picture(format: ImageFormat) -> Vec<u8> {
    let picture = RgbaImage::from_fn(64, 32, |x, _| {
        if x < 32 {
            Rgba([230, 20, 20, 255])
        } else {
            Rgba([20, 20, 230, 255])
        }
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(picture)
        .into_rgb8()
        .write_to(&mut bytes, format)
        .unwrap();
    bytes.into_inner()
}

#[tokio::test]
async fn a_team_is_made_with_its_preset_roles_and_shared_folders() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let events_client = daemon.client().await;
    let mut events = events_client.subscribe(None).await.unwrap();
    let work = create_instance(&client, "Work", None).await.instance.id;
    let project = project_dir();
    share(&client, project.path(), work).await;
    let folder = canonical(project.path()).display().to_string();

    assert!(
        client
            .call::<method::TeamsList>(())
            .await
            .unwrap()
            .is_empty()
    );
    let team = new_team(
        &client,
        "  Claude Manager ",
        vec![folder.clone(), folder.clone()],
    )
    .await
    .unwrap();
    assert_eq!(team.id.len(), 6);
    assert!(team.id.starts_with('g'));
    assert_eq!(team.name.as_deref(), Some("Claude Manager"));
    assert_eq!(
        team.folders,
        std::slice::from_ref(&folder),
        "repeats are dropped"
    );
    assert_eq!(team.rules, TeamRules::default());
    assert!(team.factory_running);
    let roles: Vec<&str> = team.roles.iter().map(|role| role.id.as_str()).collect();
    assert_eq!(
        roles,
        [
            "lead",
            "research",
            "product",
            "architecture",
            "ui_design",
            "coding",
            "code_review",
            "testing",
            "debugging",
            "acceptance",
            "operations",
            "docs"
        ]
    );
    for role in &team.roles {
        let preset = role.preset.unwrap();
        assert_eq!(role.avatar, preset.default_avatar());
        assert!(role.name.is_none() && role.duty.is_none() && role.members.is_empty());
    }
    let announced = next_event(&mut events, |event| matches!(event, Event::TeamsChanged(_))).await;
    assert_eq!(announced, Event::TeamsChanged(Box::new(team.clone())));
    assert_eq!(
        client.call::<method::TeamsList>(()).await.unwrap(),
        std::slice::from_ref(&team)
    );

    let lead_only = client
        .call::<method::TeamsCreate>(NewTeam {
            name: "Small".into(),
            folders: Vec::new(),
            with_presets: false,
        })
        .await
        .unwrap();
    assert_eq!(lead_only.roles.len(), 1);
    assert_eq!(lead_only.roles[0].id, "lead");

    let elsewhere = tempfile::tempdir().unwrap();
    let refused = new_team(
        &client,
        "Outside",
        vec![elsewhere.path().display().to_string()],
    )
    .await
    .unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidRequest);
    assert_eq!(refused.param("field"), Some("folders"));
    assert_eq!(
        new_team(&client, " ", Vec::new())
            .await
            .unwrap_err()
            .param("reason"),
        Some("empty")
    );
    assert_eq!(
        new_team(&client, &"長".repeat(65), Vec::new())
            .await
            .unwrap_err()
            .param("reason"),
        Some("too_long")
    );

    let changed = client
        .call::<method::TeamsUpdate>(UpdateTeam {
            team: team.id.clone(),
            name: Some("Renamed".into()),
            folders: Some(Vec::new()),
            rules: Some(TeamRules {
                five_hour_switches: true,
                failures_switch: false,
                failures_before_switch: 5,
            }),
            factory_running: Some(false),
        })
        .await
        .unwrap();
    assert_eq!(changed.name.as_deref(), Some("Renamed"));
    assert!(changed.folders.is_empty());
    assert!(changed.rules.five_hour_switches && !changed.rules.failures_switch);
    assert!(!changed.factory_running);
    let bad_rules = client
        .call::<method::TeamsUpdate>(UpdateTeam {
            team: team.id.clone(),
            name: None,
            folders: None,
            rules: Some(TeamRules {
                failures_before_switch: 11,
                ..TeamRules::default()
            }),
            factory_running: None,
        })
        .await
        .unwrap_err();
    assert_eq!(bad_rules.param("field"), Some("failuresBeforeSwitch"));
    let missing = client
        .call::<method::TeamsUpdate>(UpdateTeam {
            team: "gzzzzz".into(),
            name: Some("x".into()),
            folders: None,
            rules: None,
            factory_running: None,
        })
        .await
        .unwrap_err();
    assert_eq!(missing.code, ErrorCode::NotFound);
}

/// The same account in two roles of one team and one role of another keeps three numbers.
#[tokio::test]
async fn each_assignment_keeps_its_own_concurrency() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let work = TeamMemberRef::Account(create_instance(&client, "Work", None).await.instance.id);
    let personal =
        TeamMemberRef::Account(create_instance(&client, "Personal", None).await.instance.id);
    let first = new_team(&client, "First", Vec::new()).await.unwrap();
    let second = new_team(&client, "Second", Vec::new()).await.unwrap();

    set_members(
        &client,
        &first.id,
        "coding",
        &[(work.clone(), 3), (personal.clone(), 1)],
    )
    .await
    .unwrap();
    set_members(&client, &first.id, "operations", &[(work.clone(), 1)])
        .await
        .unwrap();
    set_members(&client, &second.id, "testing", &[(work.clone(), 2)])
        .await
        .unwrap();
    let teams = client.call::<method::TeamsList>(()).await.unwrap();
    assert_eq!(concurrency(&teams[0], "coding", &work), Some(3));
    assert_eq!(concurrency(&teams[0], "operations", &work), Some(1));
    assert_eq!(concurrency(&teams[1], "testing", &work), Some(2));
    let coding = teams[0]
        .roles
        .iter()
        .find(|role| role.id == "coding")
        .unwrap();
    let names: Vec<&str> = coding
        .members
        .iter()
        .map(|member| member.name.as_str())
        .collect();
    assert_eq!(
        names,
        ["Work", "Personal"],
        "in switching order, with names"
    );
    assert!(coding.members.iter().all(|member| member.running == 0));

    let duplicate = set_members(
        &client,
        &first.id,
        "coding",
        &[(work.clone(), 1), (work.clone(), 2)],
    )
    .await
    .unwrap_err();
    assert_eq!(duplicate.param("reason"), Some("duplicate_member"));
    let zero = set_members(&client, &first.id, "coding", &[(work.clone(), 0)])
        .await
        .unwrap_err();
    assert_eq!(zero.param("field"), Some("concurrency"));
    assert!(
        set_members(&client, &first.id, "coding", &[(work.clone(), 1025)])
            .await
            .is_err()
    );
    let agent_lead = set_members(
        &client,
        &first.id,
        "lead",
        &[(TeamMemberRef::Agent("a7k2".into()), 1)],
    )
    .await
    .unwrap_err();
    assert_eq!(agent_lead.param("reason"), Some("agent_lead"));
    let unknown = set_members(
        &client,
        &first.id,
        "coding",
        &[(TeamMemberRef::Account(cm_model::InstanceId::generate()), 1)],
    )
    .await
    .unwrap_err();
    assert_eq!(unknown.code, ErrorCode::NotFound);
    let no_role = set_members(&client, &first.id, "rnope1", &[])
        .await
        .unwrap_err();
    assert_eq!(no_role.code, ErrorCode::NotFound);
    let after = client.call::<method::TeamsList>(()).await.unwrap();
    assert_eq!(after, teams, "refusals change nothing");

    // Deleting Work takes it out of every role; Personal stays.
    let events_client = daemon.client().await;
    let mut events = events_client.subscribe(None).await.unwrap();
    let TeamMemberRef::Account(work_id) = work.clone() else {
        unreachable!()
    };
    client
        .call::<method::InstanceDelete>(DeleteInstance {
            id: work_id,
            confirm: "claude1".into(),
            delete_proxy: false,
        })
        .await
        .unwrap();
    let changed = next_event(
        &mut events,
        |event| matches!(event, Event::TeamsChanged(team) if team.id == first.id),
    )
    .await;
    let Event::TeamsChanged(changed) = changed else {
        unreachable!()
    };
    assert_eq!(concurrency(&changed, "coding", &work), None);
    assert_eq!(concurrency(&changed, "coding", &personal), Some(1));
    assert!(
        changed
            .roles
            .iter()
            .find(|role| role.id == "operations")
            .unwrap()
            .members
            .is_empty()
    );
}

#[tokio::test]
async fn roles_are_added_changed_moved_and_removed() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let team = new_team(&client, "Roles", Vec::new()).await.unwrap();
    let new_role =
        |name: &str, duty: &str, avatar: TeamRoleAvatar, before: Option<&str>| NewTeamRole {
            team: team.id.clone(),
            name: name.into(),
            duty: duty.into(),
            avatar,
            model: Some("opus".into()),
            effort: Some("high".into()),
            rules: TeamRoleRules {
                five_hour_switches: Some(true),
                failures_switch: None,
            },
            kinds: Vec::new(),
            before: before.map(Into::into),
        };
    let monogram = |text: &str| TeamRoleAvatar::Text {
        text: text.into(),
        color: TeamColor::Red,
    };
    let added = client
        .call::<method::TeamsAddRole>(new_role(
            "資安審查",
            "Look for security problems.",
            monogram("資"),
            Some("coding"),
        ))
        .await
        .unwrap();
    let at = added
        .roles
        .iter()
        .position(|role| role.preset.is_none())
        .unwrap();
    assert_eq!(added.roles[at + 1].id, "coding", "it went before 程式設計");
    let custom = added.roles[at].clone();
    assert!(custom.id.starts_with('r') && custom.id.len() == 6);
    assert_eq!(custom.name.as_deref(), Some("資安審查"));
    assert_eq!(custom.model.as_deref(), Some("opus"));
    assert_eq!(custom.rules.five_hour_switches, Some(true));

    for (refused, reason) in [
        (
            new_role(&"x".repeat(33), "duty", monogram("x"), None),
            "too_long",
        ),
        (
            new_role("Long duty", &"d".repeat(4 * 1024 + 1), monogram("x"), None),
            "too_long",
        ),
        (new_role("Three", "duty", monogram("ABC"), None), "too_long"),
        (
            new_role(
                "Secret",
                "Deploy with\npassword=hunter22",
                monogram("x"),
                None,
            ),
            "secret",
        ),
        (
            new_role("Before lead", "duty", monogram("x"), Some("lead")),
            "lead_role",
        ),
        (
            new_role(
                "Picture",
                "duty",
                TeamRoleAvatar::Image {
                    version: "0123456789abcdef".into(),
                },
                None,
            ),
            "image_unchanged_only",
        ),
    ] {
        let error = client
            .call::<method::TeamsAddRole>(refused)
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
        assert_eq!(error.param("reason"), Some(reason));
    }

    // A preset role returns to its own name and duty; one the person added keeps its own.
    let update = |role: &str, name: Option<&str>, duty: Option<&str>| UpdateTeamRole {
        team: team.id.clone(),
        role: role.into(),
        name: name.map(Into::into),
        duty: duty.map(Into::into),
        avatar: TeamRoleAvatar::Icon {
            icon: TeamRoleIcon::Security,
            color: TeamColor::Indigo,
        },
        model: None,
        effort: None,
        rules: TeamRoleRules::default(),
    };
    let renamed = client
        .call::<method::TeamsUpdateRole>(update("coding", Some("寫程式"), Some("Write the code.")))
        .await
        .unwrap();
    let coding = renamed
        .roles
        .iter()
        .find(|role| role.id == "coding")
        .unwrap();
    assert_eq!(coding.name.as_deref(), Some("寫程式"));
    let reset = client
        .call::<method::TeamsUpdateRole>(update("coding", None, None))
        .await
        .unwrap();
    let coding = reset.roles.iter().find(|role| role.id == "coding").unwrap();
    assert!(coding.name.is_none() && coding.duty.is_none());
    let needs_text = client
        .call::<method::TeamsUpdateRole>(update(&custom.id, None, Some("duty")))
        .await
        .unwrap_err();
    assert_eq!(needs_text.param("reason"), Some("custom_role_needs_text"));

    let moved = client
        .call::<method::TeamsMoveRole>(MoveTeamRole {
            team: team.id.clone(),
            role: custom.id.clone(),
            before: None,
        })
        .await
        .unwrap();
    assert_eq!(moved.roles.last().unwrap().id, custom.id);
    assert_eq!(moved.roles[0].id, "lead");
    let move_lead = client
        .call::<method::TeamsMoveRole>(MoveTeamRole {
            team: team.id.clone(),
            role: "lead".into(),
            before: None,
        })
        .await
        .unwrap_err();
    assert_eq!(move_lead.param("reason"), Some("lead_role"));
    let remove_lead = client
        .call::<method::TeamsRemoveRole>(role_target(&team.id, "lead"))
        .await
        .unwrap_err();
    assert_eq!(remove_lead.param("reason"), Some("lead_role"));
    let removed = client
        .call::<method::TeamsRemoveRole>(role_target(&team.id, &custom.id))
        .await
        .unwrap();
    assert!(removed.roles.iter().all(|role| role.id != custom.id));
    assert_eq!(
        client
            .call::<method::TeamsRemoveRole>(role_target(&team.id, &custom.id))
            .await
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
    let bad_id = client
        .call::<method::TeamsRemoveRole>(role_target(&team.id, "../../x"))
        .await
        .unwrap_err();
    assert_eq!(bad_id.param("field"), Some("role"));
}

#[tokio::test]
async fn a_role_picture_is_checked_redrawn_kept_and_fetched() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let team = new_team(&client, "Pictures", Vec::new()).await.unwrap();
    let set = |bytes: &[u8]| SetTeamRoleImage {
        team: team.id.clone(),
        role: "coding".into(),
        image: STANDARD.encode(bytes),
        crop: None,
    };
    assert_eq!(
        client
            .call::<method::TeamsRoleImage>(role_target(&team.id, "coding"))
            .await
            .unwrap(),
        None
    );
    let changed = client
        .call::<method::TeamsSetRoleImage>(set(&picture(ImageFormat::Jpeg)))
        .await
        .unwrap();
    let coding = changed
        .roles
        .iter()
        .find(|role| role.id == "coding")
        .unwrap();
    let TeamRoleAvatar::Image { version } = &coding.avatar else {
        panic!("a picture: {:?}", coding.avatar)
    };
    let fetched = client
        .call::<method::TeamsRoleImage>(role_target(&team.id, "coding"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&fetched.version, version);
    let png = STANDARD
        .decode(
            fetched
                .data_url
                .strip_prefix("data:image/png;base64,")
                .unwrap(),
        )
        .unwrap();
    let decoded = image::load_from_memory_with_format(&png, ImageFormat::Png).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (512, 512));
    let file = daemon
        .paths
        .data_dir()
        .join("teams")
        .join(&team.id)
        .join("roles")
        .join("coding.png");
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let folder = file.parent().unwrap();
        assert_eq!(
            std::fs::metadata(folder).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }

    // Kept as it is through other changes; a picture of its own is never given here.
    let keep = UpdateTeamRole {
        team: team.id.clone(),
        role: "coding".into(),
        name: None,
        duty: None,
        avatar: coding.avatar.clone(),
        model: Some("sonnet".into()),
        effort: None,
        rules: TeamRoleRules::default(),
    };
    client
        .call::<method::TeamsUpdateRole>(keep.clone())
        .await
        .unwrap();
    assert!(file.exists());

    for refused in [
        b"GIF89a not really".to_vec(),
        b"plain text".to_vec(),
        Vec::new(),
    ] {
        let error = client
            .call::<method::TeamsSetRoleImage>(set(&refused))
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::AvatarInvalid, "{error:?}");
    }
    let huge = SetTeamRoleImage {
        image: "A".repeat(14 * 1024 * 1024),
        ..set(&[])
    };
    assert_eq!(
        client
            .call::<method::TeamsSetRoleImage>(huge)
            .await
            .unwrap_err()
            .code,
        ErrorCode::AvatarInvalid
    );
    let other_team = SetTeamRoleImage {
        team: "../../etc".into(),
        ..set(&picture(ImageFormat::Png))
    };
    assert_eq!(
        client
            .call::<method::TeamsSetRoleImage>(other_team)
            .await
            .unwrap_err()
            .param("field"),
        Some("team")
    );

    // Back to an icon: the file goes.
    client
        .call::<method::TeamsUpdateRole>(UpdateTeamRole {
            avatar: TeamRoleAvatar::Icon {
                icon: TeamRoleIcon::Code,
                color: TeamColor::Blue,
            },
            ..keep
        })
        .await
        .unwrap();
    assert!(!file.exists());
    assert_eq!(
        client
            .call::<method::TeamsRoleImage>(role_target(&team.id, "coding"))
            .await
            .unwrap(),
        None
    );

    // Deleting the team takes its pictures.
    client
        .call::<method::TeamsSetRoleImage>(set(&picture(ImageFormat::Png)))
        .await
        .unwrap();
    assert!(file.exists());
    client
        .call::<method::TeamsDelete>(DeleteTeam {
            team: team.id.clone(),
            cancel: false,
        })
        .await
        .unwrap();
    assert!(
        !daemon
            .paths
            .data_dir()
            .join("teams")
            .join(&team.id)
            .exists()
    );
}

#[tokio::test]
async fn team_memory_keeps_its_revision_and_no_secrets() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let events_client = daemon.client().await;
    let mut events = events_client.subscribe(None).await.unwrap();
    let team = new_team(&client, "Memory", Vec::new()).await.unwrap();
    let empty = client
        .call::<method::TeamsMemoryGet>(target(&team.id))
        .await
        .unwrap();
    assert_eq!((empty.text.as_str(), empty.revision), ("", 0));
    let write = |text: &str, revision: u32| SetTeamMemory {
        team: team.id.clone(),
        text: text.into(),
        revision,
    };
    let first = client
        .call::<method::TeamsSetMemory>(write("Use pnpm.\nDeploy with `just deploy`.", 0))
        .await
        .unwrap();
    assert_eq!(first.revision, 1);
    assert_eq!(first.updated_by, Some(cm_proto::TeamMemoryAuthor::User));
    let announced = next_event(&mut events, |event| matches!(event, Event::TeamsMemory(_))).await;
    assert_eq!(announced, Event::TeamsMemory(Box::new(first.clone())));

    let stale = client
        .call::<method::TeamsSetMemory>(write("late", 0))
        .await
        .unwrap_err();
    assert_eq!(stale.code, ErrorCode::Conflict);
    let secret = client
        .call::<method::TeamsSetMemory>(write(
            "Use pnpm.\nexport TOKEN=ghp_0123456789abcdefghijABCDEFGHIJ",
            1,
        ))
        .await
        .unwrap_err();
    assert_eq!(
        (secret.code, secret.param("reason"), secret.param("line")),
        (ErrorCode::InvalidRequest, Some("secret"), Some("2"))
    );
    let too_long = client
        .call::<method::TeamsSetMemory>(write(&"x".repeat(32 * 1024 + 1), 1))
        .await
        .unwrap_err();
    assert_eq!(too_long.param("reason"), Some("too_large"));
    assert_eq!(
        client
            .call::<method::TeamsMemoryGet>(target(&team.id))
            .await
            .unwrap(),
        first,
        "refusals change nothing"
    );
    assert_eq!(
        client
            .call::<method::TeamsMemoryGet>(target("gzzzzz"))
            .await
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
}

#[tokio::test]
async fn a_deleted_team_is_announced_and_gone() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let events_client = daemon.client().await;
    let mut events = events_client.subscribe(None).await.unwrap();
    let team = new_team(&client, "Short-lived", Vec::new()).await.unwrap();
    client
        .call::<method::TeamsDelete>(DeleteTeam {
            team: team.id.clone(),
            cancel: false,
        })
        .await
        .unwrap();
    let removed = next_event(&mut events, |event| matches!(event, Event::TeamsRemoved(_))).await;
    assert_eq!(
        removed,
        Event::TeamsRemoved(cm_proto::Removed {
            id: team.id.clone()
        })
    );
    assert!(
        client
            .call::<method::TeamsList>(())
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        client
            .call::<method::TeamsMemoryGet>(target(&team.id))
            .await
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
    assert_eq!(
        client
            .call::<method::TeamsDelete>(DeleteTeam {
                team: team.id.clone(),
                cancel: false
            })
            .await
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
}

#[tokio::test]
async fn check_commands_and_review_policy_belong_to_the_team() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let work = create_instance(&client, "Work", None).await.instance.id;
    let project = project_dir();
    let repository = project.path().join("app");
    std::fs::create_dir_all(repository.join(".git")).unwrap();
    std::fs::create_dir_all(repository.join("src")).unwrap();
    std::fs::create_dir_all(project.path().join("loose")).unwrap();
    share(&client, project.path(), work).await;
    let root = canonical(project.path());
    let team = new_team(
        &client,
        "Checks",
        vec![root.join("app").display().to_string()],
    )
    .await
    .unwrap();
    assert!(
        client
            .call::<method::TeamsProjects>(target(&team.id))
            .await
            .unwrap()
            .is_empty()
    );
    let set =
        |folder: &std::path::Path, command: Option<&str>, minutes: Option<u32>| SetTeamsProject {
            team: team.id.clone(),
            folder: folder.display().to_string(),
            check_command: command.map(Into::into),
            check_timeout_minutes: minutes,
            checks: None,
        };
    let project_check = client
        .call::<method::TeamsSetProject>(set(
            &repository.join("src"),
            Some(" just test "),
            Some(15),
        ))
        .await
        .unwrap();
    assert_eq!(
        project_check.folder,
        root.join("app").display().to_string(),
        "the repository"
    );
    assert_eq!(project_check.check_command.as_deref(), Some("just test"));
    assert_eq!(project_check.check_timeout_minutes, 15);
    let cleared = client
        .call::<method::TeamsSetProject>(set(&repository, Some(""), None))
        .await
        .unwrap();
    assert_eq!(
        (cleared.check_command, cleared.check_timeout_minutes),
        (None, 15)
    );
    assert_eq!(
        client
            .call::<method::TeamsProjects>(target(&team.id))
            .await
            .unwrap()
            .len(),
        1
    );
    for refused in [
        set(&project.path().join("loose"), Some("x"), None),
        set(&repository, None, Some(0)),
        set(&repository, None, Some(121)),
        set(&repository, Some(&"x".repeat(4097)), None),
    ] {
        let error = client
            .call::<method::TeamsSetProject>(refused)
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest, "{error:?}");
    }

    let policy = client
        .call::<method::TeamsReviewPolicyGet>(target(&team.id))
        .await
        .unwrap();
    assert_eq!(
        (
            policy.check_rounds,
            policy.digest_minutes,
            policy.digest_tasks
        ),
        (3, 30, 5)
    );
    let changed = client
        .call::<method::TeamsSetReviewPolicy>(SetTeamsReviewPolicy {
            team: team.id.clone(),
            check_rounds: Some(10),
            digest_minutes: Some(0),
            digest_tasks: None,
        })
        .await
        .unwrap();
    assert_eq!(
        (
            changed.check_rounds,
            changed.digest_minutes,
            changed.digest_tasks
        ),
        (10, 0, 5)
    );
    for (rounds, minutes, tasks, field) in [
        (Some(0), None, None, "checkRounds"),
        (Some(11), None, None, "checkRounds"),
        (None, Some(1441), None, "digestMinutes"),
        (None, None, Some(0), "digestTasks"),
        (None, None, Some(101), "digestTasks"),
    ] {
        let error = client
            .call::<method::TeamsSetReviewPolicy>(SetTeamsReviewPolicy {
                team: team.id.clone(),
                check_rounds: rounds,
                digest_minutes: minutes,
                digest_tasks: tasks,
            })
            .await
            .unwrap_err();
        assert_eq!(error.param("field"), Some(field));
    }
    assert_eq!(
        client
            .call::<method::TeamsReviewPolicyGet>(target("gzzzzz"))
            .await
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
}
