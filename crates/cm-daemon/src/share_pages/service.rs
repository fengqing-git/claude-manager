//! `sharePage.*`: the App managing the signed-in person's pages. Server refusals reach the App
//! as protocol errors: `not_found` for another person's or a missing page, `invalid_request`
//! with `reason=locked` for a page staff turned off, `field=expiresAt` for a wrong expiry.

use cm_proto::{
    ApiError, ErrorCode, SetSharePageEnabled, SetSharePageExpiry, SharePage, SharePageTarget,
    SharePages as Listed,
};
use jiff::{SignedDuration, Timestamp};

use super::SharePages;
use super::rules::MAX_EXPIRY_HOURS;
use super::server::{Change, is_id};
use crate::auth::Refusal;

impl SharePages {
    /// `sharePage.list`.
    pub(crate) async fn list(&self) -> Result<Listed, ApiError> {
        self.signed_in()?;
        let listing = self.server.list().await.map_err(client_error)?;
        Ok(Listed {
            pages: listing
                .pages
                .iter()
                .map(super::server::Page::view)
                .collect(),
            usage: listing.usage.view(),
        })
    }

    /// `sharePage.setEnabled`.
    pub(crate) async fn set_enabled(
        &self,
        params: SetSharePageEnabled,
    ) -> Result<SharePage, ApiError> {
        let change = Change {
            enabled: Some(params.enabled),
            ..Change::default()
        };
        self.change(&params.id, &change).await
    }

    /// `sharePage.setExpiry`.
    pub(crate) async fn set_expiry(
        &self,
        params: SetSharePageExpiry,
    ) -> Result<SharePage, ApiError> {
        if let Some(at) = params.expires_at {
            let now = Timestamp::now();
            if at <= now || at > now + SignedDuration::from_hours(MAX_EXPIRY_HOURS) {
                return Err(ApiError::invalid_request(
                    "the expiry must be in the future and at most ten years away",
                )
                .with_param("field", "expiresAt"));
            }
        }
        let change = Change {
            expires_at: Some(params.expires_at),
            ..Change::default()
        };
        self.change(&params.id, &change).await
    }

    /// `sharePage.delete`.
    pub(crate) async fn delete(&self, params: SharePageTarget) -> Result<(), ApiError> {
        self.signed_in()?;
        known(&params.id)?;
        self.server.delete(&params.id).await.map_err(client_error)?;
        self.changed();
        Ok(())
    }

    async fn change(&self, id: &str, change: &Change) -> Result<SharePage, ApiError> {
        self.signed_in()?;
        known(id)?;
        let page = self.server.change(id, change).await.map_err(client_error)?;
        self.changed();
        Ok(page.view())
    }

    fn signed_in(&self) -> Result<(), ApiError> {
        if self.server.is_signed_in() {
            Ok(())
        } else {
            Err(ApiError::new(
                ErrorCode::AuthRequired,
                "sign in to Claude Manager first",
            ))
        }
    }
}

/// Only the server's ids can name a page.
fn known(id: &str) -> Result<(), ApiError> {
    if is_id(id) {
        Ok(())
    } else {
        Err(ApiError::new(ErrorCode::NotFound, "no such share page"))
    }
}

fn client_error(refusal: Refusal) -> ApiError {
    if refusal.is("page_locked") {
        return ApiError::invalid_request(
            "Claude Manager's staff turned this page off; only they can turn it on",
        )
        .with_param("reason", "locked");
    }
    refusal.error
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    #[test]
    fn a_locked_page_reads_as_an_invalid_request_with_its_reason() {
        let locked = client_error(Refusal {
            error: ApiError::internal("the account server could not complete the request"),
            code: Some("page_locked".into()),
            params: BTreeMap::new(),
        });
        assert_eq!(locked.code, ErrorCode::InvalidRequest);
        assert_eq!(locked.param("reason"), Some("locked"));
        let missing = client_error(Refusal {
            error: ApiError::new(ErrorCode::NotFound, "the account server answered not_found"),
            code: Some("not_found".into()),
            params: BTreeMap::new(),
        });
        assert_eq!(missing.code, ErrorCode::NotFound);
        assert_eq!(known("../../v1/me").unwrap_err().code, ErrorCode::NotFound);
    }
}
