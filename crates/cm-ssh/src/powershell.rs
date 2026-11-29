//! Windows PowerShell command lines that both default shells of Windows' OpenSSH, cmd.exe
//! and PowerShell, pass on unchanged: the script travels base64-encoded (UTF-16LE) in
//! `-EncodedCommand`, so the outer shell only ever sees plain words. Text too long for the
//! line (cmd.exe takes at most 8191 characters) goes ahead of the script's input instead.

use base64::Engine;
use bytes::Bytes;

/// cmd.exe's longest command line.
pub const MAX_LINE: usize = 8191;

const PREFIX: &str = "powershell -NoProfile -NonInteractive -EncodedCommand ";

/// Ahead of every script: no progress records (they would reach stderr as CLIXML); errors as
/// text, which Windows PowerShell only writes as CLIXML for an encoded command because of an
/// internal flag that is reset here (best effort); UTF-8 for input, output and the native
/// programs the script starts. No cmdlets: the first one from a module costs about half a
/// second of loading, so scripts here call .NET directly where they can.
const SETUP: &str = r"$ProgressPreference = 'SilentlyContinue'
try { & { $flags = [Reflection.BindingFlags]'NonPublic,Instance'; $console = $Host.GetType().GetField('externalHostRef', $flags).GetValue($Host); $console = $console.GetType().GetProperty('Value', $flags).GetValue($console); $console.GetType().GetField('wasInitialCommandEncoded', $flags).SetValue($console, $false) } } catch {}
[Console]::InputEncoding = [Console]::OutputEncoding = $OutputEncoding = [Text.UTF8Encoding]::new($false)
";

/// `text` as a single-quoted PowerShell string. PowerShell also ends such a string at the
/// typographic single quotes, so every kind is doubled.
pub fn literal(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('\'');
    for character in text.chars() {
        if matches!(
            character,
            '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}'
        ) {
            quoted.push(character);
        }
        quoted.push(character);
    }
    quoted.push('\'');
    quoted
}

/// The command line running `script` (after the setup) in Windows PowerShell.
pub fn command(script: &str) -> String {
    let source = format!("{SETUP}{script}");
    let utf16: Vec<u8> = source.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let encoded = base64::engine::general_purpose::STANDARD.encode(utf16);
    format!("{PREFIX}{encoded}")
}

/// Values a script reads from its input before anything else, as `$cmArgs`.
#[derive(Debug, Clone)]
pub struct Arguments {
    /// Script lines that read exactly `stdin` and split it into `$cmArgs`.
    pub reader: String,
    /// What to send first on the command's input.
    pub stdin: Bytes,
}

/// `values` (without NUL characters) for a script: the reader takes exactly their bytes off
/// the input, unbuffered, so whatever follows stays for the script and the programs it starts.
pub fn arguments(values: &[&str]) -> Arguments {
    let joined = values.join("\0");
    let length = joined.len();
    let reader = format!(
        "$cmArgs = @(& {{ $in = [Console]::OpenStandardInput(); $bytes = [byte[]]::new({length}); $read = 0\n\
         while ($read -lt {length}) {{ $count = $in.Read($bytes, $read, {length} - $read); if ($count -le 0) {{ exit 1 }}; $read += $count }}\n\
         [Text.Encoding]::UTF8.GetString($bytes).Split([char]0) }})\n"
    );
    Arguments {
        reader,
        stdin: Bytes::from(joined.into_bytes()),
    }
}

/// A path on the server as Windows programs take it: `/C:/x` (how SFTP spells it) becomes
/// `C:/x`, and `~` or `~/x` becomes relative to the home folder, where commands start.
pub fn native_path(path: &str) -> String {
    let unified = path.replace('\\', "/");
    let unified = match unified.as_bytes() {
        [b'/', drive, b':', ..] if drive.is_ascii_alphabetic() => unified[1..].to_owned(),
        _ => unified,
    };
    match unified.as_str() {
        "~" => ".".to_owned(),
        other => other.strip_prefix("~/").unwrap_or(other).to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literals_double_every_kind_of_single_quote() {
        assert_eq!(literal("plain"), "'plain'");
        assert_eq!(literal(""), "''");
        assert_eq!(literal("it's"), "'it''s'");
        assert_eq!(literal("a\u{2019}b"), "'a\u{2019}\u{2019}b'");
        assert_eq!(literal("$x `y` \"z\""), "'$x `y` \"z\"'");
    }

    #[test]
    fn the_line_is_plain_words_whatever_the_script() {
        let line = command("Write-Output 'a & b | c > d'; \"%PATH%\" ^ ! 中文");
        let encoded = line.strip_prefix(PREFIX).unwrap();
        assert!(
            encoded
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'='))
        );
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .unwrap();
        let units: Vec<u16> = decoded
            .chunks(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        let script = String::from_utf16(&units).unwrap();
        assert!(script.starts_with(SETUP));
        assert!(script.ends_with("Write-Output 'a & b | c > d'; \"%PATH%\" ^ ! 中文"));
    }

    #[test]
    fn arguments_go_ahead_of_the_input_with_their_exact_length() {
        let arguments = arguments(&["C:/a b", "中文"]);
        assert_eq!(&arguments.stdin[..], "C:/a b\0中文".as_bytes());
        assert!(arguments.reader.contains("[byte[]]::new(13);"));
        assert!(arguments.reader.contains("$cmArgs ="));
    }

    #[test]
    fn server_paths_become_windows_paths() {
        assert_eq!(native_path("/C:/Users/me/a.txt"), "C:/Users/me/a.txt");
        assert_eq!(native_path(r"C:\Users\me"), "C:/Users/me");
        assert_eq!(native_path("~"), ".");
        assert_eq!(native_path("~/x y"), "x y");
        assert_eq!(native_path(r"~\x"), "x");
        assert_eq!(native_path("relative/p"), "relative/p");
        assert_eq!(native_path("/srv"), "/srv");
    }
}
