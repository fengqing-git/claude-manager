use pretty_assertions::assert_eq;

use super::*;

fn sources(text: &str) -> Sources {
    let mut sources = Sources::default();
    sources.read_text(text).unwrap();
    sources
}

#[test]
fn finds_the_number_behind_lists_options_and_wrappers() {
    let sources = sources(
        "
        pub struct Port(NonZeroU16);
        pub struct Proxy {
            pub port: Port,
            pub delays: Option<Vec<f64>>,
            pub uses: BTreeMap<String, Box<u32>>,
            pub checked_at: Option<jiff::Timestamp>,
            #[serde(default, rename = \"sort\", skip_serializing_if = \"Option::is_none\")]
            pub order: Option<i64>,
            pub name: String,
        }
        ",
    );
    for (field, scalar) in [
        ("port", Some(Scalar::U16)),
        ("delays", Some(Scalar::F64)),
        ("uses", Some(Scalar::U32)),
        ("checkedAt", Some(Scalar::Time)),
        ("sort", Some(Scalar::S64)),
        ("order", None),
        ("name", None),
        ("password", None),
    ] {
        assert_eq!(sources.field("Proxy", None, field), scalar, "{field}");
    }
    assert_eq!(sources.wrapped("Port", None), Some(Scalar::U16));
    assert_eq!(sources.wrapped("Proxy", None), None);
}

#[test]
fn looks_into_the_cases_of_an_enum() {
    let sources = sources(
        "
        pub enum Limit {
            /// As many as there are.
            None,
            Tasks(u8),
            Time { #[serde(rename = \"for\")] seconds: u64 },
        }
        ",
    );
    assert_eq!(sources.wrapped("Limit", Some("tasks")), Some(Scalar::U8));
    assert_eq!(
        sources.field("Limit", Some("time"), "for"),
        Some(Scalar::U64)
    );
    assert_eq!(sources.case_docs("Limit", "none"), "As many as there are.");
    assert_eq!(sources.case_docs("Limit", "tasks"), "");
}

#[test]
fn says_nothing_when_types_of_one_name_disagree() {
    let sources = sources(
        "
        mod old { pub struct Port { pub number: u32, pub at: u8 } }
        mod new { pub struct Port { pub number: u16, pub at: u8 } }
        struct Port { number: u64, at: u64 }
        ",
    );
    assert_eq!(sources.field("Port", None, "number"), None);
    assert_eq!(sources.field("Port", None, "at"), Some(Scalar::U8));
}

#[test]
fn works_out_the_constants_docs_name() {
    let sources = sources(
        "
        const KIB: usize = 1024;
        pub const MAX_BYTES: usize = 256 * KIB;
        pub const WAIT: Duration = Duration::from_secs(2 * (60));
        pub const SHORT: Duration = Duration::from_millis(5);
        pub const HOST: &str = \"localhost\";
        pub const LIMITS: [u8; 2] = [1, 2];
        mod a { const PAGE: u8 = 10; }
        mod b { const PAGE: u8 = 20; }
        ",
    );
    for (name, value) in [
        ("MAX_BYTES", Some(Constant::Number(262_144))),
        ("WAIT", Some(Constant::Seconds(120))),
        ("HOST", Some(Constant::Text("localhost".to_owned()))),
        ("SHORT", None),
        ("LIMITS", None),
        ("PAGE", None),
        ("UNKNOWN", None),
    ] {
        assert_eq!(sources.constant(name), value, "{name}");
    }
}
