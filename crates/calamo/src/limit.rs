//! A limit on how long a render is waited for. Typst can't be interrupted, so a render that takes
//! longer runs on in its thread until the instance ends (DESIGN.md, 12.5).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

static STUCK: AtomicUsize = AtomicUsize::new(0);

/// Renders of this instance that were given up and still run.
pub(crate) fn stuck() -> usize {
    STUCK.load(Ordering::Relaxed)
}

/// Why there is no result.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ended {
    /// It took longer than the limit, and runs on.
    Late,
    /// It panicked, or no thread could be started.
    Failed,
}

/// Runs `work` and waits for it for `limit` at most.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) async fn within<T: Send + 'static>(
    limit: Duration,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Ended> {
    use std::sync::atomic::AtomicU8;
    use std::sync::{mpsc, Arc};
    const RUNNING: u8 = 0;
    const DONE: u8 = 1;
    const GIVEN_UP: u8 = 2;

    let answer = native::Answer::default();
    let waiter = answer.clone();
    let spawned = std::thread::Builder::new()
        .name("calamo-wait".to_owned())
        .spawn(move || {
            let (done, result) = mpsc::channel();
            let state = Arc::new(AtomicU8::new(RUNNING));
            let its_state = state.clone();
            let render = std::thread::Builder::new()
                .name("calamo-render".to_owned())
                // What the main thread has. Typst's layout is recursive.
                .stack_size(8 << 20)
                .spawn(move || {
                    let value = work();
                    let order = Ordering::SeqCst;
                    if its_state
                        .compare_exchange(RUNNING, DONE, order, order)
                        .is_err()
                    {
                        // It was given up, and has ended after all.
                        STUCK.fetch_sub(1, Ordering::Relaxed);
                    }
                    let _ = done.send(value);
                });
            let value = match render {
                Err(_) => Err(Ended::Failed),
                Ok(_) => match result.recv_timeout(limit) {
                    Ok(value) => Ok(value),
                    Err(mpsc::RecvTimeoutError::Disconnected) => Err(Ended::Failed),
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        let order = Ordering::SeqCst;
                        match state.compare_exchange(RUNNING, GIVEN_UP, order, order) {
                            Ok(_) => {
                                STUCK.fetch_add(1, Ordering::Relaxed);
                                Err(Ended::Late)
                            }
                            // It ended at this very moment.
                            Err(_) => result.recv().map_err(|_| Ended::Failed),
                        }
                    }
                },
            };
            waiter.set(value);
        });
    if spawned.is_err() {
        return Err(Ended::Failed);
    }
    answer.await
}

/// A Worker has no threads: the render runs here, and Cloudflare's own CPU limit ends it.
#[cfg(target_arch = "wasm32")]
pub(crate) async fn within<T: Send + 'static>(
    _limit: Duration,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Ended> {
    Ok(work())
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::{Arc, Mutex, PoisonError};
    use std::task::{Context, Poll, Waker};

    /// A value that another thread sets once. Works with every async runtime.
    pub(super) struct Answer<T>(Arc<Mutex<State<T>>>);

    struct State<T> {
        value: Option<T>,
        waker: Option<Waker>,
    }

    impl<T> Default for Answer<T> {
        fn default() -> Self {
            Answer(Arc::new(Mutex::new(State {
                value: None,
                waker: None,
            })))
        }
    }

    impl<T> Clone for Answer<T> {
        fn clone(&self) -> Self {
            Answer(self.0.clone())
        }
    }

    impl<T> Answer<T> {
        pub fn set(&self, value: T) {
            let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            state.value = Some(value);
            if let Some(waker) = state.waker.take() {
                waker.wake();
            }
        }
    }

    impl<T> Future for Answer<T> {
        type Output = T;

        fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
            let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            match state.value.take() {
                Some(value) => Poll::Ready(value),
                None => {
                    state.waker = Some(cx.waker().clone());
                    Poll::Pending
                }
            }
        }
    }
}
