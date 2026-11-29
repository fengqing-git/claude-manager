use tokio::io::AsyncWriteExt;

use crate::app::{App, Failure};

pub(crate) async fn run(app: &mut App, lines: u32, follow: bool) -> Result<i32, Failure> {
    let mut tail = cm_client::tail_logs(app.options(), lines, follow).await?;
    let mut stdout = tokio::io::stdout();
    while let Some(chunk) = tail.next_chunk().await {
        if stdout.write_all(&chunk?).await.is_err() {
            break;
        }
    }
    let _ = stdout.flush().await;
    Ok(0)
}
