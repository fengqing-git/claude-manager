//! What the official `agy login` says while somebody signs in with it, by the words of 1.6.6
//! (`scripts/agy`): first the address of Google's page, and why it came to nothing at the end.

use bytes::Bytes;
use cm_model::plain_text::plain_line;
use cm_proto::{ApiError, ErrorCode, ProviderProblem, ProviderSignIn};
use tokio_util::sync::CancellationToken;
use url::Url;

use super::look::account_in;
use super::switched_off::{suspension, switched_off};
use super::{MAX_WORDS, refusal};
use crate::guest_browser::validate_url;
use crate::runtime::{AgyLogin, AgyLoginWay, AgySaid};

/// Of what it prints before the page; more than its few lines is not looked at.
const MAX_SAID: usize = 64 * 1024;

/// How a sign-in ends without anybody signed in.
#[derive(Debug)]
pub(super) enum End {
    /// Shown until the person tries again or gives up.
    Failed(ApiError),
    /// Nothing to show: Linux stopped, or somebody ended the program.
    Gone,
}

impl From<ApiError> for End {
    fn from(error: ApiError) -> Self {
        match error.code {
            ErrorCode::InstanceNotRunning => Self::Gone,
            _ => Self::Failed(error),
        }
    }
}

/// The program as it runs, for the account with this command.
pub(super) struct Login {
    program: AgyLogin,
    /// By what it says itself once it named the page.
    way: AgyLoginWay,
    account: String,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

impl Login {
    pub(super) fn new(program: AgyLogin, way: AgyLoginWay, account: String) -> Self {
        Self {
            program,
            way,
            account,
            stdout: Vec::new(),
            stderr: Vec::new(),
        }
    }

    pub(super) fn lines(&self) -> tokio::sync::mpsc::Sender<secrecy::SecretString> {
        self.program.lines.clone()
    }

    /// Where it finds no screen it has the page show a code, whatever it was asked for.
    pub(super) fn way(&self) -> AgyLoginWay {
        self.way
    }

    /// Done once the program is gone, which is a moment after nobody has this any more.
    pub(super) fn gone(&self) -> CancellationToken {
        self.program.gone.clone()
    }

    /// Until it says where the person signs in.
    pub(super) async fn page(&mut self) -> Result<Url, End> {
        loop {
            if let Some(page) = page(&self.stdout) {
                if brings_code(&page) {
                    self.way = AgyLoginWay::Code;
                }
                return Ok(page);
            }
            if self.next().await? {
                return Err(self.failed("agy did not say where to sign in"));
            }
        }
    }

    /// Until somebody signed in: who, as far as it says.
    pub(super) async fn signed_in(&mut self) -> Result<ProviderSignIn, End> {
        while !self.next().await? {}
        let said = [&*self.stderr, b"\n", &*self.stdout].concat();
        Ok(account_in(&String::from_utf8_lossy(&said)))
    }

    /// Whether it is over, and well.
    async fn next(&mut self) -> Result<bool, End> {
        match self.program.said.recv().await {
            Some(AgySaid::Stdout(bytes)) => keep(&mut self.stdout, &bytes),
            Some(AgySaid::Stderr(bytes)) => keep(&mut self.stderr, &bytes),
            Some(AgySaid::Ended { is_signed_in: true }) => return Ok(true),
            Some(AgySaid::Ended {
                is_signed_in: false,
            }) => {
                let said = String::from_utf8_lossy(&self.stderr).into_owned();
                return Err(ended(&said, self.way, &self.account));
            }
            // The connection to Linux is gone.
            None => return Err(End::Gone),
        }
        Ok(false)
    }

    fn failed(&self, words: &str) -> End {
        failed("other", words, &self.account)
    }
}

/// The last of it, where that is too much.
fn keep(said: &mut Vec<u8>, bytes: &Bytes) {
    said.extend_from_slice(bytes);
    if said.len() > MAX_SAID {
        said.drain(..said.len() - MAX_SAID);
    }
}

/// It stands on a line of its own, which has to be there to its end.
fn page(said: &[u8]) -> Option<Url> {
    let end = said.iter().rposition(|byte| *byte == b'\n')?;
    let said = String::from_utf8_lossy(&said[..end]);
    let mut words = said.lines().map(str::trim);
    words.find_map(|line| {
        let page = line
            .starts_with("https://")
            .then(|| validate_url(line).ok());
        page.flatten()
    })
}

/// Whether whoever signs in there gets a code to bring back: a page that ends the sign-in by
/// itself comes back to this computer.
fn brings_code(page: &Url) -> bool {
    let mut words = page.query_pairs();
    let back = words.find_map(|(key, back)| (key == "redirect_uri").then_some(back));
    let back = back.and_then(|back| Url::parse(&back).ok());
    back.is_some_and(|back| !matches!(back.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")))
}

/// Why, by the last line that says so.
fn ended(stderr: &str, way: AgyLoginWay, account: &str) -> End {
    let line = stderr
        .lines()
        .filter_map(|line| line.trim().strip_prefix("Error: "))
        .next_back();
    // With 127 our own launcher says why, in a line without a mark.
    let last = || stderr.lines().rev().find(|line| !line.trim().is_empty());
    let words = line.or_else(last).unwrap_or("agy ended").trim();
    if words.starts_with("login cancelled") {
        return End::Gone;
    }
    // Nobody is signed in then, so it is no trouble of whoever the account has.
    if let Some(ProviderProblem::Suspended {
        words, appeal_page, ..
    }) = suspension(stderr)
    {
        return End::Failed(switched_off(&words, appeal_page.as_deref(), account));
    }
    let has = |any: &[&str]| any.iter().any(|word| words.contains(word));
    let is_refused = has(&["denied in the browser", "access_denied"]);
    // Google was there, and did not answer in the time that agy gives it.
    let is_slow = has(&["deadline exceeded", "Client.Timeout"]) && !has(&["dial tcp"]);
    // A code that is wrong, too old, or of the page of another sign-in.
    let is_code = way == AgyLoginWay::Code
        && has(&["token exchange failed", "callback state mismatch"])
        && !has(&OF_THE_NETWORK);
    let reason = if is_refused {
        "refused"
    } else if is_slow {
        "slow"
    } else if is_code {
        "code"
    } else {
        "other"
    };
    failed(reason, words, account)
}

const OF_THE_NETWORK: [&str; 9] = [
    "dial tcp",
    "network error",
    "no such host",
    "timeout",
    "connection re",
    "proxyconnect",
    "tls:",
    "x509:",
    "EOF",
];

/// `words` are for the person alone: never in the message, which may be logged.
fn failed(reason: &str, words: &str, account: &str) -> End {
    let detail = plain_line(&without_queries(words), MAX_WORDS);
    let message = "signing in with a Google account failed";
    let error = refusal(ErrorCode::ProviderSignInFailed, message, account);
    End::Failed(
        error
            .with_param("reason", reason)
            .with_param("detail", detail),
    )
}

/// The words with every address cut where its parameters begin: they can let somebody in.
fn without_queries(words: &str) -> String {
    let cut = words.split(' ').map(|word| {
        let is_address = word.contains("://");
        let end = word.find(['?', '#']).filter(|_| is_address);
        end.map_or(word, |end| &word[..end])
    });
    cut.collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str =
        "https://accounts.example.com/o/oauth2/auth?client_id=made-up&state=let-me-in";

    #[test]
    fn the_page_is_the_address_on_a_line_of_its_own() {
        let browser = format!(
            "Opening your browser to sign in with Google... If the browser doesn't open \
             automatically, visit:\n\n  {PAGE}\n\nWaiting for sign-in to complete..."
        );
        let code = format!("Open this URL in a browser to sign in with Google:\n\n  {PAGE}\n");
        let no_screen = format!(
            "Browser sign-in isn't available here (no graphical display available); switching to \
             manual code entry.\n\n{code}\nPaste the authorization code (or full callback URL) and \
             press Enter:\n"
        );
        for said in [browser, code, no_screen] {
            assert_eq!(page(said.as_bytes()).unwrap().as_str(), PAGE);
        }
        // Half of it is not the address of anything.
        let half = format!("Open this URL:\n\n  {}", &PAGE[..40]);
        assert_eq!(page(half.as_bytes()), None);
        assert_eq!(page(b"see https://example.com for help\n"), None);
    }

    /// Its code, `reason` and `detail`; `None` where nothing shows.
    fn told(end: End) -> Option<(ErrorCode, String, String)> {
        let End::Failed(error) = end else {
            return None;
        };
        assert_eq!(error.param("account"), Some("agy2"));
        assert_eq!(error.param("provider"), Some("Antigravity"));
        let param = |key| error.param(key).unwrap_or_default().to_owned();
        Some((error.code, param("reason"), param("detail")))
    }

    #[test]
    fn each_failure_says_why_and_a_sign_in_given_up_shows_none() {
        let offline = "token exchange failed: Post \"https://oauth2.googleapis.com/token\": dial \
                       tcp: lookup oauth2.googleapis.com: Temporary failure in name resolution";
        let wrong = "token exchange failed: oauth2: \"invalid_grant\" \"Malformed auth code.\"";
        // A code, or the address with it, that the page of an earlier sign-in showed.
        let older = "token exchange failed: oauth2: \"invalid_grant\" \"Invalid code verifier.\"";
        let address = "oauth callback state mismatch";
        // Google took the code, and then did not say in time what the account is.
        let slow = "Post \"https://cloudcode.example.com/v1internal:loadCodeAssist\": context \
                    deadline exceeded";
        let slow_code = "token exchange failed: Post \"https://oauth2.example.com/token\": context \
                         deadline exceeded (Client.Timeout exceeded while awaiting headers)";
        let unreached = "token exchange failed: Post \"https://oauth2.example.com/token\": dial tcp \
                         192.0.2.1:443: i/o timeout";
        let denied = "sign-in was denied in the browser (access_denied)";
        let (browser, code) = (AgyLoginWay::Browser, AgyLoginWay::Code);
        for (words, way, reason) in [
            (denied, browser, "refused"),
            (denied, code, "refused"),
            (wrong, code, "code"),
            (older, code, "code"),
            (address, code, "code"),
            (slow, code, "slow"),
            (slow, browser, "slow"),
            (slow_code, code, "slow"),
            (unreached, code, "other"),
            (wrong, browser, "other"),
            (offline, code, "other"),
            (offline, browser, "other"),
        ] {
            let said = format!("E0102 03:04:05 unified_oauth.go:278] something\nError: {words}\n");
            let expected = (ErrorCode::ProviderSignInFailed, reason.into(), words.into());
            assert_eq!(told(ended(&said, way, "agy2")), Some(expected), "{words}");
        }
        for words in [
            "login cancelled",
            "login cancelled: no authorization code was entered",
        ] {
            assert!(told(ended(&format!("Error: {words}\n"), browser, "agy2")).is_none());
        }
        let (_, reason, detail) = told(ended("agy is not installed yet\n", code, "agy2")).unwrap();
        assert_eq!(
            (reason.as_str(), detail.as_str()),
            ("other", "agy is not installed yet")
        );
    }

    #[test]
    fn whoever_google_switched_off_learns_that_and_where_to_appeal() {
        // As people posted it, and with a page, should it ever name one.
        let words = "Eligibility check failed: PERMISSION_DENIED (code 403): This service has \
                     been disabled in this account for violation of Terms of Service. Please \
                     submit an appeal to continue using this product.";
        let with_page = format!("{words} See https://support.example.com/appeal.");
        let page = Some("https://support.example.com/appeal");
        for (words, page) in [(words, None), (&*with_page, page)] {
            let ended = ended(&format!("Error: {words}\n"), AgyLoginWay::Code, "agy2");
            let End::Failed(error) = ended else {
                panic!("it shows");
            };
            assert_eq!(error.code, ErrorCode::ProviderSuspended);
            assert_eq!(error.param("detail"), Some(words));
            assert_eq!(error.param("page"), page);
            assert_eq!(error.param("account"), Some("agy2"));
        }
    }

    #[test]
    fn a_page_that_does_not_come_back_here_shows_a_code() {
        let back = |to: &str| {
            let mut page = Url::parse(PAGE).unwrap();
            page.query_pairs_mut().append_pair("redirect_uri", to);
            brings_code(&page)
        };
        assert!(back("https://antigravity.example.com/oauth-callback"));
        for here in ["localhost:45727", "127.0.0.1:45727", "[::1]:45727"] {
            assert!(!back(&format!("http://{here}/auth/callback")), "{here}");
        }
        assert!(!brings_code(&Url::parse(PAGE).unwrap()), "it does not say");
    }

    #[test]
    fn an_address_in_the_words_loses_what_lets_somebody_in() {
        let said = format!("Error: could not open {PAGE} (why?)\n");
        let (_, _, detail) = told(ended(&said, AgyLoginWay::Browser, "agy2")).unwrap();
        let left = "could not open https://accounts.example.com/o/oauth2/auth (why?)";
        assert_eq!(detail, left);
    }
}
