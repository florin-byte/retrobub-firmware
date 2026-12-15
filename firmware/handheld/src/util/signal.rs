//! A one-time signal from one thread to another.
//!
//! GB-382: used where a `std::sync::mpsc` channel was made for one answer. A channel is aligned
//! to 64 bytes while it is built, and a function with such a local moves its stack pointer and
//! returns without putting it back (the Xtensa compiler): if its caller's registers were saved
//! meanwhile, they are restored from the wrong place. No channel is made after the start-up.

use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

#[derive(Clone, Debug, Default)]
pub struct Signal(Arc<(Mutex<bool>, Condvar)>);

impl Signal {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&self) {
        if let Ok(mut set) = self.0 .0.lock() {
            *set = true;
        }
        self.0 .1.notify_all();
    }

    /// True if the signal came within `limit`.
    pub fn wait(&self, limit: Duration) -> bool {
        let Ok(set) = self.0 .0.lock() else { return false };
        match self.0 .1.wait_timeout_while(set, limit, |set| !*set) {
            Ok((set, _)) => *set,
            Err(_) => false,
        }
    }
}
