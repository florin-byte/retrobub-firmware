//! GB-435: what opens over the list of the Games screen: the lists to choose from (Y), the lists a
//! game is put in (X), a new list and its name, and the changes to a list. The Games screen
//! (`games_screen.rs`) hands the buttons over while a panel is open and carries out what it asks.

use core::fmt::Write as _;

use super::draw::{Pixel, Rect, Span, StackStr, FONT10, FONT12, FONT12B};
use super::game_screen::Key;
use super::games_index::search_fold;
use super::games_keys;
use super::games_lists::{Filter, Kind, Overview, FAVORITES};
use super::games_tags::{Icon, Move, Style, Surface, Tag, GENRES};
use super::widgets::{self, Colors, GAP, LINE, PILL, STATUS};

const MINE: &str = "My lists";
const GENRE: &str = "Genres";
/// Genres and folders with fewer games than this, where one is, are not worth a tag.
const FEW: u32 = 3;
const FOLDER: &str = "Folders";
/// Names for a new list, so that most lists need no typing.
const IDEAS: [&str; 6] = ["Kids", "To finish", "With friends", "Short games", "Best of", "Type a name"];
/// The side of a picture under the lists, and how many there are.
pub const PREVIEW: usize = 33;
pub const PREVIEWS: usize = 4;
const STRIP: i32 = PREVIEW as i32 + 4;

/// A change to the lists on the card.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Edit {
    /// This game of the index is put in the list, or taken out.
    Put { list: String, game: u32, on: bool },
    /// A new list, with this game in it.
    Create { name: String, game: Option<u32> },
    /// A new list of what a search finds.
    Search { name: String, text: String },
    Rename { from: String, to: String },
    Delete { name: String },
}

/// What the Games screen has to do after a button.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Did {
    /// Only the panel changed.
    Stay,
    /// The panel closes; the list of games is as it was.
    Close,
    /// The panel closes and these games are listed.
    Show(Filter),
    Edit(Edit),
}

/// What a tag stands for.
#[derive(Clone, PartialEq, Eq, Debug)]
enum What {
    List(Filter),
    New,
    Idea,
}

#[derive(Clone, PartialEq, Eq, Debug)]
enum For {
    New(Option<u32>),
    Rename(String),
}

enum Mode {
    Closed,
    /// The lists. `found`: only those with this text in their name.
    Lists { found: Option<String> },
    /// The keys, to look for a list.
    Find,
    /// The lists a game is put in.
    Add { game: u32, title: String },
    /// The names a new list can have.
    Ideas { game: Option<u32> },
    Type { what: For },
    Change { list: String, delete: bool },
    Sure { list: String },
}

pub struct Panels {
    mode: Mode,
    style: Style,
    /// The console whose games are listed.
    console: Option<String>,
    screen: Rect,
    /// The lists of the card with their numbers of games (None: to be read).
    overview: Option<Overview>,
    /// The lists the game at hand is in (None: to be read).
    holds: Option<Vec<String>>,
    surface: Surface,
    items: Vec<What>,
    /// The list the games are shown from.
    here: Filter,
    /// The selected list, kept when the tags are made anew.
    chosen: Filter,
    text: String,
    key: usize,
    /// The lists with the text in their name, as places among the tags, and the keys that lead on.
    hits: Vec<u16>,
    next: u64,
    /// The pictures under the lists, and the list they are of.
    preview: Option<(Filter, Vec<Vec<u16>>)>,
}

impl Panels {
    pub const fn new() -> Self {
        Panels {
            mode: Mode::Closed,
            style: Style::Covers,
            console: None,
            screen: Rect::new(0, 0, 0, 0),
            overview: None,
            holds: None,
            surface: Surface::new_empty(),
            items: Vec::new(),
            here: Filter::All,
            chosen: Filter::All,
            text: String::new(),
            key: 0,
            hits: Vec::new(),
            next: 0,
            preview: None,
        }
    }

    pub fn is_open(&self) -> bool {
        !matches!(self.mode, Mode::Closed)
    }

    /// The selected key of the letters, while they have the buttons.
    #[allow(dead_code)] // the host harness types with it
    pub fn key_at(&self) -> Option<usize> {
        matches!(self.mode, Mode::Find | Mode::Type { .. }).then_some(self.key)
    }

    #[cfg(test)]
    pub fn typed(&self) -> &str {
        &self.text
    }

    /// The open panel is the one of X.
    pub fn adding(&self) -> bool {
        !matches!(self.mode, Mode::Lists { .. } | Mode::Closed)
    }

    pub fn set_style(&mut self, style: Style) {
        self.style = style;
    }

    /// Y: the lists, over the games of `here`.
    pub fn open_lists(&mut self, screen: Rect, console: Option<String>, here: Filter) {
        // Y and then A are the favorites, as Y alone was before there were other lists.
        self.chosen = if here == Filter::All { Filter::List(FAVORITES.to_string()) } else { here.clone() };
        (self.screen, self.console, self.here) = (screen, console, here);
        self.show(Mode::Lists { found: None });
    }

    /// X: the lists this game can be put in.
    pub fn open_add(&mut self, screen: Rect, console: Option<String>, game: u32, title: String) {
        self.chosen = Filter::List(FAVORITES.to_string());
        (self.screen, self.console) = (screen, console);
        self.holds = None;
        self.show(Mode::Add { game, title });
    }

    /// The panel closes. What was read stays until `forget`.
    pub fn close(&mut self) {
        self.mode = Mode::Closed;
        self.surface = Surface::new_empty();
        self.items = Vec::new();
        self.preview = None;
        self.holds = None;
    }

    /// The lists on the card have changed, or the screen is left.
    pub fn forget(&mut self) {
        self.overview = None;
        self.preview = None;
    }

    fn show(&mut self, mode: Mode) {
        self.mode = mode;
        self.build();
    }

    pub fn title(&self) -> String {
        let of = |what: &str| match &self.console {
            Some(name) => {
                let title = format!("{name} - {what}");
                if FONT12.text_width(&title) <= 160 { title } else { what.to_string() }
            }
            None => what.to_string(),
        };
        match &self.mode {
            Mode::Closed => String::new(),
            Mode::Lists { found: Some(text) } => format!("Lists: {}", text.trim()),
            Mode::Lists { found: None } => of("Lists"),
            Mode::Find => "Find a list".to_string(),
            Mode::Add { .. } => "Add to".to_string(),
            Mode::Ideas { .. } | Mode::Type { what: For::New(_) } => "New list".to_string(),
            Mode::Type { what: For::Rename(_) } => "Rename".to_string(),
            Mode::Change { list, .. } | Mode::Sure { list } => list.clone(),
        }
    }

    // ---- what is read from the card ----

    pub fn wants_overview(&self) -> bool {
        self.is_open() && self.overview.is_none()
    }

    pub fn wants_holds(&self) -> Option<u32> {
        match self.mode {
            Mode::Add { game, .. } if self.holds.is_none() => Some(game),
            _ => None,
        }
    }

    /// The list whose pictures are to be shown.
    pub fn wants_preview(&self) -> Option<Filter> {
        let Mode::Lists { .. } = self.mode else { return None };
        let list = self.selected_list()?;
        let empty = self.surface.current().is_some_and(|t| t.count == Some(0));
        (self.style == Style::Covers && !empty && !self.preview.as_ref().is_some_and(|(of, _)| of == list)).then(|| list.clone())
    }

    pub fn set_overview(&mut self, overview: Overview) {
        self.overview = Some(overview);
        if matches!(self.mode, Mode::Find) {
            // The letters were opened before the lists were read.
            self.show(Mode::Lists { found: None });
            self.mode = Mode::Find;
            self.retype();
        }
        if matches!(self.mode, Mode::Lists { .. } | Mode::Add { .. } | Mode::Ideas { .. }) {
            self.build();
        }
    }

    pub fn set_holds(&mut self, game: u32, lists: Vec<String>) {
        if self.wants_holds() == Some(game) {
            self.holds = Some(lists);
            self.check();
        }
    }

    pub fn set_preview(&mut self, list: Filter, pictures: Vec<Vec<u16>>) {
        if self.selected_list() == Some(&list) {
            self.preview = Some((list, pictures));
        }
    }

    /// A change was written: the panel goes on from there. Returns what to tell.
    pub fn changed(&mut self, edit: &Edit) -> String {
        self.forget();
        match edit {
            Edit::Put { list, on, .. } => {
                if let Some(holds) = &mut self.holds {
                    holds.retain(|l| l != list);
                    if *on {
                        holds.push(list.clone());
                    }
                    self.check();
                }
                format!("{} {list}", if *on { "Added to" } else { "Taken out of" })
            }
            Edit::Create { name, game: Some(_) } => {
                self.close();
                format!("Added to {name}")
            }
            Edit::Create { name, .. } => {
                self.chosen = Filter::List(name.clone());
                self.show(Mode::Lists { found: None });
                format!("Made: {name}")
            }
            Edit::Search { name, .. } => format!("Saved: {name}"),
            Edit::Rename { from, to } => {
                if self.here == Filter::List(from.clone()) {
                    self.here = Filter::List(to.clone());
                }
                self.chosen = Filter::List(to.clone());
                self.show(Mode::Lists { found: None });
                "Renamed".to_string()
            }
            Edit::Delete { name } => {
                if self.here == Filter::List(name.clone()) {
                    self.here = Filter::All;
                }
                self.chosen = Filter::All;
                self.show(Mode::Lists { found: None });
                "List deleted".to_string()
            }
        }
    }

    /// The list the games behind the panel are of: a renamed or deleted one is another by now.
    pub fn here(&self) -> &Filter {
        &self.here
    }

    // ---- the tags ----

    fn selected_item(&self) -> Option<&What> {
        self.items.get(self.surface.selected())
    }

    fn selected_list(&self) -> Option<&Filter> {
        match self.selected_item()? {
            What::List(list) => Some(list),
            _ => None,
        }
    }

    fn build(&mut self) {
        let mut tags = Vec::new();
        self.items = Vec::new();
        let mut add = |items: &mut Vec<What>, what: What, name: &str, icon: Icon, count: Option<u32>, section: &'static str| {
            tags.push(Tag { name: name.to_string(), icon, count, section, checked: false });
            items.push(what);
        };
        let genres = self.has_genres();
        let items = &mut self.items;
        if let (Mode::Ideas { .. }, Some(over)) = (&self.mode, &self.overview) {
            for (i, idea) in IDEAS.iter().enumerate() {
                let typed = i + 1 == IDEAS.len();
                if typed || !over.lists.iter().any(|l| l.name.eq_ignore_ascii_case(idea)) {
                    add(items, What::Idea, idea, if typed { Icon::New } else { Icon::Heart }, None, "Name");
                }
            }
        } else if let Some(over) = &self.overview {
            let adding = matches!(self.mode, Mode::Add { .. });
            let found = match &self.mode {
                Mode::Lists { found } => found.as_deref(),
                _ => None,
            };
            let shown = |name: &str| found.is_none_or(|text| matches(name, text));
            if !adding && shown("All games") {
                add(items, What::List(Filter::All), "All games", Icon::All, Some(over.games), MINE);
            }
            for list in &over.lists {
                let favorites = list.name == FAVORITES;
                let search = list.kind == Kind::Search;
                // On a console: the lists that have games of it.
                let here = favorites || self.console.is_none() || list.count > 0;
                if if adding { !search } else { here && shown(&list.name) } {
                    let icon = if favorites { Icon::Star } else if search { Icon::Find } else { Icon::Heart };
                    add(items, What::List(Filter::List(list.name.clone())), &list.name, icon, Some(list.count), MINE);
                }
            }
            if adding || (self.console.is_none() && found.is_none()) {
                add(items, What::New, "New list", Icon::New, None, MINE);
            }
            if !adding {
                if genres {
                    for (i, (name, ..)) in GENRES.iter().enumerate() {
                        let genre = i as u8 + 1;
                        if over.genres[genre as usize] >= FEW && shown(name) {
                            add(items, What::List(Filter::Genre(genre)), name, Icon::Genre(genre), Some(over.genres[genre as usize]), GENRE);
                        }
                    }
                    if over.genres[0] >= FEW && shown("Other") {
                        add(items, What::List(Filter::Genre(0)), "Other", Icon::Other, Some(over.genres[0]), GENRE);
                    }
                }
                for folder in over.folders.iter().filter(|f| f.count >= FEW && shown(&f.name)) {
                    add(items, What::List(Filter::Folder(folder.name.clone())), &folder.name, Icon::Folder, Some(folder.count), FOLDER);
                }
            }
        }
        // A list that begins with the text that was looked for comes before one that has it later.
        let best = match &self.mode {
            Mode::Lists { found: Some(text) } => tags.iter().position(|t| begins(&t.name, text)).unwrap_or(0),
            _ => {
                let chosen = What::List(self.chosen.clone());
                self.items.iter().position(|w| *w == chosen).unwrap_or(0)
            }
        };
        let view = self.view();
        self.surface = Surface::new(tags, best, self.style, view.w, view.h);
        self.check();
    }

    /// The marks of the lists the game at hand is in.
    fn check(&mut self) {
        let Some(holds) = &self.holds else { return };
        for (tag, item) in self.surface.tags_mut().iter_mut().zip(&self.items) {
            tag.checked = matches!(item, What::List(Filter::List(name)) if holds.contains(name));
        }
    }

    fn has_genres(&self) -> bool {
        self.overview.as_ref().is_some_and(|o| o.genres[1..].iter().any(|&n| n > 0))
    }

    /// The text has changed: the lists that have it in their name, those that have it at the start
    /// of a word first, and the keys that lead on to one.
    fn look(&mut self) {
        (self.hits, self.next) = (Vec::new(), 0);
        if !matches!(self.mode, Mode::Find) {
            return;
        }
        let text = self.text.trim_start();
        let mut later = Vec::new();
        for (i, (tag, item)) in self.surface.tags().iter().zip(&self.items).enumerate() {
            let name = search_fold(&tag.name);
            if !matches!(item, What::List(_)) || !name.contains(text) {
                continue;
            }
            if begins(&tag.name, text) { &mut self.hits } else { &mut later }.push(i as u16);
            // Before anything is typed every letter of a name leads to it.
            let ends = name.match_indices(text).map(|(at, _)| at + text.len());
            for c in ends.filter_map(|end| name[end..].chars().next()) {
                if let Some(key) = (0..games_keys::DELETE).find(|&k| games_keys::character(k) == c) {
                    self.next |= 1 << key;
                }
            }
        }
        self.hits.append(&mut later);
        if text.is_empty() {
            self.next &= !(1 << games_keys::SPACE);
        }
    }

    /// The text is another: look again, and leave a key that leads nowhere.
    fn retype(&mut self) {
        self.look();
        self.key = games_keys::still(self.key, |k| self.key_on(k));
    }

    fn key_on(&self, key: usize) -> bool {
        match (key, &self.mode) {
            (games_keys::DELETE, _) => !self.text.is_empty(),
            _ if self.text.len() >= games_keys::TEXT => false,
            (games_keys::SPACE, Mode::Type { .. }) => !self.text.is_empty(),
            (_, Mode::Type { .. }) => true,
            _ => self.next & (1 << key) != 0,
        }
    }

    // ---- buttons ----

    /// Select on the lists: look for one by its name.
    pub fn select_key(&mut self) -> Did {
        match self.mode {
            Mode::Lists { .. } => {
                // All of the lists are looked through.
                self.show(Mode::Lists { found: None });
                self.text.clear();
                self.mode = Mode::Find;
                self.key = 0;
                self.retype();
            }
            Mode::Find => self.show(Mode::Lists { found: None }),
            _ => {}
        }
        Did::Stay
    }

    pub fn button(&mut self, key: Key, repeat: bool) -> Did {
        match &self.mode {
            Mode::Closed => Did::Close,
            Mode::Find | Mode::Type { .. } => self.typing(key, repeat),
            Mode::Change { list, delete } => {
                let (list, delete) = (list.clone(), *delete);
                match key {
                    Key::Up | Key::Down if !repeat => self.mode = Mode::Change { list, delete: !delete },
                    Key::B if !repeat => self.show(Mode::Lists { found: None }),
                    Key::A if !repeat && delete => self.mode = Mode::Sure { list },
                    Key::A if !repeat => {
                        self.text = search_fold(&list).chars().take(games_keys::TEXT).collect();
                        self.key = games_keys::DELETE;
                        self.mode = Mode::Type { what: For::Rename(list) };
                    }
                    _ => {}
                }
                Did::Stay
            }
            Mode::Sure { list } => {
                let list = list.clone();
                match key {
                    Key::A if !repeat => return Did::Edit(Edit::Delete { name: list }),
                    Key::B if !repeat => self.mode = Mode::Change { list, delete: true },
                    _ => {}
                }
                Did::Stay
            }
            Mode::Lists { .. } | Mode::Add { .. } | Mode::Ideas { .. } => self.on_tags(key, repeat),
        }
    }

    fn on_tags(&mut self, key: Key, repeat: bool) -> Did {
        let go = match key {
            Key::Up => Some(Move::Up),
            Key::Down => Some(Move::Down),
            Key::Left => Some(Move::Left),
            Key::Right => Some(Move::Right),
            Key::L => Some(Move::Section(false)),
            Key::R => Some(Move::Section(true)),
            _ => None,
        };
        if let Some(go) = go {
            // Held, it stops at the end.
            if self.surface.go(go) || (!repeat && self.surface.wrap(go)) {
                if let Some(list) = self.selected_list().cloned() {
                    self.chosen = list;
                }
            }
            return Did::Stay;
        }
        if repeat {
            return Did::Stay;
        }
        let item = self.selected_item().cloned();
        match (&self.mode, key) {
            (Mode::Lists { found: Some(_) }, Key::B) => {
                // Back to the letters, with the text as it was.
                self.show(Mode::Lists { found: None });
                self.mode = Mode::Find;
                self.retype();
            }
            (Mode::Lists { .. }, Key::B | Key::Y) => return Did::Close,
            (Mode::Lists { .. }, Key::A) => match item {
                Some(What::List(list)) => return Did::Show(list),
                Some(What::New) => self.show(Mode::Ideas { game: None }),
                _ => {}
            },
            (Mode::Lists { .. }, Key::X) => {
                if let Some(What::List(Filter::List(name))) = item {
                    if name != FAVORITES {
                        self.mode = Mode::Change { list: name, delete: false };
                    }
                }
            }
            (Mode::Add { .. }, Key::B | Key::X) => return Did::Close,
            (&Mode::Add { game, .. }, Key::A) => match (item, &self.holds) {
                (Some(What::New), _) => self.show(Mode::Ideas { game: Some(game) }),
                (Some(What::List(Filter::List(list))), Some(holds)) => {
                    let on = !holds.contains(&list);
                    return Did::Edit(Edit::Put { list, game, on });
                }
                _ => {}
            },
            (Mode::Ideas { game }, Key::B) => {
                // The lists again, or the list of games when a game was to be put in the new one.
                if game.is_some() {
                    return Did::Close;
                }
                self.show(Mode::Lists { found: None });
            }
            (&Mode::Ideas { game }, Key::A) => {
                let Some(tag) = self.surface.current() else { return Did::Stay };
                if Some(tag.name.as_str()) != IDEAS.last().copied() {
                    return Did::Edit(Edit::Create { name: tag.name.clone(), game });
                }
                self.text.clear();
                self.key = 0;
                self.mode = Mode::Type { what: For::New(game) };
            }
            _ => {}
        }
        Did::Stay
    }

    fn typing(&mut self, key: Key, repeat: bool) -> Did {
        let (dx, dy) = match key {
            Key::Up => (0, -1),
            Key::Down => (0, 1),
            Key::Left => (-1, 0),
            Key::Right => (1, 0),
            _ => (0, 0),
        };
        if (dx, dy) != (0, 0) {
            match games_keys::next(self.key, dx, dy, |k| self.key_on(k)) {
                Some(key) => self.key = key,
                None if dx > 0 && matches!(self.mode, Mode::Find) => self.show_found(),
                None => {}
            }
            return Did::Stay;
        }
        match key {
            Key::A if !repeat && self.key == games_keys::DELETE => drop(self.text.pop()),
            Key::A if !repeat && self.key_on(self.key) => {
                self.text.push(games_keys::character(self.key));
                // The last letter there was to type.
                self.look();
                if matches!(self.mode, Mode::Find) && self.next == 0 {
                    self.show_found();
                    return Did::Stay;
                }
            }
            Key::B if !self.text.is_empty() => drop(self.text.pop()),
            Key::B if !repeat => {
                match &self.mode {
                    Mode::Type { what: For::New(game) } => {
                        let game = *game;
                        self.show(Mode::Ideas { game });
                    }
                    _ => self.show(Mode::Lists { found: None }),
                }
                return Did::Stay;
            }
            Key::Y if !repeat => match &self.mode {
                Mode::Type { what } => {
                    let name = list_name(&self.text);
                    if name.is_empty() {
                        return Did::Stay;
                    }
                    return Did::Edit(match what {
                        For::New(game) => Edit::Create { name, game: *game },
                        For::Rename(from) => Edit::Rename { from: from.clone(), to: name },
                    });
                }
                _ => {
                    self.show_found();
                    return Did::Stay;
                }
            },
            _ => {}
        }
        self.retype();
        Did::Stay
    }

    /// The lists that were found, as tags.
    fn show_found(&mut self) {
        if !self.text.is_empty() && !self.hits.is_empty() {
            let found = Some(self.text.clone());
            self.show(Mode::Lists { found });
            if let Some(list) = self.selected_list().cloned() {
                self.chosen = list;
            }
        }
    }

    // ---- drawing ----

    fn area(&self) -> Rect {
        widgets::area(self.screen)
    }

    /// The window of the tags: from the status bar to what is said of the selected one.
    fn view(&self) -> Rect {
        let area = self.area();
        let strip = if self.pictures() { STRIP } else { LINE };
        let top = STATUS + GAP;
        Rect::new(area.x, top, area.w, area.bottom() - PILL - GAP - strip - GAP - top)
    }

    fn pictures(&self) -> bool {
        self.style == Style::Covers && matches!(self.mode, Mode::Lists { .. } | Mode::Find)
    }

    fn strip(&self) -> Rect {
        let (area, view) = (self.area(), self.view());
        Rect::new(area.x, view.bottom() + GAP, area.w, area.bottom() - PILL - GAP - view.bottom() - GAP)
    }

    fn keys_box(&self) -> Rect {
        let area = self.area();
        Rect::new(area.x, area.y + LINE + 3, games_keys::W, games_keys::H)
    }

    pub fn paint<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>) {
        match &self.mode {
            Mode::Closed => {}
            Mode::Lists { .. } | Mode::Add { .. } | Mode::Ideas { .. } => self.paint_tags(span, c),
            Mode::Find | Mode::Type { .. } => self.paint_typing(span, c),
            Mode::Change { delete, .. } => {
                let area = self.area();
                for (i, name) in ["Rename", "Delete list"].iter().enumerate() {
                    let on = *delete == (i == 1);
                    let rect = Rect::new(area.x + (area.w - 160) / 2, area.y + 24 + i as i32 * 26, 160, 22);
                    if widgets::style_button(span, c, rect, rect.y + 3, name, on) {
                        continue;
                    }
                    span.pill(rect, 8, if on { c.logo_face } else { c.surface });
                    span.text_middle(if on { &FONT12B } else { &FONT12 }, rect.x, rect.w, rect.y + 3, name, if on { c.fg_accent } else { c.fg_surface }, rect);
                }
                widgets::pill_hints(span, c, self.screen, &[], &[("B", "Back"), ("A", "Choose")]);
            }
            Mode::Sure { list } => {
                let area = self.area();
                let rect = Rect::new(area.x + (area.w - 184) / 2, area.y + 26, 184, 3 * LINE + 16);
                if c.look.style().is_some() {
                    widgets::overlay(span, c, rect);
                } else {
                    span.pill(rect, 10, c.logo_face);
                    span.pill(rect.inset(2), 8, c.surface);
                }
                let mut first = StackStr::<48>::new();
                let _ = write!(first, "Delete \"{list}\"?");
                for (i, text) in [first.as_str(), "Only the list goes away.", "The games stay on the card."].iter().enumerate() {
                    let (font, fg) = if i == 0 { (&FONT12B, c.fg_surface) } else { (&FONT12, c.text_secondary) };
                    span.text_middle(font, rect.x, rect.w, rect.y + 8 + i as i32 * LINE, text, fg, rect.inset(4));
                }
                widgets::pill_hints(span, c, self.screen, &[], &[("B", "Keep"), ("A", "Delete")]);
            }
        }
    }

    fn paint_tags<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>) {
        let area = self.area();
        if self.overview.is_none() {
            widgets::panel(span, c, Rect::new(area.x, area.y + 44, area.w, LINE + 8));
            span.text_middle(&FONT12, area.x, area.w, area.y + 48, "Loading...", c.text_secondary, area);
            return;
        }
        let lists = matches!(self.mode, Mode::Lists { .. });
        let here = if lists { self.items.iter().position(|w| matches!(w, What::List(list) if list == &self.here)) } else { None };
        self.surface.paint(span, c, self.view(), here);
        let (item, tag) = (self.selected_item(), self.surface.current());
        let strip = self.strip();
        if !self.pictures() {
            widgets::panel(span, c, strip);
        }
        let mut about = StackStr::<64>::new();
        match (&self.mode, tag) {
            (Mode::Add { title, .. }, _) => drop(write!(about, "{}", FONT12.fit(title, strip.w - 8).0)),
            (Mode::Ideas { .. }, _) => drop(about.write_str("Pick a name or type one")),
            // An index made before there were genres. Said where one looks first.
            (_, Some(tag)) if matches!(tag.icon, Icon::All | Icon::Star) && !self.has_genres() => {
                drop(about.write_str("Genres: scan the card in Tools"));
            }
            (_, Some(Tag { count: None, .. })) => drop(about.write_str("Make a list of your own")),
            (_, Some(Tag { count: Some(0), .. })) => drop(about.write_str("Empty: X on a game adds it")),
            (_, Some(Tag { count: Some(n), .. })) => drop(write!(about, "{n} game{}", if *n == 1 { "" } else { "s" })),
            (_, None) => {}
        }
        if self.pictures() {
            if c.look.style().is_some() {
                widgets::panel(span, c, strip);
            } else {
                span.pill(strip, 6, c.surface);
            }
            // No room is kept for more pictures than there are games.
            let places = tag.and_then(|t| t.count).unwrap_or(0).min(PREVIEWS as u32) as i32;
            let (left, pictures) = (strip.x + 4, places * (PREVIEW as i32 + 1));
            let line = span.y - strip.y - 2;
            if let (Some((of, px)), 0..) = (&self.preview, line) {
                if self.selected_list() == Some(of) && line < PREVIEW as i32 {
                    for (i, px) in px.iter().enumerate().filter(|(_, px)| px.len() == PREVIEW * PREVIEW) {
                        let row = &px[line as usize * PREVIEW..][..PREVIEW];
                        for (x, &pixel) in row.iter().enumerate() {
                            let at = left + i as i32 * (PREVIEW as i32 + 1) + x as i32 - span.x;
                            if let (Some([r, g, b]), true) = (super::games_index::rgb(pixel), at >= 0 && (at as usize) < span.px.len()) {
                                span.px[at as usize] = P::from_rgb(r, g, b);
                            }
                        }
                    }
                }
            }
            let x = left + pictures + 4;
            let room = strip.right() - 4 - x;
            if let Some(tag) = tag {
                span.text_fit(&FONT12B, x, room, strip.y + 1, &tag.name, c.fg_surface, strip);
            }
            // The number, on two short lines when it is a sentence.
            let (first, rest) = FONT10.wrap(about.as_str(), room);
            span.text(&FONT10, x, strip.y + 14, first, c.text_secondary, strip);
            span.text_fit(&FONT10, x, room, strip.y + 24, rest, c.text_secondary, strip);
        } else {
            span.text_middle(&FONT12, strip.x, strip.w, strip.y, about.as_str(), c.text_secondary, strip);
        }
        let own = matches!(item, Some(What::List(Filter::List(name))) if name != FAVORITES);
        let new = matches!(item, Some(What::New));
        match &self.mode {
            Mode::Add { .. } => {
                let a = if new { "Make" } else if tag.is_some_and(|t| t.checked) { "Take out" } else { "Add" };
                widgets::pill_hints(span, c, self.screen, &[], &[("B", "Done"), ("A", a)]);
            }
            Mode::Ideas { .. } => widgets::pill_hints(span, c, self.screen, &[], &[("B", "Back"), ("A", "Choose")]),
            Mode::Lists { found } => {
                let (find, edit, a) = (("SEL", "Find"), ("X", "Edit"), ("A", if new { "Make" } else { "Show" }));
                let back = ("B", if found.is_some() { "Letters" } else { "Back" });
                match (found.is_none(), own) {
                    (true, true) => widgets::pill_hints(span, c, self.screen, &[], &[find, edit, back, a]),
                    (true, false) => widgets::pill_hints(span, c, self.screen, &[], &[find, back, a]),
                    (false, true) => widgets::pill_hints(span, c, self.screen, &[], &[edit, back, a]),
                    (false, false) => widgets::pill_hints(span, c, self.screen, &[], &[back, a]),
                }
            }
            _ => {}
        }
    }

    fn paint_typing<P: Pixel>(&self, span: &mut Span<P>, c: &Colors<P>) {
        let (area, keys) = (self.area(), self.keys_box());
        let mut note = StackStr::<16>::new();
        let x = keys.right() + 6;
        let right = Rect::new(x, keys.y, area.right() - x, area.bottom() - PILL - GAP - keys.y);
        widgets::panel(span, c, right);
        let inset = if c.look.backdrop() { 4 } else { 0 };
        let content = Rect::new(right.x + inset, right.y, right.w - 2 * inset, right.h);
        let delete = if self.text.is_empty() { "Back" } else { "Delete" };
        let field = Rect::new(area.x, area.y, area.w, LINE);
        match &self.mode {
            Mode::Find => {
                if field.has_line(span.y) {
                    let n = self.hits.len();
                    let _ = write!(note, "{n} list{}", if n == 1 { "" } else { "s" });
                }
                let at = (span.y - right.y).div_euclid(LINE);
                if right.has_line(span.y) && (at + 1) * LINE <= right.h {
                    if let Some(tag) = self.hits.get(at as usize).and_then(|&i| self.surface.tags().get(i as usize)) {
                        let top = right.y + at * LINE;
                        tag.icon.paint(span, content.x, top + 3, right);
                        span.text_fit(&FONT12, content.x + 13, content.w - 13 - 26, top, &tag.name, c.fg, right);
                        let mut count = StackStr::<12>::new();
                        let _ = write!(count, "{}", tag.count.unwrap_or(0));
                        span.text_right(&FONT10, content.right() - 26, 24, top + 2, count.as_str(), c.text_dim, right);
                    }
                }
                widgets::pill_hints(span, c, self.screen, &[], &[("B", delete), ("Y", "Show"), ("A", "Letter")]);
            }
            _ => {
                let _ = write!(note, "{} / {}", self.text.len(), games_keys::TEXT);
                for (i, text) in ["The list is saved on", "the card as a text", "file with this name:"].iter().enumerate() {
                    span.text_fit(&FONT12, content.x, content.w, right.y + 4 + i as i32 * LINE, text, c.text_secondary, right);
                }
                let mut name = StackStr::<32>::new();
                let _ = write!(name, "{}.txt", list_name(&self.text));
                if !self.text.is_empty() {
                    span.text_fit(&FONT12B, content.x, content.w, right.y + 4 + 4 * LINE, name.as_str(), c.fg, right);
                }
                widgets::pill_hints(span, c, self.screen, &[], &[("B", delete), ("Y", "Save"), ("A", "Letter")]);
            }
        }
        games_keys::paint_field(span, c, field, &self.text, note.as_str());
        games_keys::paint(span, c, keys, Some(self.key), |key| self.key_on(key));
    }
}

/// The name has the text at the start of a word.
fn begins(name: &str, text: &str) -> bool {
    let name = search_fold(name);
    let text = text.trim_start();
    name.starts_with(text) || name.match_indices(text).any(|(at, _)| at > 0 && name.as_bytes()[at - 1] == b' ')
}

fn matches(name: &str, text: &str) -> bool {
    search_fold(name).contains(text.trim_start())
}

/// What was typed, as the name of a list: "TO FINISH" is "To finish".
pub fn list_name(text: &str) -> String {
    let text = text.trim();
    let mut name = text.to_ascii_lowercase();
    if let Some(first) = name.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    name
}

/// How a list is called.
pub fn name_of(list: &Filter) -> &str {
    match list {
        Filter::All => "All games",
        Filter::Genre(genre) => GENRES.get((*genre as usize).wrapping_sub(1)).map_or("Other", |(name, ..)| name),
        Filter::Folder(name) | Filter::Search(name) | Filter::List(name) => name,
    }
}

#[cfg(test)]
mod tests {
    use super::super::games_lists::{Folder, List};
    use super::*;

    #[test]
    fn a_genre_or_a_folder_needs_three_games_and_a_list_of_the_user_none() {
        let mut genres = [0; 17];
        (genres[0], genres[1], genres[7], genres[16]) = (2, 3, 2, 3);
        let folder = |name: &str, count| Folder { name: name.into(), count };
        let mut over = Overview {
            games: 9,
            genres,
            folders: vec![folder("Top 20", 3), folder("Hidden Gems", 2)],
            lists: vec![List::new(FAVORITES, 0), List::new("Kids", 1)],
        };
        let shown = |over: &Overview| {
            let mut panels = Panels::new();
            panels.open_lists(Rect::new(0, 0, 240, 160), Some("Retro-Bub.Dreamcast".into()), Filter::All);
            panels.set_overview(over.clone());
            panels.items.iter().filter_map(|item| match item {
                What::List(list) => Some(name_of(&list).to_string()),
                _ => None,
            }).collect::<Vec<_>>()
        };
        assert_eq!(shown(&over), ["All games", FAVORITES, "Kids", "Platformer", "Arcade Classics", "Top 20"]);
        (over.genres[0], over.genres[7], over.folders[1].count) = (3, 3, 3);
        assert_eq!(shown(&over),
            ["All games", FAVORITES, "Kids", "Platformer", "Racing", "Arcade Classics", "Other", "Top 20", "Hidden Gems"]);
    }
}
