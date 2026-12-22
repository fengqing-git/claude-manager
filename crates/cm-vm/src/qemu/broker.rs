//! Converts the authenticated service's bounded QMP events into a byte stream.
use super::{Endpoints, QemuFiles};
use crate::{VmError, VmSpec};
use base64::Engine;
use cm_runtime_service::{
    linux::{Linux, QmpCommand},
    protocol::Event,
    windows::{
        InstalledRelease,
        client::{Connection, Writer},
    },
};
use std::io;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{Mutex, watch};

pub(super) struct Broker {
    pub pid: u32,
    pub io: tokio::io::DuplexStream,
    pub writer: Arc<Mutex<Writer>>,
    pub lease: uuid::Uuid,
    pub exit: watch::Receiver<Option<Option<u32>>>,
    stderr: Arc<parking_lot::Mutex<super::diagnostics::StderrCapture>>,
    tasks: Tasks,
    _release: Arc<InstalledRelease>,
}
struct Tasks(Vec<tokio::task::JoinHandle<()>>);
impl Drop for Tasks {
    fn drop(&mut self) {
        for task in &self.0 {
            task.abort();
        }
    }
}
impl Broker {
    pub async fn start(
        spec: &VmSpec,
        files: &QemuFiles,
        endpoints: Endpoints,
    ) -> Result<Self, VmError> {
        let release = Arc::new(
            tokio::task::spawn_blocking(InstalledRelease::current)
                .await
                .map_err(|error| {
                    VmError::StartFailed(format!("runtime release verification task: {error}"))
                })?
                .map_err(VmError::io("verifying privileged runtime release"))?,
        );
        let linux = release
            .manifest
            .linux
            .as_ref()
            .ok_or(VmError::Unsupported("installed Linux runtime assets"))?;
        if release.root.join(&linux.qemu) != files.executable
            || release.root.join(&linux.firmware_code) != files.firmware_code
        {
            return Err(VmError::InvalidSpec(
                "QEMU paths do not match the signed runtime release".into(),
            ));
        }
        let account = uuid::Uuid::parse_str(&spec.id)
            .map_err(|_| VmError::InvalidSpec("invalid account UUID".into()))?;
        let storage = super::disk_location::of(account, &spec.state_dir)?;
        let names_location = storage.is_some();
        let configuration = Linux {
            account,
            release_id: release.manifest.build_id.clone(),
            cpus: u16::try_from(spec.cpus)
                .map_err(|_| VmError::InvalidSpec("invalid CPU count".into()))?,
            memory_mib: spec.memory_mib,
            mac: spec.nics[0].mac.to_string(),
            ethernet_port: endpoints.ethernet.port(),
            management_port: endpoints.management.port(),
            smbios: match &spec.hardware {
                Some(profile) => super::smbios::values(profile)?,
                None => Vec::new(),
            },
            disk_serial: spec
                .hardware
                .as_ref()
                .and_then(|profile| profile.disks.first())
                .map(|disk| disk.serial.chars().take(20).collect()),
            presentation: spec
                .hardware
                .as_ref()
                .and_then(|profile| profile.presentation.clone()),
            disk_identity: spec
                .hardware
                .as_ref()
                .and_then(super::devices::disk_identity),
            cpu_brand: spec
                .hardware
                .as_ref()
                .filter(|profile| profile.presentation.is_some())
                .map(|profile| profile.cpu.brand.chars().take(48).collect()),
            storage,
        };
        let mut connection = super::runtime_connect::connect(
            || Connection::connect(&release),
            || async {
                tokio::task::spawn_blocking(cm_runtime_service::windows::start_service)
                    .await
                    .map_err(io::Error::other)?
            },
        )
        .await?;
        let (lease, pid) = match connection
            .start_linux(configuration)
            .await
            .map_err(|error| super::disk_location::unanswered(error, names_location))?
        {
            Event::Started { lease, pid } => (lease, pid),
            Event::Rejected { code } => return Err(super::startup_rejection::failure(&code)),
            _ => {
                return Err(VmError::StartFailed(
                    "runtime service rejected Linux launch".into(),
                ));
            }
        };
        let (mut reader, writer) = connection.split();
        let writer = Arc::new(Mutex::new(writer));
        let (io, peer) = tokio::io::duplex(256 * 1024);
        let (input, mut output) = tokio::io::split(peer);
        let mut input = BufReader::new(input);
        let (exit_sender, exit) = watch::channel(None);
        let stderr = Arc::new(parking_lot::Mutex::new(
            super::diagnostics::StderrCapture::default(),
        ));
        let event_stderr = stderr.clone();
        let event_exit = exit_sender.clone();
        let events = tokio::spawn(async move {
            loop {
                match reader.next().await {
                    Ok(Event::Output {
                        stderr: false,
                        base64,
                    }) => {
                        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(base64)
                        else {
                            break;
                        };
                        if bytes.len() > 64 * 1024 || output.write_all(&bytes).await.is_err() {
                            break;
                        }
                    }
                    Ok(Event::Output {
                        stderr: true,
                        base64,
                    }) => {
                        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(base64)
                        else {
                            break;
                        };
                        if bytes.len() > 64 * 1024 {
                            break;
                        }
                        event_stderr.lock().append(&bytes);
                    }
                    Ok(Event::Running { .. }) => {}
                    Ok(Event::Exited { code }) => {
                        let _ = event_exit.send(Some(Some(code)));
                        return;
                    }
                    _ => break,
                }
            }
            let _ = event_exit.send(Some(None));
        });
        let output_writer = writer.clone();
        let commands = tokio::spawn(async move {
            loop {
                let mut line = Vec::new();
                match (&mut input).take(4097).read_until(b'\n', &mut line).await {
                    Ok(0) | Err(_) => break,
                    _ => {}
                }
                if line.len() > 4096 || line.last() != Some(&b'\n') {
                    break;
                }
                let parsed = serde_json::from_slice::<serde_json::Value>(&line);
                let Ok(value) = parsed else {
                    break;
                };
                let Some(id) = value
                    .get("id")
                    .and_then(serde_json::Value::as_u64)
                    .filter(|x| *x > 0)
                else {
                    break;
                };
                let command = if let Some(console) =
                    super::boot_diagnostics::request_console(&value)
                {
                    match console {
                        super::boot_diagnostics::Console::Uart => QmpCommand::ReadUartConsole,
                        super::boot_diagnostics::Console::Virtio => QmpCommand::ReadVirtioConsole,
                    }
                } else {
                    if value.as_object().is_none_or(|object| object.len() != 2) {
                        break;
                    }
                    match value
                        .get("execute")
                        .and_then(serde_json::Value::as_str)
                        .and_then(plain_command)
                    {
                        Some(command) => command,
                        None => break,
                    }
                };
                if output_writer
                    .lock()
                    .await
                    .qmp(lease, command, id)
                    .await
                    .is_err()
                {
                    break;
                }
            }
            let _ = exit_sender.send(Some(None));
        });
        Ok(Self {
            pid,
            io,
            writer,
            lease,
            exit,
            stderr,
            tasks: Tasks(vec![events, commands]),
            _release: release,
        })
    }
    pub fn split(self) -> (tokio::io::DuplexStream, Lease) {
        (
            self.io,
            Lease {
                writer: self.writer,
                lease: self.lease,
                exit: self.exit,
                stderr: self.stderr,
                _tasks: self.tasks,
                _release: self._release,
            },
        )
    }
}
/// The service's typed command for a QMP command without arguments; the service runs only
/// these, so anything else ends the connection.
fn plain_command(execute: &str) -> Option<QmpCommand> {
    match execute {
        "qmp_capabilities" => Some(QmpCommand::Capabilities),
        "query-status" => Some(QmpCommand::QueryStatus),
        "cont" => Some(QmpCommand::Continue),
        "system_powerdown" => Some(QmpCommand::PowerDown),
        "quit" => Some(QmpCommand::Quit),
        "query-blockstats" => Some(QmpCommand::QueryBlockstats),
        _ => None,
    }
}

pub(super) struct Lease {
    writer: Arc<Mutex<Writer>>,
    lease: uuid::Uuid,
    pub exit: watch::Receiver<Option<Option<u32>>>,
    stderr: Arc<parking_lot::Mutex<super::diagnostics::StderrCapture>>,
    _tasks: Tasks,
    _release: Arc<InstalledRelease>,
}
impl Lease {
    pub fn startup_failure(&self, error: VmError) -> VmError {
        super::diagnostics::startup_failure(error, &self.stderr.lock(), *self.exit.borrow())
    }

    pub async fn stop(&self) -> io::Result<()> {
        self.writer.lock().await.stop(self.lease).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_plain_command_reaches_the_service_as_itself() {
        for execute in [
            "qmp_capabilities",
            "query-status",
            "cont",
            "system_powerdown",
            "quit",
            "query-blockstats",
        ] {
            let command = plain_command(execute).unwrap();
            assert_eq!(command.execute(), execute);
            assert_eq!(command.message(7)["execute"], execute);
        }
    }

    #[test]
    fn other_commands_are_not_forwarded() {
        for execute in [
            "human-monitor-command",
            "ringbuf-read",
            "query-blockstats ",
            "",
        ] {
            assert!(plain_command(execute).is_none(), "{execute}");
        }
    }
}
