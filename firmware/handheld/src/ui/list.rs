//! GB-325: what a list of the UI does, without the drawing: the selected row, the scrolling that
//! keeps it in view, paging, and the clock of the text that scrolls on the selected row.
//!
//! The rules are those of the Slint lists it replaces (`ListBase`, `ScrollingText`), so that a list
//! drawn from Rust moves as it did.

/// A list of `count` rows of one height in a window `visible` pixels high.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct List {
    count: usize,
    current: Option<usize>,
    /// Pixels of the list above the top of the window.
    scroll: i32,
    /// Up from the first row goes to the last one, and down from the last to the first.
    wrap: bool,
}

impl List {
    pub const fn new(wrap: bool) -> Self {
        List { count: 0, current: None, scroll: 0, wrap }
    }

    /// The selected row, if the list has it.
    pub fn current(&self) -> Option<usize> {
        self.current.filter(|&i| i < self.count)
    }

    pub fn scroll(&self) -> i32 {
        self.scroll
    }

    /// New rows, with `current` selected (None: no selection, as a list that is still loading).
    pub fn reset(&mut self, count: usize, current: Option<usize>, row: i32, visible: i32) {
        self.count = count;
        self.current = current.map(|i| i.min(count.saturating_sub(1))).filter(|_| count > 0);
        self.scroll = 0;
        self.into_view(row, visible);
    }

    /// Scroll to `scroll` if the rows allow it, keeping the selected row in view.
    pub fn set_scroll(&mut self, scroll: i32, row: i32, visible: i32) {
        self.scroll = scroll.clamp(0, (self.count as i32 * row - visible).max(0));
        self.resize(row, visible);
    }

    /// The window has another height.
    pub fn resize(&mut self, row: i32, visible: i32) {
        self.into_view(row, visible);
    }

    /// Scroll just enough to show the selected row.
    fn into_view(&mut self, row: i32, visible: i32) {
        let Some(current) = self.current() else { return };
        if visible <= 0 || row <= 0 {
            return;
        }
        if self.count as i32 * row <= visible {
            self.scroll = 0;
            return;
        }
        let top = current as i32 * row;
        if top < self.scroll {
            self.scroll = top;
        }
        if top + row > self.scroll + visible {
            self.scroll = top + row - visible;
        }
    }

    fn step(&mut self, delta: i32, wrap: bool, row: i32, visible: i32) {
        if self.count == 0 {
            return;
        }
        let count = self.count as i32;
        self.current = Some(match self.current() {
            None => {
                if wrap && delta < 0 {
                    self.count - 1
                } else {
                    0
                }
            }
            Some(current) if wrap => (current as i32 + delta).rem_euclid(count) as usize,
            Some(current) => (current as i32 + delta).clamp(0, count - 1) as usize,
        });
        self.into_view(row, visible);
    }

    /// Select row `at` (the last one, past the end) and bring it into view.
    pub fn select(&mut self, at: usize, row: i32, visible: i32) {
        if self.count > 0 {
            self.current = Some(at.min(self.count - 1));
            self.into_view(row, visible);
        }
    }

    pub fn up(&mut self, row: i32, visible: i32) {
        self.step(-1, self.wrap, row, visible);
    }

    pub fn down(&mut self, row: i32, visible: i32) {
        self.step(1, self.wrap, row, visible);
    }

    /// A page is the whole rows that fit the window; paging stops at the ends.
    pub fn page_up(&mut self, row: i32, visible: i32) {
        if row > 0 {
            self.step(-(visible / row).max(1), false, row, visible);
        }
    }

    pub fn page_down(&mut self, row: i32, visible: i32) {
        if row > 0 {
            self.step((visible / row).max(1), false, row, visible);
        }
    }

    /// The scrollbar's thumb in a track `track` pixels high: top and bottom, or None when all rows
    /// fit.
    pub fn thumb(&self, row: i32, visible: i32, track: i32) -> Option<(i32, i32)> {
        let total = self.count as i32 * row;
        if total <= visible || total <= 0 {
            return None;
        }
        Some(thumb(self.scroll as f32 / total as f32, visible as f32 / total as f32, track))
    }
}

/// A scrollbar's thumb in a track `track` pixels high: top and bottom, for a window that starts at
/// `start` and shows `shown` of the whole (both 0..=1). Its two ends are rounded, as Slint does
/// with a rectangle (rounding its height by itself can pass the end of the track by a pixel).
pub fn thumb(start: f32, shown: f32, track: i32) -> (i32, i32) {
    let top = start * track as f32;
    let round = |v: f32| (v + 0.5).floor() as i32;
    (round(top), round(top + shown * track as f32))
}

/// The text of the selected row waits this long at each end, then moves a pixel per step.
pub const MARQUEE_PAUSE_MS: u32 = 1000;
pub const MARQUEE_STEP_MS: u32 = 40;

/// How far a text `overflow` pixels too wide has moved, `ms` after its row was selected: it waits,
/// moves to its end, waits there, and starts again.
pub fn marquee(ms: u32, overflow: i32) -> i32 {
    if overflow <= 0 {
        return 0;
    }
    let overflow = overflow as u32;
    let cycle = 2 * MARQUEE_PAUSE_MS + (overflow + 1) * MARQUEE_STEP_MS;
    let at = ms % cycle;
    (at.saturating_sub(MARQUEE_PAUSE_MS) / MARQUEE_STEP_MS).min(overflow) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_wraps_and_pages_stop_at_the_ends() {
        let mut list = List::new(true);
        list.reset(40, Some(0), 16, 100);
        list.up(16, 100);
        assert_eq!((list.current(), list.scroll()), (Some(39), 40 * 16 - 100));
        list.down(16, 100);
        assert_eq!((list.current(), list.scroll()), (Some(0), 0));
        list.page_down(16, 100);
        assert_eq!(list.current(), Some(6));
        list.page_up(16, 100);
        list.page_up(16, 100);
        assert_eq!(list.current(), Some(0));
        for _ in 0..10 {
            list.page_down(16, 100);
        }
        assert_eq!(list.current(), Some(39));
    }

    #[test]
    fn scrolling_shows_the_selected_row_and_no_more() {
        let mut list = List::new(false);
        list.reset(40, Some(0), 16, 100);
        for _ in 0..6 {
            list.down(16, 100);
        }
        // Row 6 ends at 112: 12 pixels are scrolled away.
        assert_eq!(list.scroll(), 12);
        list.up(16, 100);
        assert_eq!(list.scroll(), 12);
        for _ in 0..5 {
            list.up(16, 100);
        }
        assert_eq!(list.scroll(), 0);
    }

    #[test]
    fn a_list_without_selection_starts_at_an_end() {
        let mut list = List::new(true);
        list.reset(5, None, 16, 100);
        assert_eq!(list.current(), None);
        list.up(16, 100);
        assert_eq!(list.current(), Some(4));
        list.reset(5, None, 16, 100);
        list.page_down(16, 100);
        assert_eq!(list.current(), Some(0));
        list.reset(0, Some(3), 16, 100);
        list.down(16, 100);
        assert_eq!(list.current(), None);
        assert_eq!(list.thumb(16, 100, 100), None);
    }

    #[test]
    fn the_marquee_waits_moves_and_starts_again() {
        assert_eq!(marquee(5000, 0), 0);
        assert_eq!(marquee(999, 10), 0);
        assert_eq!(marquee(1040, 10), 1);
        assert_eq!(marquee(1400, 10), 10);
        assert_eq!(marquee(2400, 10), 10);
        assert_eq!(marquee(2440, 10), 0);
    }
}
