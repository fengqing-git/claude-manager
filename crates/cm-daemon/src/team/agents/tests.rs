//! Registering agents on this computer and asking them for their models, with fake programs
//! (small shell scripts in a scratch folder).
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

#[path = "tests_models.rs"]
mod models;

/// What a fake Codex's `app-server` answers `model/list` with.
const CODEX_MODELS: &str = r#"{"id":2,"result":{"data":[{"id":"gpt-a","displayName":"GPT A","hidden":false,"supportedReasoningEfforts":[{"reasoningEffort":"low"},{"reasoningEffort":"high"}],"defaultReasoningEffort":"low","isDefault":true},{"id":"gpt-b","displayName":"GPT B","hidden":false,"supportedReasoningEfforts":[{"reasoningEffort":"low"},{"reasoningEffort":"medium"}],"isDefault":false}],"nextCursor":null}}"#;
/// What a fake Claude Code answers `initialize` with; the account is never read.
const CLAUDE_MODELS: &str = r#"{"type":"control_response","response":{"subtype":"success","request_id":"cm-models","response":{"account":{"email":"never@example.invalid"},"models":[{"value":"default","displayName":"Default","supportsEffort":true,"supportedEffortLevels":["low","high"]},{"value":"haiku","displayName":"Haiku","supportsEffort":false}]}}}"#;

/// A fake agent: answers `--version`, sign-in checks and what asks for its models; counts any
/// other run in `control`.
pub(super) fn fake(control: &Path, name: &str) -> PathBuf {
    std::fs::create_dir_all(control).unwrap();
    let program = control.join(name);
    let script = format!(
        "#!/bin/sh\n\
         CONTROL='{control}'\n\
         case \"$1\" in --version) echo '{name} 9.9.9'; exit 0;; login|auth) cat \"$CONTROL/login\" >&2 2>/dev/null || echo '{{\"loggedIn\": true}}'; exit 0;; esac\n\
         case \"$1\" in app-server) read -r l; echo '{{\"id\":1,\"result\":{{}}}}'; read -r l; read -r l; echo '{CODEX_MODELS}'; cat > /dev/null; exit 0;; esac\n\
         case \"$1\" in models) echo 'Fetching available models...' >&2; printf 'agy-fast\\tAgy Fast\\nagy-deep\\tAgy Deep\\n'; exit 0;; --help) echo '  --effort   Reasoning effort (low|high)' >&2; exit 0;; esac\n\
         case \"$*\" in *--strict-mcp-config*) read -r l; echo '{CLAUDE_MODELS}'; cat > /dev/null; exit 0;; esac\n\
         n=$(cat \"$CONTROL/count\" 2>/dev/null || echo 0); n=$((n+1)); echo $n > \"$CONTROL/count\"\n\
         exit 0\n",
        control = control.display(),
    );
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    program
}
