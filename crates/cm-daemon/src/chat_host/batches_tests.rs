//! What the answers of `chatHost.list` give, over hosts numbered in the order they were made.

use std::path::PathBuf;

use cm_model::{InstanceId, Preferences};
use cm_proto::{ChatHostEndedBy, ChatHostState, ChatRecord, ErrorCode};
use serde_json::json;
use tokio::sync::watch;

use super::*;
use crate::chat_host::host::Surroundings;
use crate::chat_host::signals::Signals;
use crate::chat_host::store::Saved;
use crate::events::EventBus;

/// A live host whose id is `number`, with a draft of `draft` letters.
fn made_at(created_at: Timestamp, number: u32, draft: usize) -> Arc<Host> {
    let mut saved = Saved::new(
        format!("{number:032x}"),
        InstanceId::generate(),
        "/Users/someone/app".into(),
        "0.1.41".into(),
        ChatRecord(json!({"v": 1, "draft": "x".repeat(draft)})),
    );
    saved.created_at = created_at;
    let (_, preferences) = watch::channel(Preferences::default());
    let surroundings = Surroundings {
        folder: PathBuf::new(),
        run_folder: PathBuf::new(),
        events: EventBus::new(),
        preferences,
        signals: Signals::new(),
    };
    Arc::new(Host::new(saved, None, Vec::new(), surroundings))
}

fn live(number: u32, draft: usize) -> Arc<Host> {
    let created_at = Timestamp::from_second(1_800_000_000 + i64::from(number)).unwrap();
    made_at(created_at, number, draft)
}

fn ended(number: u32, draft: usize) -> Arc<Host> {
    let host = live(number, draft);
    end(&host);
    host
}

fn end(host: &Host) {
    host.lock().ended = Some(ChatHostEndedBy::Exited);
}

/// What a host counts for in an answer.
fn size(host: &ChatHost) -> usize {
    let plain = ChatHost {
        next: None,
        ..host.clone()
    };
    encoded_len(&plain).unwrap() + 1
}

fn next_of(answer: &[ChatHost]) -> Option<Place> {
    let mut said = answer.iter().filter_map(|host| host.next.as_deref());
    let next = said.next().map(|next| Place::parse(next).unwrap());
    assert_eq!(said.next(), None, "one host of an answer says it");
    next
}

/// The answers after `first`, until one leaves none out.
fn asked_on(hosts: &[Arc<Host>], first: &[ChatHost], limit: usize) -> Vec<Vec<ChatHost>> {
    let mut answers = Vec::new();
    let mut next = next_of(first);
    while let Some(after) = next {
        assert!(answers.len() < hosts.len(), "it comes to an end");
        let answer = answer(hosts, Some(&after), limit);
        next = next_of(&answer);
        answers.push(answer);
    }
    answers
}

fn every_answer(hosts: &[Arc<Host>], limit: usize) -> Vec<Vec<ChatHost>> {
    let first = answer(hosts, None, limit);
    let rest = asked_on(hosts, &first, limit);
    std::iter::once(first).chain(rest).collect()
}

fn numbers(answer: &[ChatHost]) -> Vec<u32> {
    answer
        .iter()
        .map(|host| u32::from_str_radix(&host.id, 16).unwrap())
        .collect()
}

fn numbers_of(answers: &[Vec<ChatHost>]) -> Vec<Vec<u32>> {
    answers.iter().map(|answer| numbers(answer)).collect()
}

#[test]
fn hosts_that_fit_are_given_as_they_are_oldest_first() {
    let hosts = [ended(1, 10), live(2, 10), ended(3, 10), live(4, 10)];
    hosts[2].lock().is_blank = true;
    let whole: Vec<ChatHost> = hosts.iter().map(|host| listed_view(host)).collect();
    assert!(whole[2].is_blank);
    let bytes: usize = whole.iter().map(size).sum();
    assert_eq!(answer(&hosts, None, bytes), whole, "none says `next`");
    let short = answer(&hosts, None, bytes - 1);
    assert_eq!(numbers(&short), [2, 3, 4], "one byte less leaves one out");
    assert!(next_of(&short).is_some());
    assert!(answer(&[], None, bytes).is_empty());
}

#[test]
fn every_live_host_is_in_the_first_answer_whatever_they_take() {
    let hosts = [
        live(1, 5000),
        ended(2, 10),
        ended(3, 10),
        live(4, 5000),
        ended(5, 10),
    ];
    let answers = every_answer(&hosts, 100);
    assert_eq!(numbers_of(&answers), [vec![1, 4, 5], vec![3], vec![2]]);
}

#[test]
fn ended_hosts_come_newest_first_each_once_in_answers_within_the_limit() {
    let mut hosts: Vec<_> = (1..=9).map(|number| ended(number, 10)).collect();
    hosts[2] = live(3, 10);
    let limit = 3 * size(&listed_view(&hosts[0]));
    let answers = every_answer(&hosts, limit);
    assert_eq!(
        numbers_of(&answers),
        [vec![3, 8, 9], vec![5, 6, 7], vec![1, 2, 4]]
    );
    for answer in &answers {
        assert!(answer.iter().map(size).sum::<usize>() <= limit);
    }
}

#[test]
fn a_host_larger_than_an_answer_goes_alone() {
    let hosts = [
        ended(1, 10),
        ended(2, 10),
        ended(3, 5000),
        ended(4, 10),
        ended(5, 10),
    ];
    let limit = 2 * size(&listed_view(&hosts[0]));
    let answers = every_answer(&hosts, limit);
    assert_eq!(numbers_of(&answers), [vec![4, 5], vec![3], vec![1, 2]]);
}

#[test]
fn asking_on_works_once_the_host_that_said_next_is_gone() {
    let mut hosts: Vec<_> = (1..=5).map(|number| ended(number, 10)).collect();
    let limit = 2 * size(&listed_view(&hosts[0]));
    let first = answer(&hosts, None, limit);
    assert_eq!(numbers(&first), [4, 5]);
    let after = next_of(&first).unwrap();
    hosts.remove(3);
    assert_eq!(numbers(&answer(&hosts, Some(&after), limit)), [2, 3]);
    hosts.clear();
    assert!(answer(&hosts, Some(&after), limit).is_empty());
}

#[test]
fn hosts_that_end_between_two_answers_have_no_other_skipped() {
    let hosts = [
        live(1, 10),
        ended(2, 10),
        ended(3, 10),
        ended(4, 10),
        live(5, 10),
    ];
    let first = answer(&hosts, None, 1);
    assert_eq!(numbers(&first), [1, 4, 5]);
    end(&hosts[0]);
    end(&hosts[4]);
    let rest = asked_on(&hosts, &first, 1);
    assert_eq!(numbers_of(&rest), [[3], [2], [1]]);
    assert!(
        matches!(rest[2][0].state, ChatHostState::Ended { .. }),
        "given again, as it is now"
    );
}

#[test]
fn hosts_made_within_one_moment_each_come_once() {
    let at = |nanosecond| Timestamp::new(1_800_000_000, nanosecond).unwrap();
    // Made later, the lower the number; two at the very same moment.
    let hosts = [(1, 4), (2, 3), (2, 2), (3, 1)].map(|(nanosecond, number)| {
        let host = made_at(at(nanosecond), number, 10);
        end(&host);
        host
    });
    let mut hosts = Vec::from(hosts);
    hosts.sort_by_key(|host| Place::of(host));
    let answers = every_answer(&hosts, 1);
    assert_eq!(numbers_of(&answers), [[1], [3], [2], [4]]);
}

#[test]
fn only_what_an_answer_said_goes_on() {
    let id = "0123456789abcdef0123456789abcdef";
    let said = format!("{id}@2026-12-23T08:00:00.123456789Z");
    assert_eq!(Place::parse(&said).unwrap().to_string(), said);
    for wrong in [
        "",
        "@",
        id,
        &format!("{id}@"),
        &format!("{id}@soon"),
        &format!("{said}@1"),
        "@2026-12-23T08:00:00Z",
        "../record@2026-12-23T08:00:00Z",
    ] {
        let error = Place::parse(wrong).unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest, "{wrong}");
    }
}
