use serde_json::json;

use super::*;
use crate::{MAX_FRAMES_IN_FLIGHT, VERSION};

#[test]
fn requests_flatten_their_action() {
    let request = ToHost::Request {
        id: 3,
        action: WindowAction::Resize {
            edge: Edge::BottomRight,
        },
    };
    assert_eq!(
        serde_json::to_value(&request).unwrap(),
        json!({"type": "request", "id": 3, "action": "resize", "edge": "bottom_right"})
    );
    let back: ToHost = serde_json::from_value(
        json!({"type": "request", "id": 3, "action": "resize", "edge": "bottom_right"}),
    )
    .unwrap();
    assert_eq!(back, request);
}

#[test]
fn cursor_shapes_use_css_names() {
    let cursor = ToHost::Cursor {
        shape: CursorShape::NwseResize,
    };
    assert_eq!(
        serde_json::to_value(cursor).unwrap(),
        json!({"type": "cursor", "shape": "nwse-resize"})
    );
}

#[test]
fn rejects_a_frame_rectangle_outside_its_buffer() {
    let frame = ToHost::Frame {
        id: 1,
        serial: 1,
        scale: 2,
        scale_120: None,
        width: 100,
        height: 100,
        rects: vec![FrameRect {
            x: 90,
            y: 0,
            width: 20,
            height: 10,
            len: 5,
        }],
    };
    assert!(frame.validate(5).is_err());
}

#[test]
fn rejects_a_frame_whose_blocks_do_not_fill_the_payload() {
    let frame = ToHost::Frame {
        id: 1,
        serial: 1,
        scale: 1,
        scale_120: None,
        width: 100,
        height: 100,
        rects: vec![FrameRect {
            x: 0,
            y: 0,
            width: 10,
            height: 10,
            len: 5,
        }],
    };
    assert!(frame.validate(5).is_ok());
    assert!(frame.validate(6).is_err());
}

#[test]
fn rejects_rectangles_that_cover_more_than_the_buffer() {
    let rect = FrameRect {
        x: 0,
        y: 0,
        width: 100,
        height: 100,
        len: 1,
    };
    let frame = ToHost::Frame {
        id: 1,
        serial: 1,
        scale: 1,
        scale_120: None,
        width: 100,
        height: 100,
        rects: vec![rect, rect],
    };
    assert!(frame.validate(2).is_err());
}

#[test]
fn rejects_a_payload_on_anything_but_a_frame() {
    let closed = ToHost::Closed { id: 1 };
    assert!(closed.validate(0).is_ok());
    assert!(closed.validate(1).is_err());
}

#[test]
fn open_uri_takes_only_claude_links() {
    let link = |url: &str| ToGuest::OpenUri {
        url: url.to_owned(),
    };
    assert!(link("claude://login/callback?code=x").validate().is_ok());
    assert!(link("CLAUDE://x").validate().is_ok());
    assert!(link("https://claude.ai").validate().is_err());
    assert!(link("claude://").validate().is_err());
    assert!(link("claude://a b").validate().is_err());
    assert!(link("claude://a\nb").validate().is_err());
}

#[test]
fn open_page_takes_only_web_links() {
    let page = |url: &str| ToGuest::OpenPage {
        url: url.to_owned(),
    };
    for url in [
        "https://claude.ai/oauth/authorize?code=true&redirect_uri=http%3A%2F%2Flocalhost%3A1",
        "http://localhost:3000/",
        "HTTPS://example.com",
        "http://127.0.0.1",
        "https://[::1]:8080/x",
    ] {
        assert!(page(url).validate().is_ok(), "{url}");
    }
    for url in [
        "",
        "https://",
        "http:///etc/passwd",
        "https://?x",
        "https:example.com",
        "//example.com",
        "example.com",
        "ftp://example.com",
        "javascript:alert(1)",
        "data:text/html,x",
        "claude://login",
        "chrome://settings",
        "-https://example.com",
        " https://example.com",
        "https://a b",
        "https://a\nb",
        "https://a\u{7f}",
        "https://a\u{85}b",
    ] {
        assert!(page(url).validate().is_err(), "{url:?}");
    }
    let long = format!("https://example.com/{}", "a".repeat(crate::MAX_URL_BYTES));
    assert!(page(&long).validate().is_err());
    let longest = format!(
        "https://example.com/{}",
        "a".repeat(crate::MAX_URL_BYTES - "https://example.com/".len())
    );
    assert!(page(&longest).validate().is_ok());
    assert!(
        page("https://example.com").validate_payload(1).is_err(),
        "no payload"
    );
    let wire = serde_json::to_value(page("https://example.com")).unwrap();
    assert_eq!(
        wire,
        json!({"type": "open_page", "url": "https://example.com"})
    );
}

#[test]
fn open_page_takes_file_links_without_a_host_or_dots() {
    let page = |url: &str| ToGuest::OpenPage {
        url: url.to_owned(),
    };
    for url in [
        "file:///Users/me/site/index.html",
        "file:///Users/me/%E5%A0%B1%E5%91%8A%20100%25%23.html",
        "file:///mnt/cm-host/c/site/a.htm",
        "file:///Users/me/..hidden/a...html",
    ] {
        assert!(page(url).validate().is_ok(), "{url}");
        assert!(is_file_link(url) && !is_web_link(url), "{url}");
    }
    for url in [
        "file:",
        "file://",
        "file:///",
        "file:/Users/me/a.html",
        "file://server/share/a.html",
        "file://localhost/Users/me/a.html",
        "file://me@/Users/me/a.html",
        "file:////server/share/a.html",
        "file:///Users/me/../other/a.html",
        "file:///Users/me/%2e%2E/other/a.html",
        "file:///Users/me/.%2e/other/a.html",
        "file:///Users/me/./a.html",
        "file:///Users/me//a.html",
        "file:///Users/me/",
        "file:///Users/me%2Fa.html",
        "file:///Users/me/a%00.html",
        "file:///Users/me/a%0A.html",
        "file:///Users/me/a%.html",
        "file:///Users/me/a%2",
        "file:///Users/me/a%+1.html",
        "file:///Users/me/%FF.html",
        "file:///Users/me/a.html?x",
        "file:///Users/me/a.html#x",
        "file:///Users/me\\a.html",
        "file:///Users/me/a b.html",
        " file:///Users/me/a.html",
        "FILE:///Users/me/a.html",
        "view-source:file:///Users/me/a.html",
    ] {
        assert!(page(url).validate().is_err(), "{url:?}");
    }
    let long = format!("file:///{}", "a".repeat(crate::MAX_URL_BYTES));
    assert!(page(&long).validate().is_err());
}

#[test]
fn only_offers_and_chunks_carry_a_payload_from_the_host() {
    let offer = ToGuest::ClipboardOffer {
        items: vec![ClipboardItem {
            mime: "image/png".into(),
            len: 4,
        }],
        files: vec![],
    };
    assert!(offer.validate_payload(4).is_ok());
    assert!(offer.validate_payload(3).is_err());
    let chunk = ToGuest::FileChunk { transfer: 1 };
    assert!(chunk.validate_payload(1).is_ok());
    assert!(chunk.validate_payload(0).is_err());
    assert!(chunk.validate_payload(crate::MAX_FILE_CHUNK + 1).is_err());
    assert!(ToGuest::Activate.validate_payload(1).is_err());
}

#[test]
fn sent_files_have_plain_names_and_shared_files_clean_paths() {
    let begin = |name: &str| ToGuest::FileBegin {
        transfer: 1,
        name: name.to_owned(),
        size: 10,
    };
    assert!(begin("a.png").validate().is_ok());
    assert!(begin("../a.png").validate().is_err());
    let drop = |path: &str| ToGuest::DragDrop {
        id: 1,
        x: 1.0,
        y: 1.0,
        files: vec![FileRef::Shared {
            path: path.to_owned(),
        }],
    };
    assert!(drop("/Users/me/a.png").validate().is_ok());
    assert!(drop("/Users/me/../../etc").validate().is_err());
}

#[test]
fn a_copied_image_must_be_a_png_payload() {
    let image = ToHost::ClipboardImage {
        mime: "image/png".into(),
    };
    assert!(image.validate(10).is_ok());
    assert!(image.validate(0).is_err());
    let other = ToHost::ClipboardImage {
        mime: "image/svg+xml".into(),
    };
    assert!(other.validate(10).is_err());
}

#[test]
fn the_app_icon_is_one_png_payload_of_bounded_size() {
    let icon = ToHost::AppIcon {
        mime: "image/png".into(),
    };
    assert!(icon.validate(73_230).is_ok());
    assert!(icon.validate(crate::MAX_APP_ICON_BYTES).is_ok());
    assert!(icon.validate(0).is_err());
    assert!(icon.validate(crate::MAX_APP_ICON_BYTES + 1).is_err());
    let svg = ToHost::AppIcon {
        mime: "image/svg+xml".into(),
    };
    assert!(svg.validate(10).is_err());
    let decoded: ToHost =
        serde_json::from_str(r#"{"type":"app_icon","mime":"image/png"}"#).unwrap();
    assert_eq!(decoded, icon);
}

#[test]
fn rejects_a_scale_of_zero() {
    let hello = ToGuest::Hello {
        version: crate::VERSION,
        scale: 0,
        output_width: 1440,
        output_height: 900,
        dark: false,
        frames_in_flight: 1,
        scale_120: None,
        work_area: None,
        sound: false,
    };
    assert!(hello.validate().is_err());
}

#[test]
fn the_appearance_rides_in_hello_and_in_its_own_message() {
    let hello: ToGuest = serde_json::from_str(
        r#"{"type":"hello","version":3,"scale":2,"output_width":1440,"output_height":900,"dark":true}"#,
    )
    .unwrap();
    assert!(matches!(hello, ToGuest::Hello { dark: true, .. }));
    let switched = ToGuest::Appearance { dark: false };
    assert_eq!(
        serde_json::to_string(&switched).unwrap(),
        r#"{"type":"appearance","dark":false}"#
    );
    assert!(switched.validate().is_ok() && switched.validate_payload(0).is_ok());
}

#[test]
fn a_path_to_open_must_be_absolute_and_clean() {
    let open = |path: &str| ToHost::OpenPath {
        path: path.to_owned(),
        reveal: false,
    };
    assert!(open("/Users/me/專案/a.pdf").validate(0).is_ok());
    assert!(open("/Users/me/../../etc/passwd").validate(0).is_err());
    assert!(open("a.pdf").validate(0).is_err());
}

#[test]
fn a_hello_without_frames_in_flight_means_one_and_any_offer_is_taken() {
    let old: ToGuest = serde_json::from_value(json!({
        "type": "hello", "version": VERSION, "scale": 2,
        "output_width": 1440, "output_height": 900, "dark": false
    }))
    .unwrap();
    assert!(matches!(
        old,
        ToGuest::Hello {
            frames_in_flight: 1,
            ..
        }
    ));
    assert!(old.validate().is_ok());
    let hello = |frames_in_flight| ToGuest::Hello {
        version: VERSION,
        scale: 2,
        output_width: 1440,
        output_height: 900,
        dark: false,
        frames_in_flight,
        scale_120: None,
        work_area: None,
        sound: false,
    };
    // Any offer is fine: Linux clamps it to what it can do.
    for offer in [
        0,
        1,
        MAX_FRAMES_IN_FLIGHT,
        MAX_FRAMES_IN_FLIGHT + 1,
        u32::MAX,
    ] {
        assert!(hello(offer).validate().is_ok(), "{offer}");
    }
    // A display program from before reads it as it always did.
    let value = serde_json::to_value(hello(2)).unwrap();
    assert_eq!(value["frames_in_flight"], 2);
}

/// `hello`, `output`, `pointer_motion` and `key` as display programs from before trails, work
/// areas and the times of keys read them.
#[derive(Debug, PartialEq, serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Before {
    Hello {
        output_width: u32,
        output_height: u32,
    },
    Output {
        width: u32,
        height: u32,
    },
    PointerMotion {
        id: u32,
        x: f64,
        y: f64,
    },
    Key {
        code: u32,
        pressed: bool,
    },
}

fn moved(time: Option<f64>, trail: Vec<PointerPoint>) -> ToGuest {
    ToGuest::PointerMotion {
        id: 4,
        x: 30.5,
        y: 8.0,
        time,
        trail,
    }
}

fn point(x: f64, time: f64) -> PointerPoint {
    PointerPoint { x, y: 8.0, time }
}

#[test]
fn a_pointers_trail_is_new_to_neither_side() {
    let message = moved(
        Some(1016.0),
        vec![point(10.0, 1004.0), point(20.25, 1008.0)],
    );
    let text = serde_json::to_string(&message).unwrap();
    assert_eq!(
        text,
        r#"{"type":"pointer_motion","id":4,"x":30.5,"y":8.0,"time":1016.0,"trail":[{"x":10.0,"y":8.0,"time":1004.0},{"x":20.25,"y":8.0,"time":1008.0}]}"#
    );
    assert!(message.validate().is_ok());
    assert_eq!(serde_json::from_str::<ToGuest>(&text).unwrap(), message);
    // A display program from before goes to the last point, as it always did.
    assert_eq!(
        serde_json::from_str::<Before>(&text).unwrap(),
        Before::PointerMotion {
            id: 4,
            x: 30.5,
            y: 8.0
        }
    );
    // An app from before sends that point alone.
    let old = r#"{"type":"pointer_motion","id":4,"x":30.5,"y":8.0}"#;
    assert_eq!(
        serde_json::from_str::<ToGuest>(old).unwrap(),
        moved(None, Vec::new())
    );
    assert_eq!(
        serde_json::to_string(&moved(None, Vec::new())).unwrap(),
        old
    );
}

#[test]
fn a_pointers_trail_is_short_finite_and_timed() {
    let trail = |points: usize| vec![point(1.0, 2.0); points];
    assert!(
        moved(Some(3.0), trail(crate::MAX_POINTER_TRAIL))
            .validate()
            .is_ok()
    );
    assert!(
        moved(Some(3.0), trail(crate::MAX_POINTER_TRAIL + 1))
            .validate()
            .is_err()
    );
    assert!(moved(None, trail(1)).validate().is_err(), "no time");
    assert!(moved(Some(f64::NAN), Vec::new()).validate().is_err());
    assert!(
        moved(Some(3.0), vec![point(f64::INFINITY, 2.0)])
            .validate()
            .is_err()
    );
    assert!(
        moved(Some(3.0), vec![point(1.0, f64::NAN)])
            .validate()
            .is_err()
    );
}

#[test]
fn the_time_of_a_key_is_new_to_neither_side() {
    let key = |time| ToGuest::Key {
        code: 30,
        pressed: true,
        time,
    };
    let text = serde_json::to_string(&key(Some(1016.5))).unwrap();
    assert_eq!(
        text,
        r#"{"type":"key","code":30,"pressed":true,"time":1016.5}"#
    );
    assert_eq!(
        serde_json::from_str::<ToGuest>(&text).unwrap(),
        key(Some(1016.5))
    );
    let before = Before::Key {
        code: 30,
        pressed: true,
    };
    assert_eq!(serde_json::from_str::<Before>(&text).unwrap(), before);
    let old = r#"{"type":"key","code":30,"pressed":true}"#;
    assert_eq!(serde_json::from_str::<ToGuest>(old).unwrap(), key(None));
    assert_eq!(serde_json::to_string(&key(None)).unwrap(), old);

    let preedit = |time| ToGuest::Preedit {
        text: "ni".to_owned(),
        cursor_begin: 2,
        cursor_end: 2,
        time,
    };
    let commit = |time| ToGuest::Commit {
        text: "你".to_owned(),
        time,
    };
    let kinds: [fn(Option<f64>) -> ToGuest; 3] = [key, preedit, commit];
    for typed in kinds {
        assert!(typed(None).validate().is_ok() && typed(Some(0.0)).validate().is_ok());
        assert!(typed(Some(f64::NAN)).validate().is_err());
        assert!(typed(Some(f64::INFINITY)).validate().is_err());
        let text = serde_json::to_string(&typed(Some(2.0))).unwrap();
        assert_eq!(
            serde_json::from_str::<ToGuest>(&text).unwrap(),
            typed(Some(2.0))
        );
    }
}

#[test]
fn the_work_area_rides_beside_the_whole_screen() {
    let work_area = Some(WorkArea {
        width: 1440,
        height: 794,
    });
    let hello = ToGuest::Hello {
        version: VERSION,
        scale: 2,
        output_width: 1440,
        output_height: 900,
        dark: false,
        frames_in_flight: 2,
        scale_120: None,
        work_area,
        sound: false,
    };
    let output = ToGuest::Output {
        scale: 2,
        width: 1440,
        height: 900,
        scale_120: None,
        work_area,
    };
    for message in [&hello, &output] {
        let value = serde_json::to_value(message).unwrap();
        assert_eq!(value["work_area"], json!({"width": 1440, "height": 794}));
        assert_eq!(&serde_json::from_value::<ToGuest>(value).unwrap(), message);
    }
    // A display program from before hears of the whole screen alone.
    assert_eq!(
        serde_json::from_value::<Before>(serde_json::to_value(&hello).unwrap()).unwrap(),
        Before::Hello {
            output_width: 1440,
            output_height: 900
        }
    );
    // An app from before sends no work area.
    let old = json!({"type": "output", "scale": 2, "width": 1440, "height": 860});
    assert!(matches!(
        serde_json::from_value::<ToGuest>(old).unwrap(),
        ToGuest::Output {
            work_area: None,
            ..
        }
    ));
}
