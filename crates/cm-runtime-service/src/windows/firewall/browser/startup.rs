use std::io;
use std::path::Path;

use crate::manifest::{BROWSER_PROGRAM, Release, Role};

pub(crate) fn requires_bfe(release: &Release) -> bool {
    release
        .files
        .iter()
        .any(|member| member.role == Role::Browser)
}

pub(super) fn prepare(
    root: &Path,
    release: &Release,
    isolate: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    if !requires_bfe(release) {
        return Ok(());
    }
    if !release
        .files
        .iter()
        .any(|member| member.role == Role::Browser && member.path == Path::new(BROWSER_PROGRAM))
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "browser release has no signed browser program",
        ));
    }
    isolate(&root.join(BROWSER_PROGRAM))
}

pub(crate) fn bfe_dependencies(existing: &[String]) -> io::Result<Vec<u16>> {
    let mut dependencies = Vec::new();
    for name in existing {
        if name.is_empty() || name.contains('\0') {
            return Err(io::Error::other("invalid service dependency"));
        }
        dependencies.extend(name.encode_utf16());
        dependencies.push(0);
    }
    if !existing.iter().any(|name| name.eq_ignore_ascii_case("BFE")) {
        dependencies.extend("BFE".encode_utf16());
        dependencies.push(0);
    }
    dependencies.push(0);
    if dependencies.len() > 4096 {
        return Err(io::Error::other(
            "service dependencies exceeded their bound",
        ));
    }
    Ok(dependencies)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::json;

    fn release(browser: Option<(&str, &str)>) -> Release {
        let files: Vec<_> = browser
            .into_iter()
            .map(|(path, role)| json!({"path":path,"role":role,"size":0,"sha256":"0".repeat(64)}))
            .collect();
        serde_json::from_value(json!({
            "version":1,"platform":"windows-x86_64","build_id":"fixture",
            "data_directory":"dev.zoe.claude-manager","files":files
        }))
        .unwrap()
    }

    #[test]
    fn a_release_without_a_browser_does_not_touch_bfe() {
        let old = release(None);
        assert!(!requires_bfe(&old));
        prepare(Path::new("fixture"), &old, |_| {
            panic!("no browser to isolate")
        })
        .unwrap();
    }

    #[test]
    fn only_the_signed_browser_program_is_prepared_and_failures_propagate() {
        let browser = release(Some((BROWSER_PROGRAM, "browser")));
        assert!(requires_bfe(&browser));
        let error = prepare(Path::new("fixture"), &browser, |path| {
            assert_eq!(path, Path::new("fixture").join(BROWSER_PROGRAM));
            Err(io::Error::from_raw_os_error(1722))
        })
        .unwrap_err();
        assert_eq!(error.raw_os_error(), Some(1722));
        let incomplete = release(Some(("browser/resource.pak", "browser")));
        assert!(
            prepare(Path::new("fixture"), &incomplete, |_| panic!(
                "missing signed program"
            ))
            .is_err()
        );
        let wrong_role = release(Some((BROWSER_PROGRAM, "data")));
        assert!(!requires_bfe(&wrong_role));
    }

    #[test]
    fn bfe_is_added_once_without_losing_other_dependencies() {
        assert_eq!(
            bfe_dependencies(&[]).unwrap(),
            "BFE\0\0".encode_utf16().collect::<Vec<_>>()
        );
        let existing = vec!["OtherService".to_owned(), "bfe".to_owned()];
        assert_eq!(
            bfe_dependencies(&existing).unwrap(),
            "OtherService\0bfe\0\0".encode_utf16().collect::<Vec<_>>()
        );
        let existing = vec!["OtherService".to_owned()];
        assert_eq!(
            bfe_dependencies(&existing).unwrap(),
            "OtherService\0BFE\0\0".encode_utf16().collect::<Vec<_>>()
        );
        assert!(bfe_dependencies(&["invalid\0service".to_owned()]).is_err());
        assert!(bfe_dependencies(&["x".repeat(4096)]).is_err());
    }
}
