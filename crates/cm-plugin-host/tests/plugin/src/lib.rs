//! Each `lifecycle.start` config is one thing a plugin can do to its host, good or bad.

mod bindings {
    wit_bindgen::generate!({
        path: "../../../../wit/plugin",
        world: "account",
    });
}

use std::cell::Cell;
use std::rc::Rc;

use bindings::claude_manager::plugin::{clock, events, http, log, storage};
use bindings::exports::claude_manager::plugin::{lifecycle, tools, ui_messages};

struct Plugin;

fn say(line: impl AsRef<str>) {
    log::write(log::Level::Info, line.as_ref());
}

impl lifecycle::Guest for Plugin {
    async fn start(config: String) -> Result<(), String> {
        match config.as_str() {
            "ok" => Ok(()),
            "fail" => Err("refused to start".into()),
            "fail-late" => {
                clock::sleep(3_000).await;
                Err("gave up".into())
            }
            "follow" => follow().await,
            "hog" => hog(),
            "hog-late" => {
                clock::sleep(3_000).await;
                hog()
            }
            "yielding" => yielding().await,
            "memory" => memory(),
            "calls" => calls().await,
            "logs" => logs(),
            "stdout" => {
                println!("to standard output");
                eprintln!("to standard error");
                Ok(())
            }
            "panic" => panic!("on purpose"),
            "wasi" => wasi(),
            "bytes" => bytes().await,
            other => Err(format!("no mode {other}")),
        }
    }

    async fn stop() {
        say("stopping");
    }
}

/// Follows events for as long as the subscription lasts.
async fn follow() -> Result<(), String> {
    let mut heard = events::subscribe(vec!["accounts.changed".into()])
        .await
        .map_err(|error| format!("{:?}: {}", error.code, error.message))?;
    say("following");
    while let Some(event) = heard.next().await {
        say(format!(
            "heard {} {:?} {}",
            event.name, event.account, event.json
        ));
    }
    say("the subscription ended");
    Ok(())
}

/// Keeps the processor and never lets go.
fn hog() -> ! {
    let mut n: u64 = 0;
    loop {
        n = std::hint::black_box(n.wrapping_add(1));
    }
}

/// Works in stretches of 200 ms, letting go in between, for three seconds.
async fn yielding() -> Result<(), String> {
    let started = clock::now();
    while clock::now() - started < 3_000 {
        let stretch = clock::now();
        while clock::now() - stretch < 200 {
            std::hint::black_box(());
        }
        wit_bindgen::yield_async().await;
    }
    say("worked for three seconds");
    Ok(())
}

/// Takes memory until there is none.
fn memory() -> Result<(), String> {
    let mut blocks = Vec::new();
    loop {
        blocks.push(vec![1u8; 1 << 20]);
        std::hint::black_box(&blocks);
    }
}

/// 200 calls at once.
async fn calls() -> Result<(), String> {
    let ok = Rc::new(Cell::new(0));
    let limited = Rc::new(Cell::new(0));
    let other = Rc::new(Cell::new(0));
    let mut running = Vec::new();
    for n in 0..200 {
        let (ok, limited, other) = (ok.clone(), limited.clone(), other.clone());
        running.push(wit_bindgen::spawn_local(async move {
            match storage::get(format!("key{n}")).await {
                Ok(_) => ok.set(ok.get() + 1),
                Err(error) if error.retry_after_ms.is_some() => limited.set(limited.get() + 1),
                Err(_) => other.set(other.get() + 1),
            }
        }));
    }
    for call in running {
        call.await;
    }
    say(format!(
        "calls ok={} limited={} other={}",
        ok.get(),
        limited.get(),
        other.get()
    ));
    Ok(())
}

fn logs() -> Result<(), String> {
    for n in 0..10_000 {
        say(format!("line {n}"));
    }
    Ok(())
}

/// What WASI gives: no files, no environment, a clock and random numbers.
fn wasi() -> Result<(), String> {
    let file = std::fs::read("/etc/hosts").is_ok();
    let root = std::fs::read_dir("/").is_ok();
    let here = std::fs::read_dir(".").is_ok();
    let variables = std::env::vars().count();
    let arguments = std::env::args().count();
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let random = std::collections::hash_map::RandomState::new();
    let _ = std::hint::black_box(random);
    say(format!(
        "wasi file={file} root={root} here={here} variables={variables} arguments={arguments} time={}",
        time > 1_700_000_000
    ));
    Ok(())
}

/// A mebibyte through `storage.write-file`, `storage.read-file` and `http.fetch`.
async fn bytes() -> Result<(), String> {
    let failed = |error: storage::ApiError| format!("{:?}: {}", error.code, error.message);
    let data: Vec<u8> = (0..=255u8).cycle().take(1 << 20).collect();
    storage::write_file("data.bin".into(), data.clone())
        .await
        .map_err(failed)?;
    let back = storage::read_file("data.bin".into())
        .await
        .map_err(failed)?;
    let response = http::fetch(http::Request {
        method: "POST".into(),
        url: "https://example.com/upload".into(),
        headers: vec![("content-type".into(), "application/octet-stream".into())],
        body: Some(data.clone()),
    })
    .await
    .map_err(failed)?;
    say(format!(
        "bytes back={} status={} headers={:?} body={}",
        back == data,
        response.status,
        response.headers,
        response.body == data
    ));
    Ok(())
}

impl tools::Guest for Plugin {
    async fn list() -> Vec<tools::ToolDef> {
        vec![tools::ToolDef {
            name: "echo".into(),
            description: "Says what it is given".into(),
            input_schema: "{}".into(),
        }]
    }

    async fn call(account: String, name: String, args: String) -> Result<String, tools::ToolError> {
        match name.as_str() {
            "echo" => Ok(format!("{account}:{args}")),
            "slow" => {
                clock::sleep(500).await;
                Ok("slow".into())
            }
            other => Err(tools::ToolError {
                message: format!("no tool {other}"),
            }),
        }
    }
}

impl ui_messages::Guest for Plugin {
    async fn on_message(page: String, json: String) {
        say(format!("message {page} {json}"));
    }
}

bindings::export!(Plugin with_types_in bindings);
