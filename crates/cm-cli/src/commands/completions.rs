//! `cm completions <shell>`: a completion script, with descriptions in the user's language.

use std::io::{self, Write};

use cm_proto::ApiError;

use crate::app::Failure;
use crate::cli::{self, CompletionShell};
use crate::i18n;

pub(crate) async fn run(shell: CompletionShell) -> Result<i32, Failure> {
    let language = i18n::preferred_language()
        .await
        .unwrap_or_else(i18n::system_language);
    // The script completes the name the program was started as: cm or claude-manager.
    let bin_name = std::env::args_os()
        .next()
        .and_then(|program| {
            std::path::Path::new(&program)
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_owned)
        })
        .filter(|name| name == "claude-manager")
        .unwrap_or_else(|| "cm".to_owned());
    let mut command = cli::command(language, &bin_name);
    // clap_complete panics when it can't write, as when the reader quit early (`| head`);
    // writing a finished script ourselves turns that into an ordinary end.
    let mut script = Vec::new();
    clap_complete::generate(
        clap_complete::Shell::from(shell),
        &mut command,
        bin_name,
        &mut script,
    );
    match io::stdout().lock().write_all(&script) {
        Ok(()) => Ok(0),
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(0),
        Err(error) => Err(Failure::Api(ApiError::internal(error.to_string()))),
    }
}
