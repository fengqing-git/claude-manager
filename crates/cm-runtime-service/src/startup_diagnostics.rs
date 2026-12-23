use std::error::Error;
use std::fmt;
use std::io;
use std::time::{Duration, Instant};

pub(crate) const READ_START_REQUEST: &str = "read start request";
pub(crate) const SEND_STARTED: &str = "send Started event";

/// The stages of the guest's S4U identity (`windows/s4u`) and disk location, shared with
/// `linux_stage` so each one keeps its public code.
pub(crate) mod stage {
    pub(crate) const RESOLVE_ACCOUNT: &str = "resolve guest S4U account";
    pub(crate) const ALLOCATE_LOGON: &str = "allocate guest logon identity";
    pub(crate) const CREATE_LOGON: &str = "create guest S4U logon";
    pub(crate) const VERIFY_IDENTITY: &str = "verify guest S4U identity";
    pub(crate) const RESTRICT_TOKEN: &str = "restrict guest S4U token";
    pub(crate) const VERIFY_TOKEN: &str = "verify guest restricted token";
    pub(crate) const VERIFY_TOKEN_ACCESS: &str = "verify guest token object access";
    pub(crate) const HARDEN_TOKEN: &str = "harden recreated guest token object";
    pub(crate) const PUBLISH_PROCESS: &str = "publish guest process query access";
    /// Helper steps name where a failure happened in the event log. Without one of the
    /// policy stages below inside them, a failure keeps `linux_identity`: the service's own
    /// failures are never blamed on company policy.
    pub(crate) const READ_HELPER: &str = "read guest helper record";
    pub(crate) const CREATE_HELPER: &str = "create guest helper account";
    pub(crate) const RECORD_HELPER: &str = "record guest helper account";
    pub(crate) const CONFIGURE_HELPER: &str = "configure guest helper account";
    pub(crate) const HELPER_PLATFORM: &str = "check guest helper platform";
    pub(crate) const HELPER_REFUSED: &str = "company policy refused the guest helper account";
    pub(crate) const VERIFY_HELPER: &str = "verify guest helper account";
    pub(crate) const VERIFY_HELPER_GROUPS: &str = "verify guest helper groups";
    pub(crate) const ADOPT_HELPER: &str = "adopt guest helper account";
    pub(crate) const HELPER_LOGON: &str = "company policy refused the guest helper S4U logon";
    /// The helper's batch logon with NETWORK added, when LSA fails it for any other reason.
    pub(crate) const HELPER_BATCH_LOGON: &str = "create guest helper batch logon with NETWORK";
    pub(crate) const VERIFY_HELPER_LOGON: &str = "verify guest helper BATCH and NETWORK groups";
    /// The rules of `linux_location_policy`, never an error Windows itself reported.
    pub(crate) const LOCATION_REFUSED: &str = "refuse Linux disk location";
    /// Windows lets the person's sign-in read no drive letter at all, not just the location's.
    pub(crate) const DRIVES_HIDDEN: &str = "read what any drive letter stands for";
    /// QEMU does not find the file at a path whose characters the computer's code page lacks: one
    /// of the account's files, or the installed firmware.
    pub(crate) const STORAGE_CHARACTERS: &str = "find what QEMU opens as Linux storage";
    pub(crate) const INSTALL_CHARACTERS: &str = "find what QEMU opens as Linux firmware";
}
const MAX_MESSAGE_CHARS: usize = 4096;
const RATE_WINDOW: Duration = Duration::from_secs(60);
const MAX_PER_WINDOW: u8 = 8;

pub(crate) trait StartupStage<T> {
    fn at(self, stage: &'static str) -> io::Result<T>;
}

impl<T> StartupStage<T> for io::Result<T> {
    fn at(self, stage: &'static str) -> io::Result<T> {
        self.map_err(|source| io::Error::new(source.kind(), StageError { stage, source }))
    }
}

#[derive(Debug)]
struct StageError {
    stage: &'static str,
    source: io::Error,
}

impl fmt::Display for StageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: ", self.stage)?;
        if let Some(code) = self.source.raw_os_error() {
            write!(formatter, "Windows error {code} (0x{:08X}): ", code as u32)?;
        }
        fmt::Display::fmt(&self.source, formatter)
    }
}

impl Error for StageError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.source)
    }
}

/// The kind of an error whose text may name a path, as `tempfile`'s does. Every user of the
/// computer may read the event log. What Windows itself reported stays whole.
pub(crate) fn without_text(error: io::Error) -> io::Error {
    if error.raw_os_error().is_some() {
        error
    } else {
        error.kind().into()
    }
}

#[derive(Default)]
pub(crate) struct StartupRejection {
    is_accepted: bool,
}

impl StartupRejection {
    pub(crate) fn accept_linux(&mut self) {
        self.is_accepted = true;
    }

    pub(crate) fn before_started(&mut self) {
        self.is_accepted = false;
    }

    pub(crate) fn code(&self, error: &io::Error) -> Option<&'static str> {
        self.is_accepted.then(|| rejection_code(error))
    }
}

fn rejection_code(mut error: &io::Error) -> &'static str {
    let mut code = "linux_startup";
    for _ in 0..32 {
        let Some(stage) = error
            .get_ref()
            .and_then(|error| error.downcast_ref::<StageError>())
        else {
            break;
        };
        if let Some(known) = linux_stage(stage.stage) {
            code = known;
        }
        error = &stage.source;
    }
    code
}

fn linux_stage(name: &str) -> Option<&'static str> {
    match name {
        "validate Linux configuration"
        | "build Linux process arguments"
        | "build Linux process environment" => Some("linux_configuration"),
        "acquire account lease" => Some("linux_account_lease"),
        "identify Linux client" | "verify Linux listeners" => Some("linux_client"),
        "prepare Linux restricted identity" | stage::RESOLVE_ACCOUNT => Some("linux_identity"),
        stage::ALLOCATE_LOGON | stage::CREATE_LOGON => Some("linux_logon"),
        stage::VERIFY_IDENTITY
        | stage::RESTRICT_TOKEN
        | stage::VERIFY_TOKEN
        | stage::VERIFY_TOKEN_ACCESS
        | stage::HARDEN_TOKEN
        | stage::PUBLISH_PROCESS
        | stage::VERIFY_HELPER_LOGON
        | "verify suspended process token" => Some("linux_token"),
        stage::HELPER_REFUSED | stage::VERIFY_HELPER | stage::VERIFY_HELPER_GROUPS => {
            Some("linux_helper_account")
        }
        stage::ADOPT_HELPER => Some("linux_helper_conflict"),
        stage::HELPER_LOGON => Some("linux_helper_logon"),
        stage::HELPER_PLATFORM => Some("linux_helper_domain_controller"),
        "prepare Linux storage" => Some("linux_storage"),
        stage::LOCATION_REFUSED => Some("linux_storage_location"),
        stage::DRIVES_HIDDEN => Some("linux_storage_drives"),
        stage::STORAGE_CHARACTERS => Some("linux_storage_characters"),
        stage::INSTALL_CHARACTERS => Some("linux_install_characters"),
        "prepare Linux WFP filters" => Some("linux_network_policy"),
        "match Linux release"
        | "locate signed Linux assets"
        | "grant Linux runtime asset access"
        | "resolve pinned Linux firmware" => Some("linux_assets"),
        "create private Linux desktop" => Some("linux_desktop"),
        "create isolated Linux process" => Some("linux_process"),
        _ => None,
    }
}

pub(crate) fn should_report(error: &io::Error) -> bool {
    let Some(stage) = error
        .get_ref()
        .and_then(|error| error.downcast_ref::<StageError>())
    else {
        return true;
    };
    if !matches!(stage.stage, READ_START_REQUEST | SEND_STARTED) {
        return true;
    }
    !matches!(
        stage.source.kind(),
        io::ErrorKind::UnexpectedEof
            | io::ErrorKind::BrokenPipe
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::ConnectionReset
    ) && !matches!(stage.source.raw_os_error(), Some(109 | 232 | 233 | 995))
}

pub(crate) fn message(prefix: &str, error: &io::Error) -> String {
    format!("{prefix}: {error}")
        .chars()
        .take(MAX_MESSAGE_CHARS)
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect()
}

#[derive(Default)]
pub(crate) struct RateLimit {
    started: Option<Instant>,
    emitted: u8,
}

impl RateLimit {
    pub(crate) const fn new() -> Self {
        Self {
            started: None,
            emitted: 0,
        }
    }

    pub(crate) fn allow(&mut self, now: Instant) -> bool {
        if self
            .started
            .is_none_or(|started| now.saturating_duration_since(started) >= RATE_WINDOW)
        {
            self.started = Some(now);
            self.emitted = 0;
        }
        if self.emitted == MAX_PER_WINDOW {
            return false;
        }
        self.emitted += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_stages_keep_the_native_error_and_kind() {
        let source = io::Error::from_raw_os_error(5);
        let kind = source.kind();
        let error = Err::<(), _>(source)
            .at("CreateProcessAsUserW")
            .at("spawn Linux guest")
            .expect_err("startup failed");
        assert_eq!(error.kind(), kind);
        assert!(Error::source(&error).is_some());
        let formatted = message("Runtime guest start failed", &error);
        assert!(formatted.starts_with(
            "Runtime guest start failed: spawn Linux guest: CreateProcessAsUserW: Windows error 5 (0x00000005):"
        ));
    }

    #[test]
    fn rejection_requires_a_validated_linux_request_and_no_started_attempt() {
        let error = io::Error::other("private service error");
        let mut reply = StartupRejection::default();
        assert_eq!(reply.code(&error), None);
        reply.accept_linux();
        assert_eq!(reply.code(&error), Some("linux_startup"));
        reply.before_started();
        assert_eq!(reply.code(&error), None);
    }

    #[test]
    fn rejection_uses_the_deepest_known_stage_without_private_error_text() {
        let error = Err::<(), _>(io::Error::other(
            "private D:\\user\\file S-1-5-21-1-2-3-1001\nWindows error 5",
        ))
        .at("prepare Linux WFP filters")
        .at("spawn Linux guest")
        .unwrap_err();
        let mut reply = StartupRejection::default();
        reply.accept_linux();
        let code = reply.code(&error).unwrap();
        assert_eq!(code, "linux_network_policy");
        let frame = serde_json::to_string(&crate::protocol::Event::Rejected {
            code: code.to_owned(),
        })
        .unwrap();
        assert!(!frame.contains("private"));
        assert!(!frame.contains("S-1-5"));
        assert!(!frame.contains("Windows error"));
        let error = Err::<(), _>(error).at("unrecognized stage").unwrap_err();
        assert_eq!(reply.code(&error), Some("linux_network_policy"));
        let unknown = Err::<(), _>(io::Error::other("private"))
            .at("unknown private stage")
            .unwrap_err();
        assert_eq!(reply.code(&unknown), Some("linux_startup"));
    }

    fn code_of(error: io::Error) -> Option<&'static str> {
        let error = Err::<(), _>(error)
            .at("prepare Linux restricted identity")
            .at("spawn Linux guest")
            .unwrap_err();
        let mut reply = StartupRejection::default();
        reply.accept_linux();
        reply.code(&error)
    }

    #[test]
    fn every_guest_identity_stage_keeps_its_own_public_code() {
        use stage::*;
        for (name, code) in [
            (RESOLVE_ACCOUNT, "linux_identity"),
            (ALLOCATE_LOGON, "linux_logon"),
            (CREATE_LOGON, "linux_logon"),
            (VERIFY_IDENTITY, "linux_token"),
            (RESTRICT_TOKEN, "linux_token"),
            (VERIFY_TOKEN, "linux_token"),
            (VERIFY_TOKEN_ACCESS, "linux_token"),
            (HARDEN_TOKEN, "linux_token"),
            (PUBLISH_PROCESS, "linux_token"),
            (VERIFY_HELPER_LOGON, "linux_token"),
            (HELPER_REFUSED, "linux_helper_account"),
            (VERIFY_HELPER, "linux_helper_account"),
            (VERIFY_HELPER_GROUPS, "linux_helper_account"),
            (ADOPT_HELPER, "linux_helper_conflict"),
            (HELPER_LOGON, "linux_helper_logon"),
            (HELPER_PLATFORM, "linux_helper_domain_controller"),
        ] {
            assert_eq!(linux_stage(name), Some(code), "{name}");
            let error = Err::<(), _>(io::Error::from_raw_os_error(5))
                .at(name)
                .unwrap_err();
            assert_eq!(code_of(error), Some(code), "{name}");
        }
    }

    #[test]
    fn stages_inside_the_storage_have_their_own_code_whatever_went_wrong_there() {
        for (name, code) in [
            (stage::DRIVES_HIDDEN, "linux_storage_drives"),
            (stage::STORAGE_CHARACTERS, "linux_storage_characters"),
            (stage::INSTALL_CHARACTERS, "linux_install_characters"),
        ] {
            let error = Err::<(), _>(io::Error::from_raw_os_error(3))
                .at(name)
                .at("prepare Linux storage")
                .unwrap_err();
            assert_eq!(code_of(error), Some(code));
        }
    }

    /// `steps` from the innermost out.
    fn resolving(error: io::Error, steps: &[&'static str]) -> io::Error {
        let mut result = Err::<(), _>(error);
        for &step in steps {
            result = result.at(step);
        }
        result.at(stage::RESOLVE_ACCOUNT).unwrap_err()
    }

    #[test]
    fn only_policy_refusals_inside_helper_steps_blame_company_policy() {
        use stage::*;
        for step in [READ_HELPER, CREATE_HELPER, RECORD_HELPER, CONFIGURE_HELPER] {
            assert_eq!(linux_stage(step), None, "{step}");
            let internal = resolving(io::Error::from_raw_os_error(87), &[step]);
            assert_eq!(code_of(internal), Some("linux_identity"), "{step}");
            let refused = resolving(io::Error::from_raw_os_error(5), &[HELPER_REFUSED, step]);
            assert_eq!(code_of(refused), Some("linux_helper_account"), "{step}");
        }
        let conflict = resolving(io::Error::other("private"), &[ADOPT_HELPER, CREATE_HELPER]);
        assert_eq!(code_of(conflict), Some("linux_helper_conflict"));
        let controller = resolving(io::Error::other("private"), &[HELPER_PLATFORM]);
        assert_eq!(code_of(controller), Some("linux_helper_domain_controller"));
    }

    #[test]
    fn only_a_policy_refused_logon_blames_company_policy() {
        let internal = Err::<(), _>(io::Error::from_raw_os_error(1314))
            .at(stage::CREATE_LOGON)
            .unwrap_err();
        assert_eq!(code_of(internal), Some("linux_logon"));
        let refused = Err::<(), _>(io::Error::from_raw_os_error(1385))
            .at(stage::HELPER_LOGON)
            .at(stage::CREATE_LOGON)
            .unwrap_err();
        assert_eq!(code_of(refused), Some("linux_helper_logon"));
        assert_eq!(linux_stage(stage::HELPER_BATCH_LOGON), None);
        let unexpected = Err::<(), _>(io::Error::from_raw_os_error(87))
            .at(stage::HELPER_BATCH_LOGON)
            .at(stage::CREATE_LOGON)
            .unwrap_err();
        assert_eq!(code_of(unexpected), Some("linux_logon"));
        let unknown = Err::<(), _>(io::Error::other("private S-1-5-21-1-2-3-1001"))
            .at(stage::RESOLVE_ACCOUNT)
            .unwrap_err();
        assert_eq!(code_of(unknown), Some("linux_identity"));
    }

    #[test]
    fn a_text_that_names_a_path_is_left_out_of_the_event_log() {
        let folder = tempfile::tempdir().unwrap();
        let missing = folder.path().join("private");
        let error = tempfile::NamedTempFile::new_in(&missing).unwrap_err();
        assert!(error.to_string().contains("private"));
        let kind = error.kind();
        let error = without_text(error);
        assert_eq!(error.kind(), kind);
        assert!(!message("start failed", &error).contains("private"));
        let native = without_text(io::Error::from_raw_os_error(5));
        assert_eq!(native.raw_os_error(), Some(5));
    }

    #[test]
    fn event_messages_are_bounded_and_have_no_control_characters() {
        let error = io::Error::other(format!("bad\n\r\t\0{}", "文".repeat(5000)));
        let formatted = message("Runtime guest start failed", &error);
        assert_eq!(formatted.chars().count(), MAX_MESSAGE_CHARS);
        assert!(!formatted.chars().any(char::is_control));
    }

    #[test]
    fn normal_client_disconnects_are_quiet_but_startup_failures_are_not() {
        for stage in [READ_START_REQUEST, SEND_STARTED] {
            for kind in [
                io::ErrorKind::UnexpectedEof,
                io::ErrorKind::BrokenPipe,
                io::ErrorKind::ConnectionReset,
                io::ErrorKind::ConnectionAborted,
            ] {
                let error = Err::<(), _>(io::Error::from(kind)).at(stage).unwrap_err();
                assert!(!should_report(&error));
            }
            for code in [109, 232, 233, 995] {
                let error = Err::<(), _>(io::Error::from_raw_os_error(code))
                    .at(stage)
                    .unwrap_err();
                assert!(!should_report(&error));
            }
            let error = Err::<(), _>(io::Error::from(io::ErrorKind::InvalidData))
                .at(stage)
                .unwrap_err();
            assert!(should_report(&error));
        }
        let error = Err::<(), _>(io::Error::from(io::ErrorKind::UnexpectedEof))
            .at("open Linux storage")
            .unwrap_err();
        assert!(should_report(&error));
    }

    #[test]
    fn rate_limit_caps_each_window_and_recovers_without_an_unbounded_queue() {
        let mut limit = RateLimit::new();
        let now = Instant::now();
        for _ in 0..MAX_PER_WINDOW {
            assert!(limit.allow(now));
        }
        assert!(!limit.allow(now));
        assert!(!limit.allow(now + RATE_WINDOW - Duration::from_millis(1)));
        assert!(limit.allow(now + RATE_WINDOW));
    }
}
