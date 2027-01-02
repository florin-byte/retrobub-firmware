//! GB-436: the row of consoles in time. The firmware's own screen, router and renderer, with a
//! clock that the lines sent to the screen move on, a worker that needs its time for a picture,
//! and the main loop of `ui/mod.rs`: messages, buttons, what the screens ask for, a frame.

use crate::ui::{cores_screen, draw::Rect, frame, pixel::Argb1555, route, shell};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::Ordering;
use std::sync::Mutex;

/// The size of the screen is one for the whole program, and so is the wallpaper.
pub static ONE: Mutex<()> = Mutex::new(());
const IDS: [&str; 11] = ["GB", "GBA", "GG", "Jaguar", "Lynx", "MD", "NES", "SMS", "SNES", "Saturn", "Unknown"];

struct Random(u64);

impl Random {
    fn next(&mut self, below: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % below
    }
}

/// Times are in microseconds.
#[derive(Clone, Copy)]
struct Times {
    /// A whole frame, and the part of it the lines of the pictures take, in percent.
    frame: u64,
    pictures: u64,
    /// The shortest and the longest read, and how many of 100 reads take `slow`.
    read: (u64, u64),
    slow: (u64, u64),
    /// How long the worker looks for the number of games of a console it meets for the first time.
    count: u64,
    /// Before: one picture at a time is asked for, and an answer is seen only between two frames.
    before: bool,
}

/// From E628 (GB-434: reads 11.1 to 11.3 ms on average, 13.3 at most; GB-436: about 52 ms for a
/// whole frame with a wallpaper). The pictures have the most to draw: 40% of the lines.
const E628: Times = Times { frame: 52_000, pictures: 50, read: (9_000, 13_300), slow: (0, 0), count: 0, before: false };

enum Job {
    Picture(cores_screen::WantedPicture, Option<(usize, usize)>),
    Games(usize),
}

struct World {
    times: Times,
    now: Cell<u64>,
    /// The worker: what it reads, and when it is done. It does one thing at a time.
    jobs: RefCell<VecDeque<(u64, Job)>>,
    message: Cell<bool>,
    games: RefCell<Vec<usize>>,
    random: RefCell<Random>,
}

impl World {
    fn worker(&self) {
        while self.jobs.borrow().front().is_some_and(|job| job.0 <= self.now.get()) {
            match self.jobs.borrow_mut().pop_front().unwrap().1 {
                Job::Picture(wanted, size) => {
                    wanted.answer(size);
                    self.message.set(true);
                }
                Job::Games(index) => self.games.borrow_mut().push(index),
            }
        }
    }

    fn waiting(&self) -> bool {
        self.message.get() || !self.games.borrow().is_empty()
    }

    fn next_done(&self) -> Option<u64> {
        self.jobs.borrow().front().map(|job| job.0)
    }

    fn ask(&self) {
        while !(self.times.before && self.jobs.borrow().iter().any(|job| matches!(job.1, Job::Picture(..)))) {
            let Some((mut wanted, id)) = cores_screen::with(|c| {
                let wanted = c.wanted_picture()?;
                let id = c.core(wanted.index).map(|core| core.id.clone()).unwrap();
                Some((wanted, id))
            }) else {
                break;
            };
            let (t, mut random) = (self.times, self.random.borrow_mut());
            let took = if random.next(100) < t.slow.0 { t.slow.1 } else { t.read.0 + random.next(t.read.1 - t.read.0 + 1) };
            let size = crate::card_picture(&id, &mut wanted);
            // One thing after the other.
            let mut jobs = self.jobs.borrow_mut();
            let free = jobs.back().map_or(0, |job| job.0).max(self.now.get());
            jobs.push_back((free + took, Job::Picture(wanted, size)));
            assert!(jobs.len() < 40);
        }
        if let Some((index, _)) = cores_screen::with(|c| c.wanted_games()) {
            let mut jobs = self.jobs.borrow_mut();
            let free = jobs.back().map_or(0, |job| job.0).max(self.now.get());
            jobs.push_back((free + self.times.count, Job::Games(index)));
        }
    }
}

struct Screen<'a> {
    world: &'a World,
    pixels: &'a mut [Argb1555],
    width: usize,
    height: usize,
    band: (i32, i32),
}

impl frame::Sink for Screen<'_> {
    fn write(&mut self, y: usize, x: usize, px: &[Argb1555]) {
        let at = y * self.width + x;
        self.pixels[at..at + px.len()].copy_from_slice(px);
        let (t, lines) = (self.world.times, (self.band.1 - self.band.0) as u64);
        let cost = if (self.band.0..self.band.1).contains(&(y as i32)) {
            t.frame * t.pictures / 100 / lines
        } else {
            t.frame * (100 - t.pictures) / 100 / (self.height as u64 - lines)
        };
        self.world.now.set(self.world.now.get() + cost);
        if !t.before {
            self.world.worker();
        }
    }
}

struct Run {
    world: World,
    w: usize,
    h: usize,
    pixels: Vec<Argb1555>,
    line: Vec<Argb1555>,
    /// What each console looks like when nothing is missing.
    whole: HashMap<usize, Vec<Argb1555>>,
    steps: u32,
    /// Steps after which the screen showed all three pictures before the next one.
    full: u32,
    frames: u32,
    drawn: u64,
    /// The longest time from a press to the screen as it should be, once the button was let go.
    settled: u64,
}

#[derive(Clone, Copy, PartialEq)]
enum Press {
    Right,
    Left,
    /// Down and up again: to the games and back, or out to the main menu and back.
    Leave,
}

impl Run {
    fn new(w: usize, h: usize, times: Times, seed: u64) -> Run {
        crate::WIDTH.store(w, Ordering::Relaxed);
        crate::HEIGHT.store(h, Ordering::Relaxed);
        cores_screen::with(|c| *c = cores_screen::CoresScreen::new());
        let harness = crate::Harness::new();
        shell::with(|s| s.easy = true);
        crate::set_screen(shell::ScreenId::Cores);
        let world = World { times, now: Cell::new(0), jobs: RefCell::default(), message: Cell::new(false),
                            games: RefCell::default(), random: RefCell::new(Random(seed * 2 + 1)) };
        let mut run = Run { world, w, h, pixels: vec![Argb1555::default(); w * h], line: vec![Argb1555::default(); w],
                            whole: HashMap::new(), steps: 0, full: 0, frames: 0, drawn: 0, settled: 0 };
        harness.sync();
        cores_screen::with(|c| {
            c.set_cores(IDS.iter().map(|id| cores_screen::Core { id: (*id).into(), name: format!("Console {id}").into(), author: "x".into() }).collect(), 0);
            (0..IDS.len()).for_each(|i| c.set_games(i, Some(i as u32 * 7)));
        });
        // The pictures the screen should show, drawn line by line from the top, everything read.
        for index in 0..IDS.len() {
            harness.sync();
            let whole = harness.render_whole().pixels.clone();
            run.whole.insert(index, whole);
            run.button(Press::Right);
        }
        harness.sync();
        if times.count > 0 {
            // Nothing is known of the consoles yet.
            cores_screen::with(|c| {
                let cores = (0..IDS.len()).map(|i| cores_screen::Core { id: IDS[i].into(), name: format!("Console {}", IDS[i]).into(), author: "x".into() });
                c.set_cores(cores.collect(), 0);
            });
        }
        cores_screen::with(|c| c.release_pictures());
        frame::redraw_lines(0, h as i32);
        run
    }

    fn button(&self, press: Press) {
        use crate::ui::game_screen::Key;
        let key = if press == Press::Left { Key::Left } else { Key::Right };
        cores_screen::with(|c| c.button(key, true, false));
    }

    fn selected(&self) -> usize {
        cores_screen::with(|c| c.pictures_ready().0)
    }

    fn band(&self) -> (i32, i32) {
        cores_screen::with(|c| c.picture_lines())
    }

    fn right_now(&self) -> bool {
        self.whole[&self.selected()] == self.pixels
    }

    /// The lines of the pictures. The number of games under them is looked for when no picture is
    /// being read, so it may come later.
    fn pictures_right_now(&self) -> bool {
        let (top, bottom) = self.band();
        let lines = self.w * (top - 5) as usize..self.w * (bottom + 5) as usize;
        self.whole[&self.selected()][lines.clone()] == self.pixels[lines]
    }

    /// One turn of the main loop of `ui/mod.rs`. Whether a frame was drawn.
    fn turn(&mut self, press: Option<Press>) -> bool {
        self.world.worker();
        if self.world.message.take() {
            cores_screen::with(|c| c.take_answer(false));
        }
        for index in self.world.games.take() {
            cores_screen::with(|c| c.set_games(index, Some(index as u32 * 7)));
        }
        match press {
            Some(Press::Leave) => {
                crate::set_screen(shell::ScreenId::MainMenu);
                let screen = Rect::new(0, 0, self.w as i32, self.h as i32);
                route::sync(&mut crate::Stub, screen, self.w == 240);
                assert_eq!(cores_screen::with(|c| c.pictures_held()), 0);
                crate::set_screen(shell::ScreenId::Cores);
            }
            Some(press) => self.button(press),
            None => {}
        }
        let screen = Rect::new(0, 0, self.w as i32, self.h as i32);
        route::sync(&mut crate::Stub, screen, self.w == 240);
        self.world.ask();
        if !frame::collect(screen) {
            return false;
        }
        let before = self.world.now.get();
        let band = self.band();
        frame::Renderer { screen, line: &mut self.line, outline: None,
            sink: Screen { world: &self.world, pixels: &mut self.pixels, width: self.w, height: self.h, band } }.draw(false);
        self.frames += 1;
        self.drawn += self.world.now.get() - before;
        true
    }

    /// Nothing is pressed until everything is read and drawn.
    fn settle(&mut self) {
        let since = self.world.now.get();
        loop {
            if self.turn(None) || self.world.waiting() {
                continue;
            }
            // Asleep until the worker is done.
            let Some(done) = self.world.next_done() else { break };
            self.world.now.set(self.world.now.get().max(done));
        }
        if !self.right_now() {
            let whole = &self.whole[&self.selected()];
            let wrong: Vec<_> = (0..self.w * self.h).filter(|&i| whole[i] != self.pixels[i]).map(|i| (i % self.w, i / self.w)).collect();
            panic!("console {}, {:?}: {} pixels are not as they should be, columns {:?}..={:?}, lines {}..={}, {}", self.selected(),
                cores_screen::with(|c| c.pictures_ready()), wrong.len(), wrong.iter().map(|p| p.0).min(), wrong.iter().map(|p| p.0).max(),
                wrong[0].1, wrong[wrong.len() - 1].1, cores_screen::with(|c| c.places()));
        }
        self.settled = self.settled.max(self.world.now.get() - since);
    }

    /// A button held for `count` steps, as `ui/buttons.rs` repeats it: 50 ms after the last press
    /// was seen, and seen only between two frames.
    fn hold(&mut self, press: Press, count: u32, every: u64) {
        for _ in 0..count {
            let pressed = self.world.now.get();
            self.turn(Some(press));
            while self.world.now.get() < pressed + every {
                if self.turn(None) || self.world.waiting() {
                    continue;
                }
                let done = self.world.next_done().unwrap_or(u64::MAX);
                self.world.now.set(done.max(self.world.now.get()).min(pressed + every));
            }
            self.steps += 1;
            self.full += self.pictures_right_now() as u32;
        }
    }
}

fn held(w: usize, h: usize, times: Times) -> Run {
    let mut run = Run::new(w, h, times, 7);
    run.settle();
    run.hold(Press::Right, 200, 50_000);
    run.hold(Press::Left, 200, 50_000);
    run.settle();
    run
}

#[test]
fn a_held_button_shows_all_three_pictures_at_every_step() {
    let _one = ONE.lock().unwrap_or_else(|p| p.into_inner());
    for (w, h) in [(240, 160), (360, 240)] {
        println!("{w}x{h}  frame  pictures'part  before  now   frames/step before now");
        for frame in [30_000, 38_000, 45_000, 52_000, 60_000, 70_000] {
            for pictures in [40, 50, 60] {
                let times = Times { frame, pictures, ..E628 };
                let (old, new) = (held(w, h, Times { before: true, ..times }), held(w, h, times));
                let part = |r: &Run| r.full * 100 / r.steps;
                println!("{:>14} {:>10}% {:>9}% {:>4}% {:>12.2} {:>6.2}", frame / 1000, pictures, part(&old), part(&new),
                    old.frames as f32 / 400.0, new.frames as f32 / 400.0);
                // Both turns of direction may miss one; where the read does not fit it is no worse.
                // rev4 reads two for a step, the second only when the first has come.
                if w == 240 && frame * (100 - pictures) / 100 > E628.read.1 + 500 {
                    assert!(new.full + 2 >= new.steps, "{} of {}", new.full, new.steps);
                }
                assert!(new.full >= old.full && new.frames <= old.frames + 2);
            }
        }
    }
}

/// GB-437: the same with the boxes of each style, and with a wallpaper behind.
#[test]
fn the_styles_show_all_three_pictures_too() {
    use crate::ui::{themes, wallpaper};
    let _one = ONE.lock().unwrap_or_else(|p| p.into_inner());
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/fixture/wallpaper");
    for (w, h) in [(240, 160), (360, 240)] {
        for theme in [0, 1, 2, 3, 4, 5, 7, 8, 9] {
            for picture in [true, false] {
                if picture {
                    wallpaper::bake(std::path::Path::new(dir), "landscape.jpg", w, h).unwrap();
                }
                shell::with(|s| s.theme = themes::theme(theme, false));
                let run = held(w, h, E628);
                wallpaper::disable();
                shell::with(|s| s.theme = shell::Theme::LIGHT);
                assert!(w != 240 || run.full + 2 >= run.steps, "{theme} {picture}: {} of {}", run.full, run.steps);
            }
        }
    }
}

/// The session measured on E628 with the firmware before this change (GB-436, `gb436c`): 124 steps,
/// 28 of them with all three pictures, 155 frames of 45 ms on average. Some presses one by one,
/// then a button held.
#[test]
fn the_measured_session() {
    let _one = ONE.lock().unwrap_or_else(|p| p.into_inner());
    for before in [true, false] {
        let mut run = Run::new(240, 160, Times { before, ..E628 }, 5);
        run.settle();
        (run.frames, run.drawn) = (0, 0);
        run.hold(Press::Right, 14, 130_000);
        run.hold(Press::Right, 48, 50_000);
        run.hold(Press::Left, 14, 130_000);
        run.hold(Press::Left, 48, 50_000);
        println!("before {before}: {} steps, {} with all three, {} frames of {} ms", run.steps, run.full, run.frames, run.drawn / run.frames as u64 / 1000);
        if before {
            assert!((26..=32).contains(&run.full) && (145..=165).contains(&run.frames), "the model is not the console");
        } else {
            assert!(run.full >= 122 && run.frames <= 126);
        }
    }
}

/// A button held from the moment the row of consoles is entered: nothing was read before.
#[test]
fn held_from_the_start_the_pictures_catch_up() {
    let _one = ONE.lock().unwrap_or_else(|p| p.into_inner());
    for (w, h) in [(240, 160), (360, 240)] {
        for count in [0, 10_000, 25_000, 40_000] {
            for frame in [38_000, 52_000] {
                let run = |before| {
                    let mut run = Run::new(w, h, Times { frame, count, before, ..E628 }, 3);
                    run.hold(Press::Right, 11, 50_000);
                    let first = run.full;
                    run.hold(Press::Right, 44, 50_000);
                    (first, run.full - first)
                };
                let (old, new) = (run(true), run(false));
                println!("{w}x{h} frame {} count {}: first 11 steps {} -> {}, next 44 {} -> {}", frame / 1000, count / 1000, old.0, new.0, old.1, new.1);
                if w == 240 {
                    assert!(new.1 >= 43);
                }
                assert!(new.0 >= old.0 && new.1 >= old.1);
            }
        }
    }
}

#[test]
fn slow_reads_are_no_worse_than_before() {
    let _one = ONE.lock().unwrap_or_else(|p| p.into_inner());
    for slow in [(5, 40_000), (30, 40_000), (30, 200_000), (100, 30_000), (100, 90_000)] {
        let times = Times { slow, ..E628 };
        let (old, new) = (held(240, 160, Times { before: true, ..times }), held(240, 160, times));
        println!("{}% of the reads take {} ms: {} -> {} of {}", slow.0, slow.1 / 1000, old.full, new.full, new.steps);
        assert!(new.full >= old.full);
    }
}

/// Whatever is pressed and however long the card takes, the screen ends as it should be.
#[test]
fn any_presses_with_any_reads_end_with_the_right_screen() {
    let _one = ONE.lock().unwrap_or_else(|p| p.into_inner());
    for (w, h, runs) in [(240, 160, 400), (360, 240, 120)] {
        let (mut steps, mut leaves) = (0, 0);
        for seed in 1..=runs {
            let mut random = Random(seed * 7919);
            let times = Times {
                frame: 10_000 + random.next(90_000), pictures: 20 + random.next(60),
                read: (random.next(5_000), 5_000 + random.next(60_000)), slow: (random.next(30), random.next(400_000)),
                count: random.next(80_000), before: false,
            };
            let mut run = Run::new(w, h, times, seed);
            for _ in 0..25 {
                match random.next(12) {
                    0 => run.settle(),
                    1 => {
                        run.turn(Some(Press::Leave));
                        leaves += 1;
                    }
                    n => {
                        let count = 1 + random.next(6) as u32;
                        let every = [50_000, 80_000, 200_000][random.next(3) as usize];
                        run.hold(if n % 2 == 0 { Press::Left } else { Press::Right }, count, every);
                        steps += count;
                    }
                }
            }
            run.settle();
            assert!(cores_screen::with(|c| c.pictures_held()) <= 3);
        }
        println!("{w}x{h}: {runs} runs, {steps} steps, {leaves} times left and entered again");
    }
}

/// The worker is a thread of its own here, and answers at any moment of a frame.
#[test]
fn a_worker_on_another_thread_loses_nothing() {
    let _one = ONE.lock().unwrap_or_else(|p| p.into_inner());
    // The time of the model stands still: no frame, no read takes any.
    let mut run = Run::new(240, 160, Times { frame: 0, read: (0, 0), ..E628 }, 1);
    let (ask, asked) = std::sync::mpsc::channel::<(cores_screen::WantedPicture, String)>();
    let (tell, told) = std::sync::mpsc::channel::<()>();
    let worker = std::thread::spawn(move || {
        let mut random = Random(99);
        for (mut wanted, id) in asked {
            let size = crate::card_picture(&id, &mut wanted);
            std::thread::sleep(std::time::Duration::from_micros(random.next(700)));
            wanted.answer(size);
            tell.send(()).unwrap();
        }
    });
    let mut random = Random(5);
    let screen = Rect::new(0, 0, 240, 160);
    let (mut reads, mut answers) = (0, 0);
    let mut turn = |run: &mut Run, wait: bool| {
        if wait {
            told.recv_timeout(std::time::Duration::from_secs(5)).expect("an answer");
            answers += 1;
            cores_screen::with(|c| c.take_answer(false));
        }
        while told.try_recv().is_ok() {
            answers += 1;
            cores_screen::with(|c| c.take_answer(false));
        }
        route::sync(&mut crate::Stub, screen, true);
        while let Some(wanted) = cores_screen::with(|c| {
            let wanted = c.wanted_picture()?;
            let id = c.core(wanted.index).unwrap().id.to_string();
            Some((wanted, id))
        }) {
            reads += 1;
            ask.send(wanted).unwrap();
        }
        if frame::collect(screen) {
            frame::Renderer { screen, line: &mut run.line, outline: None,
                sink: Screen { world: &run.world, pixels: &mut run.pixels, width: 240, height: 160, band: (35, 99) } }.draw(false);
        }
        reads - answers
    };
    for _ in 0..1500 {
        for _ in 0..random.next(6) {
            match random.next(20) {
                0 => {
                    crate::set_screen(shell::ScreenId::MainMenu);
                    route::sync(&mut crate::Stub, screen, true);
                    crate::set_screen(shell::ScreenId::Cores);
                }
                n => run.button(if n % 2 == 0 { Press::Left } else { Press::Right }),
            }
            turn(&mut run, false);
        }
        while turn(&mut run, false) > 0 {
            turn(&mut run, true);
        }
        assert!(run.right_now());
    }
    println!("{reads} pictures read");
    drop(ask);
    worker.join().unwrap();
}

/// GB-437: what a whole frame costs on this computer, to compare the themes with each other.
/// Run it alone, with `--ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn the_cost_of_a_frame() {
    use crate::ui::{themes, wallpaper};
    let _one = ONE.lock().unwrap_or_else(|p| p.into_inner());
    for scene in ["consoles", "games", "settings", "main_menu"] {
        for (theme, hill) in [(0, false), (0, true), (1, true), (2, true), (3, true), (4, true), (5, true), (7, true), (8, true), (9, true), (8, false)] {
            crate::WIDTH.store(240, Ordering::Relaxed);
            crate::HEIGHT.store(160, Ordering::Relaxed);
            let harness = crate::Harness::new();
            let overlay = crate::setup(&harness, scene);
            if hill {
                wallpaper::bake(std::path::Path::new(""), wallpaper::OWN, 240, 160).unwrap();
            }
            shell::with(|s| s.theme = themes::theme(theme, false));
            let _ = harness.render(overlay);
            let mut line = vec![Argb1555::default(); 240];
            let colors = shell::with(|s| s.theme.colors());
            let took = (0..5).map(|_| {
                let start = std::time::Instant::now();
                for _ in 0..100 {
                    (0..160).for_each(|y| frame::paint_line(y, 0, &mut line, &colors));
                }
                start.elapsed().as_micros() / 100
            }).min().unwrap();
            wallpaper::disable();
            shell::with(|s| s.theme = shell::Theme::LIGHT);
            println!("{scene:10} {:9} hill:{hill:5} {took} us", themes::THEME_NAMES[themes::theme_place(theme) as usize]);
        }
    }
}
