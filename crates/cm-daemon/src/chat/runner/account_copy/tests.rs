//! When the watch asks for the copy, on paused time; what the runner makes of the answers is in
//! `tests/chat_runner/account_copy_served.rs`.

use super::*;

const ORIGINAL: &str = "11111111-2222-4333-8444-555555555555";
const COPY: &str = "22222222-2222-4333-8444-555555555555";

fn copy() -> AccountCopy {
    AccountCopy {
        from: ORIGINAL.into(),
        session: COPY.into(),
        made_title: Some("Hello there (Branch)".into()),
    }
}

fn watching(start: &LaunchStart) -> CopyWatch {
    let mut watch = CopyWatch::new();
    watch.begins(start);
    watch
}

fn resumed() -> CopyWatch {
    watching(&LaunchStart::Resume {
        session: ORIGINAL.into(),
    })
}

fn answered(copy: Option<AccountCopy>) -> oneshot::Receiver<Option<AccountCopy>> {
    let (sender, answer) = oneshot::channel();
    sender.send(copy).unwrap();
    answer
}

/// What comes of `watch` within `wait`; none when nothing does.
async fn news_within(watch: &mut CopyWatch, wait: Duration) -> Option<CopyNews> {
    tokio::time::timeout(wait, watch.news()).await.ok()
}

const LONG: Duration = Duration::from_secs(60 * 60);

#[tokio::test(start_paused = true)]
async fn it_is_asked_for_once_the_question_is_answered() {
    let mut watch = resumed();
    watch.question(false);
    assert_eq!(news_within(&mut watch, LONG).await, None, "not asked yet");
    watch.question(true);
    let soon = Duration::from_millis(1);
    assert_eq!(news_within(&mut watch, soon).await, Some(CopyNews::Due));
    watch.asked(answered(Some(copy())));
    let found = news_within(&mut watch, soon).await;
    assert_eq!(found, Some(CopyNews::Found(copy())));
}

/// The person may still sign in to the other account, or leave.
#[tokio::test(start_paused = true)]
async fn it_is_asked_for_again_a_few_times_ever_later() {
    let mut watch = resumed();
    watch.question(true);
    let began = Instant::now();
    let mut asked = Vec::new();
    while let Some(news) = news_within(&mut watch, LONG).await {
        assert_eq!(news, CopyNews::Due);
        asked.push(began.elapsed().as_secs());
        watch.asked(answered(None));
    }
    assert_eq!(asked, [0, 1, 3, 7, 15, 30, 60, 120]);
}

#[tokio::test(start_paused = true)]
async fn a_question_that_shows_again_starts_over() {
    let mut watch = resumed();
    watch.question(true);
    assert_eq!(news_within(&mut watch, LONG).await, Some(CopyNews::Due));
    watch.asked(answered(None));
    watch.question(false);
    assert_eq!(news_within(&mut watch, LONG).await, None, "it shows");
    watch.question(true);
    let soon = Duration::from_millis(1);
    assert_eq!(news_within(&mut watch, soon).await, Some(CopyNews::Due));
}

/// Such as a runner that was asked for something else while Linux still thinks.
#[tokio::test(start_paused = true)]
async fn waiting_for_the_answer_may_be_left_and_taken_up_again() {
    let mut watch = resumed();
    watch.question(true);
    assert_eq!(news_within(&mut watch, LONG).await, Some(CopyNews::Due));
    let (sender, answer) = oneshot::channel();
    watch.asked(answer);
    let second = Duration::from_secs(1);
    assert_eq!(news_within(&mut watch, second).await, None);
    sender.send(Some(copy())).unwrap();
    assert_eq!(
        news_within(&mut watch, second).await,
        Some(CopyNews::Found(copy()))
    );
}

#[tokio::test(start_paused = true)]
async fn only_a_conversation_taken_up_can_go_on_in_a_copy() {
    let session = ORIGINAL.to_owned();
    for start in [
        LaunchStart::New {
            session: session.clone(),
        },
        LaunchStart::Fork { session },
    ] {
        let mut watch = watching(&start);
        watch.question(true);
        assert_eq!(news_within(&mut watch, LONG).await, None, "{start:?}");
    }
    let mut over = resumed();
    over.question(true);
    over.ends();
    assert_eq!(news_within(&mut over, LONG).await, None);
}

/// One that could not be is seen to at the next start.
#[tokio::test(start_paused = true)]
async fn only_what_was_carried_over_whole_is_said_to_be() {
    let mut watch = resumed();
    let (done, carried) = oneshot::channel();
    watch.carried = Some(carried);
    done.send(()).unwrap();
    let news = news_within(&mut watch, LONG).await;
    assert_eq!(news, Some(CopyNews::CarriedOver));
    assert_eq!(news_within(&mut watch, LONG).await, None, "said once");

    let (failed, carried) = oneshot::channel();
    watch.carried = Some(carried);
    drop(failed);
    assert_eq!(news_within(&mut watch, LONG).await, None);
}
