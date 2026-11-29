//! What clients ask for: registering, signing in and out, and the profile. Input is checked
//! here before anything is sent.

use std::sync::atomic::Ordering;

use cm_proto::{
    ApiError, AuthStatus, ErrorCode, RegisterAccount, SendAuthCode, SetAvatar, SignIn,
    SignInMethods, SignInOptions, UpdateProfile,
};

use super::avatar;
use super::client::Call;
use super::service::Remote;
use super::wire::{
    AuthOptions, AuthResult, CodeRequest, LoginRequest, Me, RegisterRequest, UpdateMe,
};

const MAX_TOKEN: usize = 4096;
const MAX_USERNAME: usize = 32;
const LOGOUT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
/// The sign-in screen waits on this answer; past it, the check is shown as before.
const OPTIONS_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
/// Far more than `{"turnstile":false,"methods":{…}}` takes.
const MAX_OPTIONS: usize = 16 * 1024;

impl Remote {
    /// Whether sending a code needs a Turnstile token, and which sign-ins in the browser the
    /// server offers. Only a clear "no" from the server turns the check off: an older server
    /// without the endpoint, a broken answer, or none at all keep it (and offer nothing else).
    pub(super) async fn sign_in_options(&self) -> SignInOptions {
        let call = Call::get("/v1/auth/options").limit(MAX_OPTIONS);
        let answer = tokio::time::timeout(OPTIONS_TIMEOUT, self.public::<AuthOptions>(call, None));
        let mut methods = SignInMethods::default();
        let turnstile = match answer.await {
            Ok(Ok(options)) => {
                methods = options.methods.unwrap_or_default();
                options.turnstile
            }
            Ok(Err(error)) => {
                tracing::debug!(code = %error.code, "no sign-in options from the account server; keeping Turnstile");
                true
            }
            Err(_) => {
                tracing::debug!(
                    "the account server's sign-in options took too long; keeping Turnstile"
                );
                true
            }
        };
        self.is_turnstile_off.store(!turnstile, Ordering::Relaxed);
        SignInOptions { turnstile, methods }
    }

    /// An empty token goes out only while the server's latest answer was an explicit "off":
    /// older servers refuse it, and so does a server whose switch is on. Without that answer
    /// the server is asked first; still without it, the code is refused here as the server
    /// would refuse it.
    pub(super) async fn send_code(&self, params: SendAuthCode) -> Result<(), ApiError> {
        let request = CodeRequest {
            email: email(&params.email)?,
            purpose: params.purpose,
            turnstile_token: token(&params.turnstile_token)?,
        };
        let is_without_token = request.turnstile_token.is_empty();
        if is_without_token
            && !self.is_turnstile_off.load(Ordering::Relaxed)
            && self.sign_in_options().await.turnstile
        {
            return Err(ApiError::new(
                ErrorCode::TurnstileFailed,
                "the account server asks for a human check",
            ));
        }
        let sent = self
            .public_answer(Call::post("/v1/auth/code", &request), None)
            .await;
        if is_without_token
            && let Err(error) = &sent
            && error.code == ErrorCode::TurnstileFailed
        {
            // Switched back on since it was asked.
            self.is_turnstile_off.store(false, Ordering::Relaxed);
        }
        sent.map(drop)
    }

    pub(super) async fn register(&self, params: RegisterAccount) -> Result<AuthStatus, ApiError> {
        let request = RegisterRequest {
            email: email(&params.email)?,
            code: code(&params.code)?,
            device: self.device.clone(),
        };
        let result: AuthResult = self
            .public(Call::post("/v1/auth/register", &request), None)
            .await?;
        self.signed_in(result).await
    }

    pub(super) async fn login(&self, params: SignIn) -> Result<AuthStatus, ApiError> {
        let request = LoginRequest {
            email: email(&params.email)?,
            code: code(&params.code)?,
            device: self.device.clone(),
        };
        let result: AuthResult = self
            .public(Call::post("/v1/auth/login", &request), None)
            .await?;
        self.signed_in(result).await
    }

    /// Keeps the new session, then registers this computer's accounts with it.
    async fn signed_in(&self, result: AuthResult) -> Result<AuthStatus, ApiError> {
        self.begin_session(result).await?;
        self.web.end();
        tracing::info!("signed in to Claude Manager");
        self.sync().await;
        Ok(self.status())
    }

    /// Ends the session on the server when it answers, and on this computer in any case.
    pub(super) async fn logout(&self) -> AuthStatus {
        let token = match self.current_access().await {
            Some(token) => Some(token),
            None => tokio::time::timeout(LOGOUT_TIMEOUT, self.access_to_sign_out())
                .await
                .ok()
                .and_then(Result::ok),
        };
        if let Some(token) = token {
            let call = Call::post("/v1/auth/logout", &serde_json::json!({}));
            let ended =
                tokio::time::timeout(LOGOUT_TIMEOUT, self.http.send(&call, Some(&token))).await;
            if !matches!(ended, Ok(Ok(_))) {
                tracing::info!("the account server did not confirm signing out");
            }
        }
        self.sign_out_locally().await;
        tracing::info!("signed out of Claude Manager");
        self.status()
    }

    pub(super) async fn update_profile(
        &self,
        params: UpdateProfile,
    ) -> Result<AuthStatus, ApiError> {
        let request = UpdateMe {
            username: username(&params.username)?,
        };
        let me: Me = self.authed(Call::patch("/v1/me", &request)).await?;
        self.update_me(me);
        self.publish();
        Ok(self.status())
    }

    pub(super) async fn set_avatar(&self, params: SetAvatar) -> Result<AuthStatus, ApiError> {
        let (bytes, format) = avatar::upload(&params.image, &params.mime)?;
        let me: Me = self
            .authed(Call::put_raw("/v1/me/avatar", bytes, format.mime()))
            .await?;
        self.update_me(me);
        self.fetch_avatar().await;
        self.publish();
        Ok(self.status())
    }

    pub(super) async fn remove_avatar(&self) -> Result<AuthStatus, ApiError> {
        let me: Me = self.authed(Call::delete("/v1/me/avatar")).await?;
        self.update_me(me);
        super::service::remove_quietly(&self.files.avatar);
        self.publish();
        Ok(self.status())
    }

    /// Fetches the picture the profile names unless it is the one kept.
    pub(super) async fn fetch_avatar(&self) {
        let wanted = {
            let inner = self.lock();
            let wanted = inner.me.as_ref().and_then(|me| me.avatar_id.clone());
            if wanted.as_deref() == inner.avatar.as_ref().map(|cached| cached.id.as_str()) {
                return;
            }
            wanted
        };
        let Some(id) = wanted.filter(|id| is_plain_id(id)) else {
            return;
        };
        let call = Call::get(format!("/v1/avatars/{id}")).limit(avatar::MAX_PICTURE);
        let cached = match self.authed_answer(call).await {
            Ok(answer) => avatar::data_url(&answer.bytes, answer.content_type.as_deref())
                .map(|data_url| avatar::Cached { id, data_url }),
            Err(error) => {
                tracing::info!(code = %error.code, "could not fetch the profile picture");
                return;
            }
        };
        let Some(cached) = cached else {
            tracing::warn!("the account server's profile picture was not a small picture");
            return;
        };
        avatar::save(&self.files.avatar, &cached);
        let mut inner = self.lock();
        if inner.me.as_ref().and_then(|me| me.avatar_id.as_deref()) == Some(cached.id.as_str()) {
            inner.avatar = Some(cached);
        }
    }
}

fn invalid(message: &str) -> ApiError {
    ApiError::invalid_request(message.to_owned())
}

fn email(text: &str) -> Result<String, ApiError> {
    let email = text.trim();
    let valid = (3..=254).contains(&email.len())
        && email.split_once('@').is_some_and(|(name, domain)| {
            !name.is_empty() && !domain.is_empty() && !domain.contains('@')
        })
        && !email
            .chars()
            .any(|character| character.is_whitespace() || character.is_control());
    if valid {
        Ok(email.to_owned())
    } else {
        Err(invalid("not an email address"))
    }
}

fn code(text: &str) -> Result<String, ApiError> {
    let code = text.trim();
    if code.len() == 6 && code.bytes().all(|byte| byte.is_ascii_digit()) {
        Ok(code.to_owned())
    } else {
        Err(invalid("the code has six digits"))
    }
}

/// Empty when the server said it asks for no human check; `send_code` makes sure it did.
fn token(text: &str) -> Result<String, ApiError> {
    if text.len() <= MAX_TOKEN && text.bytes().all(|byte| byte.is_ascii_graphic()) {
        Ok(text.to_owned())
    } else {
        Err(invalid("the human check's answer is malformed"))
    }
}

fn username(text: &str) -> Result<String, ApiError> {
    let name = text.trim();
    if !name.is_empty()
        && name.chars().count() <= MAX_USERNAME
        && !name.chars().any(char::is_control)
    {
        Ok(name.to_owned())
    } else {
        Err(invalid("the name has 1 to 32 characters"))
    }
}

/// Ids the server hands out are UUIDs or similar; nothing that could change the path.
fn is_plain_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_what_people_type() {
        assert_eq!(email(" zoe@example.com ").unwrap(), "zoe@example.com");
        for bad in [
            "",
            "zoe",
            "@example.com",
            "zoe@",
            "zo e@example.com",
            "a@b@c",
        ] {
            assert!(email(bad).is_err(), "{bad}");
        }
        assert_eq!(code(" 123456 ").unwrap(), "123456");
        for bad in ["12345", "1234567", "12345a"] {
            assert!(code(bad).is_err(), "{bad}");
        }
        assert!(token("abc.DEF_123-").is_ok());
        assert!(token("a b").is_err());
        assert_eq!(token("").unwrap(), "");
        assert!(token(&"a".repeat(MAX_TOKEN + 1)).is_err());
        assert_eq!(username("  Zoe  ").unwrap(), "Zoe");
        assert!(username(&"x".repeat(33)).is_err());
        assert!(username(" ").is_err());
        assert!(is_plain_id("3f2a-11"));
        assert!(!is_plain_id("../me"));
    }
}
