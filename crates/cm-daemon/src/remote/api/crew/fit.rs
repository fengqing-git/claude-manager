//! 協作's answers cut to what one answer to a phone holds.

use cm_chat_proto::limits::encoded_len;
use cm_remote::api::limits::{CREW_PAGE_BYTES, MAX_BODY_BYTES};
use cm_remote::api::{
    CrewLineups, CrewMerges, CrewOverview, CrewTaskDetail, CrewTranscript, CrewTranscriptItem,
};
use serde::Serialize;

/// Room in one answer for what goes around.
const AROUND: usize = 1024;

pub(super) fn len<T: Serialize>(value: &T) -> usize {
    encoded_len(value).unwrap_or(usize::MAX)
}

pub(super) fn fits_body<T: Serialize>(value: &T) -> bool {
    len(value).saturating_add(AROUND) <= MAX_BODY_BYTES
}

pub(super) fn fits_page<T: Serialize>(value: &T) -> bool {
    len(value) <= CREW_PAGE_BYTES
}

/// The files lose their last, then the history its oldest, until it fits.
pub(super) fn detail(mut detail: CrewTaskDetail) -> CrewTaskDetail {
    let all = u32::try_from(detail.files.len()).unwrap_or(u32::MAX);
    while !fits_body(&detail) {
        if detail.files.len() > 20 {
            let kept = detail.files.len() / 2;
            detail.files.truncate(kept.max(20));
            detail.files_total = Some(all);
        } else if !detail.history.is_empty() {
            let cut = detail.history.len().div_ceil(2);
            detail.history.drain(..cut);
        } else if !detail.files.is_empty() {
            detail.files.clear();
            detail.files_total = Some(all);
        } else {
            break;
        }
    }
    detail
}

/// Merges lose the files in conflict, from the last, then their reasons.
pub(super) fn merges(mut merges: CrewMerges) -> CrewMerges {
    for index in (0..merges.merges.len()).rev() {
        if fits_body(&merges) {
            return merges;
        }
        merges.merges[index].files.clear();
    }
    for index in (0..merges.merges.len()).rev() {
        if fits_body(&merges) {
            break;
        }
        let merge = &mut merges.merges[index];
        merge.reason = None;
        merge.task.question = None;
        merge.task.summary = None;
    }
    merges
}

pub(super) fn lineups(mut lineups: CrewLineups) -> CrewLineups {
    while lineups.lineups.len() > 1 && !fits_page(&lineups) {
        lineups.lineups.pop();
    }
    lineups
}

/// The events nearest to where the page was asked from, as many as fit: the first with `after`,
/// the last otherwise. What was cut off is told by the numbers the page covers.
pub(super) fn transcript(mut page: CrewTranscript, is_after: bool) -> CrewTranscript {
    while page.events.len() > 1 && !fits_page(&page) {
        let kept = page.events.len() / 2;
        if is_after {
            if let Some(first_cut) = page.events.get(kept) {
                page.to = first_cut.seq;
            }
            page.events.truncate(kept);
            page.has_later = true;
        } else {
            let cut = page.events.len() - kept;
            page.events.drain(..cut);
            if let Some(first) = page.events.first() {
                page.from = first.seq;
            }
            page.has_earlier = true;
        }
    }
    // One too large for any answer would keep the page, and all past it, from being read.
    if !fits_body(&page)
        && let Some(event) = page.events.first_mut()
    {
        event.item = CrewTranscriptItem::Unknown;
    }
    page
}

/// The pages of an overview, in the order of its lists; every page says the pause.
pub(super) fn pages(whole: CrewOverview) -> Vec<CrewOverview> {
    let CrewOverview {
        pause,
        projects,
        workers,
        goals,
        tasks,
        lineups,
        next: _,
    } = whole;
    let mut pages = Pages {
        blank: CrewOverview {
            pause,
            ..CrewOverview::default()
        },
        pages: Vec::new(),
        size: 0,
    };
    for project in projects {
        pages.room(len(&project)).projects.push(project);
    }
    for worker in workers {
        pages.room(len(&worker)).workers.push(worker);
    }
    for goal in goals {
        pages.room(len(&goal)).goals.push(goal);
    }
    for task in tasks {
        pages.room(len(&task)).tasks.push(task);
    }
    for lineup in lineups {
        pages.room(len(&lineup)).lineups.push(lineup);
    }
    if pages.pages.is_empty() {
        pages.pages.push(pages.blank.clone());
    }
    pages.pages
}

struct Pages {
    blank: CrewOverview,
    pages: Vec<CrewOverview>,
    size: usize,
}

impl Pages {
    /// The page the next entry, of `size`, goes on.
    fn room(&mut self, size: usize) -> &mut CrewOverview {
        if self.pages.is_empty() || self.size.saturating_add(size) > CREW_PAGE_BYTES {
            self.pages.push(self.blank.clone());
            self.size = len(&self.blank);
        }
        self.size = self.size.saturating_add(size).saturating_add(1);
        let last = self.pages.len() - 1;
        &mut self.pages[last]
    }
}

#[cfg(test)]
mod tests {
    use cm_remote::api::{CrewGoal, CrewProject, CrewTask, CrewTranscriptEvent};
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    const AT: &str = "2026-11-21T08:00:00Z";

    fn goal(id: usize, title: &str) -> CrewGoal {
        serde_json::from_value(json!({
            "id": format!("o{id:05}"), "project": "g1a2b3", "title": title,
            "createdAt": AT, "updatedAt": AT,
        }))
        .unwrap()
    }

    fn task(title: &str) -> CrewTask {
        serde_json::from_value(json!({
            "id": "t00001", "goal": "o00001", "project": "g1a2b3", "title": title,
            "summary": "x".repeat(2000), "createdAt": AT, "since": AT,
        }))
        .unwrap()
    }

    #[test]
    fn an_overview_comes_in_pages_that_hold_it_all() {
        let project: CrewProject = serde_json::from_value(json!({
            "id": "g1a2b3", "createdAt": AT, "updatedAt": AT,
        }))
        .unwrap();
        let title = "x".repeat(1000);
        let whole = CrewOverview {
            projects: vec![project],
            goals: (0..500).map(|id| goal(id, &title)).collect(),
            tasks: vec![task("t"); 60],
            ..CrewOverview::default()
        };
        let pages = pages(whole.clone());
        assert!(pages.len() > 3);
        let mut goals = Vec::new();
        for page in &pages {
            assert!(fits_body(page), "{}", len(page));
            assert_eq!(page.pause, whole.pause);
            goals.extend(page.goals.iter().map(|goal| goal.id.clone()));
        }
        let all: Vec<String> = whole.goals.iter().map(|goal| goal.id.clone()).collect();
        assert_eq!(goals, all);
        assert_eq!(pages.iter().map(|page| page.tasks.len()).sum::<usize>(), 60);
        assert_eq!(super::pages(CrewOverview::default()).len(), 1);
    }

    #[test]
    fn the_largest_task_still_fits_an_answer() {
        // Escapes make JSON longer than its text.
        let escaped = "\u{1}".repeat(2048);
        let large: CrewTaskDetail = serde_json::from_value(json!({
            "task": task("t"),
            "spec": { "text": "\u{1}".repeat(16 * 1024), "total": 32768 },
            "report": { "text": "\n".repeat(32 * 1024) },
            "files": (0..200).map(|_| json!({ "path": "a".repeat(400) })).collect::<Vec<_>>(),
            "history": (0..200)
                .map(|_| json!({ "at": AT, "what": "note", "text": escaped }))
                .collect::<Vec<_>>(),
        }))
        .unwrap();
        assert!(!fits_body(&large));
        let cut = detail(large);
        assert!(fits_body(&cut));
        assert!(!cut.spec.text.is_empty() && cut.report.is_some());
        assert_eq!(cut.files_total, Some(200));
    }

    #[test]
    fn fifty_merges_still_fit_an_answer() {
        let merge = json!({
            "task": task("t"), "result": "conflict",
            "files": (0..20).map(|_| "漢".repeat(130)).collect::<Vec<_>>(),
            "reason": "x".repeat(2000),
        });
        let many: CrewMerges =
            serde_json::from_value(json!({ "merges": vec![merge; 50] })).unwrap();
        assert!(!fits_body(&many));
        let cut = merges(many);
        assert!(fits_body(&cut));
        assert_eq!(cut.merges.len(), 50, "each task's result is there");
    }

    #[test]
    fn a_transcript_keeps_what_is_nearest_to_where_it_was_asked_from() {
        let event = |seq: u64| -> CrewTranscriptEvent {
            serde_json::from_value(json!({
                "seq": seq, "at": AT,
                "item": { "kind": "text", "text": { "text": "x".repeat(4000) } },
            }))
            .unwrap()
        };
        let page = CrewTranscript {
            task: "t00001".into(),
            events: (1..=200).map(event).collect(),
            from: 1,
            to: 201,
            next: 201,
            has_earlier: false,
            has_later: false,
        };
        let latest = transcript(page.clone(), false);
        assert!(fits_page(&latest) && latest.has_earlier && !latest.has_later);
        assert_eq!(latest.events.last().unwrap().seq, 200);
        assert_eq!((latest.from, latest.to), (latest.events[0].seq, 201));
        let onward = transcript(page, true);
        assert!(fits_page(&onward) && onward.has_later && !onward.has_earlier);
        assert_eq!(onward.from, 1);
        assert_eq!(onward.to, onward.events.last().unwrap().seq + 1);
    }

    #[test]
    fn an_event_too_large_for_any_answer_goes_without_its_words() {
        let todo = json!({ "content": "\n".repeat(2048), "activeForm": "\"".repeat(2048) });
        let page: CrewTranscript = serde_json::from_value(json!({
            "task": "t00001", "from": 7, "to": 8, "next": 8,
            "events": [{
                "seq": 7, "at": AT, "item": { "kind": "todos", "items": vec![todo; 50] },
            }],
        }))
        .unwrap();
        assert!(!fits_body(&page));
        let shown = transcript(page, true);
        assert!(fits_body(&shown));
        assert_eq!(shown.events[0].item, CrewTranscriptItem::Unknown);
        assert_eq!((shown.from, shown.to), (7, 8), "read past");
    }
}
