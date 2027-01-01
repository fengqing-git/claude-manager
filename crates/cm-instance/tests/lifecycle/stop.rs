//! Stopping on request, by idling, by crashing, from inside, and by dropping.

use std::sync::atomic::Ordering;
use std::time::Duration;

use cm_instance::testing::FAKE_REPORTING_ORDER;
use cm_instance::{
    ExitStatus, FailureKind, InstanceState, SessionCommand, SessionEvent, StopCause, StopMode,
};
use cm_vm::MemoryReturn;

use crate::fixture::{Fixture, collect};
use crate::is_done;

#[tokio::test]
async fn graceful_stop_powers_off_from_inside_and_detaches_the_gateway() {
    let fixture = Fixture::new().ready().await;
    fixture.wait_for(is_done).await;
    let vm = fixture.hypervisor.last_vm();
    fixture.runtime.stop(StopMode::Graceful).await.unwrap();
    assert_eq!(
        fixture.state(),
        InstanceState::Stopped(StopCause::Requested)
    );
    assert_eq!(
        vm.os.lock().unwrap().count("systemctl --no-block poweroff"),
        1
    );
    assert_eq!(vm.acpi_stops.load(Ordering::SeqCst), 0);
    assert_eq!(vm.force_stops.load(Ordering::SeqCst), 1);
    assert!(vm.killed.load(Ordering::SeqCst));
    assert!(!vm.gateway_answers().await);
    // Stopping again is a no-op.
    fixture.runtime.stop(StopMode::Graceful).await.unwrap();
}

#[tokio::test]
async fn forced_stop_does_not_ask_the_guest() {
    let fixture = Fixture::new().ready().await;
    let vm = fixture.hypervisor.last_vm();
    fixture.runtime.stop(StopMode::Force).await.unwrap();
    assert_eq!(vm.os.lock().unwrap().count("poweroff"), 0);
    assert_eq!(vm.force_stops.load(Ordering::SeqCst), 1);
    assert_eq!(
        fixture.state(),
        InstanceState::Stopped(StopCause::Requested)
    );
}

#[tokio::test]
async fn a_crash_fails_the_instance_detaches_the_gateway_and_can_restart() {
    let fixture = Fixture::new().ready().await;
    fixture.wait_for(is_done).await;
    let vm = fixture.hypervisor.last_vm();
    vm.crash("QEMU error");
    let state = fixture
        .wait_for(|state| matches!(state, InstanceState::Failed(_)))
        .await;
    let InstanceState::Failed(failure) = state else {
        unreachable!()
    };
    assert_eq!(failure.kind, FailureKind::Crashed);
    assert_eq!(failure.message, "QEMU error");
    assert!(!vm.gateway_answers().await);
    fixture.runtime.ensure_ready().await.unwrap();
    assert_eq!(fixture.hypervisor.launches(), 2);
}

#[tokio::test]
async fn a_guest_poweroff_is_a_stop() {
    let fixture = Fixture::new().ready().await;
    fixture.hypervisor.last_vm().power_off();
    fixture
        .wait_for(|state| *state == InstanceState::Stopped(StopCause::GuestPoweredOff))
        .await;
}

#[tokio::test]
async fn idle_instances_stop_after_the_configured_minutes() {
    let fixture = Fixture::with(|spec| spec.idle_minutes = 1);
    fixture.hypervisor.os.lock().unwrap().provisioned = true;
    let fixture = fixture.ready().await;
    fixture.wait_for(is_done).await;
    let session = fixture
        .session(SessionCommand::Exec(vec!["wait".into()]), true)
        .await;
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(120)).await;
    assert!(is_done(&fixture.state()), "a session keeps Linux running");
    session.input().write(&b"\x03"[..]).await.unwrap();
    let (.., status) = collect(session).await;
    assert!(matches!(status, ExitStatus::Signal { ref name, .. } if name == "INT"));
    assert_eq!(fixture.runtime.activity().borrow().sessions, 0);
    let hold = fixture.runtime.hold();
    tokio::time::advance(Duration::from_secs(120)).await;
    assert!(is_done(&fixture.state()), "a hold keeps Linux running");
    drop(hold);
    let started = tokio::time::Instant::now();
    fixture
        .wait_for_within(Duration::from_secs(600), |state| {
            *state == InstanceState::Stopped(StopCause::Idle)
        })
        .await;
    assert!(started.elapsed() >= Duration::from_secs(60));
    let vm = fixture.hypervisor.last_vm();
    assert_eq!(
        vm.os.lock().unwrap().count("systemctl --no-block poweroff"),
        1
    );
}

#[tokio::test]
async fn page_cache_goes_back_once_per_quiet_stretch() {
    let fixture = Fixture::new();
    fixture.hypervisor.os.lock().unwrap().provisioned = true;
    let fixture = fixture.ready().await;
    fixture.wait_for(is_done).await;
    let vm = fixture.hypervisor.last_vm();
    let trims = || vm.os.lock().unwrap().count(IDLE_TRIM);
    tokio::time::pause();
    // Lets the trimmer see that Linux is set up before the clock moves.
    tokio::time::sleep(Duration::from_millis(10)).await;
    tokio::time::advance(Duration::from_secs(9 * 60)).await;
    assert_eq!(trims(), 0, "not before ten idle minutes");
    tokio::time::advance(Duration::from_secs(2 * 60)).await;
    wait_for_trims(&trims, 1).await;
    tokio::time::advance(Duration::from_secs(3600)).await;
    assert_eq!(trims(), 1, "once per idle stretch");

    let mut session = fixture.session(copying(), true).await;
    for _ in 0..6 {
        tokio::time::advance(Duration::from_secs(5 * 60)).await;
        print_something(&mut session).await;
    }
    assert_eq!(trims(), 1, "never while a session keeps printing");
    tokio::time::advance(Duration::from_secs(9 * 60)).await;
    assert_eq!(trims(), 1, "not before ten quiet minutes");
    tokio::time::advance(Duration::from_secs(2 * 60)).await;
    wait_for_trims(&trims, 2).await;
    tokio::time::advance(Duration::from_secs(3600)).await;
    assert_eq!(trims(), 2, "once per quiet stretch, sessions open or not");

    vm.os.lock().unwrap().load_average = Some("1.50 1.20 0.90 3/140 999\n".into());
    print_something(&mut session).await;
    tokio::time::advance(Duration::from_secs(11 * 60)).await;
    wait_until(|| vm.os.lock().unwrap().count("cat /proc/loadavg") == 2).await;
    assert_eq!(trims(), 2, "a busy Linux is not quiet, whatever it printed");
    vm.os.lock().unwrap().load_average = None;
    tokio::time::advance(Duration::from_secs(11 * 60)).await;
    wait_for_trims(&trims, 3).await;

    session.input().write(&b"\x03"[..]).await.unwrap();
    collect(session).await;
    // Lets the trimmer see the session end before the clock moves.
    tokio::time::sleep(Duration::from_millis(10)).await;
    tokio::time::advance(Duration::from_secs(9 * 60)).await;
    assert_eq!(trims(), 3, "a new stretch waits ten minutes again");
    tokio::time::advance(Duration::from_secs(2 * 60)).await;
    wait_for_trims(&trims, 4).await;
    assert!(is_done(&fixture.state()), "trimming never stops Linux");
    assert_eq!(
        vm.os.lock().unwrap().count("# cm-memory: reporting"),
        0,
        "free page reporting stays on where the hypervisor allows it"
    );
}

#[tokio::test]
async fn a_silent_task_keeps_the_page_cache_until_it_ends() {
    for memory_return in [MemoryReturn::Always, MemoryReturn::WhileIdle] {
        let fixture = Fixture::new();
        fixture.hypervisor.os.lock().unwrap().provisioned = true;
        *fixture.hypervisor.memory_return.lock().unwrap() = memory_return;
        let fixture = fixture.ready().await;
        fixture.wait_for(is_done).await;
        let vm = fixture.hypervisor.last_vm();
        let count = |needle: &str| vm.os.lock().unwrap().count(needle);
        let task = fixture
            .task(SessionCommand::Exec(vec!["wait".into()]))
            .await;
        tokio::time::pause();
        for _ in 0..12 {
            tokio::time::advance(Duration::from_secs(15 * 60)).await;
            // Lets the trimmer look again before the clock moves on.
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(
            count(IDLE_TRIM),
            0,
            "never while a task works, however long it stays silent ({memory_return:?})"
        );
        assert_eq!(count("cat /proc/loadavg"), 0, "nothing to ask Linux");
        assert_eq!(count("# cm-memory: reporting on"), 0);

        task.input().write(&b"\x03"[..]).await.unwrap();
        collect(task).await;
        tokio::time::sleep(Duration::from_millis(10)).await;
        tokio::time::advance(Duration::from_secs(9 * 60)).await;
        assert_eq!(
            count(IDLE_TRIM),
            0,
            "the quiet wait starts when the task ends"
        );
        tokio::time::advance(Duration::from_secs(2 * 60)).await;
        wait_until(|| count(IDLE_TRIM) == 1).await;
        tokio::time::resume();
    }
}

#[tokio::test]
async fn reporting_runs_only_while_quiet_where_reuse_is_slow() {
    let fixture = Fixture::new();
    fixture.hypervisor.os.lock().unwrap().provisioned = true;
    *fixture.hypervisor.memory_return.lock().unwrap() = MemoryReturn::WhileIdle;
    let fixture = fixture.ready().await;
    fixture.wait_for(is_done).await;
    let vm = fixture.hypervisor.last_vm();
    let count = |needle: &str| vm.os.lock().unwrap().count(needle);
    let (on, off) = (
        "# cm-memory: reporting on\n",
        "# cm-memory: reporting off\n",
    );
    let trims = || count(IDLE_TRIM);
    wait_until(|| count(off) == 1).await;
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(9 * 60)).await;
    assert_eq!(
        (count(on), trims()),
        (0, 0),
        "off for the first ten idle minutes"
    );
    tokio::time::advance(Duration::from_secs(2 * 60)).await;
    wait_for_trims(&trims, 1).await;
    {
        let os = vm.os.lock().unwrap();
        let position = |needle: &str| {
            os.scripts
                .iter()
                .position(|script| script.contains(needle))
                .expect("the script ran")
        };
        assert!(position(on) < position(IDLE_TRIM), "on before the trim");
        assert!(sets_the_platforms_order(&os.scripts[position(on)]));
    }
    assert_eq!(count(off), 1);

    vm.os.lock().unwrap().reporting_delay = Duration::from_secs(5);
    let opening = tokio::time::Instant::now();
    let mut session = fixture.session(copying(), true).await;
    assert!(
        opening.elapsed() >= Duration::from_secs(5),
        "the session opens only once reporting is off"
    );
    assert_eq!(count(off), 2);
    vm.os.lock().unwrap().reporting_delay = Duration::ZERO;
    for _ in 0..6 {
        tokio::time::advance(Duration::from_secs(5 * 60)).await;
        print_something(&mut session).await;
    }
    assert_eq!(count(on), 1, "never on while a session keeps printing");
    tokio::time::advance(Duration::from_secs(11 * 60)).await;
    wait_until(|| count(on) == 2).await;
    assert_eq!(count(off), 2, "on while the open session is quiet");
    print_something(&mut session).await;
    wait_until(|| count(off) == 3).await;
    session.input().write(&b"\x03"[..]).await.unwrap();
    collect(session).await;
    tokio::time::sleep(Duration::from_millis(10)).await;
    tokio::time::advance(Duration::from_secs(11 * 60)).await;
    wait_until(|| count(on) == 3).await;

    let hold = fixture.runtime.hold();
    wait_until(|| count(off) == 4).await;
    drop(hold);
    assert!(is_done(&fixture.state()));
    // The cold cache still goes in use, so Linux reuses that memory instead of touching more,
    // but without compaction, which would move pages into memory it never touched.
    let os = vm.os.lock().unwrap();
    let cold: Vec<&String> = os
        .scripts
        .iter()
        .filter(|script| script.contains(COLD_CACHE))
        .collect();
    assert!(cold.len() >= 2, "every two minutes in use too");
    for script in cold {
        assert!(!script.contains("virtio_balloon"));
        assert!(script.contains("if [ 0 = 1 ] && "));
    }
}

#[tokio::test]
async fn cold_page_cache_goes_back_while_the_account_is_in_use() {
    let fixture = Fixture::new();
    fixture.hypervisor.os.lock().unwrap().provisioned = true;
    let fixture = fixture.ready().await;
    fixture.wait_for(is_done).await;
    let vm = fixture.hypervisor.last_vm();
    let count = |needle: &str| vm.os.lock().unwrap().count(needle);
    wait_until(|| count(COLD_CACHE) == 1).await;
    let session = fixture
        .session(SessionCommand::Exec(vec!["wait".into()]), true)
        .await;
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(90)).await;
    assert_eq!(count(COLD_CACHE), 1, "then every two minutes");
    tokio::time::advance(Duration::from_secs(31)).await;
    wait_until(|| count(COLD_CACHE) == 2).await;
    tokio::time::advance(Duration::from_secs(2 * 60)).await;
    wait_until(|| count(COLD_CACHE) == 3).await;
    assert_eq!(count(IDLE_TRIM), 0, "the idle trim still waits for nobody");
    assert!(
        vm.os
            .lock()
            .unwrap()
            .scripts
            .iter()
            .filter(|script| script.contains(COLD_CACHE))
            .all(|script| script.contains("Inactive\\(file\\)")
                && sets_the_platforms_order(script)),
        "only the inactive list, and finer reports"
    );
    session.input().write(&b"\x03"[..]).await.unwrap();
    collect(session).await;
    assert!(is_done(&fixture.state()), "trimming never stops Linux");

    tokio::time::resume();
    fixture.runtime.stop(StopMode::Graceful).await.unwrap();
    fixture.runtime.ensure_ready().await.unwrap();
    fixture.wait_for(is_done).await;
    wait_until(|| count(COLD_CACHE) == 4).await;
}

fn sets_the_platforms_order(script: &str) -> bool {
    script.contains(&format!(
        "echo {FAKE_REPORTING_ORDER} 2>/dev/null > \"$order\""
    ))
}

/// A terminal program that answers every key with output (`copy` in the fake guest).
fn copying() -> SessionCommand {
    SessionCommand::Exec(vec!["copy".into(), "text".into()])
}

/// Types a key into a `copying` session and takes what it prints back.
async fn print_something(session: &mut cm_instance::SessionHandle) {
    session.input().write(&b"k"[..]).await.unwrap();
    loop {
        match session.recv().await {
            Some(SessionEvent::Clipboard(_)) => return,
            Some(_) => {}
            None => panic!("the session ended"),
        }
    }
}

const IDLE_TRIM: &str = "# cm-memory: idle trim\n";
const COLD_CACHE: &str = "# cm-memory: cold cache\n";

async fn wait_until(condition: impl Fn() -> bool) {
    for _ in 0..100 {
        if condition() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(condition());
}

async fn wait_for_trims(trims: &impl Fn() -> usize, expected: usize) {
    for _ in 0..100 {
        if trims() >= expected {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(trims(), expected);
}

#[tokio::test]
async fn dropping_the_runtime_kills_the_vm_at_once() {
    let fixture = Fixture::ready(Fixture::new()).await;
    let vm = fixture.hypervisor.last_vm();
    let Fixture { runtime, .. } = fixture;
    drop(runtime);
    assert!(vm.killed.load(Ordering::SeqCst));
    assert!(!vm.gateway_answers().await);
}

#[tokio::test]
async fn a_stop_whose_caller_gives_up_still_finishes() {
    let fixture = Fixture::new().ready().await;
    let vm = fixture.hypervisor.last_vm();
    tokio::select! {
        biased;
        _ = fixture.wait_for(|state| *state == InstanceState::Stopping) => {}
        _ = fixture.runtime.stop(StopMode::Graceful) => panic!("the stop finished before it could be abandoned"),
    }
    // The stop future is gone; its task carries on.
    fixture
        .wait_for(|state| *state == InstanceState::Stopped(StopCause::Requested))
        .await;
    assert!(vm.killed.load(Ordering::SeqCst));
}

#[tokio::test]
async fn a_forced_stop_cuts_a_stuck_graceful_stop_short() {
    let fixture = Fixture::new();
    fixture.hypervisor.behavior.lock().unwrap().is_stuck = true;
    let fixture = fixture.ready().await;
    let vm = fixture.hypervisor.last_vm();
    let started = std::time::Instant::now();
    let graceful = fixture.runtime.stop(StopMode::Graceful);
    let forced = async {
        // Let the graceful stop ask the guest first.
        tokio::time::sleep(Duration::from_millis(300)).await;
        fixture.runtime.stop(StopMode::Force).await
    };
    let (graceful, forced) = tokio::join!(graceful, forced);
    graceful.unwrap();
    forced.unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(
        vm.os.lock().unwrap().count("systemctl --no-block poweroff"),
        1
    );
    assert_eq!(vm.force_stops.load(Ordering::SeqCst), 1);
    assert_eq!(
        fixture.state(),
        InstanceState::Stopped(StopCause::Requested)
    );
}

#[tokio::test]
async fn dropping_the_runtime_during_a_boot_kills_the_vm() {
    let fixture = Fixture::new().created().await;
    fixture.hypervisor.behavior.lock().unwrap().ssh_never = true;
    let booting = {
        let mut state = fixture.runtime.state();
        let starting = fixture.runtime.ensure_ready();
        tokio::select! {
            _ = starting => panic!("the boot ended early"),
            _ = state.wait_for(|state| matches!(state, InstanceState::Booting(_))) => {}
        }
        fixture.hypervisor.last_vm()
    };
    let Fixture { runtime, .. } = fixture;
    drop(runtime);
    assert!(booting.killed.load(Ordering::SeqCst));
}

#[tokio::test]
async fn the_idle_limit_follows_changes_while_running() {
    let fixture = Fixture::new();
    fixture.hypervisor.os.lock().unwrap().provisioned = true;
    let fixture = fixture.ready().await;
    fixture.wait_for(is_done).await;
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(3600)).await;
    assert!(is_done(&fixture.state()), "no limit, no idle stop");

    fixture
        .runtime
        .set_idle_limit(Some(Duration::from_secs(300)));
    tokio::time::advance(Duration::from_secs(200)).await;
    assert!(is_done(&fixture.state()));
    // A new limit starts the countdown again.
    fixture
        .runtime
        .set_idle_limit(Some(Duration::from_secs(120)));
    tokio::time::advance(Duration::from_secs(100)).await;
    assert!(is_done(&fixture.state()));
    fixture.runtime.set_idle_limit(Some(Duration::ZERO));
    tokio::time::advance(Duration::from_secs(600)).await;
    assert!(is_done(&fixture.state()), "zero means never");

    fixture
        .runtime
        .set_idle_limit(Some(Duration::from_secs(60)));
    let started = tokio::time::Instant::now();
    fixture
        .wait_for_within(Duration::from_secs(600), |state| {
            *state == InstanceState::Stopped(StopCause::Idle)
        })
        .await;
    assert!(started.elapsed() >= Duration::from_secs(60));
}
