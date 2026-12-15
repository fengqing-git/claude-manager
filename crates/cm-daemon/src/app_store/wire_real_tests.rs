//! Answers of a real store server, saved byte for byte after its developer API set captions,
//! release notes, a maintenance note, links and a picture, read into the app's types.

use cm_model::Language;
use cm_proto::StoreListing;

use super::*;

const CATALOG: &str = include_str!("fixtures/catalog.json");
const CATALOG_NEW: &str = include_str!("fixtures/catalog-new.json");
const CATALOG_RATING: &str = include_str!("fixtures/catalog-rating.json");
const QUOTA_RADAR: &str = include_str!("fixtures/page-quota-radar.json");
const TRANSLATE_POLISH: &str = include_str!("fixtures/page-translate-polish.json");
const CHAT_EXPORT: &str = include_str!("fixtures/page-chat-export.json");

const MAINTENANCE_NOTE: &str = "正在修正與新版 Claude CLI 的相容問題，已安裝的照常運作";

fn slugs(items: &[StoreListing]) -> Vec<&str> {
    items.iter().map(|item| item.slug.as_str()).collect()
}

fn read_page(answer: &str, language: Language) -> StorePluginPage {
    page(serde_json::from_str(answer).unwrap(), language).unwrap()
}

#[test]
fn a_real_catalog_reads_whole_with_its_maintenance_note() {
    let (items, featured, next, total) = catalog(serde_json::from_str(CATALOG).unwrap());
    assert_eq!((items.len(), featured.len(), next, total), (7, 6, None, 7));
    let notes: Vec<(&str, &str)> = items
        .iter()
        .filter_map(|item| Some((item.slug.as_str(), item.maintenance_note.as_deref()?)))
        .collect();
    assert_eq!(notes, [("translate-polish", MAINTENANCE_NOTE)]);
    assert!(
        items
            .iter()
            .all(|item| item.maintenance == item.maintenance_note.is_some())
    );
}

#[test]
fn each_order_stays_as_the_store_gave_it() {
    for (answer, order) in [
        (
            CATALOG,
            [
                "quota-radar",
                "proxy-health",
                "chat-export",
                "usage-weekly",
                "focus-timer",
                "team-bridge",
                "translate-polish",
            ],
        ),
        (
            CATALOG_NEW,
            [
                "team-bridge",
                "focus-timer",
                "usage-weekly",
                "translate-polish",
                "proxy-health",
                "chat-export",
                "quota-radar",
            ],
        ),
        (
            CATALOG_RATING,
            [
                "chat-export",
                "proxy-health",
                "quota-radar",
                "usage-weekly",
                "team-bridge",
                "focus-timer",
                "translate-polish",
            ],
        ),
    ] {
        let (items, ..) = catalog(serde_json::from_str(answer).unwrap());
        assert_eq!(slugs(&items), order);
    }
}

#[test]
fn a_real_page_brings_captions_links_a_picture_and_release_notes() {
    let read = read_page(QUOTA_RADAR, Language::ZhTw);
    assert_eq!(read.screenshots.len(), 3);
    assert_eq!(
        read.captions,
        [
            Some("每個帳號的額度條排在一起，誰快用完一眼就知道".to_owned()),
            Some("快用完時跳出提醒，門檻可以自己設".to_owned()),
            None,
        ]
    );
    let publisher = &read.publisher;
    assert_eq!(
        publisher.avatar.as_deref(),
        Some(
            "/v1/store/publishers/871df717-6ccb-4073-aa1d-8bb4c927cc27/avatar/\
             ed46fe40-0feb-461f-98fb-abfa91be0d93"
        )
    );
    assert_eq!(
        [&publisher.website, &publisher.support, &publisher.privacy].map(Option::as_deref),
        [
            Some("https://mori-lab.example.com/"),
            Some("https://mori-lab.example.com/help"),
            Some("https://mori-lab.example.com/privacy"),
        ]
    );
    let notes: Vec<(&str, Option<&str>)> = read
        .versions
        .iter()
        .map(|version| (version.version.as_str(), version.notes.as_deref()))
        .collect();
    assert_eq!(
        notes,
        [
            (
                "1.4.3",
                Some(
                    "新增提醒門檻：每個帳號可以自己決定剩多少時提醒。\n\
                     深色模式下的額度條與格線更清楚。\n\
                     修正帳號名稱太長時被截斷。"
                )
            ),
            (
                "1.4.2",
                Some("支援 Claude Manager 0.1.56 的帳號狀態，停止中的帳號不再顯示 0%。")
            ),
            ("1.4.1", None),
            ("1.4.0", Some("第一版：每個帳號的額度條與一週走勢。")),
        ]
    );
    assert!(!read.maintenance);
    assert_eq!(read.maintenance_note, None);
}

#[test]
fn captions_and_notes_come_in_the_closest_language_written() {
    let read = read_page(QUOTA_RADAR, Language::Ja);
    assert_eq!(
        read.captions,
        [
            Some("アカウントごとの使用量を並べて表示".to_owned()),
            Some("A heads-up before you run out, at the threshold you choose".to_owned()),
            None,
        ]
    );
    let first = read.versions.last().unwrap();
    assert_eq!(
        (first.version.as_str(), first.notes.as_deref()),
        ("1.4.0", Some("第一版：每個帳號的額度條與一週走勢。"))
    );
    let read = read_page(QUOTA_RADAR, Language::ZhCn);
    assert_eq!(
        read.captions[1].as_deref(),
        Some("快用完时弹出提醒，门槛可以自己设")
    );
}

#[test]
fn a_real_page_in_maintenance_brings_its_note() {
    let read = read_page(TRANSLATE_POLISH, Language::ZhTw);
    assert!(read.maintenance);
    assert_eq!(read.maintenance_note.as_deref(), Some(MAINTENANCE_NOTE));
    let read = read_page(TRANSLATE_POLISH, Language::Ja);
    assert_eq!(
        read.maintenance_note.as_deref(),
        Some("Fixing compatibility with the new Claude CLI; installed copies keep working")
    );
}

#[test]
fn a_real_page_without_any_of_it_shows_none() {
    for answer in [CHAT_EXPORT, TRANSLATE_POLISH] {
        let read = read_page(answer, Language::ZhTw);
        assert_eq!(read.captions, [None]);
        let publisher = &read.publisher;
        assert_eq!(publisher.name, "小島工坊");
        assert_eq!(
            [
                &publisher.avatar,
                &publisher.website,
                &publisher.support,
                &publisher.privacy
            ]
            .map(Option::as_deref),
            [None; 4]
        );
        assert!(read.versions.iter().all(|version| version.notes.is_none()));
    }
}
