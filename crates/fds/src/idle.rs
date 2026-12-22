//! SDK-managed I/O idle timing, applied with the client's `read_timeout`.
//!
//! reqwest's own `read_timeout` is a single deadline until the response headers
//! arrive and is not reset by request-body progress, so it cannot bound uploads
//! by idleness. The SDK therefore does not configure it and instead:
//!
//! - wraps every request body in [`TrackedBody`], which records the time of the
//!   last chunk handed to the transport in a shared [`ProgressClock`];
//! - releases that body's source once the attempt is abandoned, also while its
//!   response is read, or the server rejected it ([`SourceGuard`]);
//! - races each send against [`ProgressClock::stalled`], which completes once
//!   neither upload progress nor response headers occurred for the idle period
//!   (for bodyless requests this is a deadline from the start of the attempt);
//! - wraps every response body in [`IdleBody`], which fails a read that waits
//!   longer than the idle period, reset after every received frame.

use std::{
    future::Future,
    io,
    pin::Pin,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, MutexGuard, PoisonError,
    },
    task::{ready, Context, Poll},
    time::Duration,
};

use bytes::Bytes;
use futures_util::Stream;
use tokio::time::{Instant, Sleep};

/// Largest piece handed to the transport at once. Splitting large chunks keeps
/// progress observable while the transport drains a big in-memory body.
pub(crate) const MAX_PIECE: usize = 64 * 1024;

/// The time of the last observed upload progress, shared between the body and
/// the send watchdog of one attempt.
pub(crate) struct ProgressClock {
    start: Instant,
    /// Nanoseconds since `start` of the last progress; only ever increases.
    last: AtomicU64,
}

impl ProgressClock {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            start: Instant::now(),
            last: AtomicU64::new(0),
        })
    }

    fn touch(&self) {
        let nanos = u64::try_from(self.start.elapsed().as_nanos()).unwrap_or(u64::MAX);
        self.last.fetch_max(nanos, Ordering::Relaxed);
    }

    /// Completes once no progress has been recorded for `idle`.
    pub(crate) async fn stalled(&self, idle: Duration) {
        loop {
            let last = Duration::from_nanos(self.last.load(Ordering::Relaxed));
            let Some(deadline) = self
                .start
                .checked_add(last)
                .and_then(|instant| instant.checked_add(idle))
            else {
                return std::future::pending().await;
            };
            if Instant::now() >= deadline {
                return;
            }
            tokio::time::sleep_until(deadline).await;
        }
    }
}

type ByteStream = Pin<Box<dyn Stream<Item = io::Result<Bytes>> + Send>>;

/// What a [`TrackedBody`] still has to send; `None` once released.
#[derive(Clone)]
struct SharedSource(Arc<Mutex<Option<BodySource>>>);

struct BodySource {
    inner: ByteStream,
    pending: Bytes,
}

impl SharedSource {
    fn lock(&self) -> MutexGuard<'_, Option<BodySource>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A request body stream that yields at most [`MAX_PIECE`] bytes at a time and
/// records progress on the clock whenever the transport pulls a piece.
pub(crate) struct TrackedBody {
    source: SharedSource,
    clock: Arc<ProgressClock>,
}

impl TrackedBody {
    /// The body to hand to the transport, and the guard its sender keeps.
    pub(crate) fn new(inner: ByteStream, clock: Arc<ProgressClock>) -> (Self, SourceGuard) {
        let source = SharedSource(Arc::new(Mutex::new(Some(BodySource {
            inner,
            pending: Bytes::new(),
        }))));
        let guard = SourceGuard(Some(source.clone()));
        (Self { source, clock }, guard)
    }
}

impl Stream for TrackedBody {
    type Item = io::Result<Bytes>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let mut source = self.source.lock();
        let Some(BodySource { inner, pending }) = source.as_mut() else {
            return Poll::Ready(Some(Err(io::Error::other("upload was abandoned"))));
        };
        while pending.is_empty() {
            match ready!(inner.as_mut().poll_next(cx)) {
                Some(Ok(bytes)) => *pending = bytes,
                other => return Poll::Ready(other),
            }
        }
        let piece = pending.split_to(pending.len().min(MAX_PIECE));
        self.clock.touch();
        Poll::Ready(Some(Ok(piece)))
    }
}

/// Releases the source of a [`TrackedBody`] when dropped, unless disarmed.
///
/// Dropping the send future does not release it by itself: since 1.11, hyper
/// keeps a closing connection, and the request body with it, until the bytes
/// it already buffered are flushed, which a stalled peer delays indefinitely.
pub(crate) struct SourceGuard(Option<SharedSource>);

impl SourceGuard {
    /// Leave the rest of the body to the transport.
    pub(crate) fn disarm(mut self) {
        self.0 = None;
    }
}

impl Drop for SourceGuard {
    fn drop(&mut self) {
        // Taken out first, so that the caller's stream drops unlocked.
        let source = self.0.as_ref().and_then(|source| source.lock().take());
        drop(source);
    }
}

/// A response body whose reads fail after waiting `idle` without a frame.
/// Like reqwest's read timeout, only time spent waiting inside a poll counts:
/// a slow consumer does not trigger it.
pub(crate) struct IdleBody {
    inner: reqwest::Body,
    idle: Duration,
    sleep: Pin<Box<Sleep>>,
    armed: bool,
    /// The upload this body answers, with the response status.
    ///
    /// Its source is released with this body and not before: that may break
    /// the connection this body is read from. Only a complete success response
    /// leaves the rest of the upload to the transport, since the server may
    /// still be reading it.
    upload: Option<(SourceGuard, http::StatusCode)>,
}

impl IdleBody {
    pub(crate) fn new(
        inner: reqwest::Body,
        idle: Duration,
        upload: Option<(SourceGuard, http::StatusCode)>,
    ) -> Self {
        Self {
            inner,
            idle,
            sleep: Box::pin(tokio::time::sleep(idle)),
            armed: false,
            upload,
        }
    }
}

type BoxError = Box<dyn std::error::Error + Send + Sync>;

impl http_body::Body for IdleBody {
    type Data = Bytes;
    type Error = BoxError;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<http_body::Frame<Bytes>, BoxError>>> {
        let this = self.get_mut();
        if let Poll::Ready(frame) = Pin::new(&mut this.inner).poll_frame(cx) {
            this.armed = false;
            if frame.is_none() {
                match this.upload.take() {
                    Some((guard, status)) if status.is_success() => guard.disarm(),
                    _ => {}
                }
            }
            return Poll::Ready(frame.map(|frame| frame.map_err(Into::into)));
        }
        if !this.armed {
            // `read_timeout` is validated to be representable from now.
            this.sleep.as_mut().reset(Instant::now() + this.idle);
            this.armed = true;
        }
        ready!(this.sleep.as_mut().poll(cx));
        Poll::Ready(Some(Err(Box::new(io::Error::new(
            io::ErrorKind::TimedOut,
            "response body read idle timeout elapsed",
        )))))
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> http_body::SizeHint {
        self.inner.size_hint()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::StreamExt;

    #[tokio::test(start_paused = true)]
    async fn tracked_body_splits_chunks_and_resets_the_clock() {
        let clock = ProgressClock::new();
        let source = futures_util::stream::iter([
            Ok(Bytes::from(vec![1; MAX_PIECE * 2 + 1])),
            Ok(Bytes::new()),
            Ok(Bytes::from_static(b"x")),
        ]);
        let (mut body, _guard) = TrackedBody::new(Box::pin(source), clock.clone());
        let idle = Duration::from_millis(100);
        let mut sizes = Vec::new();
        while let Some(piece) = body.next().await {
            tokio::time::advance(Duration::from_millis(60)).await;
            sizes.push(piece.unwrap().len());
            // Each pull happened 60ms ago at most: not yet stalled.
            let stalled = tokio::time::timeout(Duration::ZERO, clock.stalled(idle)).await;
            assert!(stalled.is_err());
        }
        assert_eq!(sizes, [MAX_PIECE, MAX_PIECE, 1, 1]);
        tokio::time::advance(Duration::from_millis(40)).await;
        tokio::time::timeout(Duration::ZERO, clock.stalled(idle))
            .await
            .expect("stalled once idle elapsed since the last pull");
    }

    #[tokio::test]
    async fn guard_releases_the_source_unless_disarmed() {
        for disarm in [false, true] {
            let alive = Arc::new(());
            let held = alive.clone();
            let source = futures_util::stream::iter([Bytes::from_static(b"a"), Bytes::new()]).map(
                move |bytes| {
                    let _ = &held;
                    Ok(bytes)
                },
            );
            let (mut body, guard) = TrackedBody::new(Box::pin(source), ProgressClock::new());
            if disarm {
                guard.disarm();
                assert_eq!(body.next().await.unwrap().unwrap(), "a");
                assert_eq!(Arc::strong_count(&alive), 2);
            } else {
                drop(guard);
                assert_eq!(Arc::strong_count(&alive), 1);
                assert!(body.next().await.unwrap().is_err());
            }
        }
    }
}
