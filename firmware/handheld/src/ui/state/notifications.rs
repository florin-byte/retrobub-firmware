use std::{cell::RefCell, time::Duration};

use crate::ui::timer::TimerMode;

use super::UiState;
use crate::ui::chrome;

/// Down time between showing two notifications
const INTERVAL: Duration = Duration::from_millis(500);

#[derive(Debug)]
pub struct Notification {
    pub text: String,
    pub duration: Duration,
}

impl Notification {
    pub fn new_short(text: String) -> Notification {
        Notification {
            text,
            duration: Duration::from_millis(2000),
        }
    }

    pub fn new_long(text: String) -> Notification {
        Notification {
            text,
            duration: Duration::from_millis(3500),
        }
    }

    pub fn new_alert(text: String) -> Notification {
        Notification {
            text,
            duration: Duration::from_millis(5000),
        }
    }
}

impl UiState {
    pub fn queue_notification(
        &mut self,
        state: &'static RefCell<Self>,
        notification: Notification,
    ) {
        if self.notification_active {
            self.notification_queue.push_back(notification);
            return;
        }

        self.notification_active = true;
        chrome::with(|c| c.set_note(Some(notification.text)));

        // First timer: showing the
        self.notification_timer
            .start(TimerMode::SingleShot, notification.duration, move || {
                let inner = state.borrow_mut();
                chrome::with(|c| c.set_note(None));

                // After a delay, show the next one.
                inner
                    .notification_timer
                    .start(TimerMode::SingleShot, INTERVAL, move || {
                        let mut inner = state.borrow_mut();
                        inner.notification_active = false;

                        if let Some(next) = inner.notification_queue.pop_front() {
                            inner.queue_notification(state, next);
                        }
                    });
            })
    }
}
