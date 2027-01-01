//! The bridge while it is brought up to date: a hub, the servers Claude Code runs and the
//! programs that carry them may each be of the version before (`fixtures/cm-mcp-v28`, what
//! accounts had until assets v29).

use super::*;

fn before() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cm-mcp-v28")
}

/// A server as Claude Code runs it, and the program that carries it, which answers in capitals.
struct Connection {
    client: Child,
    attach: Child,
    input: ChildStdin,
    output: Lines,
}

impl Connection {
    fn open(home: &Path, hub: &Hub, connect: &Path, attach: &Path) -> TestResult<Self> {
        let mut client = bridge_of(connect, home, home, &["connect", "user:echo"], &[])?;
        let open = hub.output.json()?;
        let attach = echo(attach_program_of(
            attach,
            home,
            &open["open"],
            &open["nonce"],
        )?)?;
        let input = client.stdin.take().ok_or("client stdin")?;
        let output = Lines::of(client.stdout.take().ok_or("client stdout")?);
        Ok(Self {
            client,
            attach,
            input,
            output,
        })
    }

    fn is_carried(&mut self) -> TestResult {
        writeln!(self.input, "still here")?;
        self.input.flush()?;
        assert_eq!(self.output.next()?, "STILL HERE");
        Ok(())
    }

    fn end(mut self) -> TestResult {
        drop(self.input);
        assert!(wait(&mut self.client)?.success());
        assert!(wait(&mut self.attach)?.success());
        Ok(())
    }
}

#[test]
fn a_connection_is_carried_whichever_version_each_of_the_three_has() -> TestResult {
    if !has_python() {
        return Ok(());
    }
    for hub_script in [before(), script()] {
        let home = tempfile::tempdir()?;
        let hub = Hub::start_of(&hub_script, home.path())?;
        for connect in [before(), script()] {
            for attach in [before(), script()] {
                let mut connection = Connection::open(home.path(), &hub, &connect, &attach)?;
                connection.is_carried()?;
                connection.end()?;
            }
        }
        assert!(hub.stop()?.success());
    }
    Ok(())
}

#[test]
fn replacing_the_bridge_cuts_no_connection() -> TestResult {
    if !has_python() {
        return Ok(());
    }
    let home = tempfile::tempdir()?;
    let installed = home.path().join("cm-mcp");
    std::fs::copy(before(), &installed)?;
    let hub = Hub::start_of(&installed, home.path())?;
    let mut old = Connection::open(home.path(), &hub, &installed, &installed)?;
    old.is_carried()?;

    // As the installer does: beside it, then in its place.
    let beside = home.path().join("cm-mcp.tmp");
    std::fs::copy(script(), &beside)?;
    std::fs::rename(&beside, &installed)?;
    old.is_carried()?;
    // The hub that runs is still the old one.
    let mut between = Connection::open(home.path(), &hub, &installed, &installed)?;
    between.is_carried()?;

    // A hub hands connections over and is not needed for them afterwards.
    assert!(hub.stop()?.success());
    let hub = Hub::start_of(&installed, home.path())?;
    let mut new = Connection::open(home.path(), &hub, &installed, &installed)?;
    for connection in [&mut old, &mut between, &mut new] {
        connection.is_carried()?;
    }
    for connection in [old, between, new] {
        connection.end()?;
    }
    assert!(hub.stop()?.success());
    Ok(())
}
