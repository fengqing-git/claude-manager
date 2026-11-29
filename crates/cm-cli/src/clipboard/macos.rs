//! Through `pbcopy`, by absolute path, with a UTF-8 locale so text outside ASCII survives.

use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, Stdio};

const PBCOPY: &str = "/usr/bin/pbcopy";
const UTF8_LOCALE: &str = "en_US.UTF-8";

pub(super) fn is_available() -> bool {
    Path::new(PBCOPY).is_file()
}

pub(super) fn write(text: &str) -> io::Result<()> {
    let mut command = Command::new(PBCOPY);
    command
        .env_clear()
        .env("LANG", UTF8_LOCALE)
        .env("LC_ALL", UTF8_LOCALE)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = cm_platform::spawn_std_child(&mut command)?;
    let written = match child.stdin.take() {
        // Dropping stdin ends the input, so pbcopy can finish.
        Some(mut stdin) => stdin.write_all(text.as_bytes()),
        None => Err(io::Error::other("pbcopy has no input")),
    };
    let status = child.wait()?;
    written?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("pbcopy ended with {status}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Mac clipboard as it was, put back when the test ends.
    struct Saved(Vec<u8>);

    impl Saved {
        fn take() -> Self {
            Self(paste())
        }
    }

    impl Drop for Saved {
        fn drop(&mut self) {
            let text = String::from_utf8_lossy(&self.0).into_owned();
            let _ = write(&text);
        }
    }

    fn paste() -> Vec<u8> {
        let mut command = Command::new("/usr/bin/pbpaste");
        command.env_clear().env("LANG", UTF8_LOCALE);
        cm_platform::std_child_output(&mut command).unwrap().stdout
    }

    #[test]
    #[ignore = "writes the Mac clipboard (and puts its text back); run with --ignored"]
    fn writes_text_that_pbpaste_reads_back() {
        assert!(is_available());
        let _saved = Saved::take();
        let text = "Claude Manager 剪貼簿測試 ✓\n\tsecond line";
        write(text).unwrap();
        assert_eq!(paste(), text.as_bytes());
    }
}
