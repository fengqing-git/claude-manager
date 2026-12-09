#![allow(clippy::unwrap_used)]

use cm_proto::{CrewDisk, CrewMachine, CrewMachines, MAX_CREW_DISKS};
use pretty_assertions::assert_eq;
use serde_json::json;

use super::super::report;
use super::low::{has_room, is_low, line, size};

const GB: u64 = 1_000_000_000;

fn disk(name: &str, free: u64, total: Option<u64>) -> CrewDisk {
    CrewDisk {
        name: name.to_owned(),
        path: None,
        free_bytes: free,
        total_bytes: total,
        has_project: false,
        is_network: false,
        is_low: is_low(free, total),
    }
}

#[test]
fn a_disk_is_nearly_full_under_twenty_gigabytes_and_a_tenth() {
    assert!(is_low(19 * GB, Some(1000 * GB)));
    assert!(is_low(9 * GB, Some(100 * GB)));
    assert!(is_low(19 * GB, None));
    // A small disk with a fifth free, and a large one with more than 20 GB, have room.
    assert!(!is_low(19 * GB, Some(100 * GB)));
    assert!(!is_low(21 * GB, Some(1000 * GB)));
    assert!(!is_low(21 * GB, None));
    // Once told, a disk needs clearly more before it is told of again.
    assert!(!has_room(21 * GB, Some(1000 * GB)));
    assert!(has_room(26 * GB, Some(1000 * GB)));
    assert!(has_room(13 * GB, Some(100 * GB)));
    assert!(!has_room(24 * GB, None));
}

#[test]
fn sizes_and_lines_read_as_finder_shows_them() {
    let sizes: Vec<String> = [
        0,
        999,
        1000,
        12_400_000_000,
        476 * GB,
        1500 * GB,
        999_600_000,
    ]
    .into_iter()
    .map(size)
    .collect();
    assert_eq!(
        sizes,
        [
            "0 B", "999 B", "1.0 KB", "12.4 GB", "476 GB", "1.5 TB", "1.0 GB"
        ]
    );
    let mut low = disk("C:", 8_100_000_000, Some(476 * GB));
    assert_eq!(line(&low), "C: 8.1 GB free of 476 GB, low");
    low.has_project = true;
    low.is_network = true;
    low.name = "share".into();
    assert_eq!(
        line(&low),
        "share: 8.1 GB free of 476 GB, the project's, network, low"
    );
    assert_eq!(line(&disk("D:", 300 * GB, None)), "D: 300 GB free");
}

#[test]
fn reads_the_disks_a_status_command_reports_one_by_one() {
    let many: Vec<_> = (0..20)
        .map(|number| json!({"name": format!("d{number}"), "freeBytes": GB}))
        .collect();
    let printed = json!({"machines": [
        {"name": "win", "running": [{"label": "build"}], "disks": [
            {"name": "C:", "freeBytes": 8_100_000_000_u64, "totalBytes": 476 * GB},
            {"name": "D:\u{7}", "freeBytes": 3.0e11, "totalBytes": 1.0e12},
            {"name": "E:", "freeBytes": -1},
            {"name": "F:", "freeBytes": "8 GB"},
            {"name": " ", "freeBytes": 1},
            {"freeBytes": 1},
            {"name": "G:", "freeBytes": 5, "totalBytes": 4},
            {"name": "C:", "freeBytes": 1},
        ]},
        {"name": "mac", "disks": "none"},
        {"name": "many", "disks": many},
    ]});
    let machines = report::parse(&printed.to_string()).unwrap();
    let win = &machines[0];
    assert_eq!(win.running.len(), 1, "a slip in the disks hides no builds");
    let told: Vec<(&str, u64, Option<u64>, bool)> = win
        .disks
        .iter()
        .map(|disk| {
            let name = disk.name.as_str();
            (name, disk.free_bytes, disk.total_bytes, disk.is_low)
        })
        .collect();
    assert_eq!(
        told,
        [
            ("C:", 8_100_000_000, Some(476 * GB), true),
            ("D:", 300 * GB, Some(1000 * GB), false),
            ("G:", 5, None, true),
        ]
    );
    assert!(machines[1].disks.is_empty());
    assert_eq!(machines[2].disks.len(), MAX_CREW_DISKS);
}

/// A project's disk, the startup disk and an external one here, and a machine's.
fn sample_view() -> CrewMachines {
    CrewMachines {
        project: "p".into(),
        build_slots: Default::default(),
        machines: vec![CrewMachine {
            name: "win".into(),
            slots: None,
            running: Vec::new(),
            queued: Vec::new(),
            disks: vec![disk("C:", 8 * GB, Some(476 * GB))],
        }],
        problem: None,
        checked_at: None,
        has_command: true,
        chats: None,
        disks: vec![
            CrewDisk {
                path: Some("/Volumes/Work".into()),
                has_project: true,
                ..disk("Work", 300 * GB, Some(1000 * GB))
            },
            CrewDisk {
                path: Some("/System/Volumes/Data".into()),
                ..disk("Macintosh HD", 300 * GB, Some(1000 * GB))
            },
            CrewDisk {
                path: Some("/Volumes/T7".into()),
                ..disk("T7", 300 * GB, Some(1000 * GB))
            },
            CrewDisk {
                path: Some("/Volumes/team-share".into()),
                is_network: true,
                ..disk("team-share", 300 * GB, Some(1000 * GB))
            },
        ],
    }
}

#[test]
fn every_disk_is_seen_with_where_it_is() {
    let seen = super::Seen::of(&sample_view());
    let words: Vec<(&str, &str, bool)> = seen
        .iter()
        .map(|one| (one.key.as_str(), one.words.as_str(), one.is_low))
        .collect();
    assert_eq!(
        words,
        [
            (
                "\n/Volumes/Work",
                "On this computer, Work: 300 GB free of 1.0 TB",
                false
            ),
            (
                "\n/System/Volumes/Data",
                "On this computer, Macintosh HD: 300 GB free of 1.0 TB",
                false
            ),
            (
                "\n/Volumes/T7",
                "On this computer, T7: 300 GB free of 1.0 TB",
                false
            ),
            (
                "\n/Volumes/team-share",
                "On this computer, team-share: 300 GB free of 1.0 TB",
                false
            ),
            ("win\nC:", "On win, C: 8.0 GB free of 476 GB", true),
        ]
    );
    // The lead hears of the disks the work lands on; another volume here is only marked.
    let for_lead: Vec<bool> = seen.iter().map(|one| one.is_for_lead).collect();
    assert_eq!(for_lead, [true, true, false, false, true]);
}

#[test]
fn agents_read_of_this_computer_only_the_disks_the_work_lands_on() {
    let mut view = sample_view();
    let lines = super::Lines::take(&mut view);
    let mut answer = json!({"machines": [{"name": "win"}]});
    lines.put(&mut answer);
    assert_eq!(
        answer["disks"],
        json!([
            "Work: 300 GB free of 1.0 TB, the project's",
            "Macintosh HD: 300 GB free of 1.0 TB"
        ]),
        "external disks and network shares are named to the person alone"
    );
    assert_eq!(
        answer["machines"][0]["disks"],
        json!(["C: 8.0 GB free of 476 GB, low"])
    );
}

#[cfg(unix)]
mod crew {
    use std::time::Duration;

    use cm_proto::{CrewDisk, CrewMachines, UpdateCrewProject};
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::{GB, disk};
    use crate::crew::machines::disks::Seen;
    use crate::crew::tests::{Fixture, fixture};

    async fn with_command(fixture: &Fixture, command: &str) {
        fixture
            .crew
            .update_project(UpdateCrewProject {
                project: fixture.project.clone(),
                machine_command: Some(command.to_owned()),
                ..UpdateCrewProject::default()
            })
            .await
            .unwrap();
    }

    fn view(fixture: &Fixture, here: Vec<CrewDisk>) -> Vec<Seen> {
        Seen::of(&CrewMachines {
            project: fixture.project.clone(),
            build_slots: Default::default(),
            machines: Vec::new(),
            problem: None,
            checked_at: None,
            has_command: false,
            chats: None,
            disks: here,
        })
    }

    /// A volume holding one of the project's folders.
    fn backup(free: u64) -> CrewDisk {
        CrewDisk {
            path: Some("/Volumes/Backup".into()),
            has_project: true,
            ..disk("Backup", free, Some(1000 * GB))
        }
    }

    #[tokio::test]
    async fn the_lead_hears_only_of_the_disks_the_work_lands_on() {
        let fixture = fixture().await;
        fixture.start("Front").await;
        fixture.read_news().await;
        let stick = CrewDisk {
            path: Some("/Volumes/Stick".into()),
            ..disk("Stick", GB, Some(16 * GB))
        };
        let only_stick = view(&fixture, vec![stick.clone()]);
        assert!(only_stick[0].is_low);
        fixture
            .crew
            .tell_low_disks(&fixture.project, &only_stick)
            .await;
        let news = fixture.read_news().await;
        assert!(
            !news.contains("Nearly full"),
            "another volume is only marked: {news}"
        );

        let startup = CrewDisk {
            path: Some("/System/Volumes/Data".into()),
            ..disk("Macintosh HD", 9 * GB, Some(994 * GB))
        };
        let both = view(&fixture, vec![startup, stick]);
        fixture.crew.tell_low_disks(&fixture.project, &both).await;
        let news = fixture.read_news().await;
        assert!(
            news.contains("On this computer, Macintosh HD: 9.0 GB free of 994 GB"),
            "{news}"
        );
        assert!(!news.contains("Stick"), "{news}");
    }

    #[tokio::test]
    async fn a_goal_at_work_hears_once_of_a_nearly_full_disk_until_it_has_room_again() {
        let mut fixture = fixture().await;
        let low = view(&fixture, vec![backup(5 * GB)]);
        fixture.crew.tell_low_disks(&fixture.project, &low).await;
        assert_eq!(fixture.news(), "", "no goal is at work");

        fixture.start("Front").await;
        fixture.crew.tell_low_disks(&fixture.project, &low).await;
        let news = fixture.read_news().await;
        let named = news.find("On this computer, Backup: 5.0 GB free of 1.0 TB");
        let data = news.find("<data ");
        assert!(
            news.contains("Nearly full") && data.is_some() && data < named,
            "the names are data: {news}"
        );
        fixture.crew.tell_low_disks(&fixture.project, &low).await;
        assert_eq!(fixture.news(), "", "once");

        // A swing of one build is not room; nor is a restart a reason to tell again.
        let swing = view(&fixture, vec![backup(22 * GB)]);
        fixture.crew.tell_low_disks(&fixture.project, &swing).await;
        fixture.restart().await;
        fixture.crew.tell_low_disks(&fixture.project, &low).await;
        let news = fixture.read_news().await;
        assert!(!news.contains("Backup"), "once across a restart: {news}");

        let room = view(&fixture, vec![backup(300 * GB)]);
        fixture.crew.tell_low_disks(&fixture.project, &room).await;
        fixture.crew.tell_low_disks(&fixture.project, &low).await;
        assert!(fixture.read_news().await.contains("Backup"));
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn the_volume_of_the_projects_folder_comes_first() {
        let fixture = fixture().await;
        let machines = fixture.crew.machines(&fixture.project).await.unwrap();
        let first = &machines.disks[0];
        assert!(first.has_project && !first.is_network, "{first:?}");
        assert!(!first.name.is_empty() && first.free_bytes > 0, "{first:?}");
        assert!(
            first
                .total_bytes
                .is_some_and(|total| total >= first.free_bytes)
        );
        let paths: Vec<_> = machines.disks.iter().map(|disk| &disk.path).collect();
        let mut distinct = paths.clone();
        distinct.sort();
        distinct.dedup();
        assert_eq!(paths.len(), distinct.len(), "{paths:?}");

        // Without folders of its own on it, the startup disk still comes, named as Finder does.
        let pending = super::super::local::Pending::default();
        let disks = super::super::local::read(&[], &pending).await;
        let startup = &disks[0];
        assert_eq!(startup.path.as_deref(), Some("/System/Volumes/Data"));
        assert!(
            !startup.has_project && !startup.name.contains('/'),
            "{startup:?}"
        );
    }

    #[tokio::test]
    async fn where_only_folders_can_be_read_each_volume_comes_once() {
        let fixture = fixture().await;
        let repo = fixture.repo.display().to_string();
        let folders = [
            repo.clone(),
            format!("{repo}/.git"),
            "/no/such/folder".into(),
        ];
        let pending = super::super::local::Pending::default();
        let disks =
            super::super::local::folders_only(&folders, &pending, cm_platform::volume_info).await;
        assert_eq!(disks.len(), 1, "{disks:?}");
        assert!(disks[0].has_project && disks[0].total_bytes.is_none());
        assert!(!disks[0].name.is_empty());
    }

    #[tokio::test]
    async fn agents_read_a_line_a_disk_and_the_lead_hears_of_a_full_one() {
        let fixture = fixture().await;
        fixture.start("Front").await;
        with_command(
            &fixture,
            "printf '{\"machines\":[{\"name\":\"win\",\"disks\":[{\"name\":\"C:\",\
             \"freeBytes\":8100000000,\"totalBytes\":476000000000}]}]}'",
        )
        .await;
        let told = fixture.lead("machines", json!({})).await.unwrap();
        assert_eq!(
            told["machines"][0]["disks"],
            json!(["C: 8.1 GB free of 476 GB, low"])
        );
        let here = told["disks"].as_array().cloned().unwrap_or_default();
        assert!(here.iter().all(serde_json::Value::is_string), "{told}");
        for _ in 0..400 {
            if fixture.news().contains("On win, C: 8.1 GB free of 476 GB") {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("the lead heard nothing of it: {}", fixture.news());
    }

    #[tokio::test]
    async fn the_background_look_tells_what_the_status_command_said_last_without_running_it() {
        let fixture = fixture().await;
        let runs = fixture.root.join("runs");
        let command = "echo run >> ../runs; printf '{\"machines\":[{\"name\":\"win\",\
             \"disks\":[{\"name\":\"C:\",\"freeBytes\":8100000000,\"totalBytes\":476000000000}]}]}'";
        with_command(&fixture, command).await;
        let count = || {
            std::fs::read_to_string(&runs)
                .map(|runs| runs.lines().count())
                .unwrap_or(0)
        };
        fixture.crew.machines(&fixture.project).await.unwrap();
        assert_eq!(count(), 1);
        // What it said is not fresh any more: a look for the person would run it again.
        let slot = fixture
            .crew
            .machines
            .checked
            .lock()
            .unwrap()
            .get(&fixture.project)
            .cloned()
            .unwrap();
        if let Some(checked) = slot.lock().await.as_mut() {
            checked.at = tokio::time::Instant::now()
                .checked_sub(super::super::super::FRESH)
                .unwrap();
        }
        fixture.start("Front").await;
        fixture.read_news().await;

        // Said by another command than the project's now: not told.
        with_command(&fixture, "printf '{\"machines\":[]}'").await;
        fixture.crew.check_disks().await;
        assert!(!fixture.read_news().await.contains("On win"));
        with_command(&fixture, command).await;
        fixture.crew.check_disks().await;
        let news = fixture.read_news().await;
        assert!(news.contains("On win, C: 8.1 GB free of 476 GB"), "{news}");
        assert_eq!(
            count(),
            1,
            "the background look runs nothing of the person's"
        );
    }
}
