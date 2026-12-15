//! Ratings, reviews, comments, likes and reports. What people write is checked before it goes; what
//! comes back is read as [`super::wire`] reads it.

use cm_proto::{
    AddStoreComment, ApiError, LikeStoreComment, MAX_STORE_COMMENT_CHARS, MAX_STORE_RATING_CHARS,
    MAX_STORE_REPORT_CHARS, ReportToStore, SetStoreRating, StoreComment, StoreCommentLikes,
    StoreCommentPage, StoreCommentSort, StoreCommentTarget, StoreCommentsQuery, StoreRatingState,
    StoreRatingsQuery, StoreReportTarget, StoreReviewPage, StoreSlug,
};
use serde_json::{Map, Value, json};

use super::AppStore;
use super::server::{About, invalid, not_understood, with_query};
use super::text::{is_cursor, is_slug, is_uuid, lines};
use super::wire::{self, WireComment, WireList, WireRatingState};
use crate::auth::client::Call;

impl AppStore {
    pub(super) async fn rating(&self, query: StoreSlug) -> Result<StoreRatingState, ApiError> {
        let slug = slug(&query.slug)?;
        let call = Call::get(format!("/v1/store/plugins/{slug}/rating"));
        self.rating_call(call, slug).await
    }

    pub(super) async fn set_rating(
        &self,
        params: SetStoreRating,
    ) -> Result<StoreRatingState, ApiError> {
        let slug = slug(&params.slug)?;
        if !(1..=5).contains(&params.stars) {
            return Err(invalid("stars"));
        }
        let mut body = Map::new();
        body.insert("stars".into(), json!(params.stars));
        if let Some(text) = written(params.text.as_deref(), MAX_STORE_RATING_CHARS)? {
            body.insert("text".into(), json!(text));
        }
        let call = Call::put(
            format!("/v1/store/plugins/{slug}/rating"),
            &Value::Object(body),
        );
        self.rating_call(call, slug).await
    }

    pub(super) async fn remove_rating(
        &self,
        query: StoreSlug,
    ) -> Result<StoreRatingState, ApiError> {
        let slug = slug(&query.slug)?;
        let call = Call::delete(format!("/v1/store/plugins/{slug}/rating"));
        self.rating_call(call, slug).await
    }

    async fn rating_call(&self, call: Call, slug: &str) -> Result<StoreRatingState, ApiError> {
        let bytes = self.ask(call, About::plugin(slug)).await?;
        let wire: WireRatingState = serde_json::from_slice(&bytes).map_err(not_understood)?;
        Ok(wire::rating_state(wire))
    }

    pub(super) async fn ratings(
        &self,
        query: StoreRatingsQuery,
    ) -> Result<StoreReviewPage, ApiError> {
        let slug = slug(&query.slug)?;
        let mut pairs = Vec::new();
        if let Some(cursor) = query.cursor.as_deref() {
            pairs.push(("cursor", page_cursor(cursor)?));
        }
        let path = with_query(&format!("/v1/store/plugins/{slug}/ratings"), &pairs);
        let bytes = self.ask(Call::get(path), About::plugin(slug)).await?;
        let wire: WireList = serde_json::from_slice(&bytes).map_err(not_understood)?;
        let (items, next) = wire::reviews(wire);
        Ok(StoreReviewPage { items, next })
    }

    pub(super) async fn comments(
        &self,
        query: StoreCommentsQuery,
    ) -> Result<StoreCommentPage, ApiError> {
        let slug = slug(&query.slug)?;
        let mut pairs = Vec::new();
        if let Some(sort) = query.sort {
            let sort = match sort {
                StoreCommentSort::Hot => "hot",
                StoreCommentSort::New => "new",
            };
            pairs.push(("sort", sort));
        }
        if let Some(root) = query.root.as_deref() {
            pairs.push(("root", id(root, "root")?));
        }
        if let Some(cursor) = query.cursor.as_deref() {
            pairs.push(("cursor", page_cursor(cursor)?));
        }
        let path = with_query(&format!("/v1/store/plugins/{slug}/comments"), &pairs);
        let about = match query.root.as_deref() {
            Some(root) => About::comment(root),
            None => About::plugin(slug),
        };
        let bytes = self.ask(Call::get(path), about).await?;
        let wire: WireList = serde_json::from_slice(&bytes).map_err(not_understood)?;
        let (items, next) = wire::comments(wire);
        Ok(StoreCommentPage { items, next })
    }

    pub(super) async fn add_comment(
        &self,
        params: AddStoreComment,
    ) -> Result<StoreComment, ApiError> {
        let slug = slug(&params.slug)?;
        let text =
            written(Some(&params.text), MAX_STORE_COMMENT_CHARS)?.ok_or_else(|| invalid("text"))?;
        let mut body = Map::new();
        body.insert("text".into(), json!(text));
        if let Some(parent) = params.parent.as_deref() {
            body.insert("parent".into(), json!(id(parent, "parent")?));
        }
        let call = Call::post(
            format!("/v1/store/plugins/{slug}/comments"),
            &Value::Object(body),
        );
        let about = match params.parent.as_deref() {
            Some(parent) => About::comment(parent),
            None => About::plugin(slug),
        };
        let bytes = self.ask(call, about).await?;
        let wire: WireComment = serde_json::from_slice(&bytes).map_err(not_understood)?;
        wire::comment(wire).ok_or_else(|| not_understood("the new comment doesn't read"))
    }

    pub(super) async fn remove_comment(&self, params: StoreCommentTarget) -> Result<(), ApiError> {
        let comment = id(&params.comment, "comment")?;
        let call = Call::delete(format!("/v1/store/comments/{comment}"));
        self.ask(call, About::comment(comment)).await.map(drop)
    }

    pub(super) async fn like_comment(
        &self,
        params: LikeStoreComment,
    ) -> Result<StoreCommentLikes, ApiError> {
        let comment = id(&params.comment, "comment")?;
        let path = format!("/v1/store/comments/{comment}/like");
        let call = if params.liked {
            Call::post_empty(path)
        } else {
            Call::delete(path)
        };
        let bytes = self.ask(call, About::comment(comment)).await?;
        serde_json::from_slice(&bytes).map_err(not_understood)
    }

    pub(super) async fn report(&self, params: ReportToStore) -> Result<(), ApiError> {
        let about = match &params.target {
            StoreReportTarget::Plugin { slug: name } => About::plugin(slug(name)?),
            StoreReportTarget::Comment { id: comment } => About::comment(id(comment, "id")?),
            StoreReportTarget::Rating { slug: name, user } => {
                id(user, "user")?;
                About::plugin(slug(name)?)
            }
            StoreReportTarget::User { id: user } => About {
                what: "user",
                reference: id(user, "id")?,
            },
        };
        let mut body = Map::new();
        body.insert("target".into(), json!(params.target));
        body.insert("reason".into(), json!(params.reason));
        if let Some(text) = written(params.text.as_deref(), MAX_STORE_REPORT_CHARS)? {
            body.insert("text".into(), json!(text));
        }
        let call = Call::post("/v1/store/reports", &Value::Object(body));
        self.ask(call, about).await.map(drop)
    }
}

fn slug(slug: &str) -> Result<&str, ApiError> {
    if is_slug(slug) {
        Ok(slug)
    } else {
        Err(invalid("slug"))
    }
}

fn id<'a>(id: &'a str, field: &str) -> Result<&'a str, ApiError> {
    if is_uuid(id) {
        Ok(id)
    } else {
        Err(invalid(field))
    }
}

fn page_cursor(cursor: &str) -> Result<&str, ApiError> {
    if is_cursor(cursor) {
        Ok(cursor)
    } else {
        Err(invalid("cursor"))
    }
}

/// What someone wrote, without what hides or reorders text: `None` when nothing is left, an
/// error when it is longer than `max` characters.
fn written(text: Option<&str>, max: usize) -> Result<Option<String>, ApiError> {
    let Some(text) = text else {
        return Ok(None);
    };
    let kept = lines(text, max).ok_or_else(|| invalid("text"))?;
    let kept = kept.trim();
    Ok((!kept.is_empty()).then(|| kept.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_people_write_is_cleaned_and_bounded() {
        assert_eq!(written(None, 10).unwrap(), None);
        assert_eq!(written(Some("  \u{200b} "), 10).unwrap(), None);
        assert_eq!(
            written(Some(" 很方便\u{202e}。\n"), 10).unwrap().as_deref(),
            Some("很方便。")
        );
        assert_eq!(
            written(Some(&"字".repeat(11)), 10)
                .unwrap_err()
                .param("field"),
            Some("text")
        );
        assert!(slug("../x").is_err());
        assert!(id("7c9e6679-7425-40de-944b-e07fc1f90ae7", "root").is_ok());
        assert_eq!(id("7", "root").unwrap_err().param("field"), Some("root"));
    }

    #[test]
    fn reports_go_as_the_store_reads_them() {
        let target = StoreReportTarget::Rating {
            slug: "weather-helper".into(),
            user: "d4c3b2a1-f0e9-48d7-96c5-b4a392817060".into(),
        };
        assert_eq!(
            json!(target),
            json!({"kind": "rating", "slug": "weather-helper", "user": "d4c3b2a1-f0e9-48d7-96c5-b4a392817060"})
        );
        assert_eq!(
            json!(cm_proto::StoreReportReason::Misleading),
            json!("misleading")
        );
    }
}
