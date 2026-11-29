//! What a push notification says, sized so that once sealed and encoded it always fits the 4096
//! bytes both push services carry, with room to spare for their own envelope.
//!
//! `version: u8 | fields_len: u16 | fields | zeros`, padded to a multiple of 256 bytes so the
//! push services learn little from its length. [`PushMessage`](super::PushMessage) adds fields
//! to the same frame; this reader skips them.

use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use zeroize::Zeroizing;

use super::fields::{
    ACCOUNT, BODY, COLLAPSE_ID, COMPUTER, CONVERSATION, CREATED_AT, ID_LEN, KIND,
    NOTIFICATION_FIELDS as KNOWN, TITLE,
};
use super::frame::{self, MAX_PADDED_LEN, PREFIX_LEN};
use super::{NONCE_LEN, TAG_LEN};
use crate::codec::{FIELD_OVERHEAD, Fields, Writer};
use crate::error::{Error, FormatError};
use crate::pairing::ComputerId;
use crate::push::PushKey;
use crate::text::{Text, check_text};

/// What APNs and FCM accept for a whole notification.
pub const PUSH_SERVICE_LIMIT: usize = 4096;
pub const MAX_TITLE_LEN: usize = 256;
pub const MAX_BODY_LEN: usize = 1280;
/// APNs' own limit for `apns-collapse-id`. The server takes only `[A-Za-z0-9._-]` in it.
pub const MAX_COLLAPSE_ID_LEN: usize = 64;
/// The longest text [`PushNotification::seal`] returns.
pub const MAX_PUSH_TEXT_LEN: usize = encoded_len(NONCE_LEN + MAX_PADDED_LEN + TAG_LEN);

// The push service's JSON around our text: `aps`, a placeholder alert, the key that holds it.
const ENVELOPE_ROOM: usize = 1024;

const MAX_FIELDS_LEN: usize = FIELD_OVERHEAD * KNOWN.len()
    + 1
    + ID_LEN * 3
    + MAX_TITLE_LEN
    + MAX_BODY_LEN
    + MAX_COLLAPSE_ID_LEN
    + 8;
const _: () = assert!(PREFIX_LEN + MAX_FIELDS_LEN <= MAX_PADDED_LEN);
const _: () = assert!(MAX_PUSH_TEXT_LEN + ENVELOPE_ROOM <= PUSH_SERVICE_LIMIT);

const fn encoded_len(bytes: usize) -> usize {
    (bytes * 4).div_ceil(3)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushKind {
    /// Claude is waiting for the person, for example to approve a tool.
    NeedsYou,
    Finished,
    Failed,
    /// Removes the notification with the same collapse id.
    Withdraw,
    /// A kind added by a newer computer; show its title and body as they are.
    Other(u8),
}

impl PushKind {
    fn code(self) -> u8 {
        match self {
            Self::NeedsYou => 1,
            Self::Finished => 2,
            Self::Failed => 3,
            Self::Withdraw => 4,
            Self::Other(code) => code,
        }
    }

    fn from_code(code: u8) -> Self {
        match code {
            1 => Self::NeedsYou,
            2 => Self::Finished,
            3 => Self::Failed,
            4 => Self::Withdraw,
            other => Self::Other(other),
        }
    }

    /// Whether it reads back as itself: not `Other` with a code this version names, nor 0.
    fn is_sound(self) -> bool {
        self.code() != 0 && Self::from_code(self.code()) == self
    }
}

/// Its `Debug` output leaves out everything it says and names only its kind.
#[derive(Clone, PartialEq, Eq)]
pub struct PushNotification {
    pub kind: PushKind,
    pub computer: ComputerId,
    /// The account's UUID.
    pub account: [u8; ID_LEN],
    /// The conversation's UUID, when the notification is about one.
    pub conversation: Option<[u8; ID_LEN]>,
    /// One line, like the body: pass the text through [`fit_text`](crate::fit_text) first, which
    /// drops what could disguise it and cuts it to [`MAX_TITLE_LEN`].
    pub title: String,
    pub body: String,
    /// A newer notification with the same collapse id replaces an older one. 1 to
    /// [`MAX_COLLAPSE_ID_LEN`] of `[A-Za-z0-9._-]`.
    pub collapse_id: String,
    pub created_at_millis: u64,
}

impl PushNotification {
    /// The text to hand the push service, at most [`MAX_PUSH_TEXT_LEN`] bytes.
    pub fn seal(&self, key: &PushKey) -> Result<String, Error> {
        let plaintext = self.encode()?;
        Ok(URL_SAFE_NO_PAD.encode(key.seal(&plaintext)?))
    }

    pub(crate) fn encode(&self) -> Result<Zeroizing<Vec<u8>>, FormatError> {
        check_text(&self.title, Text::Shown, MAX_TITLE_LEN, "the title")?;
        check_text(&self.body, Text::Shown, MAX_BODY_LEN, "the body")?;
        check_text(
            &self.collapse_id,
            Text::Identifier,
            MAX_COLLAPSE_ID_LEN,
            "the collapse id",
        )?;
        if !self.kind.is_sound() {
            return Err(FormatError::Value("the kind"));
        }
        let mut fields = Writer::with_capacity(MAX_FIELDS_LEN);
        fields.field_u8(KIND, self.kind.code())?;
        fields.field(COMPUTER, self.computer.as_bytes())?;
        fields.field(ACCOUNT, &self.account)?;
        if let Some(conversation) = &self.conversation {
            fields.field(CONVERSATION, conversation)?;
        }
        fields.field(TITLE, self.title.as_bytes())?;
        fields.field(BODY, self.body.as_bytes())?;
        fields.field(COLLAPSE_ID, self.collapse_id.as_bytes())?;
        fields.field_u64(CREATED_AT, self.created_at_millis)?;
        frame::pad(&fields.into_bytes())
    }

    pub(crate) fn decode(plaintext: &[u8]) -> Result<Self, FormatError> {
        let fields = Fields::parse(frame::unpad(plaintext)?, &KNOWN)?;
        let kind = fields.required(KIND, "the kind")?.u8()?;
        if kind == 0 {
            return Err(FormatError::Value("the kind"));
        }
        Ok(Self {
            kind: PushKind::from_code(kind),
            computer: ComputerId::from_bytes(fields.required(COMPUTER, "the computer")?.array()?),
            account: fields.required(ACCOUNT, "the account")?.array()?,
            conversation: fields
                .optional(CONVERSATION, "the conversation")
                .map(|field| field.array())
                .transpose()?,
            title: fields
                .required(TITLE, "the title")?
                .text(Text::Shown, MAX_TITLE_LEN)?,
            body: fields
                .required(BODY, "the body")?
                .text(Text::Shown, MAX_BODY_LEN)?,
            collapse_id: fields
                .required(COLLAPSE_ID, "the collapse id")?
                .text(Text::Identifier, MAX_COLLAPSE_ID_LEN)?,
            created_at_millis: fields.required(CREATED_AT, "the creation time")?.u64()?,
        })
    }
}

impl fmt::Debug for PushNotification {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PushNotification")
            .field("kind", &self.kind)
            .field("created_at_millis", &self.created_at_millis)
            .finish_non_exhaustive()
    }
}

/// The sealed bytes behind a push service's text, refused unread when longer than any this
/// version seals.
pub(crate) fn sealed_bytes(text: &str) -> Result<Vec<u8>, Error> {
    if text.len() > MAX_PUSH_TEXT_LEN {
        return Err(FormatError::TooLong {
            what: "a push payload",
            limit: MAX_PUSH_TEXT_LEN,
            actual: text.len(),
        }
        .into());
    }
    URL_SAFE_NO_PAD.decode(text).map_err(Error::PushEncoding)
}

#[cfg(test)]
#[path = "notification_tests.rs"]
mod tests;
