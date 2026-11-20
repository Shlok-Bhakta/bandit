//! A bounded queue from one thread to another, in place of std's `mpsc::sync_channel`.
//!
//! std's channels keep their counters in `CachePadded` fields, 64-byte aligned on Xtensa, and
//! a function that builds one on its stack realigns its stack pointer after `entry` with a plain
//! `add`, not `movsp` (LLVM's Xtensa backend). An interrupt in the instructions between spills the
//! caller's registers below the old stack pointer, and the return reloads them from below the new
//! one: the caller runs on with garbage (a wrong stack pointer, a stale pointer freed, a0 = 0).
//! That was the serial-update crash of 0.23.4, 0.23.9-22 and some 0.24.4 builds: `sync_channel`
//! inlined into `Updater::submit`, which every update line goes through, crashed 6 updates in 7.
//! Builds where it was inlined somewhere called once were the ones that updated.
//! `make build` refuses a build with any such function (tools/check_stack.py).

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

struct Shared<T> {
    items: Mutex<VecDeque<T>>,
    changed: Condvar,
    capacity: usize,
}

/// The sending half (one: it isn't cloned, so the other half is gone when it's alone).
pub struct SyncSender<T>(Arc<Shared<T>>);
pub struct Receiver<T>(Arc<Shared<T>>);

pub enum TrySendError<T> {
    Full(T),
    Disconnected(T),
}

pub enum RecvTimeoutError {
    Timeout,
    Disconnected,
}

/// A queue of at most `capacity` items.
pub fn sync_channel<T>(capacity: usize) -> (SyncSender<T>, Receiver<T>) {
    let shared = Arc::new(Shared { items: Mutex::new(VecDeque::with_capacity(capacity)), changed: Condvar::new(), capacity });
    (SyncSender(shared.clone()), Receiver(shared))
}

impl<T> SyncSender<T> {
    pub fn try_send(&self, item: T) -> Result<(), TrySendError<T>> {
        if Arc::strong_count(&self.0) < 2 { return Err(TrySendError::Disconnected(item)); }
        let mut items = self.0.items.lock().unwrap();
        if items.len() >= self.0.capacity { return Err(TrySendError::Full(item)); }
        items.push_back(item);
        self.0.changed.notify_one();
        Ok(())
    }
}

impl<T> Drop for SyncSender<T> {
    // A receiver waiting hears that nothing more will come.
    fn drop(&mut self) { self.0.changed.notify_all(); }
}

impl<T> Receiver<T> {
    pub fn recv_timeout(&self, timeout: Duration) -> Result<T, RecvTimeoutError> {
        let deadline = Instant::now() + timeout;
        let mut items = self.0.items.lock().unwrap();
        loop {
            if let Some(item) = items.pop_front() { return Ok(item); }
            if Arc::strong_count(&self.0) < 2 { return Err(RecvTimeoutError::Disconnected); }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() { return Err(RecvTimeoutError::Timeout); }
            items = self.0.changed.wait_timeout(items, left).unwrap().0;
        }
    }

    pub fn try_recv(&self) -> Option<T> { self.0.items.lock().unwrap().pop_front() }
}
