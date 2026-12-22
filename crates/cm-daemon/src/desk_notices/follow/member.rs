//! Who is signed in to Claude Manager: without anyone nothing shows, and what plugins said goes
//! with the person they ran for.

use std::sync::Arc;

use cm_proto::DeskNoticeEnd;

use crate::desk_notices::NoticeWindow;
use crate::desk_notices::card::Owner;
use crate::plugins::install::{Member, Turn};

pub(super) struct Follower {
    window: Arc<NoticeWindow>,
    member: Member,
}

impl Follower {
    /// `now` is who is signed in, as `Auth::signed_in_user` says.
    pub(super) fn new(window: Arc<NoticeWindow>, now: Option<Option<String>>) -> Self {
        let member = Member::new(&now);
        let mut follower = Self { window, member };
        follower.hear(now);
        follower
    }

    pub(super) fn hear(&mut self, now: Option<Option<String>>) {
        let is_signed_out = now.is_none();
        let is_over = matches!(self.member.turn(now), Turn::Stop | Turn::Restart);
        self.window.change(|stack, at| {
            stack.set_signed_out(is_signed_out);
            if is_over {
                stack.set(&Owner::Plugins, Vec::new(), |_| DeskNoticeEnd::Over, at.now);
            }
        });
    }
}

#[cfg(test)]
#[path = "member_tests.rs"]
mod tests;
