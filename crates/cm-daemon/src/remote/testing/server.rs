//! The account server as phone remote control sees it, in memory.

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use cm_proto::ApiError;
use cm_remote::DeviceId;
use jiff::{SignedDuration, Timestamp};
use tokio::sync::watch;
use tokio::time::Instant;
use url::Url;
use zeroize::Zeroizing;

use crate::remote::live::send::{Hurry, LiveAnswer, LiveRefusal, LiveResult, LiveSubmission};
use crate::remote::push::send::{OutgoingPush, PushRefusal};
use crate::remote::server::{MAX_LISTED_DEVICES, Member, MemberDevice, MemberServer, SignInCode};

pub(crate) const USER: &str = "user-zoe";
pub(crate) const SERVER: &str = "http://127.0.0.1:58080";
pub(crate) const COMPUTER: DeviceId = DeviceId::from_bytes([0xc0; 16]);
pub(crate) const CODE: &str = "cmp_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

/// What the server does when it is asked to alert a phone's Live Activity.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Alerting {
    /// It is older: it refuses whatever asks to be hurried.
    #[default]
    Unknown,
    /// Apple took the alert or did not, which it says `after` that long.
    Known { is_taken: bool, after: Duration },
}

impl Alerting {
    pub(crate) const TAKEN: Self = Self::Known {
        is_taken: true,
        after: Duration::ZERO,
    };
    pub(crate) const NOT_TAKEN: Self = Self::Known {
        is_taken: false,
        after: Duration::ZERO,
    };
}

/// What becomes of the pushes handed to it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Fate {
    #[default]
    Taken,
    /// Each comes, and the server hears nothing of that from the push service.
    WordLost,
    /// None comes.
    Refused(PushRefusal),
}

#[derive(Default)]
struct State {
    member: Option<Member>,
    tokens: u32,
    /// Every `stale` token `access` was asked to replace.
    renewed: Vec<String>,
    codes: u32,
    deleted_codes: u32,
    code_failures: VecDeque<ApiError>,
    /// `None`: a list cut short, which proves nothing about any device.
    devices: Option<Vec<MemberDevice>>,
    is_listing_failing: bool,
    listings: u32,
    removed: Vec<DeviceId>,
    is_removal_failing: bool,
    pushes: Vec<OutgoingPush>,
    pushed_at: Vec<Instant>,
    /// When each was handed to it, those that did not come too.
    tried_at: Vec<Instant>,
    push_fate: Fate,
    push_takes: Duration,
    push_refusals: VecDeque<PushRefusal>,
    lives: Vec<LiveSubmission>,
    lives_at: Vec<Instant>,
    live_refusals: VecDeque<LiveRefusal>,
    alerting: Alerting,
    /// The last submission's number of each phone: what comes with a lower one does nothing.
    last_seq: HashMap<String, u64>,
}

pub(crate) struct FakeServer {
    state: Mutex<State>,
    changes: watch::Sender<u64>,
}

impl FakeServer {
    pub(crate) fn signed_in() -> Self {
        let server = Self {
            state: Mutex::default(),
            changes: watch::Sender::new(0),
        };
        server.set_member(Some(USER));
        server
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn set_member(&self, user: Option<&str>) {
        self.state().member = Some(Member {
            user: user.map(|user| Some(user.to_owned())),
        });
        self.changes.send_modify(|count| *count += 1);
    }

    pub(crate) fn sign_out(&self) {
        self.set_member(None);
    }

    pub(crate) fn renewed(&self) -> Vec<String> {
        self.state().renewed.clone()
    }

    /// How many sign-in codes the server issued.
    pub(crate) fn codes(&self) -> u32 {
        self.state().codes
    }

    pub(crate) fn deleted_codes(&self) -> u32 {
        self.state().deleted_codes
    }

    pub(crate) fn fail_next_code(&self, error: ApiError) {
        self.state().code_failures.push_back(error);
    }

    pub(crate) fn set_devices(&self, devices: Vec<(DeviceId, bool)>) {
        self.state().devices = Some(
            devices
                .into_iter()
                .map(|(id, signed_in)| MemberDevice {
                    id: id.to_string(),
                    kind: Some(if id == COMPUTER { "computer" } else { "phone" }.to_owned()),
                    signed_in,
                })
                .collect(),
        );
    }

    /// Adds a device of `kind` to the member's list, which must have been set.
    pub(crate) fn add_device(&self, id: DeviceId, kind: &str) {
        if let Some(devices) = &mut self.state().devices {
            devices.push(MemberDevice {
                id: id.to_string(),
                kind: Some(kind.to_owned()),
                signed_in: true,
            });
        }
    }

    pub(crate) fn fail_listing(&self, is_failing: bool) {
        self.state().is_listing_failing = is_failing;
    }

    /// How many times the member's devices were listed.
    pub(crate) fn listings(&self) -> u32 {
        self.state().listings
    }

    pub(crate) fn removed(&self) -> Vec<DeviceId> {
        self.state().removed.clone()
    }

    pub(crate) fn fail_removals(&self) {
        self.state().is_removal_failing = true;
    }

    /// Every push the server took, oldest first.
    pub(crate) fn pushes(&self) -> Vec<OutgoingPush> {
        self.state().pushes.clone()
    }

    /// When it took each of [`Self::pushes`].
    pub(crate) fn pushed_at(&self) -> Vec<Instant> {
        self.state().pushed_at.clone()
    }

    /// Each push takes that long from now on, and is there once it did.
    pub(crate) fn takes_pushes_in(&self, time: Duration) {
        self.state().push_takes = time;
    }

    pub(crate) fn pushes_are(&self, fate: Fate) {
        self.state().push_fate = fate;
    }

    pub(crate) fn tried_at(&self) -> Vec<Instant> {
        self.state().tried_at.clone()
    }

    pub(crate) fn refuse_next_push(&self, refusal: PushRefusal) {
        self.state().push_refusals.push_back(refusal);
    }

    pub(crate) fn allow_removals(&self) {
        self.state().is_removal_failing = false;
    }

    /// Every Live Activity submission the server was sent, refused ones too, oldest first.
    pub(crate) fn lives(&self) -> Vec<LiveSubmission> {
        self.state().lives.clone()
    }

    /// When it was sent each of [`Self::lives`].
    pub(crate) fn lives_at(&self) -> Vec<Instant> {
        self.state().lives_at.clone()
    }

    pub(crate) fn refuse_next_live(&self, refusal: LiveRefusal) {
        self.state().live_refusals.push_back(refusal);
    }

    pub(crate) fn set_alerting(&self, alerting: Alerting) {
        self.state().alerting = alerting;
    }

    /// Takes `submission`; what it answers, and after how long.
    fn take_live(&self, submission: LiveSubmission) -> (Duration, Result<LiveAnswer, LiveRefusal>) {
        const MINUTE: Duration = Duration::from_secs(60);
        let mut state = self.state();
        let now = Instant::now();
        let lately = state.lives_at.iter().filter(|at| now - **at < MINUTE);
        let is_too_much = lately.count() >= 20;
        state.lives.push(submission.clone());
        state.lives_at.push(now);
        if let Some(refusal) = state.live_refusals.pop_front() {
            return (Duration::ZERO, Err(refusal));
        }
        if is_too_much {
            return (Duration::ZERO, Err(LiveRefusal::RateLimited(MINUTE)));
        }
        let Alerting::Known { is_taken, after } = state.alerting else {
            let answer = if submission.is_hurried() {
                Err(LiveRefusal::Invalid)
            } else {
                Ok(LiveAnswer::default())
            };
            return (Duration::ZERO, answer);
        };
        let mut waits = Duration::ZERO;
        let mut phones = Vec::new();
        for phone in submission.phones {
            let last = state.last_seq.entry(phone.device.clone()).or_default();
            let is_late = submission.seq < *last;
            *last = submission.seq.max(*last);
            let alerted = (phone.hurry == Some(Hurry::Alert)).then(|| {
                waits = after;
                is_taken && !is_late && phone.state.is_some()
            });
            phones.push(LiveResult {
                device: phone.device,
                result: "stored".to_owned(),
                alerted,
            });
        }
        let answer = LiveAnswer {
            phones,
            hurry: true,
        };
        (waits, Ok(answer))
    }
}

#[async_trait]
impl MemberServer for FakeServer {
    fn member(&self) -> Member {
        self.state().member.clone().unwrap_or(Member { user: None })
    }

    fn changes(&self) -> Option<watch::Receiver<u64>> {
        Some(self.changes.subscribe())
    }

    fn url(&self) -> Option<Url> {
        Url::parse(SERVER).ok()
    }

    fn device(&self) -> Option<DeviceId> {
        Some(COMPUTER)
    }

    fn computer_name(&self) -> String {
        "Studio\n的 Mac\u{202E}".to_owned()
    }

    async fn access(&self, stale: Option<&str>) -> Result<Zeroizing<String>, ApiError> {
        let mut state = self.state();
        if state
            .member
            .as_ref()
            .is_none_or(|member| !member.is_signed_in())
        {
            return Err(ApiError::new(
                cm_proto::ErrorCode::AuthRequired,
                "signed out",
            ));
        }
        if let Some(stale) = stale {
            state.renewed.push(stale.to_owned());
        }
        state.tokens += 1;
        Ok(Zeroizing::new(format!("secret-token-{}", state.tokens)))
    }

    async fn create_sign_in_code(&self) -> Result<SignInCode, ApiError> {
        let mut state = self.state();
        if let Some(error) = state.code_failures.pop_front() {
            return Err(error);
        }
        state.codes += 1;
        let expires_at = Timestamp::now()
            .checked_add(SignedDuration::from_secs(600))
            .expect("a time");
        Ok(SignInCode::new(CODE, expires_at))
    }

    async fn delete_sign_in_code(&self) -> Result<(), ApiError> {
        self.state().deleted_codes += 1;
        Ok(())
    }

    async fn devices(&self) -> Result<Vec<MemberDevice>, ApiError> {
        let mut state = self.state();
        state.listings += 1;
        if state.is_listing_failing {
            return Err(ApiError::new(
                cm_proto::ErrorCode::ServerUnreachable,
                "down",
            ));
        }
        Ok(state.devices.clone().unwrap_or_else(|| {
            (0..MAX_LISTED_DEVICES)
                .map(|_| MemberDevice {
                    id: "someone else's".to_owned(),
                    kind: Some("phone".to_owned()),
                    signed_in: true,
                })
                .collect()
        }))
    }

    async fn remove_device(&self, device: DeviceId) -> Result<(), ApiError> {
        let mut state = self.state();
        if state.is_removal_failing {
            return Err(ApiError::new(
                cm_proto::ErrorCode::ServerUnreachable,
                "down",
            ));
        }
        if let Some(devices) = &mut state.devices {
            devices.retain(|listed| listed.id != device.to_string());
        }
        state.removed.push(device);
        Ok(())
    }

    async fn push(&self, push: &OutgoingPush) -> Result<(), PushRefusal> {
        let takes = self.state().push_takes;
        if !takes.is_zero() {
            tokio::time::sleep(takes).await;
        }
        let mut state = self.state();
        state.tried_at.push(Instant::now());
        if let Some(refusal) = state.push_refusals.pop_front() {
            return Err(refusal);
        }
        if let Fate::Refused(refusal) = state.push_fate {
            return Err(refusal);
        }
        state.pushes.push(push.clone());
        state.pushed_at.push(Instant::now());
        match state.push_fate {
            Fate::WordLost => Err(PushRefusal::Failed),
            _ => Ok(()),
        }
    }

    async fn live(&self, submission: LiveSubmission) -> Result<LiveAnswer, LiveRefusal> {
        let (after, answer) = self.take_live(submission);
        if !after.is_zero() {
            tokio::time::sleep(after).await;
        }
        answer
    }
}
