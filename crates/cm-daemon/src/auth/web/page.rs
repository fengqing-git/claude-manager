//! The small page the browser shows once it came back: signed in, or why not, in the app's
//! language. Static text only (nothing the request carried is echoed), no scripts, no
//! resources, and a policy that allows only its own style.

use std::sync::LazyLock;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_model::Language;
use cm_proto::WebSignInProblem;
use sha2::{Digest, Sha256};

const STYLE: &str = r#":root{color-scheme:light dark;--page:#f5f5f7;--card:#fff;--text:#1d1d1f;--muted:#6e6e73;--edge:rgba(0,0,0,.06);--ok:#248a3d;--problem:#c4372c}
@media (prefers-color-scheme:dark){:root{--page:#161618;--card:#242426;--text:#f5f5f7;--muted:#a1a1a6;--edge:rgba(255,255,255,.08);--ok:#4fcc76;--problem:#ff7a6e}}
*{box-sizing:border-box;margin:0}
html,body{height:100%}
body{display:grid;place-items:center;padding:24px;background:var(--page);color:var(--text);font:15px/1.55 -apple-system,BlinkMacSystemFont,"Segoe UI",system-ui,sans-serif;-webkit-font-smoothing:antialiased}
main{width:min(100%,380px);padding:36px 32px 28px;border-radius:18px;background:var(--card);box-shadow:0 0 0 1px var(--edge),0 16px 40px -12px rgba(0,0,0,.18);text-align:center;animation:rise .36s cubic-bezier(.2,.8,.2,1) both}
main[data-tone=ok]{--tone:var(--ok)}
main[data-tone=problem]{--tone:var(--problem)}
.mark{display:grid;place-items:center;width:48px;height:48px;margin:0 auto 18px;border-radius:50%;color:var(--tone);background:color-mix(in srgb,var(--tone) 13%,transparent)}
.mark svg{width:24px;height:24px}
h1{font-size:19px;font-weight:600;line-height:1.35;letter-spacing:-.01em;text-wrap:balance}
p{margin-top:8px;color:var(--muted);text-wrap:pretty}
footer{margin-top:28px;font-size:12px;color:var(--muted);opacity:.75}
@keyframes rise{from{opacity:0;transform:translateY(6px) scale(.985)}}
@media (prefers-reduced-motion:reduce){main{animation:none}}"#;

const CHECK: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.25" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12.5l4.5 4.5L19 7.5"/></svg>"#;
const ALERT: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.25" stroke-linecap="round"><path d="M12 7v6"/><path d="M12 17h.01"/></svg>"#;

static POLICY: LazyLock<String> = LazyLock::new(|| {
    let hash = STANDARD.encode(Sha256::digest(STYLE.as_bytes()));
    format!(
        "default-src 'none'; style-src 'sha256-{hash}'; base-uri 'none'; form-action 'none'; \
         frame-ancestors 'none'"
    )
});

/// What the browser is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Outcome {
    SignedIn,
    Failed(WebSignInProblem),
    /// A callback that doesn't belong to the sign-in that waits (wrong or missing state).
    Stray,
    NotFound,
}

pub(super) struct Page {
    status: &'static str,
    body: String,
}

impl Page {
    pub(super) fn new(outcome: Outcome, language: Language) -> Self {
        let texts = texts(language);
        let (status, tone, mark, title, detail) = match outcome {
            Outcome::SignedIn => ("200 OK", "ok", CHECK, texts.signed_in, texts.return_now),
            Outcome::Failed(problem) => {
                let (title, detail) = (texts.problem)(problem);
                ("200 OK", "problem", ALERT, title, detail)
            }
            Outcome::Stray => (
                "400 Bad Request",
                "problem",
                ALERT,
                texts.stray,
                texts.stray_detail,
            ),
            Outcome::NotFound => {
                return Self {
                    status: "404 Not Found",
                    body: String::new(),
                };
            }
        };
        let lang = tag(language);
        Self {
            status,
            body: format!(
                "<!doctype html>\n<html lang=\"{lang}\"><head><meta charset=\"utf-8\">\
                 <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
                 <meta name=\"color-scheme\" content=\"light dark\">\
                 <title>{title} · Claude Manager</title><style>{STYLE}</style></head>\
                 <body><main data-tone=\"{tone}\"><div class=\"mark\" aria-hidden=\"true\">{mark}</div>\
                 <h1>{title}</h1><p>{detail}</p><footer>Claude Manager</footer></main></body></html>\n"
            ),
        }
    }

    /// The whole HTTP/1.1 response.
    pub(super) fn response(&self) -> Vec<u8> {
        let (content_type, policy) = if self.body.is_empty() {
            ("text/plain; charset=utf-8", "default-src 'none'")
        } else {
            ("text/html; charset=utf-8", POLICY.as_str())
        };
        let mut response = format!(
            "HTTP/1.1 {}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\
             Content-Security-Policy: {policy}\r\nCache-Control: no-store\r\n\
             Referrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\n\
             X-Frame-Options: DENY\r\nConnection: close\r\n\r\n",
            self.status,
            self.body.len()
        )
        .into_bytes();
        response.extend_from_slice(self.body.as_bytes());
        response
    }
}

fn tag(language: Language) -> &'static str {
    match language {
        Language::ZhTw => "zh-Hant-TW",
        Language::ZhCn => "zh-Hans-CN",
        Language::En => "en",
        Language::Ja => "ja",
    }
}

struct Texts {
    signed_in: &'static str,
    return_now: &'static str,
    stray: &'static str,
    stray_detail: &'static str,
    problem: fn(WebSignInProblem) -> (&'static str, &'static str),
}

fn texts(language: Language) -> &'static Texts {
    match language {
        Language::ZhTw => &ZH_TW,
        Language::ZhCn => &ZH_CN,
        Language::En => &EN,
        Language::Ja => &JA,
    }
}

static ZH_TW: Texts = Texts {
    signed_in: "已登入 Claude Manager",
    return_now: "可以關閉這個分頁，回到 Claude Manager 了。",
    stray: "這個登入連結已經失效",
    stray_detail: "它不屬於 Claude Manager 正在等待的登入。請回到 Claude Manager 再試一次。",
    problem: |problem| match problem {
        WebSignInProblem::AccessDenied => (
            "已取消登入",
            "沒有完成授權。可以回到 Claude Manager 再試一次。",
        ),
        WebSignInProblem::NoVerifiedEmail => (
            "這個帳號沒有已驗證的 email",
            "請先在 GitHub 或 Google 驗證 email，或回到 Claude Manager 改用 email 驗證碼登入。",
        ),
        WebSignInProblem::AccountBanned => ("這個會員帳戶已停用", "它無法再登入 Claude Manager。"),
        WebSignInProblem::Expired | WebSignInProblem::TimedOut => {
            ("登入已逾時", "請回到 Claude Manager 再試一次。")
        }
        WebSignInProblem::InvalidCode => ("登入沒有完成", "請回到 Claude Manager 再試一次。"),
        WebSignInProblem::ServerUnreachable => (
            "連不上伺服器",
            "請檢查網路連線，再回到 Claude Manager 重試。",
        ),
        WebSignInProblem::NotSaved => {
            ("無法在這台電腦保存登入", "請回到 Claude Manager 查看詳情。")
        }
        WebSignInProblem::ServerError => (
            "伺服器暫時無法完成登入",
            "請稍後回到 Claude Manager 再試一次。",
        ),
    },
};

static ZH_CN: Texts = Texts {
    signed_in: "已登录 Claude Manager",
    return_now: "可以关闭此标签页，回到 Claude Manager 了。",
    stray: "此登录链接已失效",
    stray_detail: "它不属于 Claude Manager 正在等待的登录。请回到 Claude Manager 重试。",
    problem: |problem| match problem {
        WebSignInProblem::AccessDenied => {
            ("已取消登录", "没有完成授权。可以回到 Claude Manager 重试。")
        }
        WebSignInProblem::NoVerifiedEmail => (
            "此账号没有已验证的邮箱",
            "请先在 GitHub 或 Google 验证邮箱，或回到 Claude Manager 改用邮箱验证码登录。",
        ),
        WebSignInProblem::AccountBanned => ("此会员账户已停用", "它无法再登录 Claude Manager。"),
        WebSignInProblem::Expired | WebSignInProblem::TimedOut => {
            ("登录已超时", "请回到 Claude Manager 重试。")
        }
        WebSignInProblem::InvalidCode => ("登录没有完成", "请回到 Claude Manager 重试。"),
        WebSignInProblem::ServerUnreachable => (
            "无法连接服务器",
            "请检查网络连接，再回到 Claude Manager 重试。",
        ),
        WebSignInProblem::NotSaved => (
            "无法在这台电脑上保存登录",
            "请回到 Claude Manager 查看详情。",
        ),
        WebSignInProblem::ServerError => {
            ("服务器暂时无法完成登录", "请稍后回到 Claude Manager 重试。")
        }
    },
};

static EN: Texts = Texts {
    signed_in: "You’re signed in to Claude Manager",
    return_now: "You can close this tab and return to Claude Manager.",
    stray: "This sign-in link no longer works",
    stray_detail: "It isn’t the sign-in Claude Manager is waiting for. Return to Claude Manager and try again.",
    problem: |problem| match problem {
        WebSignInProblem::AccessDenied => (
            "Sign-in cancelled",
            "Access wasn’t granted. You can return to Claude Manager and try again.",
        ),
        WebSignInProblem::NoVerifiedEmail => (
            "This account has no verified email",
            "Verify an email address with GitHub or Google first, or return to Claude Manager and sign in with an email code.",
        ),
        WebSignInProblem::AccountBanned => (
            "This account has been suspended",
            "It can no longer sign in to Claude Manager.",
        ),
        WebSignInProblem::Expired | WebSignInProblem::TimedOut => (
            "The sign-in timed out",
            "Return to Claude Manager and try again.",
        ),
        WebSignInProblem::InvalidCode => (
            "The sign-in didn’t finish",
            "Return to Claude Manager and try again.",
        ),
        WebSignInProblem::ServerUnreachable => (
            "Can’t reach the server",
            "Check your connection, then return to Claude Manager and try again.",
        ),
        WebSignInProblem::NotSaved => (
            "The sign-in couldn’t be saved on this computer",
            "Return to Claude Manager for details.",
        ),
        WebSignInProblem::ServerError => (
            "The server couldn’t finish signing in",
            "Return to Claude Manager and try again in a moment.",
        ),
    },
};

static JA: Texts = Texts {
    signed_in: "Claude Manager にログインしました",
    return_now: "このタブを閉じて Claude Manager に戻ってください。",
    stray: "このログインのリンクは無効です",
    stray_detail: "Claude Manager が待っているログインのものではありません。Claude Manager に戻ってもう一度お試しください。",
    problem: |problem| match problem {
        WebSignInProblem::AccessDenied => (
            "ログインをキャンセルしました",
            "許可されませんでした。Claude Manager に戻ってもう一度お試しください。",
        ),
        WebSignInProblem::NoVerifiedEmail => (
            "このアカウントには確認済みのメールアドレスがありません",
            "GitHub または Google でメールアドレスを確認するか、Claude Manager に戻ってメールの確認コードでログインしてください。",
        ),
        WebSignInProblem::AccountBanned => (
            "このアカウントは停止されています",
            "Claude Manager にはログインできません。",
        ),
        WebSignInProblem::Expired | WebSignInProblem::TimedOut => (
            "ログインの有効期限が切れました",
            "Claude Manager に戻ってもう一度お試しください。",
        ),
        WebSignInProblem::InvalidCode => (
            "ログインを完了できませんでした",
            "Claude Manager に戻ってもう一度お試しください。",
        ),
        WebSignInProblem::ServerUnreachable => (
            "サーバーに接続できません",
            "ネットワーク接続を確認してから、Claude Manager に戻ってもう一度お試しください。",
        ),
        WebSignInProblem::NotSaved => (
            "このコンピュータにログインを保存できませんでした",
            "詳しくは Claude Manager をご確認ください。",
        ),
        WebSignInProblem::ServerError => (
            "サーバーでログインを完了できませんでした",
            "しばらくしてから Claude Manager に戻ってもう一度お試しください。",
        ),
    },
};

#[cfg(test)]
mod tests {
    use super::*;

    fn text(page: &Page) -> String {
        String::from_utf8(page.response()).unwrap()
    }

    #[test]
    fn pages_are_localized_and_closed_to_everything_but_their_style() {
        let page = text(&Page::new(Outcome::SignedIn, Language::ZhTw));
        assert!(page.starts_with("HTTP/1.1 200 OK\r\n"), "{page}");
        assert!(page.contains("已登入 Claude Manager"));
        assert!(page.contains("lang=\"zh-Hant-TW\""));
        assert!(page.contains("Referrer-Policy: no-referrer"));
        assert!(page.contains("Connection: close"));
        assert!(page.contains(POLICY.as_str()));
        assert!(!page.contains("<script"));
        let (head, body) = page.split_once("\r\n\r\n").unwrap();
        assert!(head.contains(&format!("Content-Length: {}", body.len())));

        let english = text(&Page::new(
            Outcome::Failed(WebSignInProblem::AccessDenied),
            Language::En,
        ));
        assert!(english.contains("Sign-in cancelled"));
        let stray = text(&Page::new(Outcome::Stray, Language::Ja));
        assert!(stray.starts_with("HTTP/1.1 400 "));
        let missing = text(&Page::new(Outcome::NotFound, Language::ZhCn));
        assert!(missing.starts_with("HTTP/1.1 404 "));
        assert!(missing.ends_with("\r\n\r\n"));
    }

    #[test]
    fn every_problem_has_words_in_every_language() {
        for language in [Language::ZhTw, Language::ZhCn, Language::En, Language::Ja] {
            for problem in [
                WebSignInProblem::AccessDenied,
                WebSignInProblem::NoVerifiedEmail,
                WebSignInProblem::AccountBanned,
                WebSignInProblem::Expired,
                WebSignInProblem::ServerError,
                WebSignInProblem::InvalidCode,
                WebSignInProblem::TimedOut,
                WebSignInProblem::ServerUnreachable,
                WebSignInProblem::NotSaved,
            ] {
                let (title, detail) = (texts(language).problem)(problem);
                assert!(!title.is_empty() && !detail.is_empty());
                assert!(!title.contains('<') && !detail.contains('<'));
            }
        }
    }
}
