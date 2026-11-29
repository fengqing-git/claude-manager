use super::{Result, protocol::ensure};
use crate::browser::location::BrowserLocation;
use serde_json::{Value, json};

pub(super) struct Region {
    pub(super) language: &'static str,
    pub(super) locale: &'static str,
    pub(super) timezone: &'static str,
    pub(super) offsets: [i32; 2],
    pub(super) date: &'static str,
    pub(super) number: &'static str,
    pub(super) coordinates: Option<(f64, f64)>,
}

pub(super) const REGIONS: [Region; 4] = [
    Region {
        language: "en-US",
        locale: "en_US.UTF-8",
        timezone: "America/New_York",
        offsets: [300, 240],
        date: "1/15/2026",
        number: "1,234,567.89",
        coordinates: Some((40.7128, -74.0060)),
    },
    Region {
        language: "zh-TW",
        locale: "zh_TW.UTF-8",
        timezone: "Asia/Taipei",
        offsets: [-480, -480],
        date: "2026/1/15",
        number: "1,234,567.89",
        coordinates: Some((25.0330, 121.5654)),
    },
    Region {
        language: "de-DE",
        locale: "de_DE.UTF-8",
        timezone: "Europe/Berlin",
        offsets: [-60, -120],
        date: "15.1.2026",
        number: "1.234.567,89",
        coordinates: None,
    },
    Region {
        language: "es-419",
        locale: "es_419.UTF-8",
        timezone: "America/Mexico_City",
        offsets: [360, 360],
        date: "15/1/2026",
        number: "1,234,567.89",
        coordinates: None,
    },
];

pub(super) fn validate_sample(region: &Region, value: &Value) -> Result<()> {
    ensure(
        value["canvasFingerprint"].as_str().is_some_and(|hash| {
            hash.len() == 8
                && hash
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        }),
        "missing or invalid Canvas fingerprint",
    )?;
    let languages = value["languages"]
        .as_array()
        .ok_or("missing navigator.languages")?;
    let base = region
        .language
        .split('-')
        .next()
        .ok_or("invalid expected language")?;
    ensure(
        (languages == &vec![json!(region.language)]
            || languages == &vec![json!(region.language), json!(base)])
            && value["language"] == region.language
            && value["locale"] == region.language
            && value["numberLocale"] == region.language
            && value["timezone"] == region.timezone
            && value["winterOffset"] == region.offsets[0]
            && value["summerOffset"] == region.offsets[1]
            && value["date"] == region.date
            && value["number"] == region.number
            && value["secure"] == true,
        "browser regional values differ from the account",
    )
}

pub(super) fn validate_echo(region: &Region, value: &Value, url: &str) -> Result<()> {
    let header = value["header"]
        .as_str()
        .or_else(|| {
            value["header"]
                .as_array()
                .filter(|rows| rows.len() == 1)
                .and_then(|rows| rows[0].as_str())
        })
        .ok_or("echo did not return exactly one Accept-Language header")?;
    let base = region
        .language
        .split('-')
        .next()
        .ok_or("invalid expected language")?;
    ensure(
        value["status"] == 200
            && value["url"] == url
            && header.len() <= 256
            && (header == region.language || header == format!("{},{base};q=0.9", region.language)),
        "real HTTPS echo returned an unexpected Accept-Language header",
    )
}

pub(super) fn validate_location(location: Option<&BrowserLocation>, value: &Value) -> Result<()> {
    ensure(
        value["permission"] == "granted",
        "geolocation grant did not reach the website",
    )?;
    if let Some(location) = location {
        let matches = |key: &str, expected: f64| {
            value[key]
                .as_f64()
                .is_some_and(|actual| actual.is_finite() && (actual - expected).abs() < 0.000001)
        };
        ensure(
            value["ok"] == true
                && matches("latitude", location.latitude)
                && matches("longitude", location.longitude)
                && matches("accuracy", location.accuracy),
            "website location differs from the supplied coarse proxy point",
        )
    } else {
        ensure(
            value["ok"] == false && value["code"] == 2,
            "missing proxy location must return PositionUnavailable",
        )
    }
}

#[test]
fn regional_validator_rejects_host_values_and_worker_drift() {
    for region in &REGIONS {
        let mut sample = json!({"language":region.language,"languages":[region.language],"locale":region.language,
            "numberLocale":region.language,"timezone":region.timezone,"winterOffset":region.offsets[0],
            "summerOffset":region.offsets[1],"date":region.date,"number":region.number,"secure":true,
            "canvasFingerprint":"12ab34cd"});
        validate_sample(region, &sample).unwrap();
        sample["timezone"] = json!("UTC");
        assert!(validate_sample(region, &sample).is_err());
        sample["timezone"] = json!(region.timezone);
        sample["languages"] = json!([region.language, "fr-FR"]);
        assert!(validate_sample(region, &sample).is_err());
        sample["languages"] = json!([region.language]);
        for invalid in [
            Value::Null,
            json!(12),
            json!(["12ab34cd"]),
            json!("12AB34CD"),
            json!("1234567"),
            json!("zzzzzzzz"),
        ] {
            sample["canvasFingerprint"] = invalid;
            assert!(validate_sample(region, &sample).is_err());
        }
        sample.as_object_mut().unwrap().remove("canvasFingerprint");
        assert!(validate_sample(region, &sample).is_err());
    }
}

#[test]
fn echo_validator_requires_the_server_header_and_fixed_https_endpoint() {
    let region = &REGIONS[1];
    let url = "https://httpbingo.org/headers";
    for header in [json!("zh-TW"), json!(["zh-TW,zh;q=0.9"])] {
        validate_echo(
            region,
            &json!({"status":200,"url":url,"header":header}),
            url,
        )
        .unwrap();
    }
    for header in [
        Value::Null,
        json!("en-US"),
        json!(["zh-TW", "en-US"]),
        json!("zh-TW,fr;q=0.9"),
    ] {
        assert!(
            validate_echo(
                region,
                &json!({"status":200,"url":url,"header":header}),
                url
            )
            .is_err()
        );
    }
    assert!(
        validate_echo(
            region,
            &json!({"status":200,"url":"http://httpbingo.org/headers","header":"zh-TW"}),
            url
        )
        .is_err()
    );
}

#[test]
fn geolocation_validator_distinguishes_missing_location_and_permission_denial() {
    validate_location(None, &json!({"permission":"granted","ok":false,"code":2})).unwrap();
    assert!(validate_location(None, &json!({"permission":"denied","ok":false,"code":1})).is_err());
    validate_location(
        Some(&BrowserLocation::new(40.7128, -74.0060, 100000.0).unwrap()),
        &json!({"permission":"granted","ok":true,
        "latitude":40.7128,"longitude":-74.0060,"accuracy":100000.0}),
    )
    .unwrap();
    assert!(
        validate_location(
            Some(&BrowserLocation::new(40.7128, -74.0060, 100000.0).unwrap()),
            &json!({"permission":"granted","ok":true,
        "latitude":25.0330,"longitude":121.5654,"accuracy":100000.0})
        )
        .is_err()
    );
}
