//! The queue of messages of a thread, with the few methods of `std::sync::mpsc` the firmware uses.
//!
//! GB-384: a `std::sync::mpsc` channel is aligned to 64 bytes while it is built, and the Xtensa
//! compiler realigns the stack pointer of a function with such a local without putting it back
//! before it returns: the caller's registers, if they were saved meanwhile, are then restored
//! from the wrong place (the crashes of GB-382). Nothing here is aligned beyond a word.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

struct Shared<T> {
    queue: Mutex<VecDeque<T>>,
    ready: Condvar,
    /// The receiver is gone.
    closed: AtomicBool,
}

impl<T> Shared<T> {
    fn lock(&self) -> MutexGuard<'_, VecDeque<T>> {
        self.queue.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

pub struct Sender<T>(Arc<Shared<T>>);

impl<T> Clone for Sender<T> {
    fn clone(&self) -> Self {
        Sender(self.0.clone())
    }
}

pub struct Receiver<T>(Arc<Shared<T>>);

impl<T> std::fmt::Debug for Sender<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Sender")
    }
}

/// The receiver is gone: the message comes back.
pub struct SendError<T>(pub T);

impl<T> std::fmt::Debug for SendError<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SendError: the receiver is gone")
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum RecvTimeoutError {
    Timeout,
    /// Every sender is gone and nothing is left.
    Disconnected,
}

#[derive(Debug, PartialEq, Eq)]
pub struct RecvError;

pub fn channel<T>() -> (Sender<T>, Receiver<T>) {
    let shared = Arc::new(Shared { queue: Mutex::new(VecDeque::new()), ready: Condvar::new(), closed: AtomicBool::new(false) });
    (Sender(shared.clone()), Receiver(shared))
}

impl<T> Sender<T> {
    pub fn send(&self, message: T) -> Result<(), SendError<T>> {
        if self.0.closed.load(Ordering::Acquire) {
            return Err(SendError(message));
        }
        self.0.lock().push_back(message);
        self.0.ready.notify_one();
        Ok(())
    }
}

impl<T> Drop for Receiver<T> {
    fn drop(&mut self) {
        self.0.closed.store(true, Ordering::Release);
    }
}

impl<T> Receiver<T> {
    fn alone(&self) -> bool {
        Arc::strong_count(&self.0) == 1
    }

    pub fn try_recv(&self) -> Result<T, RecvError> {
        self.0.lock().pop_front().ok_or(RecvError)
    }

    pub fn recv(&self) -> Result<T, RecvError> {
        let mut queue = self.0.lock();
        loop {
            if let Some(message) = queue.pop_front() {
                return Ok(message);
            }
            if self.alone() {
                return Err(RecvError);
            }
            // A sender that goes away wakes nobody: look again from time to time.
            queue = match self.0.ready.wait_timeout(queue, Duration::from_millis(500)) {
                Ok((queue, _)) => queue,
                Err(poisoned) => poisoned.into_inner().0,
            };
        }
    }

    pub fn recv_timeout(&self, limit: Duration) -> Result<T, RecvTimeoutError> {
        let end = Instant::now() + limit;
        let mut queue = self.0.lock();
        loop {
            if let Some(message) = queue.pop_front() {
                return Ok(message);
            }
            if self.alone() {
                return Err(RecvTimeoutError::Disconnected);
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(RecvTimeoutError::Timeout);
            }
            queue = match self.0.ready.wait_timeout(queue, left) {
                Ok((queue, _)) => queue,
                Err(poisoned) => poisoned.into_inner().0,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_come_in_the_order_they_were_sent() {
        let (sender, receiver) = channel();
        sender.send(1).unwrap();
        sender.clone().send(2).unwrap();
        assert_eq!(receiver.try_recv(), Ok(1));
        assert_eq!(receiver.recv(), Ok(2));
        assert_eq!(receiver.try_recv(), Err(RecvError));
    }

    #[test]
    fn a_wait_ends_at_its_limit_or_with_a_message() {
        let (sender, receiver) = channel();
        assert_eq!(receiver.recv_timeout(Duration::from_millis(5)), Err(RecvTimeoutError::Timeout));
        let other = sender.clone();
        let thread = std::thread::spawn(move || other.send(7).unwrap());
        assert_eq!(receiver.recv_timeout(Duration::from_secs(5)), Ok(7));
        thread.join().unwrap();
    }

    #[test]
    fn a_queue_without_senders_says_so() {
        let (sender, receiver) = channel::<u8>();
        drop(sender);
        assert_eq!(receiver.recv(), Err(RecvError));
        assert_eq!(receiver.recv_timeout(Duration::from_secs(5)), Err(RecvTimeoutError::Disconnected));
    }

    #[test]
    fn a_message_for_a_receiver_that_is_gone_comes_back() {
        let (sender, receiver) = channel();
        drop(receiver);
        assert!(matches!(sender.send(3), Err(SendError(3))));
    }
}
