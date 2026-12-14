use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Writes and flushes go through; shutting down never does.
struct StuckShutdown;

impl AsyncWrite for StuckShutdown {
    fn poll_write(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Pending
    }
}

#[tokio::test(start_paused = true)]
async fn a_shutdown_that_waits_too_long_fails() {
    let mut guarded = WriteDeadline::new(StuckShutdown, Duration::from_secs(30));
    guarded.write_all(b"response").await.unwrap();
    guarded.flush().await.unwrap();
    let error = guarded.shutdown().await.unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
}

#[tokio::test(start_paused = true)]
async fn a_write_that_waits_too_long_fails_and_one_that_goes_through_does_not() {
    let (near, mut far) = tokio::io::duplex(16);
    let mut guarded = WriteDeadline::new(near, Duration::from_secs(30));
    // Read slowly, but read: no failure, however long it all takes.
    let reader = tokio::spawn(async move {
        let mut buffer = [0; 16];
        for _ in 0..4 {
            tokio::time::sleep(Duration::from_secs(20)).await;
            far.read_exact(&mut buffer).await.unwrap();
        }
        far
    });
    guarded.write_all(&[1; 64]).await.unwrap();
    let _far = reader.await.unwrap();
    // Nobody reads any more: the write fails after the limit.
    guarded.write_all(&[2; 16]).await.unwrap();
    let error = guarded.write_all(&[3; 16]).await.unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
}
