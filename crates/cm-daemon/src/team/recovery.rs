//! Failures that tend to pass by themselves.

/// Words of failures that tend to pass by themselves: the organization check of a sign-in,
/// the network, an overloaded or failing server.
pub(crate) fn is_transient(said: &str) -> bool {
    const PASSING: [&str; 30] = [
        "unable to verify organization",
        "rate_limit_error",
        "rate limit exceeded",
        "too many requests",
        "api error: 429",
        "econnreset",
        "etimedout",
        "econnrefused",
        "enotfound",
        "eai_again",
        "socket hang up",
        "network error",
        "network is unreachable",
        "fetch failed",
        "connection error",
        "connection reset",
        "connection refused",
        "connection closed",
        "stream disconnected",
        "error sending request",
        "timed out",
        "overloaded",
        "internal server error",
        "bad gateway",
        "service unavailable",
        "gateway timeout",
        "temporarily unavailable",
        "try again later",
        "api error: 5",
        "api error: 529",
    ];
    let lowered = said.to_lowercase();
    PASSING.iter().any(|phrase| lowered.contains(phrase))
        || ["500", "502", "503", "504", "529"].iter().any(|code| {
            lowered.contains(&format!("status {code}"))
                || lowered.contains(&format!("status code {code}"))
                || lowered.contains(&format!("http {code}"))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_and_server_errors_pass_but_other_failures_do_not() {
        for said in [
            "API Error: 529 {\"type\":\"overloaded_error\"}",
            "API Error: 500 Internal server error",
            "request failed with status code 503",
            "stream disconnected before completion: error sending request",
            "TypeError: fetch failed",
            "read ECONNRESET",
        ] {
            assert!(is_transient(said), "{said}");
        }
        for said in [
            "Invalid model name",
            "TypeError: x is undefined",
            "Please run /login",
            "exit code 1",
        ] {
            assert!(!is_transient(said), "{said}");
        }
    }
}
