//! Holds the rules here against `cm-conversations-migrate`, which brings records together in
//! Linux: random pairs of records, each brought together by both.

use std::process::Command;
use std::{fs, io};

use serde::Deserialize;

use super::bring::{Outcome, bring};
use super::folder::Folder;
use super::record::Use;

const SCRIPT: &str = include_str!("../../../cm-guest/assets/cm-conversations-migrate");
const PAIRS: usize = 500;

/// Cuts a conversation in two in every way and says what the script makes of the halves.
const MAKE_PAIRS: &str = r#"
import contextlib, io, random, shutil
time.sleep = lambda _: None
root, count = sys.argv[1], int(sys.argv[2])
random.seed(1)
ID = '00000000-0000-4000-8000-000000000000'
KINDS = ['user'] * 6 + ['assistant'] * 4 + ['system', 'custom-title', 'last-prompt', 'mode', 'summary']

def said(kind, **more):
    return json.dumps({'type': kind, **more}, separators=(',', ':')).encode() + b'\n'

def conversation():
    lines, last, number = [], None, 0
    for _ in range(random.randint(1, 9)):
        kind = random.choice(KINDS)
        if kind in ('custom-title', 'last-prompt', 'mode', 'summary'):
            lines.append(said(kind, text=random.choice('ab')))
            continue
        number += 1
        parent = last if random.random() < 0.85 else random.choice([None, *map(str, range(1, number))])
        if random.random() < 0.12:
            lines.append(said('system', subtype='compact_boundary', uuid=str(number), parentUuid=None, logicalParentUuid=parent))
        else:
            lines.append(said(kind, uuid=str(number), parentUuid=parent))
        last = str(number)
    return lines

def part(lines):
    way, (start, end) = random.random(), sorted(random.randint(0, len(lines)) for _ in range(2))
    if way < 0.3: kept = lines[:end]
    elif way < 0.6: kept = lines[start:]
    elif way < 0.85: kept = lines[:start] + lines[end:]
    else: kept = [line for line in lines if random.random() < 0.6]
    if kept and random.random() < 0.12:
        at = random.randrange(len(kept))
        kept[at] = kept[at].replace(b'{', b'{"x":1,', 1)
    if random.random() < 0.1:
        kept.append(said('user', uuid=str(random.randint(50, 55)), parentUuid=str(random.randint(1, 9))))
    if random.random() < 0.05:
        kept.insert(random.randint(0, len(kept)), random.choice([b'\n', b'\r\n', b'odd\n', b'[1]\n', b'{"type":5}\n']))
    text = b''.join(kept)
    if random.random() < 0.08: text += random.choice([b'{"type":"us', b'{"ty', b'half'])
    elif random.random() < 0.05: text = text[:-1]
    return text

path = '/-p/' + ID + '.jsonl'
while count:
    lines = conversation()
    own, there, is_open = part(lines), part(lines), random.random() < 0.4
    if not own: continue
    count -= 1
    disk, view = root + '/disk', root + '/view'
    for side, text in ((disk, own), (view, there)):
        os.makedirs(side + '/-p')
        if text or side == disk:
            with open(side + path, 'wb') as stream: stream.write(text)
    sys.argv = ['', disk, view, root + '/marker', root + '/report'] + [ID] * is_open
    out = io.StringIO()
    with contextlib.redirect_stdout(out): main()
    counts = json.loads(out.getvalue())
    [outcome] = [name for name in ('copied', 'joined', 'present', 'diverged') if counts.get(name)]
    with open(view + path, 'rb') as stream: result = stream.read()
    print(json.dumps({'own': own.decode(), 'there': there.decode(), 'is_open': is_open, 'outcome': outcome, 'result': result.decode()}))
    shutil.rmtree(disk); shutil.rmtree(view); os.unlink(root + '/marker')
"#;

#[derive(Debug, Deserialize)]
struct Pair {
    own: String,
    there: String,
    is_open: bool,
    outcome: String,
    result: String,
}

#[test]
fn both_programs_bring_records_together_alike() {
    let scratch = tempfile::tempdir().unwrap();
    let script = SCRIPT.split("if __name__ == '__main__':").next().unwrap();
    let output = cm_platform::std_child_output(
        Command::new("python3")
            .arg("-c")
            .arg(format!("{script}\n{MAKE_PAIRS}"))
            .arg(scratch.path())
            .arg(PAIRS.to_string()),
    )
    .unwrap();
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{errors}");
    let pairs: Vec<Pair> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(pairs.len(), PAIRS);
    for (at, pair) in pairs.iter().enumerate() {
        let (outcome, result) = brought(&scratch.path().join(format!("pair-{at}")), pair);
        assert_eq!(outcome, pair.outcome, "{pair:#?}");
        assert_eq!(result, pair.result, "{pair:#?}");
    }
}

fn brought(place: &std::path::Path, pair: &Pair) -> (&'static str, String) {
    let name = "a.jsonl";
    let (own, library) = (place.join("own"), place.join("library"));
    for (side, text) in [(&own, &pair.own), (&library, &pair.there)] {
        fs::create_dir_all(side).unwrap();
        if !text.is_empty() {
            fs::write(side.join(name), text).unwrap();
        }
    }
    let by = Use {
        is_open: pair.is_open,
        is_written: false,
    };
    let own = Folder::open(&own).unwrap().unwrap();
    let there = || -> io::Result<Folder> { Ok(Folder::open(&library)?.unwrap()) };
    let outcome = match bring(&own, name, by, there).unwrap() {
        Outcome::New | Outcome::Completed => "copied",
        Outcome::Joined => "joined",
        Outcome::Present => "present",
        Outcome::Diverged => "diverged",
        Outcome::Skipped => "skipped",
    };
    let result = fs::read_to_string(library.join(name)).unwrap();
    (outcome, result)
}
