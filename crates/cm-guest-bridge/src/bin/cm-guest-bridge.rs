#[cfg(target_os = "linux")]
#[tokio::main(flavor = "current_thread")]
async fn main() -> std::io::Result<()> {
    cm_guest_bridge::guest::run().await
}
#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("cm-guest-bridge only runs inside Linux");
    std::process::exit(1);
}
