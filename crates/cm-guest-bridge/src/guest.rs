//! The Linux endpoint only exposes loopback SSH and a fixed sshfs mount.
mod quick_ack;
mod serial;
use crate::mux::{Endpoint, Role, Service};
use std::io;
use std::process::Stdio;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

pub async fn run() -> io::Result<()> {
    let mut args = std::env::args().skip(1);
    let mut identity = None;
    let mut uid = None;
    let mut gid = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--instance" => identity = args.next(),
            "--uid" => uid = args.next().and_then(|x| x.parse::<u32>().ok()),
            "--gid" => gid = args.next().and_then(|x| x.parse::<u32>().ok()),
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "unknown bridge argument",
                ));
            }
        }
    }
    let identity = identity
        .filter(|x| !x.is_empty())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing instance"))?;
    let uid = uid
        .filter(|x| (1..60000).contains(x))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid uid"))?;
    let gid = gid
        .filter(|x| (1..60000).contains(x))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid gid"))?;
    let serial = serial::Serial::open()?;
    let (endpoint, mut incoming) = Endpoint::start(serial, Role::Guest, &identity)?;
    let filesystem = Arc::new(AtomicBool::new(false));
    let mut tasks = tokio::task::JoinSet::new();
    loop {
        tokio::select! {
            _=endpoint.closed()=>break,
            result=tasks.join_next(),if !tasks.is_empty()=>{if let Some(Ok(Err(error)))=result{eprintln!("guest bridge service: {error}");}},
            request=incoming.recv()=>{
                let Some(mut request)=request else{break;};
                match request.service {
                    Service::Ssh=>{tasks.spawn(async move {
                        let ssh=tokio::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST,22)).await?;
                        // Without it Nagle holds a message's second piece until sshd's delayed
                        // ACK, about 40 ms, whenever the host's bytes arrive in more than one read.
                        ssh.set_nodelay(true)?;
                        // The other way round: sshd's own Nagle waits for this side's ACKs.
                        let mut ssh=quick_ack::QuickAck(ssh);
                        tokio::io::copy_bidirectional_with_sizes(&mut request.stream,&mut ssh,64*1024,64*1024).await?;Ok::<_,io::Error>(())
                    });},
                    Service::Filesystem=>{
                        if filesystem.swap(true,Ordering::SeqCst){continue;}
                        let active=filesystem.clone();tasks.spawn(async move{
                            let result=mount(request.stream,uid,gid).await;active.store(false,Ordering::SeqCst);result
                        });
                    },
                }
            },
        }
    }
    tasks.abort_all();
    while tasks.join_next().await.is_some() {}
    Ok(())
}
async fn mount(mut stream: crate::mux::Stream, uid: u32, gid: u32) -> io::Result<()> {
    tokio::fs::create_dir_all("/mnt/cm").await?;
    let options = format!(
        "slave,allow_other,default_permissions,uid={uid},gid={gid},cache=no,dir_cache=no,attr_timeout=0.1,entry_timeout=1,negative_timeout=0,direct_io"
    );
    let mut child = tokio::process::Command::new("/usr/bin/sshfs")
        .args(["-f", "-o", &options, "cm:/", "/mnt/cm"])
        .env_clear()
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let mut pipes = Pipes {
        read: child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("missing sshfs stdout"))?,
        write: child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("missing sshfs stdin"))?,
    };
    let result = tokio::io::copy_bidirectional(&mut stream, &mut pipes).await;
    let _ = child.kill().await;
    let _ = child.wait().await;
    let _ = tokio::process::Command::new("/usr/bin/fusermount3")
        .args(["-u", "-z", "/mnt/cm"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .status()
        .await;
    result.map(drop)
}
struct Pipes {
    read: tokio::process::ChildStdout,
    write: tokio::process::ChildStdin,
}
impl AsyncRead for Pipes {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> std::task::Poll<io::Result<()>> {
        std::pin::Pin::new(&mut self.read).poll_read(cx, buf)
    }
}
impl AsyncWrite for Pipes {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<io::Result<usize>> {
        std::pin::Pin::new(&mut self.write).poll_write(cx, buf)
    }
    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<io::Result<()>> {
        std::pin::Pin::new(&mut self.write).poll_flush(cx)
    }
    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<io::Result<()>> {
        std::pin::Pin::new(&mut self.write).poll_shutdown(cx)
    }
}
