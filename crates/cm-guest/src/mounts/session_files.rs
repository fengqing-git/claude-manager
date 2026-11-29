use super::{BindMount, DesiredMounts, quote, sessions_target};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionFile {
    pub project: String,
    pub name: String,
}

pub(super) fn binds(desired: &DesiredMounts) -> Vec<BindMount> {
    desired
        .session_files
        .iter()
        .map(|session| BindMount {
            key: format!("sessions-projects/{}/{}", session.project, session.name),
            target: format!(
                "{}/{}/{}",
                sessions_target(&desired.owner),
                session.project,
                session.name
            ),
            read_only: false,
        })
        .collect()
}

pub(super) fn is_file(bind: &BindMount) -> bool {
    bind.key.starts_with("sessions-projects/")
}

pub(super) fn source_at_target(desired: &DesiredMounts, target: &str) -> Option<String> {
    let base = format!("{}/", sessions_target(&desired.owner));
    let relative = target.strip_prefix(&base)?;
    let (project, name) = relative.split_once('/')?;
    let session = SessionFile {
        project: project.to_owned(),
        name: name.to_owned(),
    };
    valid(&session).then(|| format!("sessions-projects/{project}/{name}"))
}

pub(super) fn valid(session: &SessionFile) -> bool {
    (1..=220).contains(&session.project.len())
        && session
            .project
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        && (session.name.strip_suffix(".jsonl").is_some_and(uuid_shape)
            || session
                .name
                .strip_suffix("/custom-title.json")
                .is_some_and(uuid_shape))
}

fn uuid_shape(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(index, byte)| {
            if [8, 13, 18, 23].contains(&index) {
                byte == b'-'
            } else {
                byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)
            }
        })
}

pub(super) fn mount_step(desired: &DesiredMounts, bind: &BindMount) -> String {
    command(desired, "bind", &bind.key, &bind.target)
}

pub(super) fn removal_step(desired: &DesiredMounts, root: &str, target: &str) -> String {
    command(desired, "remove", root.trim_start_matches('/'), target)
}

fn command(desired: &DesiredMounts, action: &str, source: &str, target: &str) -> String {
    let relative = source
        .strip_prefix("sessions-projects/")
        .expect("a session source");
    let (project, name) = relative.split_once('/').expect("a session file");
    format!(
        "python3 /usr/local/libexec/cm/cm-session-mount {action} {root} {home} {user} {project} {name} {target} || fail=1",
        action = quote(action),
        root = quote(&desired.root.path),
        home = quote(&desired.owner.home),
        user = quote(&desired.owner.user),
        project = quote(project),
        name = quote(name),
        target = quote(target),
    )
}
