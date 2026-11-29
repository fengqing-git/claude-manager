//! The fake engine: this test program, started through a script, playing the proxy engine.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;

use super::{MARKER, MODE};

/// The fake engine. Modes: `serve`; `refuse` (says why, with a secret, and exits);
/// `silent` (never listens); `port-once` (the first launch finds its port taken); `env`
/// (writes its environment's names to the marker, then serves).
#[test]
#[ignore = "the fake proxy engine, started by the tests in this module"]
fn fake_engine() {
    let Some(mode) = std::env::var_os(MODE) else {
        return;
    };
    let marker = PathBuf::from(std::env::var_os(MARKER).unwrap_or_default());
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input).unwrap();
    let config: Value = serde_json::from_str(&input).unwrap();
    let inbound = &config["inbounds"][0];
    let port = u16::try_from(inbound["port"].as_u64().unwrap()).unwrap();
    let account = &inbound["settings"]["accounts"][0];
    let user = account["user"].as_str().unwrap().to_owned();
    let password = account["pass"].as_str().unwrap().to_owned();
    match mode.to_str().unwrap() {
        "refuse" => {
            // As the engine does: on stdout.
            println!(
                "Failed to start: main: failed to load config files: [stdin:] > id {} refused",
                config["outbounds"][0]["settings"]["vnext"][0]["users"][0]["id"]
            );
            std::process::exit(23);
        }
        "silent" => loop {
            std::thread::sleep(Duration::from_secs(60));
        },
        "port-once" if !marker.exists() => {
            std::fs::write(&marker, "taken").unwrap();
            println!(
                "Failed to start: app/proxyman/inbound: failed to listen TCP on {port} > listen tcp 127.0.0.1:{port}: bind: address already in use"
            );
            std::process::exit(255);
        }
        "env" => {
            let names: Vec<String> = std::env::vars_os()
                .map(|(name, _)| name.to_string_lossy().into_owned())
                .collect();
            std::fs::write(&marker, names.join("\n")).unwrap();
        }
        _ => {}
    }
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
    for stream in listener.incoming().flatten() {
        let (user, password) = (user.clone(), password.clone());
        std::thread::spawn(move || {
            let _ = serve(stream, &user, &password);
        });
    }
}

fn serve(mut stream: TcpStream, user: &str, password: &str) -> std::io::Result<()> {
    let mut greeting = [0u8; 3];
    stream.read_exact(&mut greeting)?;
    stream.write_all(&[5, 2])?;
    let mut head = [0u8; 2];
    stream.read_exact(&mut head)?;
    let mut name = vec![0u8; usize::from(head[1])];
    stream.read_exact(&mut name)?;
    let mut length = [0u8; 1];
    stream.read_exact(&mut length)?;
    let mut secret = vec![0u8; usize::from(length[0])];
    stream.read_exact(&mut secret)?;
    if name != user.as_bytes() || secret != password.as_bytes() {
        return stream.write_all(&[1, 1]);
    }
    stream.write_all(&[1, 0])?;
    let mut request = [0u8; 4];
    stream.read_exact(&mut request)?;
    let address = match request[3] {
        1 => 4,
        4 => 16,
        _ => {
            let mut length = [0u8; 1];
            stream.read_exact(&mut length)?;
            usize::from(length[0])
        }
    };
    let mut rest = vec![0u8; address + 2];
    stream.read_exact(&mut rest)?;
    let port = u16::from_be_bytes([rest[address], rest[address + 1]]);
    stream.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0])?;
    if port == 53 {
        // Answer DNS over TCP: the question back, marked as a response.
        let mut length = [0u8; 2];
        stream.read_exact(&mut length)?;
        let mut message = vec![0u8; usize::from(u16::from_be_bytes(length))];
        stream.read_exact(&mut message)?;
        message[2] |= 0x80;
        stream.write_all(&length)?;
        return stream.write_all(&message);
    }
    let mut buffer = [0u8; 1024];
    loop {
        let count = stream.read(&mut buffer)?;
        if count == 0 {
            return Ok(());
        }
        stream.write_all(&buffer[..count])?;
    }
}
