//! What a phone is told of the computer's accounts beside their conversations: whether a new
//! conversation can run for it now (the engine switch) and why a start is refused, each account's
//! picture and fetching it small once a version, and the account's own folder in the phone's
//! language.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use cm_model::ChatEnginePreference;
use cm_proto::{InstanceTarget, SetInstanceAvatar, method};
use cm_remote::api::{ApiError, Missing};
use serde_json::{Value, json};

use crate::setup::{Computer, PhoneLink};

async fn first_account(phone: &mut PhoneLink) -> Value {
    let described = phone
        .call("computer.get", json!({"chat": {"protocol": 1}}))
        .await
        .unwrap();
    described["accounts"][0].clone()
}

async fn watch(phone: &mut PhoneLink) -> u64 {
    let watching = phone.call("computer.watch", json!({})).await.unwrap();
    watching["subscription"].as_u64().unwrap()
}

fn account_changed(event: &Value) -> bool {
    event["kind"] == "accountChanged"
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_hears_the_engine_turn_off_and_on_and_a_start_says_why_it_is_refused() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let account = first_account(&mut phone).await;
    assert!(
        account.get("chatStartBlocked").is_none(),
        "the engine is on: {account}"
    );
    let subscription = watch(&mut phone).await;

    cm_daemon::testing::prefer_chat_engine(computer.data(), ChatEnginePreference::App).unwrap();
    let changed = phone.computer_event(subscription, account_changed).await;
    assert_eq!(changed["account"]["id"], account["id"]);
    assert_eq!(changed["account"]["chatStartBlocked"], "engineOff");
    let described = first_account(&mut phone).await;
    assert_eq!(described["chatStartBlocked"], "engineOff");
    let folders = phone
        .call("folder.list", json!({"account": account["id"]}))
        .await
        .unwrap();
    let start = json!({"account": account["id"], "folder": folders["folders"][0]["id"],
        "key": "p-off", "text": "hi"});
    assert_eq!(
        phone.call("chat.start", start).await,
        Err(ApiError::Unsupported {
            what: "engineOff".to_owned()
        })
    );

    cm_daemon::testing::prefer_chat_engine(computer.data(), ChatEnginePreference::Daemon).unwrap();
    let changed = phone.computer_event(subscription, account_changed).await;
    assert!(
        changed["account"].get("chatStartBlocked").is_none(),
        "{changed}"
    );
    computer.served.stop().await;
}

fn picture(side: u32) -> Vec<u8> {
    let picture = image::RgbaImage::from_fn(side, side, |x, y| {
        image::Rgba([(x % 251) as u8, (y % 241) as u8, ((x * y) % 239) as u8, 255])
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    picture
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_fetches_an_accounts_picture_small_once_a_version() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let account = first_account(&mut phone).await;
    assert!(account.get("avatar").is_none());
    let id = account["id"].clone();
    assert_eq!(
        phone.call("account.avatar", json!({"account": id})).await,
        Ok(json!({})),
        "no picture yet"
    );
    let subscription = watch(&mut phone).await;
    let app = &computer.served.run.client;
    app.call::<method::InstanceSetAvatar>(SetInstanceAvatar {
        instance: "Work".into(),
        image: STANDARD.encode(picture(700)),
        crop: None,
    })
    .await
    .unwrap();
    let changed = phone.computer_event(subscription, account_changed).await;
    let version = changed["account"]["avatar"].as_str().unwrap().to_owned();
    assert_eq!(version.len(), 16);

    let fetched = phone
        .call("account.avatar", json!({"account": id}))
        .await
        .unwrap();
    assert_eq!(fetched["version"], version.as_str());
    let shown = &fetched["picture"];
    assert_eq!(shown["mediaType"], "image/png");
    assert_eq!(shown["size"], 192);
    let bytes = STANDARD.decode(shown["data"].as_str().unwrap()).unwrap();
    let decoded = image::load_from_memory(&bytes).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (192, 192));
    let again = phone
        .call("account.avatar", json!({"account": id, "version": version}))
        .await
        .unwrap();
    assert_eq!(
        again,
        json!({"version": version}),
        "the phone's copy is current"
    );

    app.call::<method::InstanceClearAvatar>(InstanceTarget {
        instance: "Work".into(),
    })
    .await
    .unwrap();
    let cleared = phone.computer_event(subscription, account_changed).await;
    assert!(cleared["account"].get("avatar").is_none(), "{cleared}");
    assert_eq!(
        phone
            .call("account.avatar", json!({"account": id, "version": version}))
            .await,
        Ok(json!({}))
    );
    assert_eq!(
        phone
            .call(
                "account.avatar",
                json!({"account": "0194e3a0-0000-7000-8000-00000000abcd"})
            )
            .await,
        Err(ApiError::NotFound {
            what: Missing::Account
        })
    );
    assert_eq!(
        phone
            .call(
                "account.avatar",
                json!({"account": id, "version": "../avatar.png"})
            )
            .await,
        Err(ApiError::Invalid {
            field: "version".to_owned()
        }),
        "a version is a name, never a path"
    );
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_accounts_own_folder_is_named_in_the_phones_language() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let account = first_account(&mut phone).await;
    computer
        .served
        .run
        .client
        .call::<method::FolderWorkspace>(InstanceTarget {
            instance: "Work".into(),
        })
        .await
        .unwrap();
    phone
        .call(
            "push.setPrefs",
            json!({"language": "zh-Hant-TW", "isDetailed": false, "kinds": ["needsYou"]}),
        )
        .await
        .unwrap();
    let folders = phone
        .call("folder.list", json!({"account": account["id"]}))
        .await
        .unwrap();
    let names: Vec<&str> = folders["folders"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|folder| folder["name"].as_str())
        .collect();
    assert_eq!(names.first(), Some(&"這臺電腦"), "{folders}");
    assert!(!names.contains(&"This computer"));
    computer.served.stop().await;
}
