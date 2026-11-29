use std::io;
use std::time::Duration;

use cm_platform::browser_process::BrowserChild;
use tokio::net::unix::OwnedWriteHalf;
use tokio::sync::Mutex;
use tokio::time::timeout;

use super::process::Children;
use super::session::{CLOSE_LIMIT, KILL_LIMIT, wait_for_exit, write};

pub(super) async fn finish(
    main: &BrowserChild,
    control: &Mutex<OwnedWriteHalf>,
    children: &Children,
) -> io::Result<()> {
    let _ = timeout(
        Duration::from_secs(2),
        write(&mut *control.lock().await, br#"{"v":1,"op":"close"}"#),
    )
    .await;
    if wait_for_exit(main, CLOSE_LIMIT).await.is_err() {
        main.signal(false)?;
        let _ = timeout(Duration::from_secs(2), async {
            while matches!(main.try_wait(), Ok(None)) {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await;
        main.signal(true)?;
        wait_for_exit(main, KILL_LIMIT).await?;
    }
    children.finish().await
}
