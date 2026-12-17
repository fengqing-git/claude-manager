//! Walks a parsed manifest field by field in the order of the schema, collecting problems. A field
//! that has a problem yields `None`; the walk goes on so that every problem is found, and only a
//! manifest without problems comes out.

use std::collections::HashSet;
use std::hash::Hash;
use std::ops::RangeInclusive;

use serde_json::{Map, Value};

use super::names::{self, extension};
use super::{
    API, Account, Build, CATEGORIES, CORNERS, Code, Detail, Domain, FLOATING_HEIGHTS,
    FLOATING_WIDTHS, Floating, Kind, LANGUAGES, Language, Localized, MAX_ACCOUNT_FILES,
    MAX_CATEGORIES, MAX_DOMAINS, MAX_NAME_CHARS, MAX_PLACEMENTS, MAX_PROBLEMS, MAX_SCREENSHOTS,
    MAX_SUMMARY_CHARS, MAX_TITLE_CHARS, MAX_WHY_CHARS, MIN_CATEGORIES, Manifest, OFFICIAL_SCOPES,
    PLACEMENTS, Permission, Placement, Problem, SCHEMA, SCOPES,
};
use crate::text;

const FIELDS: [&str; 20] = [
    "schema",
    "name",
    "names",
    "slug",
    "version",
    "kind",
    "native",
    "language",
    "api",
    "summary",
    "description",
    "icon",
    "screenshots",
    "categories",
    "build",
    "permissions",
    "network",
    "ui",
    "account",
    "minApp",
];
const IMAGES: [&str; 4] = ["png", "jpg", "jpeg", "webp"];
const SCRIPTS: [&str; 4] = ["ts", "mts", "js", "mjs"];

type Object = Map<String, Value>;

pub(super) fn manifest(root: &Value) -> Result<Manifest, Vec<Problem>> {
    let mut walk = Walk::default();
    match walk.root(root) {
        Some(manifest) if walk.problems.is_empty() => Ok(manifest),
        _ => Err(walk.problems),
    }
}

#[derive(Default)]
struct Walk {
    problems: Vec<Problem>,
}

impl Walk {
    fn push(&mut self, problem: Problem) {
        if self.problems.len() < MAX_PROBLEMS {
            self.problems.push(problem);
        }
    }

    fn report(&mut self, code: Code, path: &str) {
        self.push(Problem::new(code, path));
    }

    /// Reports and gives up on the field.
    fn refuse<T>(&mut self, code: Code, path: &str) -> Option<T> {
        self.report(code, path);
        None
    }

    fn root(&mut self, value: &Value) -> Option<Manifest> {
        let map = self.object(value, "", &FIELDS)?;
        match map.get("schema") {
            None => self.report(Code::Missing, "/schema"),
            Some(schema) if schema.as_u64() == Some(SCHEMA) => {}
            // Another schema has other rules: nothing more is checked.
            Some(schema) if schema.is_number() => {
                return self.refuse(Code::UnsupportedSchema, "/schema");
            }
            Some(_) => self.report(Code::WrongType, "/schema"),
        }
        let name = self.required(map, "", "name", |walk, value, path| {
            walk.text(value, path, MAX_NAME_CHARS)
        });
        let names = self.optional(map, "", "names", |walk, value, path| {
            walk.localized(value, path, false, |walk, value, path| {
                walk.text(value, path, MAX_NAME_CHARS)
            })
        });
        let slug = self.required(map, "", "slug", |walk, value, path| {
            walk.named(value, path, names::is_slug, Code::InvalidSlug)
        });
        let version = self.required(map, "", "version", Self::version);
        let kind = self.required(map, "", "kind", |walk, value, path| {
            let kind = walk.choice(value, path, &["app", "account"], Code::InvalidKind)?;
            Some(if kind == "app" {
                Kind::App
            } else {
                Kind::Account
            })
        });
        let native = self.optional(map, "", "native", |walk, value, path| {
            value
                .as_bool()
                .or_else(|| walk.refuse(Code::WrongType, path))
        });
        let language = self.required(map, "", "language", |walk, value, path| {
            let language =
                walk.choice(value, path, &["rust", "typescript"], Code::InvalidLanguage)?;
            Some(if language == "rust" {
                Language::Rust
            } else {
                Language::TypeScript
            })
        });
        let api = self.required(map, "", "api", |walk, value, path| {
            match walk.string(value, path)? {
                API => Some(()),
                _ => walk.refuse(Code::UnsupportedApi, path),
            }
        });
        let summary = self.required(map, "", "summary", |walk, value, path| {
            walk.localized(value, path, true, |walk, value, path| {
                walk.text(value, path, MAX_SUMMARY_CHARS)
            })
        });
        let description = self.optional(map, "", "description", |walk, value, path| {
            walk.localized(value, path, false, |walk, value, path| {
                walk.file(value, path, None, &["md"])
            })
        });
        let icon = self.required(map, "", "icon", |walk, value, path| {
            walk.file(value, path, Some("assets/"), &["png", "svg"])
        });
        let screenshots = self.optional(map, "", "screenshots", |walk, value, path| {
            let mut seen = HashSet::new();
            walk.list(value, path, 0, MAX_SCREENSHOTS, |walk, value, path| {
                let file = walk.file(value, path, Some("assets/"), &IMAGES)?;
                walk.first(&mut seen, file.clone(), path).then_some(file)
            })
        });
        let categories = self.required(map, "", "categories", |walk, value, path| {
            let mut seen = HashSet::new();
            walk.list(
                value,
                path,
                MIN_CATEGORIES,
                MAX_CATEGORIES,
                |walk, value, path| {
                    let category = walk.choice(value, path, &CATEGORIES, Code::UnknownCategory)?;
                    walk.first(&mut seen, category, path).then_some(category)
                },
            )
        });
        let build = self.required(map, "", "build", |walk, value, path| {
            walk.build(value, path, language)
        });
        let permissions = self.optional(map, "", "permissions", |walk, value, path| {
            let mut seen = HashSet::new();
            walk.list(value, path, 0, SCOPES.len(), |walk, value, path| {
                walk.permission(value, path, &mut seen)
            })
        });
        let domains = self.optional(map, "", "network", Self::network);
        let placements = self.optional(map, "", "ui", Self::ui);
        let account = match map.get("account") {
            Some(value) => self.account(value, "/account").map(Some),
            None => Some(None),
        };
        let min_app = self.required(map, "", "minApp", Self::version);

        if native == Some(true) && language == Some(Language::TypeScript) {
            self.report(Code::NativeNeedsRust, "/native");
        }
        if kind == Some(Kind::App) && map.contains_key("account") {
            self.report(Code::NotAccountKind, "/account");
        }
        if let (Some(permissions), Some([])) = (&permissions, domains.as_deref())
            && let Some(index) = permissions.iter().position(|p| p.scope == "network")
        {
            self.report(
                Code::NetworkWithoutDomains,
                &format!("/permissions/{index}/scope"),
            );
        }
        if let (Some(permissions), Some(false)) = (&permissions, native) {
            for (index, permission) in permissions.iter().enumerate() {
                if OFFICIAL_SCOPES.contains(&permission.scope) {
                    self.report(
                        Code::ScopeNotAllowed,
                        &format!("/permissions/{index}/scope"),
                    );
                }
            }
        }
        if let (Some(permissions), Some(true), Some(min_app)) = (&permissions, native, min_app)
            && min_app < super::OFFICIAL_SCOPES_MIN_APP
            && permissions
                .iter()
                .any(|permission| OFFICIAL_SCOPES.contains(&permission.scope))
        {
            self.report(Code::MinAppTooLow, "/minApp");
        }
        api?;
        Some(Manifest {
            name: name?,
            names: names?,
            slug: slug?,
            version: version?,
            kind: kind?,
            native: native?,
            language: language?,
            summary: summary?,
            description: description?,
            icon: icon?,
            screenshots: screenshots?,
            categories: categories?,
            build: build?,
            permissions: permissions?,
            domains: domains?,
            placements: placements?,
            account: account?,
            min_app: min_app?,
        })
    }

    /// An object with only `fields`; any other field is reported once, at the object.
    fn object<'v>(&mut self, value: &'v Value, path: &str, fields: &[&str]) -> Option<&'v Object> {
        let Some(map) = value.as_object() else {
            return self.refuse(Code::WrongType, path);
        };
        let unknown: Vec<String> = map
            .keys()
            .filter(|key| !fields.contains(&key.as_str()))
            .cloned()
            .collect();
        if !unknown.is_empty() {
            self.push(Problem::new(Code::UnknownField, path).with(Detail::Names(unknown)));
        }
        Some(map)
    }

    fn required<T>(
        &mut self,
        map: &Object,
        parent: &str,
        key: &str,
        check: impl FnOnce(&mut Self, &Value, &str) -> Option<T>,
    ) -> Option<T> {
        let path = format!("{parent}/{key}");
        match map.get(key) {
            Some(value) => check(self, value, &path),
            None => self.refuse(Code::Missing, &path),
        }
    }

    /// `T::default()` when the field is absent.
    fn optional<T: Default>(
        &mut self,
        map: &Object,
        parent: &str,
        key: &str,
        check: impl FnOnce(&mut Self, &Value, &str) -> Option<T>,
    ) -> Option<T> {
        match map.get(key) {
            Some(value) => check(self, value, &format!("{parent}/{key}")),
            None => Some(T::default()),
        }
    }

    fn string<'v>(&mut self, value: &'v Value, path: &str) -> Option<&'v str> {
        value
            .as_str()
            .or_else(|| self.refuse(Code::WrongType, path))
    }

    /// One line of text people see, of at most `max` characters.
    fn text(&mut self, value: &Value, path: &str, max: usize) -> Option<String> {
        let text = self.string(value, path)?;
        let length = text.chars().count();
        if text.trim().is_empty() {
            return self.refuse(Code::Empty, path);
        }
        if length > max {
            let detail = Detail::Count { found: length, max };
            self.push(Problem::new(Code::TooLong, path).with(detail));
            return None;
        }
        if let Some(position) = text::first_refused(text, text::is_line_character) {
            let detail = Detail::Character {
                character: position.character,
                line: position.line,
                column: position.column,
            };
            self.push(Problem::new(Code::InvalidCharacters, path).with(detail));
            return None;
        }
        Some(text.to_owned())
    }

    /// A string that `valid` accepts.
    fn named(
        &mut self,
        value: &Value,
        path: &str,
        valid: fn(&str) -> bool,
        code: Code,
    ) -> Option<String> {
        let text = self.string(value, path)?;
        if valid(text) {
            Some(text.to_owned())
        } else {
            self.refuse(code, path)
        }
    }

    fn choice(
        &mut self,
        value: &Value,
        path: &str,
        allowed: &[&'static str],
        code: Code,
    ) -> Option<&'static str> {
        let text = self.string(value, path)?;
        match allowed.iter().find(|item| **item == text) {
            Some(item) => Some(*item),
            None => self.refuse(code, path),
        }
    }

    fn whole(&mut self, value: &Value, path: &str, range: &RangeInclusive<u64>) -> Option<u64> {
        let number = value.as_u64().filter(|number| range.contains(number));
        if number.is_none() {
            let detail = Detail::Range {
                min: *range.start(),
                max: *range.end(),
            };
            self.push(Problem::new(Code::WrongType, path).with(detail));
        }
        number
    }

    fn version(&mut self, value: &Value, path: &str) -> Option<super::Version> {
        let text = self.string(value, path)?;
        match text.parse() {
            Ok(version) => Some(version),
            Err(_) => self.refuse(Code::InvalidVersion, path),
        }
    }

    /// A path with one of `extensions`, under `folder` (with its slash) when there is one.
    fn file(
        &mut self,
        value: &Value,
        path: &str,
        folder: Option<&str>,
        extensions: &[&str],
    ) -> Option<String> {
        let file = self.string(value, path)?;
        if !names::is_path(file) {
            return self.refuse(Code::InvalidPath, path);
        }
        if folder.is_some_and(|folder| !file.starts_with(folder)) {
            return self.refuse(Code::WrongFolder, path);
        }
        match extension(file) {
            Some(found) if extensions.contains(&found.as_str()) => Some(file.to_owned()),
            _ => self.refuse(Code::WrongFileType, path),
        }
    }

    /// A list of `min..=max` items, `min` being 0 or 1. A list that is too long is not read
    /// further; one that is too short still has its items checked.
    fn list<T>(
        &mut self,
        value: &Value,
        path: &str,
        min: usize,
        max: usize,
        mut each: impl FnMut(&mut Self, &Value, &str) -> Option<T>,
    ) -> Option<Vec<T>> {
        let Some(items) = value.as_array() else {
            return self.refuse(Code::WrongType, path);
        };
        if items.len() > max {
            let detail = Detail::Count {
                found: items.len(),
                max,
            };
            self.push(Problem::new(Code::TooMany, path).with(detail));
            return None;
        }
        let mut complete = items.len() >= min;
        if !complete {
            self.report(Code::Empty, path);
        }
        let mut checked = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            match each(self, item, &format!("{path}/{index}")) {
                Some(item) => checked.push(item),
                None => complete = false,
            }
        }
        complete.then_some(checked)
    }

    /// Whether `key` is seen for the first time; a repeat is reported at `path`.
    fn first<K: Eq + Hash>(&mut self, seen: &mut HashSet<K>, key: K, path: &str) -> bool {
        let first = seen.insert(key);
        if !first {
            self.report(Code::Duplicate, path);
        }
        first
    }

    /// Text by language from [`LANGUAGES`]: all of them when `all`, else at least one.
    fn localized(
        &mut self,
        value: &Value,
        path: &str,
        all: bool,
        mut each: impl FnMut(&mut Self, &Value, &str) -> Option<String>,
    ) -> Option<Localized> {
        let Some(map) = value.as_object() else {
            return self.refuse(Code::WrongType, path);
        };
        let mut complete = true;
        let unknown: Vec<String> = map
            .keys()
            .filter(|key| !LANGUAGES.contains(&key.as_str()))
            .cloned()
            .collect();
        if !unknown.is_empty() {
            self.push(Problem::new(Code::UnknownLocale, path).with(Detail::Names(unknown)));
            complete = false;
        }
        if all {
            for language in LANGUAGES.iter().filter(|l| !map.contains_key(**l)) {
                self.report(Code::Missing, &format!("{path}/{language}"));
                complete = false;
            }
        } else if map.is_empty() {
            self.report(Code::Empty, path);
            complete = false;
        }
        let mut texts = Localized::new();
        for language in LANGUAGES {
            if let Some(item) = map.get(language) {
                match each(self, item, &format!("{path}/{language}")) {
                    Some(text) => {
                        texts.insert(language.to_owned(), text);
                    }
                    None => complete = false,
                }
            }
        }
        complete.then_some(texts)
    }

    /// Exactly the entry of `language`: `{"rust": {"package"}}` or `{"typescript": {"entry"}}`.
    fn build(&mut self, value: &Value, path: &str, language: Option<Language>) -> Option<Build> {
        let map = self.object(value, path, &["rust", "typescript"])?;
        let build = match (map.get("rust"), map.get("typescript")) {
            (Some(_), Some(_)) => return self.refuse(Code::BuildMismatch, path),
            (None, None) => return self.refuse(Code::Empty, path),
            (Some(rust), None) => {
                let path = format!("{path}/rust");
                let rust = self.object(rust, &path, &["package"])?;
                let package = self.required(rust, &path, "package", |walk, value, path| {
                    walk.named(value, path, names::is_package, Code::InvalidPackage)
                })?;
                Build::Rust { package }
            }
            (None, Some(typescript)) => {
                let path = format!("{path}/typescript");
                let typescript = self.object(typescript, &path, &["entry"])?;
                let entry = self.required(typescript, &path, "entry", |walk, value, path| {
                    walk.file(value, path, None, &SCRIPTS)
                })?;
                Build::TypeScript { entry }
            }
        };
        let built = match build {
            Build::Rust { .. } => Language::Rust,
            Build::TypeScript { .. } => Language::TypeScript,
        };
        if language.is_some_and(|language| language != built) {
            return self.refuse(Code::BuildMismatch, path);
        }
        Some(build)
    }

    fn permission(
        &mut self,
        value: &Value,
        path: &str,
        seen: &mut HashSet<&'static str>,
    ) -> Option<Permission> {
        let map = self.object(value, path, &["scope", "why"])?;
        let scope = self.required(map, path, "scope", |walk, value, path| {
            let scope = walk.choice(value, path, &SCOPES, Code::UnknownScope)?;
            walk.first(seen, scope, path).then_some(scope)
        });
        let why = self.optional(map, path, "why", Self::why);
        Some(Permission {
            scope: scope?,
            why: why?,
        })
    }

    fn why(&mut self, value: &Value, path: &str) -> Option<Localized> {
        self.localized(value, path, false, |walk, value, path| {
            walk.text(value, path, MAX_WHY_CHARS)
        })
    }

    fn network(&mut self, value: &Value, path: &str) -> Option<Vec<Domain>> {
        let map = self.object(value, path, &["domains"])?;
        self.required(map, path, "domains", |walk, value, path| {
            let mut seen = HashSet::new();
            walk.list(value, path, 1, MAX_DOMAINS, |walk, value, path| {
                let map = walk.object(value, path, &["host", "why"])?;
                let host = walk.required(map, path, "host", |walk, value, path| {
                    let host = walk.named(value, path, names::is_host, Code::InvalidHost)?;
                    walk.first(&mut seen, host.clone(), path).then_some(host)
                });
                let why = walk.optional(map, path, "why", Self::why);
                Some(Domain {
                    host: host?,
                    why: why?,
                })
            })
        })
    }

    fn ui(&mut self, value: &Value, path: &str) -> Option<Vec<Placement>> {
        let map = self.object(value, path, &["placements"])?;
        self.required(map, path, "placements", |walk, value, path| {
            let mut seen = HashSet::new();
            walk.list(value, path, 1, MAX_PLACEMENTS, |walk, value, path| {
                // Only a window of the page's own floats: no other place has the field. A place
                // that does not exist is a problem of its own, and this is not another.
                let is_elsewhere = value
                    .get("where")
                    .and_then(Value::as_str)
                    .is_some_and(|place| place != "window" && PLACEMENTS.contains(&place));
                let fields = ["id", "where", "entry", "title", "floating"];
                let count = fields.len() - usize::from(is_elsewhere);
                let map = walk.object(value, path, &fields[..count])?;
                let id = walk.required(map, path, "id", |walk, value, path| {
                    let id = walk.named(value, path, names::is_id, Code::InvalidId)?;
                    walk.first(&mut seen, id.clone(), path).then_some(id)
                });
                let place = walk.required(map, path, "where", |walk, value, path| {
                    walk.choice(value, path, &PLACEMENTS, Code::UnknownPlacement)
                });
                let entry = walk.required(map, path, "entry", |walk, value, path| {
                    walk.file(value, path, Some("ui/"), &["html"])
                });
                let title = walk.required(map, path, "title", |walk, value, path| {
                    walk.localized(value, path, false, |walk, value, path| {
                        walk.text(value, path, MAX_TITLE_CHARS)
                    })
                });
                let floating = if is_elsewhere {
                    Some(None)
                } else {
                    walk.optional(map, path, "floating", |walk, value, path| {
                        walk.floating(value, path).map(Some)
                    })
                };
                Some(Placement {
                    id: id?,
                    place: place?,
                    entry: entry?,
                    title: title?,
                    floating: floating?,
                })
            })
        })
    }

    fn floating(&mut self, value: &Value, path: &str) -> Option<Floating> {
        let map = self.object(value, path, &["width", "height", "corner"])?;
        let width = self.required(map, path, "width", |walk, value, path| {
            walk.whole(value, path, &FLOATING_WIDTHS)
        });
        let height = self.required(map, path, "height", |walk, value, path| {
            walk.whole(value, path, &FLOATING_HEIGHTS)
        });
        let corner = match map.get("corner") {
            Some(value) => {
                let path = format!("{path}/corner");
                self.choice(value, &path, &CORNERS, Code::UnknownPlacement)
            }
            None => Some("auto"),
        };
        Some(Floating {
            width: width?,
            height: height?,
            corner: corner?,
        })
    }

    fn account(&mut self, value: &Value, path: &str) -> Option<Account> {
        let map = self.object(value, path, &["skills", "commands", "agents"])?;
        let skills = self.optional(map, path, "skills", |walk, value, path| {
            walk.account_files(value, path, "skills/", true)
        });
        let commands = self.optional(map, path, "commands", |walk, value, path| {
            walk.account_files(value, path, "commands/", false)
        });
        let agents = self.optional(map, path, "agents", |walk, value, path| {
            walk.account_files(value, path, "agents/", false)
        });
        Some(Account {
            skills: skills?,
            commands: commands?,
            agents: agents?,
        })
    }

    /// Markdown files under `folder`; a skill is exactly `skills/<name>/SKILL.md`.
    fn account_files(
        &mut self,
        value: &Value,
        path: &str,
        folder: &str,
        skills: bool,
    ) -> Option<Vec<String>> {
        let mut seen = HashSet::new();
        self.list(value, path, 0, MAX_ACCOUNT_FILES, |walk, value, path| {
            let file = walk.file(value, path, Some(folder), &["md"])?;
            let is_skill = matches!(file.split('/').collect::<Vec<_>>()[..], [_, _, "SKILL.md"]);
            if skills && !is_skill {
                return walk.refuse(Code::WrongFileType, path);
            }
            walk.first(&mut seen, file.clone(), path).then_some(file)
        })
    }
}
