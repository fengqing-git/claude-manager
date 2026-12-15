//! `cm-daemon presence-check`: shows the system's verification dialog once, worded as adding a
//! phone, turning phone remote on or turning a phone's switches on would word it, through the
//! same gate, and prints the answer. It
//! touches no account, phone, pairing or setting: it is for trying the dialog on a real
//! computer, which tests can't.

use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use cm_model::{Language, LanguagePreference};
use tokio_util::sync::CancellationToken;

use super::{Checked, Confirmed, Gate, Purpose, System, reason};
use crate::remote::switches::Raised;

const USAGE: &str = "usage: cm-daemon presence-check \
                     [--purpose add-phone|turn-on|send|answer|full-access|start-stop|all] \
                     [--phone NAME] [--language en|zh-TW|zh-CN|ja] [--close-after SECONDS]";

struct Request {
    purpose: Purpose,
    phone: String,
    language: Language,
    close_after: Option<Duration>,
}

pub(crate) fn run(args: &[String]) -> ExitCode {
    let request = match parse(args) {
        Ok(request) => request,
        Err(problem) => {
            eprintln!("cm-daemon: {problem}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("cm-daemon: could not start: {error}");
            return ExitCode::FAILURE;
        }
    };
    runtime.block_on(check(request))
}

async fn check(request: Request) -> ExitCode {
    let text = reason(request.purpose, &request.phone, request.language);
    println!("Asking the system: {text}");
    let gate = Gate::new(Arc::new(System));
    let Ok(asking) = gate.begin() else {
        return ExitCode::FAILURE;
    };
    let closed = CancellationToken::new();
    if let Some(after) = request.close_after {
        let closing = closed.clone();
        tokio::spawn(async move {
            tokio::time::sleep(after).await;
            closing.cancel();
        });
    }
    match asking.confirm(&text, &closed).await {
        Checked::Confirmed(Confirmed::BySystem) => {
            println!("Answer: verified, the system confirmed the owner of this login");
            ExitCode::SUCCESS
        }
        Checked::Confirmed(Confirmed::InAppOnly) => {
            println!(
                "Answer: unavailable, this computer has nothing to verify with \
                 (the app's own confirmation would stand alone, marked unverified)"
            );
            ExitCode::FAILURE
        }
        Checked::Ended => {
            println!("Answer: none, this program closed the dialog as asked");
            ExitCode::FAILURE
        }
        Checked::Refused(refusal) => {
            let why = refusal
                .error
                .param("reason")
                .map(|reason| format!(" ({reason})"))
                .unwrap_or_default();
            println!("Answer: {}{why}", refusal.error.code);
            ExitCode::FAILURE
        }
    }
}

fn parse(args: &[String]) -> Result<Request, String> {
    let mut request = Request {
        purpose: Purpose::AddPhone,
        phone: "Mika 的 Pixel".to_owned(),
        language: LanguagePreference::System.resolve(cm_platform::system_locale().as_deref()),
        close_after: None,
    };
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        let value = args.next().ok_or_else(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--purpose" => {
                request.purpose = match value.as_str() {
                    "add-phone" => Purpose::AddPhone,
                    "turn-on" => Purpose::TurnOn,
                    "developer-mode" => Purpose::DeveloperMode,
                    "send" => Purpose::Raise(Raised {
                        send: true,
                        ..Raised::default()
                    }),
                    "answer" => Purpose::Raise(Raised {
                        answer: true,
                        ..Raised::default()
                    }),
                    "full-access" => Purpose::Raise(Raised::FULL_ACCESS),
                    "start-stop" => Purpose::Raise(Raised {
                        start_stop: true,
                        ..Raised::default()
                    }),
                    "terminal" => Purpose::Raise(Raised {
                        terminal: true,
                        ..Raised::default()
                    }),
                    "all" => Purpose::Raise(Raised {
                        send: true,
                        answer: true,
                        full_access: true,
                        start_stop: true,
                        terminal: true,
                    }),
                    other => return Err(format!("unknown purpose {other:?}")),
                }
            }
            "--phone" => request.phone.clone_from(value),
            "--language" => {
                request.language = match value.as_str() {
                    "en" => Language::En,
                    "zh-TW" => Language::ZhTw,
                    "zh-CN" => Language::ZhCn,
                    "ja" => Language::Ja,
                    other => return Err(format!("unknown language {other:?}")),
                }
            }
            "--close-after" => {
                let seconds: u64 = value
                    .parse()
                    .map_err(|_| format!("--close-after takes whole seconds, not {value:?}"))?;
                request.close_after = Some(Duration::from_secs(seconds));
            }
            other => return Err(format!("unknown option {other:?}")),
        }
    }
    Ok(request)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|arg| (*arg).to_owned()).collect()
    }

    #[test]
    fn reads_its_options() {
        let request = parse(&args(&[
            "--purpose",
            "full-access",
            "--phone",
            "Pixel",
            "--language",
            "ja",
            "--close-after",
            "3",
        ]))
        .unwrap();
        assert_eq!(request.purpose, Purpose::Raise(Raised::FULL_ACCESS));
        assert_eq!(request.phone, "Pixel");
        assert_eq!(request.language, Language::Ja);
        assert_eq!(request.close_after, Some(Duration::from_secs(3)));
        for bad in [
            &["--purpose"][..],
            &["--purpose", "remove"],
            &["--purpose", "pair"],
            &["--close-after", "soon"],
            &["--yes", "1"],
        ] {
            assert!(parse(&args(bad)).is_err(), "{bad:?}");
        }
    }
}
