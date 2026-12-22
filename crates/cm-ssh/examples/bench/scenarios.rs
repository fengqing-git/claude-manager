//! The four comparisons. Each tool starts cold (ours opens its pool inside the timed part
//! too), runs `runs` times, and the best time counts; outputs are verified afterwards.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use cm_ssh::{
    Connection, CopyOptions, Endpoint, ExecRequest, Exit, Pool, PoolOptions, SyncOptions, copy,
    sync,
};

use crate::report::Row;
use crate::{Bench, ROOT, data};

const BIG: u64 = 1 << 30;
const TREE_FILES: usize = 5000;
const SCP_SUBSET: usize = 500;

fn bench_dir() -> PathBuf {
    PathBuf::from(ROOT).join("data/bench")
}

fn local(name: &str) -> PathBuf {
    bench_dir().join("local").join(name)
}

fn remote(name: &str) -> PathBuf {
    bench_dir().join("remote").join(name)
}

fn fresh(path: &Path) {
    if path.is_dir() {
        std::fs::remove_dir_all(path).unwrap();
    } else if path.exists() {
        std::fs::remove_file(path).unwrap();
    }
}

pub fn prepare_data() {
    for dir in ["local", "remote", "source"] {
        std::fs::create_dir_all(bench_dir().join(dir)).unwrap();
    }
    let big = bench_dir().join("source/big.bin");
    if std::fs::metadata(&big).map(|meta| meta.len()).ok() != Some(BIG) {
        eprintln!("writing 1 GiB test file");
        data::write_random(&big, BIG, 1).unwrap();
    }
    for (name, files) in [("tree", TREE_FILES), ("tree-small", SCP_SUBSET)] {
        let tree = bench_dir().join("source").join(name);
        if !tree.join(".done").exists() {
            fresh(&tree);
            std::fs::create_dir_all(&tree).unwrap();
            let bytes = data::write_tree(&tree, files, 7).unwrap();
            eprintln!("wrote {files} files, {} MiB", bytes >> 20);
            std::fs::write(tree.join(".done"), b"").unwrap();
        }
    }
}

fn row(scenario: &str, bench: &Bench, tool: &str, time: Duration, bytes: Option<u64>) -> Row {
    Row {
        scenario: scenario.to_owned(),
        rtt: bench.rtt,
        tool: tool.to_owned(),
        time,
        bytes,
        note: String::new(),
    }
}

/// The best of `runs`; a run over 20 s is not repeated.
async fn best<F, Fut>(runs: usize, mut run: F) -> Duration
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Duration>,
{
    let mut best = Duration::MAX;
    for _ in 0..runs.max(1) {
        let time = run().await;
        best = best.min(time);
        if time > Duration::from_secs(20) {
            break;
        }
    }
    best
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(work).await.unwrap()
}

async fn connections(bench: &Bench, count: usize) -> (Pool, Vec<Connection>) {
    let pool = Pool::new(PoolOptions::default());
    let connections = pool
        .get_many("bench", count, |_| async { Ok(bench.route.clone()) })
        .await
        .unwrap();
    (pool, connections)
}

fn machine<'a>(connections: &'a [Connection], path: &Path) -> Endpoint<'a> {
    Endpoint::Machine {
        shell: &connections[0],
        sftp: connections.to_vec(),
        path: path.display().to_string(),
    }
}

pub async fn commands(bench: &Bench) -> Vec<Row> {
    const COUNT: usize = 50;
    let ours = best(bench.runs, || async {
        let started = Instant::now();
        let pool = Pool::new(PoolOptions::default());
        for _ in 0..COUNT {
            let connection = pool
                .get("bench", |_| async { Ok(bench.route.clone()) })
                .await
                .unwrap();
            let output = connection
                .exec(ExecRequest {
                    command: "true".into(),
                    stdin: None,
                    timeout: Duration::from_secs(30),
                    max_output: 1024,
                })
                .await
                .unwrap();
            assert_eq!(output.exit, Exit::Code(0));
        }
        started.elapsed()
    })
    .await;
    let target = &bench.target;
    let system = best(bench.runs, || async {
        let started = Instant::now();
        for _ in 0..COUNT {
            target.ssh("true");
        }
        started.elapsed()
    })
    .await;
    let scenario = "50 sequential `true` commands";
    vec![
        row(scenario, bench, "cm-ssh (pooled)", ours, None),
        row(scenario, bench, "ssh (new connection each)", system, None),
    ]
}

pub async fn big_file(bench: &Bench) -> Vec<Row> {
    let source = bench_dir().join("source/big.bin");
    let expected = blocking({
        let source = source.clone();
        move || data::file_hash(&source).unwrap()
    })
    .await;
    let check = |path: PathBuf, expected: String| async move {
        let hash = blocking(move || data::file_hash(&path).unwrap()).await;
        assert_eq!(hash, expected, "copy differs");
    };
    let (up, down) = (remote("big.bin"), local("big.bin"));
    let mut rows = Vec::new();
    let options = CopyOptions::default();
    let ours_up = best(bench.runs, || async {
        fresh(&up);
        let started = Instant::now();
        let (_pool, connections) = connections(bench, options.parallel).await;
        copy(
            Endpoint::Local(source.clone()),
            machine(&connections, &up),
            &options,
        )
        .await
        .unwrap();
        started.elapsed()
    })
    .await;
    check(up.clone(), expected.clone()).await;
    let ours_down = best(bench.runs, || async {
        fresh(&down);
        let started = Instant::now();
        let (_pool, connections) = connections(bench, options.parallel).await;
        copy(
            machine(&connections, &up),
            Endpoint::Local(down.clone()),
            &options,
        )
        .await
        .unwrap();
        started.elapsed()
    })
    .await;
    check(down.clone(), expected.clone()).await;
    let target = &bench.target;
    let scp_up = best(bench.runs, || async {
        fresh(&up);
        target.scp_up(&source, &up, false)
    })
    .await;
    check(up.clone(), expected.clone()).await;
    let scp_down = best(bench.runs, || async {
        fresh(&down);
        target.scp_down(&up, &down, false)
    })
    .await;
    check(down.clone(), expected.clone()).await;
    let sftp_up = best(bench.runs, || async {
        fresh(&up);
        target.sftp_batch(&format!("put {} {}\n", source.display(), up.display()))
    })
    .await;
    check(up.clone(), expected.clone()).await;
    let sftp_down = best(bench.runs, || async {
        fresh(&down);
        target.sftp_batch(&format!("get {} {}\n", up.display(), down.display()))
    })
    .await;
    check(down.clone(), expected.clone()).await;
    fresh(&up);
    fresh(&down);
    for (scenario, ours, scp, sftp) in [
        ("1 GiB file upload", ours_up, scp_up, sftp_up),
        ("1 GiB file download", ours_down, scp_down, sftp_down),
    ] {
        rows.push(row(scenario, bench, "cm-ssh", ours, Some(BIG)));
        rows.push(row(scenario, bench, "scp", scp, Some(BIG)));
        rows.push(row(scenario, bench, "sftp -b", sftp, Some(BIG)));
    }
    rows
}

pub async fn tree(bench: &Bench) -> Vec<Row> {
    let source = bench_dir().join("source/tree");
    let small = bench_dir().join("source/tree-small");
    let expected = blocking({
        let source = source.clone();
        move || without_marker(data::manifest(&source).unwrap())
    })
    .await;
    let bytes: u64 = expected.values().map(|(size, _)| size).sum();
    let check = |path: PathBuf, expected: std::collections::BTreeMap<String, (u64, String)>| async move {
        let manifest = blocking(move || without_marker(data::manifest(&path).unwrap())).await;
        assert!(manifest == expected, "folder copy differs");
    };
    let (up, down) = (remote("tree"), local("tree"));
    let options = CopyOptions::default();
    let target = &bench.target;
    let mut rows = Vec::new();
    let scenario_up = format!("Folder upload ({TREE_FILES} files, {} MiB)", bytes >> 20);
    let scenario_down = format!("Folder download ({TREE_FILES} files, {} MiB)", bytes >> 20);
    let ours_up = best(bench.runs, || async {
        fresh(&up);
        let started = Instant::now();
        let (_pool, connections) = connections(bench, options.parallel).await;
        copy(
            Endpoint::Local(source.clone()),
            machine(&connections, &up),
            &options,
        )
        .await
        .unwrap();
        started.elapsed()
    })
    .await;
    check(up.clone(), expected.clone()).await;
    let ours_down = best(bench.runs, || async {
        fresh(&down);
        let started = Instant::now();
        let (_pool, connections) = connections(bench, options.parallel).await;
        copy(
            machine(&connections, &up),
            Endpoint::Local(down.clone()),
            &options,
        )
        .await
        .unwrap();
        started.elapsed()
    })
    .await;
    check(down.clone(), expected.clone()).await;
    rows.push(row(&scenario_up, bench, "cm-ssh", ours_up, Some(bytes)));
    rows.push(row(&scenario_down, bench, "cm-ssh", ours_down, Some(bytes)));
    let rsync_up = best(bench.runs, || async {
        fresh(&up);
        std::fs::create_dir_all(&up).unwrap();
        target.rsync_up(&source, &up)
    })
    .await;
    check(up.clone(), expected.clone()).await;
    let rsync_down = best(bench.runs, || async {
        fresh(&down);
        std::fs::create_dir_all(&down).unwrap();
        target.rsync_down(&up, &down)
    })
    .await;
    check(down.clone(), expected.clone()).await;
    rows.push(row(&scenario_up, bench, "rsync -a", rsync_up, Some(bytes)));
    rows.push(row(
        &scenario_down,
        bench,
        "rsync -a",
        rsync_down,
        Some(bytes),
    ));
    // scp -r pays round trips per file; beyond 0 ms it is timed on a 500-file subset and
    // scaled by the file count unless --scp-tree-full.
    let (scp_source, scale, note) = if bench.rtt == 0 || bench.scp_tree_full {
        (source.clone(), 1.0, String::new())
    } else {
        (
            small.clone(),
            (TREE_FILES / SCP_SUBSET) as f64,
            format!("{SCP_SUBSET}-file subset × {}", TREE_FILES / SCP_SUBSET),
        )
    };
    let scp_up = best(1, || async {
        fresh(&up);
        target.scp_up(&scp_source, &up, true)
    })
    .await;
    let scp_down = best(1, || async {
        fresh(&down);
        target.scp_down(&up, &down, true)
    })
    .await;
    if scale == 1.0 {
        check(down.clone(), expected.clone()).await;
    }
    for (scenario, time) in [(&scenario_up, scp_up), (&scenario_down, scp_down)] {
        let mut scp = row(scenario, bench, "scp -r", time.mul_f64(scale), Some(bytes));
        scp.note = note.clone();
        rows.push(scp);
    }
    fresh(&up);
    fresh(&down);
    rows
}

pub async fn resync(bench: &Bench) -> Vec<Row> {
    let original = bench_dir().join("source/tree");
    let work = local("resync-source");
    let (ours_target, rsync_target) = (remote("resync-ours"), remote("resync-rsync"));
    let mut ours_best = Duration::MAX;
    let mut rsync_best = Duration::MAX;
    for _ in 0..bench.runs.max(1) {
        for path in [&work, &ours_target, &rsync_target] {
            fresh(path);
            data::copy_tree(&original, path).unwrap();
        }
        let changed = data::change_one_percent(&work, bench.rtt + 3).unwrap();
        assert!(changed >= 50);
        let expected = without_marker(data::manifest(&work).unwrap());
        let started = Instant::now();
        let (_pool, connections) = connections(bench, 4).await;
        let report = sync(
            Endpoint::Local(work.clone()),
            machine(&connections, &ours_target),
            &SyncOptions::default(),
        )
        .await
        .unwrap();
        ours_best = ours_best.min(started.elapsed());
        assert_eq!(report.copied as usize, changed);
        assert!(without_marker(data::manifest(&ours_target).unwrap()) == expected);
        rsync_best = rsync_best.min(bench.target.rsync_up(&work, &rsync_target));
        assert!(without_marker(data::manifest(&rsync_target).unwrap()) == expected);
    }
    for path in [&work, &ours_target, &rsync_target] {
        fresh(path);
    }
    let scenario = format!(
        "Re-sync after changing 1% ({} of {TREE_FILES} files)",
        TREE_FILES / 100
    );
    vec![
        row(&scenario, bench, "cm-ssh sync", ours_best, None),
        row(&scenario, bench, "rsync -a", rsync_best, None),
    ]
}

fn without_marker(
    mut manifest: std::collections::BTreeMap<String, (u64, String)>,
) -> std::collections::BTreeMap<String, (u64, String)> {
    manifest.remove(".done");
    manifest
}
