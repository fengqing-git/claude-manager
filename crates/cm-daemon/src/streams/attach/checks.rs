//! What a client may ask of a session: argument and terminal limits.

use cm_proto::{
    ApiError, AttachParams, MAX_ARGS, MAX_ARGS_BYTES, Program, TerminalEnv, TtyRequest,
};

const MAX_ENV_VALUE_LEN: usize = 128;
const MAX_SWITCH_LEN: usize = 8;
const MAX_ORIGIN_CHARS: usize = 128;
const MAX_TERMINAL_SIDE: u16 = 2000;

pub(super) fn validate(params: &AttachParams) -> Result<(), ApiError> {
    let invalid = |message: &str| Err(ApiError::invalid_request(message));
    let args: &[String] = match &params.program {
        Program::Claude { args } => args,
        Program::Shell { argv: Some(argv) } if argv.is_empty() => {
            return invalid("the command is empty");
        }
        Program::Shell { argv: Some(argv) } => argv,
        Program::Shell { argv: None } => &[],
    };
    let total: usize = args.iter().map(String::len).sum();
    if args.len() > MAX_ARGS || total > MAX_ARGS_BYTES {
        return invalid("the command line is too long");
    }
    if args.iter().any(|arg| arg.contains('\0')) {
        return invalid("arguments may not contain NUL characters");
    }
    if let Some(tty) = &params.tty
        && !is_valid_tty(tty)
    {
        return invalid("invalid terminal size or type");
    }
    if !is_valid_env(&params.env) {
        return invalid("invalid terminal environment");
    }
    if params.origin.chars().count() > MAX_ORIGIN_CHARS
        || params.origin.chars().any(char::is_control)
    {
        return invalid("invalid session origin");
    }
    Ok(())
}

fn is_valid_tty(tty: &TtyRequest) -> bool {
    let sides = 1..=MAX_TERMINAL_SIDE;
    sides.contains(&tty.cols)
        && sides.contains(&tty.rows)
        && tty.term.len() <= 64
        && tty
            .term
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+'))
}

fn is_valid_env(env: &TerminalEnv) -> bool {
    let is_text = [&env.colorterm, &env.term_program, &env.term_program_version]
        .into_iter()
        .flatten()
        .all(|value| {
            value.len() <= MAX_ENV_VALUE_LEN && value.bytes().all(|b| (0x20..0x7f).contains(&b))
        });
    // Claude Code's renderer switches take a short word such as `1` or `0`.
    let is_switch = [
        &env.claude_code_no_flicker,
        &env.claude_code_disable_alternate_screen,
        &env.claude_code_alt_screen_full_repaint,
    ]
    .into_iter()
    .flatten()
    .all(|value| {
        (1..=MAX_SWITCH_LEN).contains(&value.len())
            && value.bytes().all(|b| b.is_ascii_alphanumeric())
    });
    is_text && is_switch
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renderer_switches_are_short_words() {
        let with = |value: &str| TerminalEnv {
            claude_code_no_flicker: Some(value.to_owned()),
            ..TerminalEnv::default()
        };
        for accepted in ["0", "1", "true"] {
            assert!(is_valid_env(&with(accepted)), "{accepted}");
        }
        for refused in ["", "1 ", "1;rm", "123456789", "é"] {
            assert!(!is_valid_env(&with(refused)), "{refused:?}");
        }
        assert!(!is_valid_env(&TerminalEnv {
            claude_code_alt_screen_full_repaint: Some("$(x)".into()),
            ..TerminalEnv::default()
        }));
        assert!(is_valid_env(&TerminalEnv {
            colorterm: Some("truecolor".into()),
            ..TerminalEnv::default()
        }));
    }
}
