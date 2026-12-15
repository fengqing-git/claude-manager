//! Examples of the store's answers, as the server writes them, read into the app's types.

use cm_model::Language;
use cm_proto::{PluginKind, PluginSupport, PublisherTier, StoreCategory, StoreCommentState};
use serde_json::{Value, json};

use super::*;

const CATALOG: &str = r##"{"items":[{"id":"5f0c8a52-7c1e-4b0e-9a56-2d4c1f7b9e10","slug":"weather-helper","name":"天氣小幫手","summary":"看看你所在城市的天氣","icon":"/v1/store/plugins/weather-helper/images/1.2.0/1/assets/icon.png","kind":"app","native":false,"categories":["productivity"],"publisher":{"id":"b7d1e3c4-90ab-4c2d-8e6f-1a2b3c4d5e6f","name":"Sky Studio","tier":"partner"},"version":"1.2.0","build":1,"minApp":"0.1.70","targets":["wasm32-wasip3"],"size":48213,"publishedAt":"2026-12-12T08:00:00Z","installs":128,"rating":{"count":12,"average":4.58},"maintenance":false,"installed":true}],"next":"WzEyOCwiNWYwYzhhNTItN2MxZS00YjBlLTlhNTYtMmQ0YzFmN2I5ZTEwIl0","total":37,"featured":[]}"##;
const PAGE: &str = r##"{"id":"5f0c8a52-7c1e-4b0e-9a56-2d4c1f7b9e10","slug":"weather-helper","names":{"zh-TW":"天氣小幫手","zh-CN":"天气小帮手","en":"Weather Helper","ja":"天気ヘルパー"},"summaries":{"zh-TW":"看看你所在城市的天氣","zh-CN":"看看你所在城市的天气","en":"Check the weather in your city","ja":"街の天気を確認"},"descriptions":{"zh-TW":"# 天氣小幫手\n\n在側欄顯示今天與明天的天氣。"},"icon":"/v1/store/plugins/weather-helper/images/1.2.0/1/assets/icon.png","screenshots":["/v1/store/plugins/weather-helper/images/1.2.0/1/assets/1.webp"],"kind":"app","native":false,"categories":["productivity"],"publisher":{"id":"b7d1e3c4-90ab-4c2d-8e6f-1a2b3c4d5e6f","name":"Sky Studio","tier":"partner","plugins":3,"average":4.41},"version":"1.2.0","build":1,"minApp":"0.1.70","targets":["wasm32-wasip3"],"size":48213,"publishedAt":"2026-12-12T08:00:00Z","installs":128,"comments":9,"rating":{"count":12,"average":4.58,"stars":{"1":0,"2":1,"3":0,"4":2,"5":9}},"maintenance":false,"abilities":{"sees":[{"scope":"accounts.read","text":{"zh-TW":"讀取你的帳號、狀態、額度與 Claude 說明檔","zh-CN":"读取你的账号、状态、额度与 Claude 说明文件","en":"Read your accounts, their status and usage, and their Claude instructions","ja":"アカウントとその状態、使用量、Claude への指示を読み取る"},"why":{}}],"does":[{"scope":"chat.send","text":{"zh-TW":"用你的帳號發送訊息、切換模型、整理對話","zh-CN":"用你的账号发送消息、切换模型、整理对话","en":"Use your accounts to send messages, switch models and organize conversations","ja":"あなたのアカウントでメッセージを送信し、モデルの切り替えや会話の整理を行う"},"why":{"zh-TW":"只在你按下分析時","en":"Only when you press Analyze"}}],"connects":[{"host":"api.open-meteo.com","text":{"zh-TW":"連線到：api.open-meteo.com","zh-CN":"连接到：api.open-meteo.com","en":"Connect to api.open-meteo.com","ja":"api.open-meteo.com に接続する"},"why":{"en":"Looks up the weather"}}]},"versions":[{"version":"1.2.0","build":1,"minApp":"0.1.70","size":48213,"publishedAt":"2026-12-12T08:00:00Z"}],"mine":{"installed":true,"here":"1.2.0","canRate":true,"rating":{"stars":5,"text":"早上一打開就看得到天氣，很方便。","state":"visible","createdAt":"2026-12-12T09:00:00Z","updatedAt":"2026-12-12T09:00:00Z"}}}"##;
const RATING_STATE: &str = r##"{"canRate":true,"mine":{"stars":5,"text":"早上一打開就看得到天氣，很方便。","state":"visible","createdAt":"2026-12-12T09:00:00Z","updatedAt":"2026-12-12T09:00:00Z"},"rating":{"count":12,"average":4.58,"stars":{"1":0,"2":1,"3":0,"4":2,"5":9}}}"##;
const REVIEWS: &str = r##"{"items":[{"user":{"id":"d4c3b2a1-f0e9-48d7-96c5-b4a392817060","name":"小魚"},"stars":5,"text":"早上一打開就看得到天氣，很方便。","mine":true,"createdAt":"2026-12-12T09:00:00Z","updatedAt":"2026-12-12T09:00:00Z"}],"next":null}"##;
const COMMENTS: &str = r##"{"items":[{"id":"7c9e6679-7425-40de-944b-e07fc1f90ae7","root":null,"state":"visible","author":{"id":"d4c3b2a1-f0e9-48d7-96c5-b4a392817060","name":"小魚","isAuthor":false,"stars":5},"text":"可以換成攝氏嗎？","replyTo":null,"mine":true,"likes":3,"liked":false,"replies":2,"authorReplied":true,"pinned":true,"createdAt":"2026-12-12T09:30:00Z"}],"next":null}"##;
const REPLIES: &str = r##"{"items":[{"id":"16fd2706-8baf-433b-82eb-8c7fada847da","root":"7c9e6679-7425-40de-944b-e07fc1f90ae7","state":"visible","author":{"id":"0b8f5e1c-3d2a-4f69-8e7b-5a4c3d2e1f00","name":"Sky Studio","isAuthor":true,"stars":null},"text":"下一版會加。","replyTo":{"id":"d4c3b2a1-f0e9-48d7-96c5-b4a392817060","name":"小魚"},"mine":false,"likes":1,"liked":true,"replies":0,"authorReplied":false,"pinned":false,"createdAt":"2026-12-12T10:00:00Z"}],"next":null}"##;

fn json_of(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

#[test]
fn reads_the_catalog() {
    let wire: WireCatalog = serde_json::from_str(CATALOG).unwrap();
    let (items, featured, next, total) = catalog(wire);
    assert_eq!((items.len(), featured.len(), total), (1, 0, 37));
    assert_eq!(
        next.as_deref(),
        Some("WzEyOCwiNWYwYzhhNTItN2MxZS00YjBlLTlhNTYtMmQ0YzFmN2I5ZTEwIl0")
    );
    let item = &items[0];
    assert_eq!(item.slug, "weather-helper");
    assert_eq!(item.name, "天氣小幫手");
    assert_eq!(
        item.icon.as_deref(),
        Some("/v1/store/plugins/weather-helper/images/1.2.0/1/assets/icon.png")
    );
    assert_eq!(item.kind, PluginKind::App);
    assert_eq!(item.categories, [StoreCategory::Productivity]);
    assert_eq!(item.publisher.tier, PublisherTier::Partner);
    assert_eq!(item.rating.average, Some(4.58));
    assert_eq!(
        item.support,
        support(
            Version::current(),
            "0.1.70",
            false,
            &["wasm32-wasip3".to_owned()]
        )
    );
    assert!(item.installed);
}

#[test]
fn leaves_out_items_that_do_not_read() {
    let mut wire = json_of(CATALOG);
    let good = wire["items"][0].clone();
    let mut wrong_type = good.clone();
    wrong_type["installs"] = json!("many");
    let mut bad_slug = good.clone();
    bad_slug["slug"] = json!("../../etc");
    let mut long_name = good.clone();
    long_name["name"] = json!("x".repeat(500));
    let mut odd_icon = good.clone();
    odd_icon["icon"] = json!("https://elsewhere.example/icon.png");
    odd_icon["categories"] = json!(["productivity", "gardening"]);
    odd_icon["rating"]["average"] = json!(9.5);
    wire["items"] = json!([wrong_type, bad_slug, long_name, odd_icon, 42, null]);
    wire["next"] = json!("not a cursor");
    let (items, _, next, _) = catalog(serde_json::from_value(wire).unwrap());
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].icon, None);
    assert_eq!(items[0].categories, [StoreCategory::Productivity]);
    assert_eq!(items[0].rating.average, None);
    assert_eq!(next, None);
}

#[test]
fn reads_a_plugins_page_in_the_language_asked_or_the_closest() {
    let page_in = |language| page(serde_json::from_str(PAGE).unwrap(), language).unwrap();
    let zh_cn = page_in(Language::ZhCn);
    assert_eq!(zh_cn.language, Language::ZhCn);
    assert_eq!(zh_cn.name, "天气小帮手");
    assert_eq!(zh_cn.summary, "看看你所在城市的天气");
    assert_eq!(
        zh_cn.description.as_deref(),
        Some("# 天氣小幫手\n\n在側欄顯示今天與明天的天氣。")
    );
    assert_eq!(zh_cn.screenshots.len(), 1);
    assert_eq!(zh_cn.publisher.plugins, 3);
    assert_eq!(zh_cn.rating.stars, [0, 1, 0, 2, 9]);
    assert_eq!(zh_cn.versions.len(), 1);
    assert_eq!(zh_cn.mine.here.as_deref(), Some("1.2.0"));
    assert!(!zh_cn.mine.rating.as_ref().unwrap().hidden);
    assert_eq!(zh_cn.comments, 9);
    let scopes: Vec<&str> = zh_cn
        .abilities
        .sees
        .iter()
        .chain(&zh_cn.abilities.does)
        .map(|said| said.scope.as_str())
        .collect();
    assert_eq!(scopes, ["accounts.read", "chat.send"]);
    assert_eq!(
        zh_cn.abilities.does[0].text,
        "用你的账号开 Claude 对话并发消息、整理对话；它开的对话只能读你挑的文件夹"
    );
    assert_eq!(
        zh_cn.abilities.does[0].why.as_deref(),
        Some("只在你按下分析時")
    );
    assert_eq!(
        zh_cn.abilities.connects[0].text,
        "连接到：api.open-meteo.com"
    );
    let ja = page_in(Language::Ja);
    assert_eq!(
        (ja.language, ja.name.as_str()),
        (Language::Ja, "天気ヘルパー")
    );
    assert_eq!(
        ja.description,
        Some("# 天氣小幫手\n\n在側欄顯示今天與明天的天氣。".to_owned()),
        "only one written"
    );
    assert_eq!(
        ja.abilities.connects[0].why.as_deref(),
        Some("Looks up the weather")
    );
    assert_eq!(ja.support, page_in(Language::En).support);
    assert!(matches!(
        ja.support,
        PluginSupport::Supported | PluginSupport::NeedsNewerApp
    ));

    let wire: WirePage = serde_json::from_str(PAGE).unwrap();
    let whys = wire.whys();
    assert_eq!(
        whys.scopes["chat.send"]["en"],
        "Only when you press Analyze"
    );
    assert_eq!(
        whys.hosts["api.open-meteo.com"]["en"],
        "Looks up the weather"
    );
    assert_eq!(wire.publisher().as_deref(), Some("Sky Studio"));
}

#[test]
fn a_page_with_a_wrong_type_does_not_read() {
    let mut wire = json_of(PAGE);
    wire["names"]["en"] = json!(5);
    assert!(serde_json::from_value::<WirePage>(wire).is_err());
    let mut wire = json_of(PAGE);
    wire["id"] = json!("not-an-id");
    assert!(page(serde_json::from_value(wire).unwrap(), Language::En).is_none());
    let mut wire = json_of(PAGE);
    wire["descriptions"] = json!({});
    wire["abilities"]["connects"][0]["host"] = json!("127.0.0.1");
    wire["abilities"]["does"].as_array_mut().unwrap().push(
        json!({"scope": "clipboard", "text": {"en": "Read your clipboard\u{202e}"}, "why": {}}),
    );
    let read = page(serde_json::from_value(wire).unwrap(), Language::En).unwrap();
    assert_eq!(read.description, None);
    assert!(read.abilities.connects.is_empty());
    assert_eq!(
        read.abilities.does.last().unwrap().text,
        "Read your clipboard",
        "a scope the app doesn't know yet"
    );
}

#[test]
fn reads_ratings() {
    let state = rating_state(serde_json::from_str(RATING_STATE).unwrap());
    assert!(state.can_rate);
    assert_eq!(state.mine.as_ref().unwrap().stars, 5);
    assert_eq!(state.rating.count, 12);
    let (reviews, next) = reviews(serde_json::from_str(REVIEWS).unwrap());
    assert_eq!(reviews.len(), 1);
    assert_eq!(reviews[0].user.name, "小魚");
    assert!(reviews[0].mine);
    assert_eq!(next, None);
    let mut hidden = json_of(RATING_STATE);
    hidden["mine"]["state"] = json!("hidden");
    hidden["mine"]["text"] = Value::Null;
    let state = rating_state(serde_json::from_value(hidden).unwrap());
    assert!(state.mine.as_ref().unwrap().hidden);
    assert_eq!(state.mine.unwrap().text, None);
}

#[test]
fn reads_comments_and_replies() {
    let (comments, next) = comments(serde_json::from_str(COMMENTS).unwrap());
    assert_eq!((comments.len(), next), (1, None));
    let first = &comments[0];
    assert_eq!(first.root, None);
    assert_eq!(first.state, StoreCommentState::Visible);
    assert_eq!(first.author.as_ref().unwrap().stars, Some(5));
    assert!(first.pinned && first.author_replied);
    let (replies, _) = super::comments(serde_json::from_str(REPLIES).unwrap());
    let reply = &replies[0];
    assert!(reply.author.as_ref().unwrap().is_author);
    assert_eq!(reply.reply_to.as_ref().unwrap().name, "小魚");
    assert_eq!(
        reply.root.as_deref(),
        Some("7c9e6679-7425-40de-944b-e07fc1f90ae7")
    );

    let mut removed = json_of(COMMENTS);
    removed["items"][0]["state"] = json!("removed");
    removed["items"][0]["author"] = Value::Null;
    removed["items"][0]["text"] = Value::Null;
    let (kept, _) = super::comments(serde_json::from_value(removed).unwrap());
    assert_eq!(kept[0].state, StoreCommentState::Removed);
    assert_eq!(
        (kept[0].author.is_none(), kept[0].text.is_none()),
        (true, true)
    );
    let mut unknown = json_of(COMMENTS);
    unknown["items"][0]["state"] = json!("quarantined");
    let (left, _) = super::comments(serde_json::from_value(unknown).unwrap());
    assert!(left.is_empty());
}

/// The page of `PAGE` with `edit` made to its JSON, read for `language`.
fn page_with(edit: impl FnOnce(&mut Value), language: Language) -> StorePluginPage {
    let mut wire = json_of(PAGE);
    edit(&mut wire);
    page(serde_json::from_value(wire).unwrap(), language).unwrap()
}

#[test]
fn a_store_without_the_new_fields_reads_as_before() {
    let (items, ..) = catalog(serde_json::from_str(CATALOG).unwrap());
    assert_eq!(items[0].maintenance_note, None);
    let read = page(serde_json::from_str(PAGE).unwrap(), Language::En).unwrap();
    assert_eq!(read.captions, [None]);
    assert_eq!(read.maintenance_note, None);
    let publisher = &read.publisher;
    assert_eq!(publisher.avatar, None);
    assert_eq!(publisher.website, None);
    assert_eq!(publisher.support, None);
    assert_eq!(publisher.privacy, None);
    assert!(read.versions.iter().all(|version| version.notes.is_none()));
}

#[test]
fn new_fields_of_the_wrong_shape_are_left_out() {
    let read = page_with(
        |wire| {
            wire["captions"] = json!("every screenshot");
            wire["maintenance"] = json!(true);
            wire["maintenanceNotes"] = json!(["not", "a", "map"]);
            wire["publisher"]["avatar"] = json!(7);
            wire["publisher"]["website"] = json!({"url": "https://sky.example.com"});
            wire["publisher"]["support"] = json!(null);
            wire["versions"][0]["notes"] = json!("not a map");
        },
        Language::En,
    );
    assert_eq!(read.captions, [None]);
    assert_eq!(read.maintenance_note, None);
    assert_eq!(read.publisher.avatar, None);
    assert_eq!(read.publisher.website, None);
    assert_eq!(read.publisher.support, None);
    assert_eq!(read.versions[0].notes, None);

    let mut wire = json_of(CATALOG);
    wire["items"][0]["maintenance"] = json!(true);
    wire["items"][0]["maintenanceNote"] = json!({"en": "a map"});
    let (items, ..) = catalog(serde_json::from_value(wire).unwrap());
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].maintenance_note, None);
}

#[test]
fn only_https_links_on_a_domain_are_kept() {
    let links_of = |address: Value| {
        let read = page_with(
            |wire| {
                for field in ["website", "support", "privacy"] {
                    wire["publisher"][field] = address.clone();
                }
            },
            Language::En,
        );
        let publisher = read.publisher;
        [publisher.website, publisher.support, publisher.privacy]
    };
    let kept = links_of(json!("https://sky.example.com/about?from=store"));
    assert!(
        kept.iter()
            .all(|link| link.as_deref() == Some("https://sky.example.com/about?from=store"))
    );
    assert_eq!(
        links_of(json!("https://Sky.Example.com"))[0].as_deref(),
        Some("https://sky.example.com/")
    );
    for bad in [
        "http://sky.example.com",
        "javascript:alert(1)",
        "data:text/html,<script>alert(1)</script>",
        "file:///etc/passwd",
        "ftp://sky.example.com",
        "https://127.0.0.1/",
        "https://[::1]/",
        "https://localhost/",
        "https://sky.example.com./",
        "https://user:secret@sky.example.com/",
        "https://sky.example.com/a b",
        "https://sky.example.com/\u{202e}moc.evil",
        "//sky.example.com",
        "sky.example.com",
        "",
    ] {
        assert_eq!(links_of(json!(bad)), [None, None, None], "{bad}");
    }
    let long = format!("https://sky.example.com/{}", "a".repeat(2100));
    assert_eq!(links_of(json!(long)), [None, None, None]);
}

#[test]
fn an_avatar_is_kept_only_at_its_publishers_own_path() {
    let avatar_of = |path: &str| {
        let path = path.to_owned();
        page_with(
            move |wire| wire["publisher"]["avatar"] = json!(path),
            Language::En,
        )
        .publisher
        .avatar
    };
    let own = "/v1/store/publishers/b7d1e3c4-90ab-4c2d-8e6f-1a2b3c4d5e6f/avatar/0f8fad5b-d9cb-469f-a165-70867728950e";
    assert_eq!(avatar_of(own).as_deref(), Some(own));
    for bad in [
        "/v1/store/publishers/0b8f5e1c-3d2a-4f69-8e7b-5a4c3d2e1f00/avatar/0f8fad5b-d9cb-469f-a165-70867728950e",
        "/v1/store/publishers/b7d1e3c4-90ab-4c2d-8e6f-1a2b3c4d5e6f/avatar/../../plugins",
        "https://elsewhere.example/avatar.png",
        "/v1/store/plugins/weather-helper/images/1.2.0/1/assets/icon.png",
    ] {
        assert_eq!(avatar_of(bad), None, "{bad}");
    }
}

#[test]
fn captions_stay_with_their_screenshots() {
    let shot = |n: u8| format!("/v1/store/plugins/weather-helper/images/1.2.0/1/assets/{n}.webp");
    let edit = |wire: &mut Value| {
        wire["screenshots"] = json!([
            shot(1),
            "https://elsewhere.example/2.webp",
            shot(3),
            shot(4)
        ]);
        wire["captions"] = json!([
            {"zh-TW": "今天的天氣", "en": "Today\u{202e}’s weather"},
            {"en": "Left out with its screenshot"},
            {},
            {"en": "x".repeat(301)},
            {"en": "One more than there are screenshots"}
        ]);
    };
    let ja = page_with(edit, Language::Ja);
    assert_eq!(ja.screenshots, [shot(1), shot(3), shot(4)]);
    assert_eq!(
        ja.captions,
        [Some("Today’s weather".to_owned()), None, None]
    );
    let zh_cn = page_with(edit, Language::ZhCn);
    assert_eq!(zh_cn.captions[0].as_deref(), Some("今天的天氣"));

    let fewer = page_with(
        |wire| {
            wire["screenshots"] = json!([shot(1), shot(2), shot(3)]);
            wire["captions"] = json!([{"en": "Only the first"}]);
        },
        Language::En,
    );
    assert_eq!(
        fewer.captions,
        [Some("Only the first".to_owned()), None, None]
    );
}

#[test]
fn a_maintenance_note_shows_only_while_in_maintenance() {
    let mut wire = json_of(CATALOG);
    wire["items"][0]["maintenanceNote"] = json!("Moving servers\u{200b} until Friday");
    let (items, ..) = catalog(serde_json::from_value(wire.clone()).unwrap());
    assert_eq!(items[0].maintenance_note, None, "not in maintenance");
    wire["items"][0]["maintenance"] = json!(true);
    let (items, ..) = catalog(serde_json::from_value(wire).unwrap());
    assert_eq!(
        items[0].maintenance_note.as_deref(),
        Some("Moving servers until Friday")
    );

    let note_of = |maintenance: bool, notes: Value, language| {
        page_with(
            move |wire| {
                wire["maintenance"] = json!(maintenance);
                wire["maintenanceNotes"] = notes;
            },
            language,
        )
        .maintenance_note
    };
    let notes = json!({"zh-TW": "搬家中，週五恢復", "en": "Moving, back on Friday"});
    assert_eq!(
        note_of(true, notes.clone(), Language::ZhCn).as_deref(),
        Some("搬家中，週五恢復")
    );
    assert_eq!(
        note_of(true, notes.clone(), Language::Ja).as_deref(),
        Some("Moving, back on Friday")
    );
    assert_eq!(note_of(false, notes, Language::En), None);
    assert_eq!(
        note_of(true, json!({"en": "x".repeat(201)}), Language::En),
        None
    );
    assert_eq!(note_of(true, json!({}), Language::En), None);
}

#[test]
fn version_notes_keep_their_lines() {
    let notes_of = |notes: Value, language| {
        page_with(move |wire| wire["versions"][0]["notes"] = notes, language).versions[0]
            .notes
            .clone()
    };
    let notes =
        json!({"en": "  Faster start.\r\nFixed the\u{202e} clock.\n\n  ", "zh-TW": "啟動更快。"});
    assert_eq!(
        notes_of(notes.clone(), Language::En).as_deref(),
        Some("Faster start.\nFixed the clock.")
    );
    assert_eq!(
        notes_of(notes, Language::ZhCn).as_deref(),
        Some("啟動更快。")
    );
    assert_eq!(
        notes_of(json!({"en": "x".repeat(4001)}), Language::En),
        None
    );
    assert_eq!(notes_of(json!({"en": " \n "}), Language::En), None);
}
