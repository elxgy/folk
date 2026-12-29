// Zero-dependency async wake signal bridging std::thread workers to GPUI's foreground executor
// with zero idle polling and zero extra crates.
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

#[derive(Clone, Default)]
pub(crate) struct RepaintWake {
    inner: Arc<WakeInner>,
}

#[derive(Default)]
struct WakeInner {
    notified: AtomicBool,
    waker: Mutex<Option<Waker>>,
}

impl RepaintWake {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn notify(&self) {
        self.inner.notified.store(true, Ordering::Release);
        if let Some(w) = self
            .inner
            .waker
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            w.wake();
        }
    }

    pub(crate) fn wait(&self) -> WakeFuture {
        WakeFuture {
            inner: self.inner.clone(),
        }
    }
}

pub(crate) struct WakeFuture {
    inner: Arc<WakeInner>,
}

impl Future for WakeFuture {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.inner.notified.swap(false, Ordering::AcqRel) {
            return Poll::Ready(());
        }
        *self.inner.waker.lock().unwrap_or_else(|e| e.into_inner()) = Some(cx.waker().clone());
        // Re-check after storing waker to prevent missed wake race.
        if self.inner.notified.swap(false, Ordering::AcqRel) {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }
}
