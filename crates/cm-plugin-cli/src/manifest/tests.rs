use std::fs;
use std::path::{Path, PathBuf};

use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::*;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/manifest")
}

fn codes(problems: &[Problem]) -> Vec<(String, String)> {
    problems
        .iter()
        .map(|problem| (problem.code.as_str().to_owned(), problem.path.clone()))
        .collect()
}

fn problems_of(value: &Value) -> Vec<(String, String)> {
    let bytes = serde_json::to_vec(value).expect("json");
    codes(&parse(&bytes).expect_err("problems"))
}

/// The manifest every case below changes one thing of.
fn sample() -> Value {
    json!({
        "schema": 1,
        "name": "Sample",
        "slug": "sample-plugin",
        "version": "1.0.0",
        "kind": "app",
        "language": "rust",
        "api": "1",
        "summary": {"zh-TW": "範例", "zh-CN": "范例", "en": "A sample", "ja": "サンプル"},
        "icon": "assets/icon.png",
        "categories": ["productivity"],
        "build": {"rust": {"package": "sample-plugin"}},
        "minApp": "0.1.70"
    })
}

fn with(changes: &[(&str, Value)]) -> Value {
    let mut value = sample();
    for (pointer, new) in changes {
        let (parent, key) = pointer.rsplit_once('/').expect("pointer");
        let target = if parent.is_empty() {
            &mut value
        } else {
            value.pointer_mut(parent).expect("parent")
        };
        match (target, new) {
            (Value::Object(map), Value::Null) => {
                map.remove(key);
            }
            (Value::Object(map), new) => {
                map.insert(key.to_owned(), new.clone());
            }
            (Value::Array(list), new) => {
                list[key.parse::<usize>().expect("index")] = new.clone();
            }
            _ => panic!("{pointer}"),
        }
    }
    value
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected
        .iter()
        .map(|(code, path)| ((*code).to_owned(), (*path).to_owned()))
        .collect()
}

#[test]
fn the_contract_fixtures_give_the_same_codes_and_paths() {
    let root = fixtures();
    let expected: Value =
        serde_json::from_slice(&fs::read(root.join("expected.json")).expect("expected.json"))
            .expect("json");
    let valid = expected["valid"].as_array().expect("valid");
    assert!(valid.len() >= 3);
    for name in valid {
        let name = name.as_str().expect("name");
        let bytes = fs::read(root.join(name)).expect(name);
        if let Err(problems) = parse(&bytes) {
            panic!("{name}: {:?}", codes(&problems));
        }
    }
    let invalid = expected["invalid"].as_object().expect("invalid");
    assert!(invalid.len() >= 26);
    for (name, case) in invalid {
        let bytes = fs::read(root.join(name)).expect(name);
        let want: Vec<(String, String)> = case["problems"]
            .as_array()
            .expect("problems")
            .iter()
            .map(|problem| {
                (
                    problem["code"].as_str().expect("code").to_owned(),
                    problem["path"].as_str().expect("path").to_owned(),
                )
            })
            .collect();
        let found = parse(&bytes).map_or_else(|problems| codes(&problems), |_| Vec::new());
        assert_eq!(found, want, "{name}");
    }
    // Every fixture on disk is named in expected.json.
    for folder in ["valid", "invalid"] {
        for entry in fs::read_dir(root.join(folder)).expect(folder) {
            let name = format!(
                "{folder}/{}",
                entry.expect("entry").file_name().to_string_lossy()
            );
            assert!(
                valid.iter().any(|v| v == &Value::String(name.clone()))
                    || invalid.contains_key(&name),
                "{name} is not in expected.json"
            );
        }
    }
}

#[test]
fn the_sample_passes_and_reads_back() {
    let bytes = serde_json::to_vec(&sample()).expect("json");
    let manifest = parse(&bytes).expect("valid");
    assert_eq!(manifest.slug, "sample-plugin");
    assert_eq!(manifest.version.to_string(), "1.0.0");
    assert_eq!(manifest.kind, Kind::App);
    assert!(!manifest.native);
    assert_eq!(
        manifest.files(),
        vec![("/icon".to_owned(), "assets/icon.png")]
    );
}

#[test]
fn whole_document_problems() {
    assert_eq!(
        codes(&parse(&vec![b' '; MAX_BYTES + 1]).expect_err("large")),
        pairs(&[("too_large", "")])
    );
    assert_eq!(problems_of(&json!([1])), pairs(&[("wrong_type", "")]));
    assert_eq!(problems_of(&json!("x")), pairs(&[("wrong_type", "")]));
    // Unknown fields are reported once, at their object, and checking goes on.
    assert_eq!(
        problems_of(&with(&[
            ("/homepage", json!("x")),
            ("/x", json!(1)),
            ("/slug", json!("A"))
        ])),
        pairs(&[("unknown_field", ""), ("invalid_slug", "/slug")])
    );
}

#[test]
fn another_schema_is_not_checked_further() {
    assert_eq!(
        problems_of(&with(&[("/schema", json!(2)), ("/slug", json!("A"))])),
        pairs(&[("unsupported_schema", "/schema")])
    );
    assert_eq!(
        problems_of(&with(&[("/schema", json!(1.0)), ("/slug", json!("A"))])),
        pairs(&[("unsupported_schema", "/schema")])
    );
    assert_eq!(
        problems_of(&with(&[("/schema", json!("1")), ("/slug", json!("A"))])),
        pairs(&[("wrong_type", "/schema"), ("invalid_slug", "/slug")])
    );
    assert_eq!(
        problems_of(&with(&[("/schema", Value::Null)])),
        pairs(&[("missing", "/schema")])
    );
}

#[test]
fn every_problem_in_schema_order() {
    let value = with(&[
        ("/name", json!("  ")),
        ("/version", json!("1.0")),
        ("/kind", json!("tool")),
        ("/native", json!("no")),
        ("/language", json!("go")),
        ("/api", json!(1)),
        ("/summary", json!({"en": "x", "fr": "y"})),
        ("/icon", json!("assets/icon.gif")),
        ("/categories", json!([])),
        ("/minApp", json!("x")),
    ]);
    assert_eq!(
        problems_of(&value),
        pairs(&[
            ("empty", "/name"),
            ("invalid_version", "/version"),
            ("invalid_kind", "/kind"),
            ("wrong_type", "/native"),
            ("invalid_language", "/language"),
            ("wrong_type", "/api"),
            ("unknown_locale", "/summary"),
            ("missing", "/summary/zh-TW"),
            ("missing", "/summary/zh-CN"),
            ("missing", "/summary/ja"),
            ("wrong_file_type", "/icon"),
            ("empty", "/categories"),
            ("invalid_version", "/minApp"),
        ])
    );
}

#[test]
fn texts() {
    assert_eq!(
        problems_of(&with(&[("/name", json!("a".repeat(41)))])),
        pairs(&[("too_long", "/name")])
    );
    // Characters are counted, not bytes.
    assert!(
        parse(&serde_json::to_vec(&with(&[("/name", json!("字".repeat(40)))])).expect("json"))
            .is_ok()
    );
    for hidden in [
        "a\u{200B}b",
        "a\u{2066}b",
        "a\nb",
        "a\tb",
        "\u{FEFF}ab",
        "a\u{7}",
    ] {
        assert_eq!(
            problems_of(&with(&[("/summary/en", json!(hidden))])),
            pairs(&[("invalid_characters", "/summary/en")]),
            "{hidden:?}"
        );
    }
    // An empty text is empty before it is anything else.
    assert_eq!(
        problems_of(&with(&[("/summary/en", json!(" \u{3000} "))])),
        pairs(&[("empty", "/summary/en")])
    );
    let bytes = serde_json::to_vec(&with(&[("/name", json!("ab\u{202E}c"))])).expect("json");
    let problems = parse(&bytes).expect_err("problems");
    assert_eq!(
        problems[0].detail,
        Some(Detail::Character {
            character: '\u{202E}',
            line: 1,
            column: 3
        })
    );
}

#[test]
fn names() {
    let names = json!({"zh-TW": "範例插件", "ja": "サンプル"});
    let bytes = serde_json::to_vec(&with(&[("/names", names)])).expect("json");
    let manifest = parse(&bytes).expect("valid");
    assert_eq!(manifest.name, "Sample");
    assert_eq!(
        manifest.names.iter().collect::<Vec<_>>(),
        [
            (&"ja".to_owned(), &"サンプル".to_owned()),
            (&"zh-TW".to_owned(), &"範例插件".to_owned())
        ]
    );
    let bytes = serde_json::to_vec(&sample()).expect("json");
    assert!(parse(&bytes).expect("valid").names.is_empty());
    // Each name follows the rules of `name`; at least one, only in the four languages.
    for (names, problems) in [
        (json!({}), pairs(&[("empty", "/names")])),
        (
            json!({"fr": "Exemple"}),
            pairs(&[("unknown_locale", "/names")]),
        ),
        (
            json!({"en": "a".repeat(41)}),
            pairs(&[("too_long", "/names/en")]),
        ),
        (
            json!({"en": "ab\u{202E}c"}),
            pairs(&[("invalid_characters", "/names/en")]),
        ),
        (
            json!({"ja": "a\u{200B}b"}),
            pairs(&[("invalid_characters", "/names/ja")]),
        ),
        (json!({"zh-CN": " "}), pairs(&[("empty", "/names/zh-CN")])),
        (json!(["Sample"]), pairs(&[("wrong_type", "/names")])),
    ] {
        assert_eq!(
            problems_of(&with(&[("/names", names.clone())])),
            problems,
            "{names}"
        );
    }
    assert!(
        parse(
            &serde_json::to_vec(&with(&[("/names", json!({"zh-CN": "字".repeat(40)}))]))
                .expect("json")
        )
        .is_ok()
    );
}

#[test]
fn files() {
    for (path, code) in [
        ("assets/../icon.png", "invalid_path"),
        ("assets/con.png", "invalid_path"),
        ("assets//icon.png", "invalid_path"),
        ("/assets/icon.png", "invalid_path"),
        ("icon.png", "wrong_folder"),
        ("assets/icon.jpg", "wrong_file_type"),
        ("assets/icon", "wrong_file_type"),
    ] {
        assert_eq!(
            problems_of(&with(&[("/icon", json!(path))])),
            pairs(&[(code, "/icon")]),
            "{path}"
        );
    }
    assert!(
        parse(&serde_json::to_vec(&with(&[("/icon", json!("assets/Icon.SVG"))])).expect("json"))
            .is_ok()
    );
    assert_eq!(
        problems_of(&with(&[(
            "/screenshots",
            json!([
                "assets/1.png",
                "assets/2.webp",
                "assets/1.png",
                "shots/3.png"
            ])
        )])),
        pairs(&[
            ("duplicate", "/screenshots/2"),
            ("wrong_folder", "/screenshots/3")
        ])
    );
    let eleven: Vec<String> = (0..11).map(|i| format!("assets/{i}.png")).collect();
    assert_eq!(
        problems_of(&with(&[("/screenshots", json!(eleven))])),
        pairs(&[("too_many", "/screenshots")])
    );
    assert_eq!(
        problems_of(&with(&[("/description", json!({}))])),
        pairs(&[("empty", "/description")])
    );
    assert_eq!(
        problems_of(&with(&[("/description", json!({"en": "docs/en.txt"}))])),
        pairs(&[("wrong_file_type", "/description/en")])
    );
}

#[test]
fn lists_and_choices() {
    assert_eq!(
        problems_of(&with(&[(
            "/categories",
            json!(["chat", "chat", "games", "data"])
        )])),
        pairs(&[("too_many", "/categories")])
    );
    assert_eq!(
        problems_of(&with(&[("/categories", json!(["chat", "chat", 3]))])),
        pairs(&[
            ("duplicate", "/categories/1"),
            ("wrong_type", "/categories/2")
        ])
    );
    assert_eq!(
        problems_of(&with(&[(
            "/permissions",
            json!([{"scope": "network"}, {"scope": "ui", "x": 1}])
        )])),
        pairs(&[
            ("unknown_field", "/permissions/1"),
            ("network_without_domains", "/permissions/0/scope")
        ])
    );
    // network_without_domains needs a valid list of permissions.
    assert_eq!(
        problems_of(&with(&[(
            "/permissions",
            json!([{"scope": "storage"}, {"scope": "network"}])
        )])),
        pairs(&[("network_without_domains", "/permissions/1/scope")])
    );
    assert_eq!(
        problems_of(&with(&[(
            "/permissions",
            json!([{"scope": "network"}, {"scope": "files"}])
        )])),
        pairs(&[("unknown_scope", "/permissions/1/scope")])
    );
    assert_eq!(
        problems_of(&with(&[(
            "/permissions",
            json!([{"scope": "chat.read", "why": {}}, {"why": {"en": "x"}}])
        )])),
        pairs(&[
            ("empty", "/permissions/0/why"),
            ("missing", "/permissions/1/scope")
        ])
    );
}

#[test]
fn official_scopes_are_only_for_native_plugins() {
    assert!(SCOPES.ends_with(&OFFICIAL_SCOPES));
    let listed = json!([
        {"scope": "notify"},
        {"scope": "sessions.host"},
        {"scope": "windows.linked"},
        {"scope": "ui.floating"},
        {"scope": "backend.token"}
    ]);
    let refused = pairs(&[
        ("scope_not_allowed", "/permissions/1/scope"),
        ("scope_not_allowed", "/permissions/2/scope"),
        ("scope_not_allowed", "/permissions/3/scope"),
        ("scope_not_allowed", "/permissions/4/scope"),
    ]);
    assert_eq!(
        problems_of(&with(&[("/permissions", listed.clone())])),
        refused
    );
    assert_eq!(
        problems_of(&with(&[
            ("/permissions", listed.clone()),
            ("/native", json!(false))
        ])),
        refused
    );
    let native = with(&[("/permissions", listed.clone()), ("/native", json!(true))]);
    let manifest = parse(&serde_json::to_vec(&native).expect("json")).expect("valid");
    assert_eq!(manifest.permissions.len(), 5);
    // Whether the plugin is native is not known here, so only that is wrong.
    assert_eq!(
        problems_of(&with(&[
            ("/permissions", listed),
            ("/native", json!("yes"))
        ])),
        pairs(&[("wrong_type", "/native")])
    );
    // A name that is only close to one of them is as unknown as any other.
    let misspelled = json!([{"scope": "backend.token"}, {"scope": "session.host"}]);
    assert_eq!(
        problems_of(&with(&[
            ("/permissions", misspelled),
            ("/native", json!(true))
        ])),
        pairs(&[("unknown_scope", "/permissions/1/scope")])
    );
}

#[test]
fn official_scopes_need_an_app_that_explains_them() {
    let native = |scopes: &Value, min_app: &str| {
        let manifest = with(&[
            ("/permissions", scopes.clone()),
            ("/native", json!(true)),
            ("/minApp", json!(min_app)),
        ]);
        let bytes = serde_json::to_vec(&manifest).expect("json");
        parse(&bytes).map_or_else(|problems| codes(&problems), |_| Vec::new())
    };
    let too_low = pairs(&[("min_app_too_low", "/minApp")]);
    for scope in OFFICIAL_SCOPES {
        let one = json!([{"scope": "notify"}, {"scope": scope}]);
        assert_eq!(native(&one, "0.1.60"), too_low, "{scope}");
        assert_eq!(native(&one, "0.1.61"), pairs(&[]), "{scope}");
        assert_eq!(native(&one, "0.2.0"), pairs(&[]), "{scope}");
    }
    // Once, however many there are.
    let two = json!([{"scope": "ui.floating"}, {"scope": "windows.linked"}]);
    assert_eq!(native(&two, "0.0.999"), too_low);
    // Without them any app will do, and what else is wrong is said alone.
    assert_eq!(native(&json!([{"scope": "notify"}]), "0.1.0"), pairs(&[]));
    assert_eq!(
        native(&two, "0.1"),
        pairs(&[("invalid_version", "/minApp")])
    );
    assert_eq!(
        problems_of(&with(&[
            ("/permissions", two),
            ("/minApp", json!("0.1.60"))
        ])),
        pairs(&[
            ("scope_not_allowed", "/permissions/0/scope"),
            ("scope_not_allowed", "/permissions/1/scope")
        ])
    );
}

#[test]
fn network_and_pages() {
    assert_eq!(
        problems_of(&with(&[(
            "/network",
            json!({"domains": [{"host": "a.com"}, {"host": "a.com"}, {"host": "localhost"}]})
        )])),
        pairs(&[
            ("duplicate", "/network/domains/1/host"),
            ("invalid_host", "/network/domains/2/host")
        ])
    );
    assert_eq!(
        problems_of(&with(&[("/network", json!({"domains": []}))])),
        pairs(&[("empty", "/network/domains")])
    );
    assert_eq!(
        problems_of(&with(&[("/network", json!({}))])),
        pairs(&[("missing", "/network/domains")])
    );
    let page = json!({"id": "main", "where": "sidebar", "entry": "ui/index.html", "title": {"en": "Main"}});
    assert!(
        parse(&serde_json::to_vec(&with(&[("/ui", json!({"placements": [page]}))])).expect("json"))
            .is_ok()
    );
    assert_eq!(
        problems_of(&with(&[(
            "/ui",
            json!({"placements": [
                page,
                {"id": "main", "where": "sidebar", "entry": "pages/a.html", "title": {"en": "B"}},
                {"id": "Bad", "where": "statusBar", "entry": "ui/a.htm", "title": {"en": "a".repeat(33)}}
            ]})
        )])),
        pairs(&[
            ("duplicate", "/ui/placements/1/id"),
            ("wrong_folder", "/ui/placements/1/entry"),
            ("invalid_id", "/ui/placements/2/id"),
            ("unknown_placement", "/ui/placements/2/where"),
            ("wrong_file_type", "/ui/placements/2/entry"),
            ("too_long", "/ui/placements/2/title/en"),
        ])
    );
}

/// The `ui` of a plugin with one page, in `place`, that floats as `floating` says.
fn floating_page(place: &str, floating: Value) -> Value {
    json!({"placements": [{
        "id": "storm", "where": place, "entry": "ui/storm.html", "title": {"en": "Storm"},
        "floating": floating,
    }]})
}

#[test]
fn floating_windows() {
    for (floating, width, height, corner) in [
        (json!({"width": 380, "height": 196}), 380, 196, "auto"),
        (
            json!({"width": 240, "height": 80, "corner": "topLeft"}),
            240,
            80,
            "topLeft",
        ),
        (
            json!({"width": 640, "height": 480, "corner": "bottomRight"}),
            640,
            480,
            "bottomRight",
        ),
    ] {
        let json = with(&[("/ui", floating_page("window", floating))]);
        let manifest = parse(&serde_json::to_vec(&json).expect("json")).expect("a manifest");
        assert_eq!(
            manifest.placements[0].floating,
            Some(Floating {
                width,
                height,
                corner
            })
        );
    }
}

#[test]
fn only_a_window_floats() {
    let good = json!({"width": 380, "height": 196});
    // Elsewhere nobody looks at what the field holds.
    for floating in [good.clone(), json!(7)] {
        for place in PLACEMENTS.iter().filter(|place| **place != "window") {
            assert_eq!(
                problems_of(&with(&[("/ui", floating_page(place, floating.clone()))])),
                pairs(&[("unknown_field", "/ui/placements/0")]),
                "{place}"
            );
        }
    }
    // A place that does not exist is all that is wrong then.
    assert_eq!(
        problems_of(&with(&[("/ui", floating_page("statusBar", good))])),
        pairs(&[("unknown_placement", "/ui/placements/0/where")])
    );
}

#[test]
fn a_floating_window_has_a_size_and_a_corner() {
    let size: &[(&str, &str)] = &[("wrong_type", "/width"), ("wrong_type", "/height")];
    let cases: [(Value, &[(&str, &str)]); 8] = [
        (json!({"width": 239, "height": 481}), size),
        (json!({"width": 641, "height": 79}), size),
        (json!({"width": "380", "height": 196.5}), size),
        (json!({"width": -380, "height": 65732}), size),
        (
            json!({"width": 380, "height": 196, "corner": 1}),
            &[("wrong_type", "/corner")],
        ),
        (
            json!({"corner": "center", "top": 0}),
            &[
                ("unknown_field", ""),
                ("missing", "/width"),
                ("missing", "/height"),
                ("unknown_placement", "/corner"),
            ],
        ),
        (json!(true), &[("wrong_type", "")]),
        (json!(null), &[("wrong_type", "")]),
    ];
    for (floating, problems) in cases {
        let expected: Vec<(String, String)> = problems
            .iter()
            .map(|(code, at)| {
                let path = format!("/ui/placements/0/floating{at}");
                ((*code).to_owned(), path)
            })
            .collect();
        let found = problems_of(&with(&[("/ui", floating_page("window", floating.clone()))]));
        assert_eq!(found, expected, "{floating}");
    }
}

#[test]
fn builds() {
    assert_eq!(
        problems_of(&with(&[("/build", json!({}))])),
        pairs(&[("empty", "/build")])
    );
    assert_eq!(
        problems_of(&with(&[(
            "/build",
            json!({"rust": {"package": "a"}, "typescript": {"entry": "a.ts"}})
        )])),
        pairs(&[("build_mismatch", "/build")])
    );
    assert_eq!(
        problems_of(&with(&[("/build", json!({"rust": {"package": "9a"}}))])),
        pairs(&[("invalid_package", "/build/rust/package")])
    );
    assert_eq!(
        problems_of(&with(&[
            ("/language", json!("typescript")),
            ("/build", json!({"typescript": {"entry": "src/main.py"}}))
        ])),
        pairs(&[("wrong_file_type", "/build/typescript/entry")])
    );
    // A wrong language is reported once, at the language.
    assert_eq!(
        problems_of(&with(&[("/language", json!("go"))])),
        pairs(&[("invalid_language", "/language")])
    );
}

#[test]
fn account_content() {
    let account = json!({
        "skills": ["skills/a/SKILL.md", "skills/a/SKILL.md", "skills/b/skill.md", "skills/c/d/SKILL.md"],
        "commands": ["commands/x.md", "agents/y.md"],
        "agents": ["agents/a.txt"]
    });
    assert_eq!(
        problems_of(&with(&[("/kind", json!("account")), ("/account", account)])),
        pairs(&[
            ("duplicate", "/account/skills/1"),
            ("wrong_file_type", "/account/skills/2"),
            ("wrong_file_type", "/account/skills/3"),
            ("wrong_folder", "/account/commands/1"),
            ("wrong_file_type", "/account/agents/0"),
        ])
    );
    // On an app the content is still checked, and refused last.
    assert_eq!(
        problems_of(&with(&[("/account", json!({"skills": ["x.md"]}))])),
        pairs(&[
            ("wrong_folder", "/account/skills/0"),
            ("not_account_kind", "/account")
        ])
    );
    let bytes = serde_json::to_vec(&with(&[
        ("/kind", json!("account")),
        ("/account", json!({"skills": ["skills/a/SKILL.md"]})),
    ]))
    .expect("json");
    let manifest = parse(&bytes).expect("valid");
    assert_eq!(
        manifest.files(),
        vec![
            ("/icon".to_owned(), "assets/icon.png"),
            ("/account/skills/0".to_owned(), "skills/a/SKILL.md")
        ]
    );
}

#[test]
fn at_most_fifty_problems() {
    let hosts: Vec<Value> = (0..20).map(|_| json!({"host": "-"})).collect();
    let texts: Value = json!({"zh-TW": "", "zh-CN": "", "en": "", "ja": ""});
    let pages: Vec<Value> = (0..10)
        .map(|_| json!({"id": "-", "where": "-", "entry": "-", "title": {}}))
        .collect();
    let value = with(&[
        ("/summary", texts),
        ("/network", json!({"domains": hosts})),
        ("/ui", json!({"placements": pages})),
    ]);
    assert_eq!(problems_of(&value).len(), MAX_PROBLEMS);
}
