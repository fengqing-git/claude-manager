//! What the new tables take (`0064_crew.sql`'s CHECKs) where the old ones took more: such a value
//! is cut or left out, so that one odd row never keeps everything from being converted. Goals,
//! their branches and the handbooks were checked as strictly before.

use cm_proto::{MAX_CREW_NAME_CHARS, MAX_CREW_NOTE_CHARS, MAX_CREW_SEATS};
use cm_store::{CrewConversion, CrewMemberRecord, CrewProjectRecord};

const MAX_PROJECT_NAME: usize = 256;
const MAX_MODEL: usize = 128;
const MAX_EFFORT: usize = 32;
const MAX_NEWS_BYTES: usize = 128 * 1024;

/// What was cut or left out, for the log: never the values.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Unfit(Vec<String>);

impl Unfit {
    fn note(&mut self, whose: &str, what: &str) {
        self.0.push(format!("{whose} {what}"));
    }

    pub(super) fn log(&self) {
        if !self.0.is_empty() {
            tracing::warn!(
                count = self.0.len(),
                first = ?self.0.iter().take(20).collect::<Vec<_>>(),
                "old values the crew does not take were cut or left out"
            );
        }
    }
}

pub(super) fn fit(conversion: &mut CrewConversion) -> Unfit {
    let mut unfit = Unfit::default();
    for project in &mut conversion.projects {
        fit_project(project, &mut unfit);
    }
    conversion.tasks.retain(|task| {
        let is_fit = (4..=6).contains(&chars(&task.task.id));
        if !is_fit {
            unfit.note("a task", "id");
        }
        is_fit
    });
    conversion.news.retain(|news| {
        let is_fit = news.body.len() <= MAX_NEWS_BYTES;
        if !is_fit {
            unfit.note(&news.goal, "note");
        }
        is_fit
    });
    unfit
}

/// As SQLite's `length` counts it: up to a NUL.
fn chars(text: &str) -> usize {
    text.chars().take_while(|char| *char != '\0').count()
}

fn is_within(text: &str, most: usize) -> bool {
    (1..=most).contains(&chars(text))
}

fn cut(text: &str, most: usize) -> String {
    text.chars()
        .filter(|char| *char != '\0')
        .take(most)
        .collect()
}

fn fit_project(project: &mut CrewProjectRecord, unfit: &mut Unfit) {
    if let Some(name) = &project.name
        && !is_within(name, MAX_PROJECT_NAME)
    {
        unfit.note(&project.id, "name");
        let name = cut(name, MAX_PROJECT_NAME);
        project.name = (!name.is_empty()).then_some(name);
    }
    for member in &mut project.members {
        fit_member(member, unfit);
    }
}

fn fit_member(member: &mut CrewMemberRecord, unfit: &mut Unfit) {
    if !is_within(&member.name, MAX_CREW_NAME_CHARS) {
        unfit.note(&member.id, "name");
        // Its id tells it from the project's other cards.
        let name = cut(&member.name, MAX_CREW_NAME_CHARS);
        member.name = if name.is_empty() {
            member.id.clone()
        } else {
            name
        };
    }
    for (value, most, what) in [
        (&mut member.model, MAX_MODEL, "model"),
        (&mut member.effort, MAX_EFFORT, "effort"),
        (&mut member.tier, MAX_EFFORT, "tier"),
    ] {
        // Cut, it would be another model: the worker's own choice stands instead.
        if value
            .as_deref()
            .is_some_and(|value| !is_within(value, most))
        {
            *value = None;
            unfit.note(&member.id, what);
        }
    }
    if !(1..=MAX_CREW_SEATS).contains(&member.seats) {
        member.seats = member.seats.clamp(1, MAX_CREW_SEATS);
        unfit.note(&member.id, "seats");
    }
    if let Some(note) = &member.note
        && chars(note) > MAX_CREW_NOTE_CHARS
    {
        member.note = Some(cut(note, MAX_CREW_NOTE_CHARS));
        unfit.note(&member.id, "note");
    }
}
