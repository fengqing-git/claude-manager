use pretty_assertions::assert_eq;

use super::*;

const BEGAN: &str = "2026-11-01T00:00:00Z";

fn at(time: &str) -> Timestamp {
    time.parse().unwrap()
}

fn task(id: &str) -> Subject {
    Subject::Task(id.to_owned())
}

fn keys(keys: &[&str]) -> BTreeSet<String> {
    keys.iter().map(|key| (*key).to_owned()).collect()
}

fn phone(byte: u8) -> PhoneId {
    PhoneId::from_bytes([byte; 16])
}

/// As the next daemon reads it.
fn read(told: &Told) -> Told {
    serde_json::from_str(&serde_json::to_string(told).unwrap()).unwrap()
}

#[test]
fn what_was_told_is_known_to_the_next_daemon_and_nothing_else_is() {
    let mut record = Record::new(at(BEGAN));
    assert!(!record.take_changed(), "nothing to keep yet");
    let board = Subject::Thread("o1".to_owned());
    record.tell(task("t1"), keys(&["t1:q1", "t1:q|2"]));
    record.tell(board.clone(), keys(&["thread:h1@5"]));
    record.tell_goal("o1", CrewGoalNeed::Landing);
    assert!(record.take_changed());
    record.tell(task("t1"), keys(&["t1:q1", "t1:q|2"]));
    record.tell_goal("o1", CrewGoalNeed::Landing);
    assert!(!record.take_changed(), "the same");

    let told = record.all();
    let mut next = Record::new(at("2026-12-01T00:00:00Z"));
    next.restore(read(&told));
    assert!(!next.take_changed());
    assert_eq!(next.all(), told);
    let since = at(BEGAN);
    for key in ["t1:q1", "t1:q|2"] {
        assert!(next.knows(&task("t1"), key, since), "{key}");
        assert!(!next.knows(&task("t2"), key, since), "{key}");
    }
    assert!(!next.knows(&task("t1"), "t1:q3", since));
    assert!(next.knows(&board, "thread:h1@5", since));
    let goal = Told::from([("o1".to_owned(), CrewGoalNeed::Landing)]);
    assert_eq!(next.goals(), &goal);

    next.went(&board, "thread:h1@5");
    assert!(next.take_changed() && !next.knows(&board, "thread:h1@5", since));
    next.retain(|subject| *subject == task("t1"));
    assert!(next.take_changed() && next.goals().is_empty());
    next.forget(&task("t1"));
    assert!(next.take_changed());
    assert_eq!(next.all(), Record::new(since).all());
}

/// An older version kept what goals wait for and nothing else, and drops what it does not know.
#[test]
fn an_older_versions_keeps_its_goals_and_all_before_counts_as_told() {
    let of_older = Told::from([("o1".to_owned(), CrewGoalNeed::Authorize)]);
    let mut record = Record::new(at(BEGAN));
    record.restore(of_older.clone());
    assert_eq!(record.goals(), &of_older);
    assert!(record.take_changed(), "it is kept from now on");
    let before = at("2026-10-31T23:59:59Z");
    assert!(record.is_older(before) && record.knows(&task("t1"), "t1:q1", before));
    assert!(!record.knows(&task("t1"), "t1:q1", at(BEGAN)));
    let mut told = read(&record.all());
    told.retain(|key, need| {
        let is_a_goal = !key.contains('|');
        assert_eq!(is_a_goal, *need != CrewGoalNeed::Unknown, "{key}");
        is_a_goal
    });
    assert_eq!(told, of_older);
}

#[test]
fn it_begins_with_the_clock_it_goes_by() {
    let mut record = Record::new(at("2026-11-01T00:00:00.123456789Z"));
    let since = |record: &Record| record.all().into_keys().next().expect("since when");
    assert_eq!(since(&record), "since|2026-11-01T00:00:00.123Z");
    record.go_by(at("2026-11-01T00:00:00.123Z"));
    assert!(!record.take_changed());
    record.go_by(at("2026-10-31T10:00:00Z"));
    assert!(record.take_changed());
    assert_eq!(since(&record), "since|2026-10-31T09:59:00Z");
}

#[test]
fn what_is_yet_to_ring_is_read_as_it_was_kept() {
    let mut owed: Vec<Owed> = [
        Subject::Task("t1".to_owned()),
        Subject::Goal("g1".to_owned()),
        Subject::Decision("g1".to_owned()),
        Subject::Thread("g1".to_owned()),
    ]
    .into_iter()
    .flat_map(|subject| {
        ["ask:a1|a2", ""].map(|about| Owed {
            phone: phone(1),
            subject: subject.clone(),
            about: about.to_owned(),
        })
    })
    .collect();
    let mut record = Record::new(at(BEGAN));
    record.tell_goal("o1", CrewGoalNeed::NoLead);
    let before = record.all();
    let mut told = before.clone();
    owed.iter().for_each(|owed| owed.keep(&mut told));
    assert_eq!(told.len(), before.len() + owed.len());
    let mut told = read(&told);
    let mut taken = Owed::take(&mut told);
    taken.sort();
    owed.sort();
    assert_eq!(taken, owed);
    assert_eq!(told, before);

    let reply = Owed {
        phone: phone(1),
        subject: Subject::Reply("g1".to_owned()),
        about: String::new(),
    };
    reply.keep(&mut told);
    assert_eq!(told, before, "no later daemon tells of it");
    let broken = ["owed|x|task|t1|a", "owed|1|2", "told|task", "since|x"];
    let mut told: Told = broken
        .map(|key| (key.to_owned(), CrewGoalNeed::Unknown))
        .into();
    assert_eq!(Owed::take(&mut told), []);
    let mut record = Record::new(at(BEGAN));
    record.restore(told);
    assert_eq!(record.all(), Record::new(at(BEGAN)).all());
}
