//! The app's wallpaper against an in-process daemon: setting one, every window hearing of it,
//! fetching it whole or scaled down, refusing what can't be used, how it shows as preferences,
//! and its staying on this computer through backups but not through removing all data.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_client::Client;
use cm_model::{Preferences, WallpaperFit};
use cm_proto::{
    ApiError, BeginWallpaperUpload, ErrorCode, Event, MAX_WALLPAPER_INPUT_BYTES, PreferencesPatch,
    RESET_CONFIRMATION, ResetParams, SetWallpaper, WALLPAPER_CHUNK_BYTES, Wallpaper,
    WallpaperChunk, WallpaperPatch, WallpaperQuery, method,
};
use common::{TestDaemon, backup, fast_timing, next_event};
use image::{ImageFormat, Rgba, RgbaImage};
use sha2::{Digest, Sha256};

/// Left half red, right half blue.
fn picture(width: u32, height: u32, format: ImageFormat) -> Vec<u8> {
    let picture = RgbaImage::from_fn(width, height, |x, _| {
        if x < width / 2 {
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

async fn begin(client: &Client, size: usize) -> Result<String, ApiError> {
    let size = u32::try_from(size).unwrap();
    Ok(client
        .call::<method::WallpaperBeginUpload>(BeginWallpaperUpload { size })
        .await?
        .upload)
}

async fn send(client: &Client, upload: &str, offset: usize, bytes: &[u8]) -> Result<(), ApiError> {
    client
        .call::<method::WallpaperUploadChunk>(WallpaperChunk {
            upload: upload.to_owned(),
            offset: u32::try_from(offset).unwrap(),
            data: STANDARD.encode(bytes),
        })
        .await
}

/// Sends the picture as the app does: announced, in chunks of at most 4 MiB, then kept.
async fn set(client: &Client, bytes: &[u8]) -> Result<Preferences, ApiError> {
    let upload = begin(client, bytes.len()).await?;
    for (index, chunk) in bytes.chunks(WALLPAPER_CHUNK_BYTES as usize).enumerate() {
        send(
            client,
            &upload,
            index * WALLPAPER_CHUNK_BYTES as usize,
            chunk,
        )
        .await?;
    }
    client
        .call::<method::WallpaperSet>(SetWallpaper { upload })
        .await
}

/// Noise no compression shrinks, so the file is about as large as its pixels.
fn noisy_png(width: u32, height: u32) -> Vec<u8> {
    let mut state = 0x2545_f491_u32;
    let picture = image::RgbImage::from_fn(width, height, |_, _| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let [red, green, blue, _] = state.to_le_bytes();
        image::Rgb([red, green, blue])
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut bytes, ImageFormat::Png).unwrap();
    bytes.into_inner()
}

async fn fetch(client: &Client, max_edge: Option<u32>) -> Result<Option<Wallpaper>, ApiError> {
    client
        .call::<method::WallpaperGet>(WallpaperQuery { max_edge })
        .await
}

async fn version(client: &Client) -> Option<String> {
    client
        .call::<method::PrefsGet>(())
        .await
        .unwrap()
        .wallpaper
        .version
}

fn jpeg_of(wallpaper: &Wallpaper) -> Vec<u8> {
    STANDARD
        .decode(
            wallpaper
                .data_url
                .strip_prefix("data:image/jpeg;base64,")
                .unwrap(),
        )
        .unwrap()
}

fn version_of(bytes: &[u8]) -> String {
    Sha256::digest(bytes)[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[tokio::test]
async fn a_picture_becomes_the_wallpaper_and_every_window_hears_of_it() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    assert_eq!(version(&client).await, None);
    assert_eq!(fetch(&client, None).await.unwrap(), None);

    let mut events = client.subscribe(None).await.unwrap();
    let updated = set(&client, &picture(400, 200, ImageFormat::Png))
        .await
        .unwrap();
    let marker = updated.wallpaper.version.clone().unwrap();
    assert_eq!(marker.len(), 16);
    let announced = next_event(&mut events, |event| {
        matches!(event, Event::PrefsChanged(preferences) if preferences.wallpaper.version.is_some())
    })
    .await;
    let Event::PrefsChanged(announced) = announced else {
        unreachable!()
    };
    assert_eq!(
        announced.wallpaper.version.as_deref(),
        Some(marker.as_str())
    );

    let file = daemon.paths.data_dir().join("wallpaper.jpg");
    let kept = std::fs::read(&file).unwrap();
    assert!(kept.starts_with(&[0xff, 0xd8, 0xff]));
    assert_eq!(version_of(&kept), marker);

    let whole = fetch(&client, None).await.unwrap().unwrap();
    assert_eq!(whole.version, marker);
    assert_eq!((whole.width, whole.height), (400, 200));
    assert_eq!(jpeg_of(&whole), kept);
    let roomy = fetch(&client, Some(2_560)).await.unwrap().unwrap();
    assert_eq!(jpeg_of(&roomy), kept, "a picture that fits comes as kept");

    let small = fetch(&client, Some(256)).await.unwrap().unwrap();
    assert_eq!(small.version, marker, "named after the kept picture");
    assert_eq!((small.width, small.height), (256, 128));
    let decoded = image::load_from_memory_with_format(&jpeg_of(&small), ImageFormat::Jpeg).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (256, 128));
    let blue = decoded.to_rgb8().get_pixel(240, 64).0;
    assert!(blue[2] > 180 && blue[0] < 70, "the right half: {blue:?}");

    for refused in [0, 255, 16_385, u32::MAX] {
        let error = fetch(&client, Some(refused)).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest, "{refused}");
        assert_eq!(error.param("field"), Some("maxEdge"));
    }

    // A restart keeps it.
    drop(events);
    drop(client);
    let dir = daemon.stop().await;
    let daemon = TestDaemon::start_in(dir, fast_timing()).await;
    let client = daemon.client().await;
    assert_eq!(version(&client).await.as_deref(), Some(marker.as_str()));
    assert_eq!(fetch(&client, None).await.unwrap().unwrap().version, marker);

    let mut events = client.subscribe(None).await.unwrap();
    let cleared = client.call::<method::WallpaperClear>(()).await.unwrap();
    assert_eq!(cleared.wallpaper.version, None);
    next_event(&mut events, |event| {
        matches!(event, Event::PrefsChanged(preferences) if preferences.wallpaper.version.is_none())
    })
    .await;
    assert!(!file.exists());
    assert_eq!(fetch(&client, None).await.unwrap(), None);
    // Clearing again is fine.
    let again = client.call::<method::WallpaperClear>(()).await.unwrap();
    assert_eq!(again.wallpaper.version, None);
    let leftovers: Vec<_> = std::fs::read_dir(daemon.paths.data_dir())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains("wallpaper"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
    daemon.stop().await;
}

#[tokio::test]
async fn what_cannot_be_used_is_refused_and_changes_nothing() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let kept = set(&client, &picture(64, 48, ImageFormat::Jpeg))
        .await
        .unwrap()
        .wallpaper
        .version;
    let file = daemon.paths.data_dir().join("wallpaper.jpg");
    let bytes = std::fs::read(&file).unwrap();

    let mut truncated = picture(64, 64, ImageFormat::Png);
    truncated.truncate(40);
    let mut bomb = picture(1, 1, ImageFormat::Png);
    bomb[16..20].copy_from_slice(&60_000u32.to_be_bytes());
    bomb[20..24].copy_from_slice(&60_000u32.to_be_bytes());
    for refused in [
        b"just some text".to_vec(),
        Vec::new(),
        truncated,
        bomb,
        b"BM\x46\0\0\0\0\0\0\0\x36\0\0\0".to_vec(),
    ] {
        let error = set(&client, &refused).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::AvatarInvalid);
        assert_eq!(error.param("field"), Some("image"));
    }
    let too_large = usize::try_from(MAX_WALLPAPER_INPUT_BYTES).unwrap() + 1;
    assert_eq!(
        begin(&client, too_large).await.unwrap_err().code,
        ErrorCode::AvatarInvalid
    );
    let upload = begin(&client, 8).await.unwrap();
    let error = client
        .call::<method::WallpaperUploadChunk>(WallpaperChunk {
            upload: upload.clone(),
            offset: 0,
            data: "%%%".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::AvatarInvalid);
    let error = client
        .call::<method::WallpaperUploadChunk>(WallpaperChunk {
            upload: upload.clone(),
            offset: 0,
            data: "A".repeat(6 * 1024 * 1024),
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidRequest, "a chunk over 4 MiB");
    let error = send(&client, &upload, 4, b"late").await.unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidRequest, "out of order");
    send(&client, &upload, 0, b"\x89PNG").await.unwrap();
    let error = client
        .call::<method::WallpaperSet>(SetWallpaper {
            upload: upload.clone(),
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidRequest, "not sent whole");
    let error = client
        .call::<method::WallpaperSet>(SetWallpaper { upload })
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound, "an upload is used once");

    assert_eq!(version(&client).await, kept, "nothing changed");
    assert_eq!(std::fs::read(&file).unwrap(), bytes);
    daemon.stop().await;
}

#[tokio::test]
async fn how_the_wallpaper_shows_is_a_preference() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let defaults = client.call::<method::PrefsGet>(()).await.unwrap().wallpaper;
    assert_eq!((defaults.dim, defaults.blur), (30, 20));
    assert_eq!(defaults.fit, WallpaperFit::Fill);
    let marker = set(&client, &picture(40, 40, ImageFormat::WebP))
        .await
        .unwrap()
        .wallpaper
        .version;

    let patch = |wallpaper| PreferencesPatch {
        wallpaper,
        ..PreferencesPatch::default()
    };
    let updated = client
        .call::<method::PrefsUpdate>(patch(WallpaperPatch {
            dim: Some(80),
            blur: Some(0),
            fit: Some(WallpaperFit::Center),
        }))
        .await
        .unwrap()
        .wallpaper;
    assert_eq!((updated.dim, updated.blur), (80, 0));
    assert_eq!(updated.fit, WallpaperFit::Center);
    assert_eq!(updated.version, marker, "the picture stays");

    for (wallpaper, key) in [
        (
            WallpaperPatch {
                dim: Some(81),
                ..WallpaperPatch::default()
            },
            "wallpaper.dim",
        ),
        (
            WallpaperPatch {
                blur: Some(41),
                ..WallpaperPatch::default()
            },
            "wallpaper.blur",
        ),
    ] {
        let error = client
            .call::<method::PrefsUpdate>(patch(wallpaper))
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
        assert_eq!(error.param("key"), Some(key));
    }
    let unchanged = client.call::<method::PrefsGet>(()).await.unwrap().wallpaper;
    assert_eq!(unchanged, updated);
    daemon.stop().await;
}

#[tokio::test]
async fn backups_leave_this_computers_wallpaper_alone() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    set(&client, &picture(40, 30, ImageFormat::Gif))
        .await
        .unwrap();
    client
        .call::<method::PrefsUpdate>(PreferencesPatch {
            idle_stop_minutes: Some(45),
            wallpaper: WallpaperPatch {
                dim: Some(70),
                ..WallpaperPatch::default()
            },
            ..PreferencesPatch::default()
        })
        .await
        .unwrap();
    let files = tempfile::tempdir().unwrap();
    let saved = files.path().join("settings.cmbackup");
    backup::create(&client, &saved).await.unwrap();
    let contents = backup::decrypt(&saved, backup::PASSWORD);
    assert_eq!(contents["preferences"]["idleStopMinutes"], 45);
    assert!(contents["preferences"].get("wallpaper").is_none());

    client.call::<method::WallpaperClear>(()).await.unwrap();
    let current = client
        .call::<method::PrefsUpdate>(PreferencesPatch {
            idle_stop_minutes: Some(10),
            wallpaper: WallpaperPatch {
                dim: Some(5),
                ..WallpaperPatch::default()
            },
            ..PreferencesPatch::default()
        })
        .await
        .unwrap()
        .wallpaper;
    backup::restore(&client, &saved).await.unwrap();
    let restored = client.call::<method::PrefsGet>(()).await.unwrap();
    assert_eq!(restored.idle_stop_minutes, 45);
    assert_eq!(restored.wallpaper, current, "the wallpaper stays as it is");
    assert_eq!(fetch(&client, None).await.unwrap(), None);
    daemon.stop().await;
}

#[tokio::test]
async fn removing_all_data_removes_the_wallpaper() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    set(&client, &picture(40, 30, ImageFormat::Png))
        .await
        .unwrap();
    client
        .call::<method::PrefsUpdate>(PreferencesPatch {
            wallpaper: WallpaperPatch {
                blur: Some(3),
                ..WallpaperPatch::default()
            },
            ..PreferencesPatch::default()
        })
        .await
        .unwrap();
    let file = daemon.paths.data_dir().join("wallpaper.jpg");
    assert!(file.exists());

    let mut events = client.subscribe(None).await.unwrap();
    client
        .call::<method::SystemReset>(ResetParams {
            confirm: RESET_CONFIRMATION.into(),
        })
        .await
        .unwrap();
    let Event::PrefsChanged(announced) =
        next_event(&mut events, |event| matches!(event, Event::PrefsChanged(_))).await
    else {
        unreachable!()
    };
    assert_eq!(announced.wallpaper, Preferences::default().wallpaper);
    assert!(!file.exists());
    assert_eq!(version(&client).await, None);
    assert_eq!(fetch(&client, None).await.unwrap(), None);
    daemon.stop().await;
}

#[tokio::test]
async fn a_picture_larger_than_one_frame_arrives_in_chunks() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    // Over 4 MiB of noise: two chunks at least, and more than an avatar may be.
    let png = noisy_png(1800, 1200);
    assert!(png.len() > WALLPAPER_CHUNK_BYTES as usize, "{}", png.len());
    let preferences = set(&client, &png).await.unwrap();
    let version = preferences.wallpaper.version.unwrap();
    let wallpaper = fetch(&client, None).await.unwrap().unwrap();
    assert_eq!(wallpaper.version, version);
    assert_eq!((wallpaper.width, wallpaper.height), (1800, 1200));
    daemon.stop().await;
}
