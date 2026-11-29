//! What a task says about its work (`TeamWork`, `docs/team-dispatch.md`〈任務描述〉), checked
//! before anything is queued. Areas are folders inside the repository, only ever compared as
//! prefixes; checks are ids from the project's allowed list, never commands.

use cm_proto::{
    MAX_CHECK_ID_CHARS, MAX_ESTIMATE_MINUTES, MAX_MILESTONE_CHARS, MAX_NO_CONFLICT,
    MAX_TASK_CHECKS, MAX_WORK_AREA_BYTES, MAX_WORK_AREAS, TeamWork,
};

use super::super::super::orders::refs;
use super::super::super::stream;

/// The id of the project's own check command (its 驗收指令) in its list.
pub(in crate::team) const DEFAULT_CHECK: &str = cm_proto::DEFAULT_CHECK_ID;

/// `work` with its areas normalised and each area and check named once. Whether its checks
/// are allowed depends on the project: see [`allowed`].
pub(in crate::team) fn checked(mut work: TeamWork) -> Result<TeamWork, String> {
    work.areas = areas(&work.areas)?;
    work.checks = check_ids(&work.checks)?;
    work.no_conflict_with = no_conflict(&work.no_conflict_with)?;
    work.milestone = work
        .milestone
        .as_deref()
        .map(milestone)
        .transpose()?
        .flatten();
    if let Some(minutes) = work.estimate_minutes
        && !(1..=MAX_ESTIMATE_MINUTES).contains(&minutes)
    {
        return Err(format!(
            "the estimate is 1 to {MAX_ESTIMATE_MINUTES} minutes"
        ));
    }
    Ok(work)
}

/// Every check `work` names is one of `allowed`, the project's.
pub(in crate::team) fn allowed(work: &TeamWork, allowed: &[&str]) -> Result<(), String> {
    match work
        .checks
        .iter()
        .find(|id| !allowed.contains(&id.as_str()))
    {
        None => Ok(()),
        Some(id) if allowed.is_empty() => Err(format!(
            "the check {id} is not allowed: the user set no check for this project, so leave \
             checks out"
        )),
        Some(id) => Err(format!(
            "the check {id} is not in this project's list; its checks are {} (the checks tool \
             shows them)",
            allowed.join(", ")
        )),
    }
}

fn areas(given: &[String]) -> Result<Vec<String>, String> {
    if given.len() > MAX_WORK_AREAS {
        return Err(format!("name at most {MAX_WORK_AREAS} areas"));
    }
    let mut kept: Vec<String> = Vec::with_capacity(given.len());
    for area in given {
        let normal = area_of(area).ok_or_else(|| {
            format!(
                "the area {} is not a folder inside the repository: give a relative path such \
                 as src/codec, without .., wildcards or a leading /",
                stream::clean(area, 60)
            )
        })?;
        if !kept.contains(&normal) {
            kept.push(normal);
        }
    }
    Ok(kept)
}

/// A path relative to the repository with `/` between its parts, without a leading `./` or a
/// trailing `/`; `None` for anything that could reach outside it or match more than itself.
fn area_of(area: &str) -> Option<String> {
    if area.len() > MAX_WORK_AREA_BYTES
        || area.chars().any(|found| {
            found.is_control() || is_format(found) || matches!(found, '*' | '?' | '\\' | '`')
        })
    {
        return None;
    }
    let mut rest = area.trim();
    while let Some(inner) = rest.strip_prefix("./") {
        rest = inner;
    }
    let rest = rest.trim_end_matches('/');
    let is_absolute =
        rest.starts_with('/') || rest.starts_with('~') || rest.as_bytes().get(1) == Some(&b':');
    if rest.is_empty() || is_absolute {
        return None;
    }
    rest.split('/')
        .all(|part| !matches!(part, "" | "." | ".."))
        .then(|| rest.to_owned())
}

/// Unicode's format characters (category Cf): invisible marks such as bidi overrides and
/// zero-width spaces that would make an area read as something it is not.
fn is_format(found: char) -> bool {
    matches!(
        found,
        '\u{00ad}'
            | '\u{0600}'..='\u{0605}'
            | '\u{061c}'
            | '\u{06dd}'
            | '\u{070f}'
            | '\u{0890}'..='\u{0891}'
            | '\u{08e2}'
            | '\u{180e}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206f}'
            | '\u{feff}'
            | '\u{fff9}'..='\u{fffb}'
            | '\u{110bd}'
            | '\u{110cd}'
            | '\u{13430}'..='\u{1343f}'
            | '\u{1bca0}'..='\u{1bca3}'
            | '\u{1d173}'..='\u{1d17a}'
            | '\u{e0001}'
            | '\u{e0020}'..='\u{e007f}'
    )
}

/// Tasks named as never meeting this one's changes: ids, numbers such as T-0012, or `#2` for
/// a task of the same call, each once; which tasks they are is checked against the board
/// (`create_conflicts`).
fn no_conflict(given: &[String]) -> Result<Vec<String>, String> {
    if given.len() > MAX_NO_CONFLICT {
        return Err(format!(
            "noConflictWith names at most {MAX_NO_CONFLICT} tasks"
        ));
    }
    let mut kept: Vec<String> = Vec::with_capacity(given.len());
    for name in given {
        let name = name.trim();
        if refs::parse(name).is_none() {
            return Err(format!(
                "noConflictWith: {} is not a task id such as T-0042, or #2",
                stream::clean(name, 20)
            ));
        }
        if !kept.iter().any(|known| known == name) {
            kept.push(name.to_owned());
        }
    }
    Ok(kept)
}

/// The milestone a task belongs to: one line of at most [`MAX_MILESTONE_CHARS`] characters,
/// trimmed; none when it is blank.
fn milestone(given: &str) -> Result<Option<String>, String> {
    let text = given.trim();
    if text.is_empty() {
        return Ok(None);
    }
    if text.chars().count() > MAX_MILESTONE_CHARS {
        return Err(format!(
            "the milestone is longer than {MAX_MILESTONE_CHARS} characters"
        ));
    }
    if text
        .chars()
        .any(|found| found.is_control() || is_format(found))
    {
        return Err("the milestone is one line, without control characters".into());
    }
    Ok(Some(text.to_owned()))
}

fn check_ids(given: &[String]) -> Result<Vec<String>, String> {
    if given.len() > MAX_TASK_CHECKS {
        return Err(format!("name at most {MAX_TASK_CHECKS} checks"));
    }
    let mut kept: Vec<String> = Vec::with_capacity(given.len());
    for id in given {
        let is_id = (1..=MAX_CHECK_ID_CHARS).contains(&id.len())
            && id.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-')
            });
        if !is_id {
            return Err(format!(
                "{} is not a check id: checks name the project's allowed checks, such as {}, \
                 never a command",
                stream::clean(id, 40),
                DEFAULT_CHECK
            ));
        }
        if !kept.contains(id) {
            kept.push(id.clone());
        }
    }
    Ok(kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_areas(areas: &[&str]) -> Result<Vec<String>, String> {
        checked(TeamWork {
            areas: areas.iter().map(|area| (*area).to_owned()).collect(),
            ..TeamWork::default()
        })
        .map(|work| work.areas)
    }

    #[test]
    fn areas_are_relative_folders_named_once() {
        assert_eq!(
            with_areas(&["./src/codec/", "src/codec", "docs", " ui//"]).unwrap(),
            ["src/codec", "docs", "ui"]
        );
        for refused in [
            "../secrets",
            "src/../../etc",
            "/etc",
            "~/notes",
            "C:/Windows",
            "src//codec",
            "src/./codec",
            "src/*",
            "src/?",
            "src\\codec",
            "src/\u{7}bell",
            "src/\u{202e}cedoc",
            "src\u{200b}/codec",
            "src/\u{feff}x",
            "src/`x`",
            "",
            "./",
            ".",
        ] {
            assert!(with_areas(&[refused]).is_err(), "{refused:?}");
        }
        assert!(with_areas(&[&"a".repeat(MAX_WORK_AREA_BYTES)]).is_ok());
        assert!(with_areas(&[&"a".repeat(MAX_WORK_AREA_BYTES + 1)]).is_err());
        let many: Vec<String> = (0..=MAX_WORK_AREAS).map(|at| format!("a{at}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        assert!(with_areas(&many).is_err());
        assert!(with_areas(&many[..MAX_WORK_AREAS]).is_ok());
    }

    #[test]
    fn checks_are_ids_from_the_projects_list_never_commands() {
        let work = checked(TeamWork {
            checks: vec!["default".into(), "default".into()],
            ..TeamWork::default()
        })
        .unwrap();
        assert_eq!(work.checks, ["default"]);
        assert!(allowed(&work, &[DEFAULT_CHECK]).is_ok());
        let error = allowed(&work, &[]).unwrap_err();
        assert!(error.contains("set no check"), "{error}");
        let lint = checked(TeamWork {
            checks: vec!["lint".into()],
            ..TeamWork::default()
        })
        .unwrap();
        let error = allowed(&lint, &[DEFAULT_CHECK]).unwrap_err();
        assert!(error.contains("its checks are default"), "{error}");
        assert!(error.contains("not in this project's list"), "{error}");
        for refused in ["cargo test", "rm -rf /", "Default", "", &"x".repeat(33)] {
            let work = TeamWork {
                checks: vec![refused.to_owned()],
                ..TeamWork::default()
            };
            assert!(checked(work).is_err(), "{refused:?}");
        }
        let many = TeamWork {
            checks: (0..=MAX_TASK_CHECKS).map(|at| format!("c{at}")).collect(),
            ..TeamWork::default()
        };
        assert!(checked(many).is_err());
    }

    #[test]
    fn no_conflict_names_tasks_and_a_milestone_is_one_short_line() {
        let work = checked(TeamWork {
            no_conflict_with: vec![
                " t7k2a ".into(),
                "#2".into(),
                "T-0012".into(),
                "t7k2a".into(),
            ],
            milestone: Some("  Codec MVP ".into()),
            ..TeamWork::default()
        })
        .unwrap();
        assert_eq!(work.no_conflict_with, ["t7k2a", "#2", "T-0012"]);
        assert_eq!(work.milestone.as_deref(), Some("Codec MVP"));
        for bad in ["rm -rf", "#0", "", "src/codec"] {
            let error = checked(TeamWork {
                no_conflict_with: vec![bad.into()],
                ..TeamWork::default()
            })
            .unwrap_err();
            assert!(error.contains("noConflictWith"), "{bad:?}: {error}");
        }
        let many = TeamWork {
            no_conflict_with: (1..=MAX_NO_CONFLICT + 1)
                .map(|at| format!("#{at}"))
                .collect(),
            ..TeamWork::default()
        };
        assert!(checked(many).is_err());
        let blank = checked(TeamWork {
            milestone: Some("   ".into()),
            ..TeamWork::default()
        })
        .unwrap();
        assert_eq!(blank.milestone, None);
        for bad in [
            "a".repeat(MAX_MILESTONE_CHARS + 1),
            "two\nlines".into(),
            "tab\there".into(),
            "bidi\u{202e}".into(),
        ] {
            let work = TeamWork {
                milestone: Some(bad.clone()),
                ..TeamWork::default()
            };
            assert!(checked(work).is_err(), "{bad:?}");
        }
        let longest = TeamWork {
            milestone: Some("里".repeat(MAX_MILESTONE_CHARS)),
            ..TeamWork::default()
        };
        assert!(checked(longest).is_ok());
    }

    #[test]
    fn an_estimate_is_a_minute_to_a_week() {
        for (minutes, is_ok) in [(0, false), (1, true), (10_080, true), (10_081, false)] {
            let work = TeamWork {
                estimate_minutes: Some(minutes),
                ..TeamWork::default()
            };
            assert_eq!(checked(work).is_ok(), is_ok, "{minutes}");
        }
    }
}
