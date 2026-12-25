//! App state, Google sync, the writer thread, undo/redo and the top-level screens.

use crate::api::{self, Api, Theme};
use crate::auth::{self, Grant};
use crate::config::{self, ClientCreds, Settings, ThemePref};
use crate::model::*;
use crate::ops::{self, FmtChange, Local, Op};
use crate::theme::{self, Pal, bold, font, icon};
use egui::{
    self, Align, Button, Color32, CornerRadius, Frame, Id, Key, Layout, Margin, RichText, Stroke, pos2, vec2,
};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

pub enum AuthState {
    NoClient,
    SignedOut,
    SigningIn(Arc<AtomicBool>),
    Ready,
}

/// A spreadsheet that finished opening, with the first tab's cells when they came along.
pub struct Opened {
    book: Book,
    theme: Theme,
    sheet: i64,
    grid: Option<Result<(Sheet, Grid), String>>,
}

/// Something a dialog or menu wants done to the app once it has finished drawing.
pub type Action = Option<Box<dyn FnOnce(&mut App)>>;

pub enum Msg {
    SignedIn(Result<Grant, String>),
    Files(u64, Result<Vec<FileInfo>, String>),
    Opened(String, Result<Opened, String>),
    Meta(String, Result<(Book, Theme), String>),
    Grid { book: String, sheet: i64, generation: u64, result: Result<(Sheet, Grid), String> },
    Wrote { book: String, result: Result<(), String>, reload_meta: bool },
    Created(Result<String, String>),
    /// Drive file operation finished: (message, refresh list)
    FileDone(Result<String, String>, Option<FileUndo>),
    Replaced(Result<String, String>),
    Script(crate::extensions::ScriptMsg),
    /// a message for the user (or an error)
    Notice(Result<String, String>),
    Panicked,
    /// a newer release is out: (version, release page)
    Update(String, String),
}

/// Undo for a Drive operation on the home screen.
#[derive(Clone)]
pub enum FileUndo {
    Untrash(String),
}

/// One batch of edits for the writer thread.
pub struct Job {
    api: Arc<Api>,
    book: String,
    titles: Vec<(i64, String)>,
    ops: Vec<Op>,
    reload_meta: bool,
}

/// An undoable step: what to run to undo it and to redo it.
#[derive(Clone)]
pub struct Step {
    pub undo: Vec<Op>,
    pub redo: Vec<Op>,
    pub sheet: i64,
    pub sel: Range,
    pub reload_meta: bool,
}

#[derive(Clone)]
pub struct Clip {
    pub sheet: i64,
    pub range: Range,
    pub cut: bool,
    pub text: String,
}

#[derive(Default)]
pub struct Find {
    pub query: String,
    pub matches: Vec<(usize, usize)>,
    pub idx: usize,
    pub focus: bool,
    pub match_case: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EditFocus {
    Cell,
    Bar,
}

pub struct Edit {
    pub sheet: i64,
    pub r: usize,
    pub c: usize,
    pub text: String,
    pub orig: String,
    /// Started by typing: arrow keys commit and move (like Google's "enter mode").
    pub quick: bool,
    pub focus: EditFocus,
    pub focus_req: bool,
    pub had_focus: bool,
    /// Byte range of the cell reference last inserted by clicking (formula editing).
    pub ref_span: Option<(usize, usize)>,
    pub ref_anchor: Option<(usize, usize)>,
    /// frames to keep re-focusing the editor after clicking a cell reference
    pub hold: u8,
    /// highlighted formula suggestion
    pub ac_sel: usize,
    /// suggestions were dismissed (Esc) for this text
    pub ac_off: Option<String>,
    /// AutoComplete from the column: text length last frame, whether the last change typed
    /// more (not deleted), and the text it was dismissed for (Esc)
    pub vs_len: usize,
    pub vs_grew: bool,
    pub vs_off: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Drag {
    Select,
    Rows(usize),
    Cols(usize),
    ColResize { c: usize, start_w: f32, start_x: f32 },
    RowResize { r: usize, start_h: f32, start_y: f32 },
    /// `from` = where it was pressed: it only fills once the mouse has really moved
    Fill { src: Range, from: egui::Pos2 },
    /// dragging a selection by its edge; `grab` = the cell of it that was grabbed
    Move { src: Range, grab: (usize, usize), from: egui::Pos2 },
    /// dragging selected row (true) or column headers [a, b), pressed on header `at`
    MoveDims { rows: bool, a: usize, b: usize, at: usize, from: egui::Pos2 },
    Ref,
    /// dragging the freeze bar of rows (true) or columns; `to` = how many would be frozen
    Freeze { rows: bool, to: usize },
    VScroll { start: f32, start_scroll: f32 },
    HScroll { start: f32, start_scroll: f32 },
}

pub struct Doc {
    pub book: Book,
    pub theme: Theme,
    pub sheet: i64,
    /// active cell (where the selection started)
    pub anchor: (usize, usize),
    /// moving end of the selection
    pub head: (usize, usize),
    /// Ranges picked before the current one with Ctrl+click. They belong to the selection that
    /// starts at `extra_at` (tab, anchor), so moving anywhere else drops them: use `ranges()`.
    extra: Vec<Range>,
    extra_at: (i64, (usize, usize)),
    /// Typing across with Tab: the column it started in and the cell Tab last went to.
    pub tab_run: Option<(usize, (usize, usize))>,
    /// Paint format is on: where the look comes from (tab, range).
    pub paint: Option<(i64, Range)>,
    pub scroll: egui::Vec2,
    pub edit: Option<Edit>,
    pub undo: Vec<Step>,
    pub redo: Vec<Step>,
    pub clip: Option<Clip>,
    pub find: Option<Find>,
    /// bumped on every local edit; a reload started before the latest edit is ignored
    pub edit_gen: u64,
    pub fetched_gen: HashMap<i64, u64>,
    pub loading: HashSet<i64>,
    pub last_fetch: Instant,
    pub writes: usize,
    pub saved_at: Option<Instant>,
    pub drag: Option<Drag>,
    pub fill_to: Option<Range>,
    /// where cells dragged by their edge would land
    pub move_to: Option<Range>,
    /// highlighted item of the open dropdown list (arrow keys)
    pub list_sel: Option<usize>,
    /// where dragged rows / columns would go (insert before this index)
    pub move_line: Option<usize>,
    pub name_box: Option<String>,
    pub scroll_to_sel: bool,
    /// (tab, rows?, index) sized by hand in this session: auto fit doesn't stretch them
    pub fixed: HashSet<(i64, bool, usize)>,
    pub col_x: Vec<f32>,
    pub row_y: Vec<f32>,
    pub cell_edit_id: Option<Id>,
    pub bar_edit_id: Option<Id>,
    /// right-clicked target for the context menu
    pub menu_at: Option<MenuAt>,
    pub list_open: Option<(usize, usize)>,
    /// the filter menu of one column
    pub filter_menu: Option<crate::filter::FilterMenu>,
    pub meta_reload_at: Option<Instant>,
    /// the spreadsheet's Apps Script project
    pub script: crate::extensions::ScriptState,
    /// a function waiting for queued edits to be saved before it runs
    pub pending_run: Option<String>,
    /// function running in Apps Script, and since when
    pub running: Option<(String, Instant)>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum MenuAt {
    Cell,
    Col(usize),
    Row(usize),
}

impl Doc {
    pub fn new_pub(book: Book, theme: Theme, sheet: Option<i64>) -> Self {
        Self::new(book, theme, sheet)
    }
    /// The wanted tab if it's visible, else the first visible one.
    fn pick_sheet(book: &Book, want: Option<i64>) -> i64 {
        want.filter(|id| book.sheet(*id).is_some_and(|s| !s.hidden))
            .or_else(|| book.sheets.iter().find(|s| !s.hidden).map(|s| s.id))
            .or_else(|| book.sheets.first().map(|s| s.id))
            .unwrap_or(0)
    }
    fn new(book: Book, theme: Theme, sheet: Option<i64>) -> Self {
        let sheet = Self::pick_sheet(&book, sheet);
        Self {
            book,
            theme,
            sheet,
            anchor: (0, 0),
            head: (0, 0),
            extra: vec![],
            extra_at: (0, (0, 0)),
            tab_run: None,
            paint: None,
            scroll: egui::Vec2::ZERO,
            edit: None,
            undo: vec![],
            redo: vec![],
            clip: None,
            find: None,
            edit_gen: 0,
            fetched_gen: HashMap::new(),
            loading: HashSet::new(),
            last_fetch: Instant::now(),
            writes: 0,
            saved_at: None,
            drag: None,
            fill_to: None,
            move_to: None,
            list_sel: None,
            move_line: None,
            name_box: None,
            scroll_to_sel: false,
            fixed: HashSet::new(),
            col_x: vec![],
            row_y: vec![],
            cell_edit_id: None,
            bar_edit_id: None,
            menu_at: None,
            list_open: None,
            filter_menu: None,
            meta_reload_at: None,
            script: Default::default(),
            pending_run: None,
            running: None,
        }
    }

    pub fn cur(&self) -> Option<&Sheet> {
        self.book.sheet(self.sheet)
    }
    pub fn grid(&self) -> Option<&Grid> {
        self.cur().and_then(|s| s.grid.as_ref())
    }
    pub fn titles(&self) -> Vec<(i64, String)> {
        self.book.sheets.iter().map(|s| (s.id, s.title.clone())).collect()
    }

    /// The selected range, grown to cover any merged cells it touches.
    pub fn sel(&self) -> Range {
        let r = Range::span(self.anchor, self.head);
        self.expand(r)
    }
    pub fn expand(&self, mut r: Range) -> Range {
        let Some(g) = self.grid() else { return r };
        // whole rows / columns stay as they are, as in Google (column D with A1:D1 merged is
        // still just column D)
        let (rows, cols) = self.dims();
        if (r.r0 == 0 && r.r1 >= rows) || (r.c0 == 0 && r.c1 >= cols) {
            return r;
        }
        loop {
            let mut grown = r;
            for m in &g.merges {
                if m.intersects(&grown) {
                    grown = grown.union(m);
                }
            }
            if grown == r {
                return r;
            }
            r = grown;
        }
    }
    /// Selection limited to the area holding data (for whole-column / whole-sheet selections).
    pub fn sel_used(&self) -> Range {
        self.used_part(self.sel())
    }
    pub fn used_part(&self, s: Range) -> Range {
        let (rows, cols) = self.grid().map(|g| g.used()).unwrap_or((0, 0));
        Range { r0: s.r0, c0: s.c0, r1: s.r1.min(rows.max(s.r0 + 1)), c1: s.c1.min(cols.max(s.c0 + 1)) }
    }
    pub fn select(&mut self, r: usize, c: usize) {
        self.anchor = (r, c);
        self.head = (r, c);
        self.extra.clear();
        self.scroll_to_sel = true;
    }

    // --- several ranges at once (Ctrl+click)

    /// The other selected ranges, without the current one.
    pub fn others(&self) -> &[Range] {
        if self.extra_at == (self.sheet, self.anchor) { &self.extra } else { &[] }
    }
    /// Every selected range; the current one is last.
    pub fn ranges(&self) -> Vec<Range> {
        let mut v = self.others().to_vec();
        v.push(self.sel());
        v
    }
    pub fn multi(&self) -> bool {
        !self.others().is_empty()
    }
    /// Back to just the current range.
    pub fn one_range(&mut self) {
        self.extra.clear();
    }
    /// Keeps what's selected and starts another range from `anchor` to `head`.
    pub fn add_range(&mut self, anchor: (usize, usize), head: (usize, usize)) {
        self.extra = self.ranges();
        self.anchor = anchor;
        self.head = head;
        self.extra_at = (self.sheet, anchor);
    }
    /// Ctrl+click on a range that's already selected takes it out again (the last one stays).
    pub fn drop_range(&mut self, r: Range) -> bool {
        let mut all = self.ranges();
        let Some(i) = all.iter().position(|x| *x == r) else { return false };
        if all.len() > 1 {
            all.remove(i);
            let last = all.remove(all.len() - 1);
            self.anchor = (last.r0, last.c0);
            self.head = (last.r1 - 1, last.c1 - 1);
            self.extra = all;
            self.extra_at = (self.sheet, self.anchor);
        }
        true
    }
    pub fn dims(&self) -> (usize, usize) {
        self.cur().map(|s| (s.rows.max(1), s.cols.max(1))).unwrap_or((1000, 26))
    }
}

pub struct Home {
    pub files: Vec<FileInfo>,
    pub query: String,
    pub searched: String,
    pub loading: bool,
    pub generation: u64,
    pub link: String,
    pub loaded_once: bool,
    /// The file picked with the arrow keys (its place in the list), and whether to scroll to it.
    pub picked: Option<usize>,
    pub show_picked: bool,
    pub search_id: Option<Id>,
}

pub enum Modal {
    RenameBook(String),
    RenameSheet(i64, String),
    DeleteSheet(i64),
    Note { r: usize, c: usize, text: String },
    Link { text: String, url: String },
    Replace { find: String, replace: String, match_case: bool, whole: bool, formulas: bool },
    RenameFile(String, String),
    TrashFile(String, String),
    Settings,
    Help,
    Script(crate::extensions::ScriptModal),
    Dropdown { items: String, range: String, use_range: bool },
    /// closing while offline with edits not saved yet
    Unsaved,
    /// Resize rows / columns: pixels typed
    Resize { rows: bool, px: String },
    /// Format → Number → Custom number format
    NumberFormat(String),
    /// Format → Conditional formatting (the rule being written, and why it can't be added yet)
    Cf(crate::cf::CfEdit, Option<String>),
    /// Help → Search the menus (Alt+/): what's typed, the highlighted result
    Commands(String, usize),
}

pub struct Toast {
    pub msg: String,
    pub at: Instant,
    pub undo: Option<FileUndo>,
}

pub struct App {
    pub ctx: egui::Context,
    /// measured cell sizes for auto fit, by content
    pub measure_cache: HashMap<u64, egui::Vec2>,
    /// the borders menu's line color and style (Google's updateBorders style)
    pub border_color: Color32,
    pub border_style: &'static str,
    /// When and where the grid was last pressed, to spot the second press of a double click.
    pub last_press: Option<(f64, egui::Pos2)>,
    /// A press on the cell that was already selected: releasing it there opens the editor.
    pub reclick: Option<(usize, usize)>,
    /// Holding the mouse on a scrollbar's track: when it pages next, and whether it has yet.
    pub paging: (f64, bool),
    /// Paste was picked from a menu, and the clipboard's text is on its way (true = values only).
    pub paste_req: Option<bool>,
    /// Widths of the toolbar's groups, to know which ones fit.
    pub tool_w: [f32; crate::chrome::GROUPS],
    /// The window's title, as last set.
    title: String,
    pub tx: mpsc::Sender<Msg>,
    rx: mpsc::Receiver<Msg>,
    writer: mpsc::Sender<Job>,
    pub client: Option<ClientCreds>,
    pub api: Option<Arc<Api>>,
    pub auth: AuthState,
    pub demo: bool,
    pub settings: Settings,
    pub home: Home,
    pub doc: Option<Doc>,
    pub opening: Option<String>,
    pub modal: Option<Modal>,
    pub toast: Option<Toast>,
    pub busy: usize,
    pub pal: Pal,
    pub api_notice: Option<String>,
    pub focused: bool,
    /// a sign-in asking for more permissions is open in the browser
    pub regrant: Option<Arc<AtomicBool>>,
    pub after_grant: Option<crate::extensions::AfterGrant>,
    /// tab to show when the spreadsheet being opened arrives
    pub open_sheet: Option<i64>,
    /// spreadsheet from the command line, opened once signed in
    pub pending_open: Option<(String, Option<i64>)>,
    pub sync: Arc<Sync>,
    /// the user chose to close with edits that haven't reached Google
    pub quit: bool,
    /// a newer release (version, page), until dismissed
    pub update: Option<(String, String)>,
}

/// Saving state shared with the writer thread.
#[derive(Default)]
pub struct Sync {
    /// jobs sent to the writer that haven't finished
    pub queued: AtomicUsize,
    /// Google can't be reached; queued edits are waiting to be retried
    pub offline: AtomicBool,
}

pub fn writer_thread(tx: mpsc::Sender<Msg>, ctx: egui::Context, sync: Arc<Sync>) -> mpsc::Sender<Job> {
    let (jtx, jrx) = mpsc::channel::<Job>();
    std::thread::spawn(move || {
        while let Ok(job) = jrx.recv() {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut i = 0;
                let mut wait = 2;
                while i < job.ops.len() {
                    let op = &job.ops[i];
                    match op.send(&job.api, &job.book, &job.titles) {
                        Ok(()) => {
                            i += 1;
                            wait = 2;
                            if sync.offline.swap(false, Ordering::Relaxed) {
                                ctx.request_repaint();
                            }
                        }
                        Err(e) => {
                            // connection trouble: keep the edit and try again, unless repeating
                            // it could apply it twice (inserting rows, adding a tab…)
                            let retry = match auth::last_fail() {
                                auth::NetFail::NotSent => true,
                                auth::NetFail::MaybeSent => op.idempotent(),
                                auth::NetFail::None => false,
                            };
                            if !retry {
                                return Err(e);
                            }
                            sync.offline.store(true, Ordering::Relaxed);
                            ctx.request_repaint();
                            std::thread::sleep(Duration::from_secs(wait));
                            wait = (wait * 2).min(30);
                        }
                    }
                }
                Ok(())
            }))
            .unwrap_or_else(|_| Err("Something went wrong saving that change.".into()));
            sync.queued.fetch_sub(1, Ordering::Relaxed);
            let _ = tx.send(Msg::Wrote { book: job.book, result: r, reload_meta: job.reload_meta });
            ctx.request_repaint();
        }
    });
    jtx
}

/// The double-click speed set in Windows' mouse settings, in seconds.
fn double_click_secs() -> f64 {
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn GetDoubleClickTime() -> u32;
        }
        // SAFETY: takes no arguments and only reads a system setting
        let ms = unsafe { GetDoubleClickTime() };
        if (100..=5000).contains(&ms) {
            return ms as f64 / 1000.0;
        }
    }
    0.5
}

impl App {
    pub fn new(ctx: &egui::Context) -> Self {
        let ctx = ctx.clone();
        theme::setup_fonts(&ctx);
        theme::setup_style(&ctx);
        // double clicks as slow as Windows allows (egui's own limit is 0.3 s; Windows' default is 0.5 s)
        ctx.options_mut(|o| o.input_options.max_double_click_delay = double_click_secs());
        let settings = Settings::load();
        apply_theme(&ctx, settings.theme);
        let (tx, rx) = mpsc::channel();
        let sync = Arc::new(Sync::default());
        let writer = writer_thread(tx.clone(), ctx.clone(), sync.clone());
        let demo = std::env::args().any(|a| a == "--demo");
        let client = config::load_client();
        let mut app = Self {
            measure_cache: HashMap::new(),
            border_color: Color32::BLACK,
            border_style: "SOLID",
            last_press: None,
            reclick: None,
            paging: (0.0, false),
            paste_req: None,
            tool_w: crate::chrome::GROUP_W,
            title: String::new(),
            ctx: ctx.clone(),
            tx,
            rx,
            writer,
            sync,
            quit: false,
            client: client.clone(),
            api: None,
            auth: AuthState::NoClient,
            demo,
            settings,
            home: Home {
                files: vec![],
                query: String::new(),
                searched: String::new(),
                loading: false,
                generation: 0,
                link: String::new(),
                loaded_once: false,
                picked: None,
                show_picked: false,
                search_id: None,
            },
            doc: None,
            opening: None,
            modal: None,
            toast: None,
            busy: 0,
            pal: theme::pal(false),
            api_notice: None,
            focused: true,
            regrant: None,
            after_grant: None,
            open_sheet: None,
            pending_open: None,
            update: None,
        };
        if demo {
            crate::demo::fill(&mut app);
            // UI tests: show the new-version note without asking GitHub
            if std::env::var_os("UI_TEST_UPDATE").is_some() {
                app.update = Some(("v9.9.9".into(), "https://github.com/Daniel-Geron/sheets-rs/releases/".into()));
            }
            app.auth = AuthState::Ready;
            return app;
        }
        app.home.files = config::load_files();
        app.check_for_update();
        app.auth = match (client, auth::stored_refresh_token()) {
            (None, _) => AuthState::NoClient,
            (Some(c), Some(r)) => {
                app.api = Some(Arc::new(Api::new(c, r, auth::stored_access())));
                AuthState::Ready
            }
            (Some(_), None) => AuthState::SignedOut,
        };
        // what to open: a link on the command line, else the start setting
        app.pending_open = crate::extensions::launch_target().or_else(|| match &app.settings.start {
            config::StartWith::Home => None,
            config::StartWith::Last => app.settings.last_book.clone().map(|id| (id, app.settings.last_sheet)),
            config::StartWith::Book(id, _) => Some((id.clone(), None)),
        });
        if matches!(app.auth, AuthState::Ready) {
            if app.pending_open.is_some() {
                app.open_pending(); // the file list loads when the spreadsheet is closed
            } else {
                app.load_files();
            }
        }
        app
    }

    // ------------------------------------------------------------------ background work

    pub fn spawn(&mut self, f: impl FnOnce(&Api) -> Msg + Send + 'static) {
        let Some(api) = self.api.clone() else { return };
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        self.busy += 1;
        std::thread::spawn(move || {
            let msg = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&api))).unwrap_or(Msg::Panicked);
            let _ = tx.send(msg);
            ctx.request_repaint();
        });
    }

    pub fn load_files(&mut self) {
        if self.api.is_none() {
            return;
        }
        self.home.generation += 1;
        self.home.loading = true;
        let (generation, q) = (self.home.generation, self.home.query.clone());
        self.home.searched = q.clone();
        self.spawn(move |api| Msg::Files(generation, api.list_files(&q)));
    }

    /// Opens the spreadsheet given on the command line (or by the start setting).
    pub fn open_pending(&mut self) {
        if let Some((id, sheet)) = self.pending_open.take() {
            self.open_sheet = sheet;
            self.open_book(&id);
        }
    }

    /// Fetches the tab list and the starting tab's cells. When the starting tab's title is
    /// remembered, both requests go out at once instead of one after the other.
    pub fn open_book(&mut self, id: &str) {
        if self.demo {
            return;
        }
        let id = id.to_string();
        let remembered = self.settings.tabs.get(&id).cloned();
        let want = self.open_sheet.take().or(remembered.as_ref().map(|t| t.0));
        let guess = remembered.filter(|t| Some(t.0) == want).map(|t| t.1);
        self.opening = Some(id.clone());
        self.spawn(move |api| {
            let r = std::thread::scope(|scope| {
                let early = guess.as_ref().map(|title| scope.spawn(|| api.grid(&id, title)));
                let (book, theme) = api.book(&id)?;
                let sheet = Doc::pick_sheet(&book, want);
                let s = book.sheet(sheet);
                let early = early.map(|h| h.join().unwrap_or_else(|_| Err("Something went wrong talking to Google.".into())));
                let grid = match (s, early) {
                    (Some(s), Some(g)) if guess.as_deref() == Some(s.title.as_str()) => Some(g),
                    (Some(s), _) if s.kind == "GRID" => Some(api.grid(&id, &s.title)),
                    _ => None,
                };
                Ok(Opened { book, theme, sheet, grid })
            });
            Msg::Opened(id, r)
        });
    }

    /// Remembers the open tab, for reopening the spreadsheet on it next time.
    pub fn remember_tab(&mut self) {
        let Some(d) = self.doc.as_ref() else { return };
        let Some(s) = d.book.sheet(d.sheet) else { return };
        self.settings.last_sheet = Some(d.sheet);
        if self.settings.tabs.len() > 200 && !self.settings.tabs.contains_key(&d.book.id) {
            self.settings.tabs.clear();
        }
        self.settings.tabs.insert(d.book.id.clone(), (s.id, s.title.clone()));
    }

    pub fn close_book(&mut self) {
        if let Some(d) = self.doc.as_mut() {
            commit_edit(d, false);
        }
        self.flush_pending_edit();
        self.doc = None;
        self.modal = None;
        self.settings.last_book = None;
        self.settings.save();
        self.load_files();
    }

    /// Reloads one tab's cells.
    pub fn load_grid(&mut self, sheet: i64) {
        if self.demo {
            return;
        }
        let Some(d) = self.doc.as_mut() else { return };
        let Some(s) = d.book.sheet(sheet) else { return };
        if d.loading.contains(&sheet) || s.kind != "GRID" {
            return;
        }
        d.loading.insert(sheet);
        d.last_fetch = Instant::now();
        let (book, title, generation) = (d.book.id.clone(), s.title.clone(), d.edit_gen);
        self.spawn(move |api| {
            let result = api.grid(&book, &title);
            Msg::Grid { book, sheet, generation, result }
        });
    }

    pub fn load_meta(&mut self) {
        if self.demo {
            return;
        }
        let Some(d) = self.doc.as_ref() else { return };
        let id = d.book.id.clone();
        self.spawn(move |api| {
            let r = api.book(&id);
            Msg::Meta(id, r)
        });
    }

    pub fn reload(&mut self) {
        let Some(d) = self.doc.as_ref() else { return };
        let s = d.sheet;
        self.load_meta();
        self.load_grid(s);
    }

    fn handle(&mut self, msg: Msg) {
        if !matches!(msg, Msg::SignedIn(_) | Msg::Script(crate::extensions::ScriptMsg::Granted(_))) {
            self.busy = self.busy.saturating_sub(1);
        }
        match msg {
            Msg::SignedIn(r) => match r {
                Ok(g) => {
                    if let Err(e) = auth::store_refresh_token(&g.refresh) {
                        self.notify(e);
                    }
                    let client = self.client.clone().unwrap();
                    if !g.scopes.is_empty() {
                        self.settings.scopes = g.scopes.clone();
                        self.settings.save();
                    }
                    auth::store_access(&g.access, g.expires_in);
                    self.api = Some(Arc::new(Api::new(client, g.refresh, Some((g.access, g.expires_in)))));
                    self.auth = AuthState::Ready;
                    self.load_files();
                    self.open_pending();
                }
                Err(e) => {
                    self.auth = AuthState::SignedOut;
                    self.notify(e);
                }
            },
            Msg::Files(generation, r) => {
                if generation != self.home.generation {
                    return;
                }
                self.home.loading = false;
                match r {
                    Ok(files) => {
                        if self.home.searched.is_empty() {
                            config::save_files(&files);
                        }
                        self.home.files = files;
                        self.home.loaded_once = true;
                    }
                    Err(e) => self.on_error(e),
                }
            }
            Msg::Opened(id, r) => {
                if self.opening.as_deref() != Some(id.as_str()) {
                    return;
                }
                self.opening = None;
                match r {
                    Ok(o) => {
                        let sheet = o.sheet;
                        self.doc = Some(Doc::new(o.book, o.theme, Some(sheet)));
                        self.settings.last_book = Some(id.clone());
                        self.remember_tab();
                        self.settings.save();
                        match o.grid {
                            Some(result) => self.on_grid(id, sheet, 0, result),
                            None => self.load_grid(sheet),
                        }
                        self.load_script(false);
                    }
                    Err(e) => {
                        self.on_error(e);
                        self.files_if_needed();
                    }
                }
            }
            Msg::Meta(id, r) => {
                let Some(d) = self.doc.as_mut().filter(|d| d.book.id == id) else { return };
                match r {
                    Ok((book, theme)) => {
                        d.theme = theme;
                        d.book.title = book.title;
                        d.book.url = book.url;
                        let mut old: HashMap<i64, Sheet> = d.book.sheets.drain(..).map(|s| (s.id, s)).collect();
                        d.book.sheets = book
                            .sheets
                            .into_iter()
                            .map(|mut s| {
                                if let Some(o) = old.remove(&s.id) {
                                    s.grid = o.grid;
                                }
                                s
                            })
                            .collect();
                        if d.book.sheet(d.sheet).is_none() {
                            let first = d.book.sheets.iter().find(|s| !s.hidden).map(|s| s.id).unwrap_or(0);
                            d.sheet = first;
                            d.select(0, 0);
                            self.load_grid(first);
                        }
                    }
                    Err(e) => self.on_error(e),
                }
            }
            Msg::Grid { book, sheet, generation, result } => self.on_grid(book, sheet, generation, result),
            Msg::Wrote { book, result, reload_meta } => {
                let mut failed = None;
                let Some(d) = self.doc.as_mut().filter(|d| d.book.id == book) else { return };
                d.writes = d.writes.saturating_sub(1);
                if reload_meta {
                    d.meta_reload_at = Some(Instant::now());
                }
                if let Err(e) = result {
                    failed = Some(e);
                    d.edit_gen += 1; // discard what's on screen and reload Google's version
                }
                if d.writes == 0 {
                    d.saved_at = Some(Instant::now());
                    let s = d.sheet;
                    let meta = d.meta_reload_at.take().is_some();
                    // other tabs may have formulas pointing here: reload them when opened
                    d.fetched_gen.retain(|k, _| *k == s);
                    if meta {
                        self.load_meta();
                    }
                    self.load_grid(s);
                    self.start_pending_run();
                }
                if let Some(e) = failed {
                    self.on_error(format!("Couldn't save a change: {e}"));
                }
            }
            Msg::Created(r) => match r {
                Ok(id) => self.open_book(&id),
                Err(e) => {
                    self.opening = None;
                    self.on_error(e)
                }
            },
            Msg::FileDone(r, undo) => {
                match r {
                    Ok(m) => self.toast = Some(Toast { msg: m, at: Instant::now(), undo }),
                    Err(e) => self.on_error(e),
                }
                self.load_files();
            }
            Msg::Replaced(r) => match r {
                Ok(m) => {
                    self.notify(m);
                    self.reload();
                }
                Err(e) => self.on_error(e),
            },
            Msg::Script(m) => self.handle_script(m),
            Msg::Notice(r) => match r {
                Ok(m) => self.notify(m),
                Err(e) => self.on_error(e),
            },
            Msg::Update(v, url) => self.update = Some((v, url)),
            Msg::Panicked => self.notify("Something went wrong talking to Google.".into()),
        }
    }

    fn on_grid(&mut self, book: String, sheet: i64, generation: u64, result: Result<(Sheet, Grid), String>) {
        let Some(d) = self.doc.as_mut().filter(|d| d.book.id == book) else { return };
        d.loading.remove(&sheet);
        match result {
            Ok((props, grid)) => {
                if generation != d.edit_gen || d.writes > 0 {
                    return; // a newer edit is in flight; its own reload will follow
                }
                if let Some(s) = d.book.sheet_mut(sheet) {
                    let mut props = props;
                    props.index = s.index;
                    props.grid = Some(grid);
                    *s = props;
                }
                d.fetched_gen.insert(sheet, generation);
                self.sync.offline.store(false, Ordering::Relaxed);
                if sheet == d.sheet {
                    if let Some(f) = d.find.as_mut() {
                        f.matches.clear();
                    }
                    if d.scroll_to_sel && d.anchor == (0, 0) {
                        d.scroll_to_sel = false;
                    }
                }
            }
            Err(e) if e == auth::OFFLINE && d.book.sheet(sheet).is_some_and(|s| s.grid.is_some()) => {
                self.sync.offline.store(true, Ordering::Relaxed);
            }
            Err(e) => self.on_error(e),
        }
    }

    /// The file list wasn't loaded at launch when a spreadsheet opened straight away.
    pub fn files_if_needed(&mut self) {
        if self.doc.is_none() && !self.home.loaded_once && !self.home.loading {
            self.load_files();
        }
    }

    pub fn on_error(&mut self, e: String) {
        if e.starts_with(api::API_OFF) {
            self.api_notice = Some(e);
            self.opening = None;
            return;
        }
        if e == auth::REAUTH {
            auth::clear_refresh_token();
            self.api = None;
            self.doc = None;
            self.auth = AuthState::SignedOut;
        }
        self.opening = None;
        self.notify(e);
    }

    pub fn notify(&mut self, s: String) {
        self.toast = Some(Toast { msg: s, at: Instant::now(), undo: None });
    }

    /// Follows a link stored in a cell. Links come from the spreadsheet, which may be someone
    /// else's, so only web and email links go to Windows; `#gid=` jumps to another tab here.
    pub fn open_cell_link(&mut self, link: &str) {
        let link = link.trim();
        if link.starts_with('#') {
            match crate::home::gid_from_link(link) {
                Some(gid) if self.doc.as_ref().is_some_and(|d| d.book.sheets.iter().any(|s| s.id == gid)) => self.switch_sheet(gid),
                _ => self.notify("That link points to a tab that doesn't exist.".into()),
            }
        } else if let Some(url) = safe_link(link) {
            let _ = open::that_detached(url);
        } else {
            self.notify("This link wasn't opened: only web (http, https) and email links can be opened from a cell.".into());
        }
    }

    pub fn start_sign_in(&mut self) {
        let Some(client) = self.client.clone() else { return };
        let cancel = Arc::new(AtomicBool::new(false));
        let c2 = cancel.clone();
        let scopes = self.settings.scopes.clone();
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let r = auth::sign_in(&client, &c2, &scopes, None);
            let _ = tx.send(Msg::SignedIn(r));
            ctx.request_repaint();
        });
        self.auth = AuthState::SigningIn(cancel);
    }

    pub fn sign_out(&mut self) {
        if let Some(api) = self.api.take() {
            let t = api.refresh_token().to_string();
            std::thread::spawn(move || auth::revoke(&t));
        }
        auth::clear_refresh_token();
        config::delete_files();
        self.home.files.clear();
        self.doc = None;
        self.modal = None;
        self.settings.last_book = None;
        self.settings.scopes.clear();
        self.settings.save();
        self.auth = if self.client.is_some() { AuthState::SignedOut } else { AuthState::NoClient };
    }

    // ------------------------------------------------------------------ edits

    /// Applies edits locally, sends them to Google and records them for undo.
    pub fn perform(&mut self, redo: Vec<Op>, undo: Vec<Op>, reload_meta: bool) {
        let Some(d) = self.doc.as_mut() else { return };
        let sel = d.sel();
        let sheet = d.sheet;
        d.undo.push(Step { undo, redo: redo.clone(), sheet, sel, reload_meta });
        if d.undo.len() > 200 {
            d.undo.remove(0);
        }
        d.redo.clear();
        self.run_ops(redo, reload_meta);
    }

    fn run_ops(&mut self, ops: Vec<Op>, reload_meta: bool) {
        let Some(d) = self.doc.as_mut() else { return };
        for op in &ops {
            op.apply_local(&mut d.book);
        }
        for g in d.book.sheets.iter_mut().filter_map(|s| s.grid.as_mut()) {
            g.fit = None;
        }
        if let Some(f) = d.find.as_mut() {
            f.matches.clear();
        }
        d.edit_gen += 1;
        d.saved_at = None;
        if self.demo {
            // no Google to compute formulas: show the formula itself
            for s in &mut d.book.sheets {
                for row in s.grid.iter_mut().flat_map(|g| g.cells.iter_mut()) {
                    for c in row.iter_mut().filter(|c| c.shown == "Loading…") {
                        c.shown = c.input.clone();
                    }
                }
            }
            return;
        }
        let Some(api) = self.api.clone() else { return };
        d.writes += 1;
        self.sync.queued.fetch_add(1, Ordering::Relaxed);
        let _ = self.writer.send(Job { api, book: d.book.id.clone(), titles: d.titles(), ops, reload_meta });
    }

    pub fn undo(&mut self, redo: bool) {
        let Some(d) = self.doc.as_mut() else { return };
        let step = if redo { d.redo.pop() } else { d.undo.pop() };
        let Some(step) = step else {
            self.notify(if redo { "Nothing to redo." } else { "Nothing to undo." }.into());
            return;
        };
        if d.book.sheet(step.sheet).is_some() && d.sheet != step.sheet {
            d.sheet = step.sheet;
        }
        d.one_range();
        d.anchor = (step.sel.r0, step.sel.c0);
        d.head = (step.sel.r1 - 1, step.sel.c1 - 1);
        d.scroll_to_sel = true;
        let ops = if redo { step.redo.clone() } else { step.undo.clone() };
        let meta = step.reload_meta;
        if redo { d.undo.push(step) } else { d.redo.push(step) }
        self.run_ops(ops, meta);
    }

    /// Snapshot of a range on the current tab, as an undo operation.
    pub fn restore_op(&self, range: Range) -> Option<Op> {
        let d = self.doc.as_ref()?;
        let g = d.grid()?;
        Some(Op::Restore { sheet: d.sheet, range, cells: ops::snapshot(g, range) })
    }

    /// Typed values into the current tab, top-left at (r, c).
    pub fn set_values(&mut self, r: usize, c: usize, rows: Vec<Vec<String>>) {
        let Some(d) = self.doc.as_ref() else { return };
        let h = rows.len();
        let w = rows.iter().map(|r| r.len()).max().unwrap_or(0);
        if h == 0 || w == 0 {
            return;
        }
        let (max_r, max_c) = d.dims();
        let range = Range { r0: r, c0: c, r1: r + h, c1: c + w };
        let mut grow = vec![];
        let mut ungrow = vec![];
        if range.r1 > max_r {
            grow.push(Op::Batch {
                requests: vec![json!({"appendDimension": {"sheetId": d.sheet, "dimension": "ROWS", "length": range.r1 - max_r}})],
                local: Local::InsertRows(d.sheet, max_r, range.r1 - max_r),
            });
            ungrow.push(ops::delete_dim(d.sheet, true, max_r, range.r1 - max_r));
        }
        if range.c1 > max_c {
            grow.push(Op::Batch {
                requests: vec![json!({"appendDimension": {"sheetId": d.sheet, "dimension": "COLUMNS", "length": range.c1 - max_c}})],
                local: Local::InsertCols(d.sheet, max_c, range.c1 - max_c),
            });
            ungrow.push(ops::delete_dim(d.sheet, false, max_c, range.c1 - max_c));
        }
        let Some(snap) = self.restore_op(range) else { return };
        let sheet = d.sheet;
        let mut redo = grow;
        redo.push(Op::Values { sheet, r0: r, c0: c, rows });
        let mut undo = vec![snap];
        undo.extend(ungrow);
        self.perform(redo, undo, false);
        self.grow_rows(range.r0, range.r1);
    }

    pub fn format(&mut self, ch: FmtChange) {
        if matches!(&ch, FmtChange::Number(t, _) if t == "CUSTOM") {
            // starts from the cell's own format, as in Google
            let f = self.active_fmt();
            let p = if f.num_pattern.is_empty() { crate::numfmt::default_pattern(&f.num_type).to_string() } else { f.num_pattern };
            self.modal = Some(Modal::NumberFormat(p));
            return;
        }
        let Some(d) = self.doc.as_ref() else { return };
        let ranges = d.ranges();
        let sheet = d.sheet;
        let Some(snaps) = self.restore_all(&ranges) else { return };
        let grows = matches!(ch, FmtChange::Wrap(_) | FmtChange::Size(_) | FmtChange::Bold(_) | FmtChange::Font(_));
        let op = ops::together(ranges.iter().map(|r| Op::Batch { requests: vec![ops::format_request(sheet, *r, &ch)], local: Local::Format(sheet, *r, ch.clone()) }).collect());
        self.perform(vec![op], snaps, false);
        if grows {
            for (a, b) in spans(&ranges, true) {
                self.grow_rows(a, b);
            }
        }
    }

    /// Undo snapshots of these ranges (the part of each that can hold anything).
    pub fn restore_all(&self, ranges: &[Range]) -> Option<Vec<Op>> {
        let d = self.doc.as_ref()?;
        ranges.iter().map(|r| self.restore_op(d.used_part(*r))).collect()
    }

    /// For commands that only make sense on one range: says so when several are selected.
    pub fn one_only(&mut self, what: &str) -> bool {
        let multi = self.doc.as_ref().is_some_and(|d| d.multi());
        if multi {
            self.notify(format!("{what} works on one selected range at a time."));
        }
        !multi
    }

    /// Turns paint format on (taking the look of the selection) or off.
    pub fn toggle_paint(&mut self) {
        if !self.one_only("Paint format") {
            return;
        }
        let Some(d) = self.doc.as_mut() else { return };
        d.paint = if d.paint.is_some() { None } else { Some((d.sheet, d.sel_used())) };
    }

    /// Gives the selection the look picked up by paint format.
    pub fn paint_format(&mut self) {
        let Some(d) = self.doc.as_mut() else { return };
        let Some((src_sheet, src)) = d.paint.take() else { return };
        let Some(g) = d.book.sheet(src_sheet).and_then(|s| s.grid.as_ref()) else { return };
        let looks = ops::snapshot(g, src);
        let sheet = d.sheet;
        let (rows, cols) = d.dims();
        let mut dst = d.sel();
        // one cell clicked: paint as many cells as were picked up
        if dst == d.expand(Range::cell(d.anchor.0, d.anchor.1)) {
            dst = dst.union(&Range { r0: dst.r0, c0: dst.c0, r1: (dst.r0 + src.rows()).min(rows), c1: (dst.c0 + src.cols()).min(cols) });
        }
        if src_sheet == sheet && dst == src {
            return;
        }
        let rules = |cells: &[Vec<Cell>]| cells.iter().flatten().any(|c| c.udv.is_some());
        let from_rules = rules(&looks);
        if from_rules {
            dst = d.used_part(dst);
        }
        let part = d.used_part(dst);
        let Some(g) = d.grid() else { return };
        let before = ops::snapshot(g, part);
        let keep = (from_rules || rules(&before)).then(|| (part, before.clone()));
        d.anchor = (dst.r0, dst.c0);
        d.head = (dst.r1 - 1, dst.c1 - 1);
        self.perform(vec![ops::paste_format(sheet, src_sheet, src, dst, looks, keep)], vec![Op::Restore { sheet, range: part, cells: before }], false);
        self.grow_rows(dst.r0, dst.r1);
    }

    /// Format of the active cell (for toolbar toggles).
    pub fn active_fmt(&self) -> Fmt {
        self.doc
            .as_ref()
            .and_then(|d| d.grid().and_then(|g| g.get(d.anchor.0, d.anchor.1)).and_then(|c| c.fmt.as_deref().cloned()))
            .unwrap_or_default()
    }

    pub fn clear_values(&mut self) {
        let Some(d) = self.doc.as_ref() else { return };
        let ranges = d.ranges();
        let sheet = d.sheet;
        let Some(snaps) = self.restore_all(&ranges) else { return };
        let op = ops::together(
            ranges
                .iter()
                .map(|range| Op::Batch {
                    requests: vec![json!({"updateCells": {"range": range.grid(sheet), "fields": "userEnteredValue"}})],
                    local: Local::ClearValues(sheet, *range),
                })
                .collect(),
        );
        self.perform(vec![op], snaps, false);
    }

    /// Insert → Cells (insert) or Edit → Delete → cells (delete), moving the others down/up
    /// (`rows`) or right/left.
    pub fn shift_cells(&mut self, rows: bool, insert: bool) {
        if !self.one_only(if insert { "Inserting cells" } else { "Deleting cells" }) {
            return;
        }
        let Some(d) = self.doc.as_ref() else { return };
        let sheet = d.sheet;
        let range = d.sel();
        let Some(snap) = self.restore_op(d.used_part(range)) else { return };
        if insert {
            self.perform(vec![ops::shift_range(sheet, range, rows, true)], vec![ops::shift_range(sheet, range, rows, false)], false);
        } else {
            self.perform(vec![ops::shift_range(sheet, range, rows, false)], vec![ops::shift_range(sheet, range, rows, true), snap], false);
        }
    }

    /// Edit → Paste special → Format only: the look of the cells copied in this app.
    pub fn paste_format_only(&mut self) {
        let Some(d) = self.doc.as_mut() else { return };
        let Some(c) = d.clip.clone().filter(|c| d.book.sheet(c.sheet).is_some()) else {
            self.notify("Copy some cells first: format only pastes cells copied here.".into());
            return;
        };
        d.paint = Some((c.sheet, c.range));
        self.paint_format();
    }

    pub fn insert_dim(&mut self, rows: bool, at: usize, n: usize) {
        let Some(d) = self.doc.as_ref() else { return };
        let sheet = d.sheet;
        self.perform(vec![ops::insert_dim(sheet, rows, at, n)], vec![ops::delete_dim(sheet, rows, at, n)], false);
    }

    /// Deletes the rows (or columns) of every selected range.
    pub fn delete_dims(&mut self, rows: bool) {
        let Some(d) = self.doc.as_ref() else { return };
        let sheet = d.sheet;
        let all = spans(&d.ranges(), rows);
        let (max_r, max_c) = d.dims();
        let max = if rows { max_r } else { max_c };
        let total: usize = all.iter().map(|(a, b)| b - a).sum();
        if total >= max {
            self.notify(format!("You can't delete all the {} in a sheet.", if rows { "rows" } else { "columns" }));
            return;
        }
        let (used_r, used_c) = d.grid().map(|g| g.used()).unwrap_or((0, 0));
        // Deleted from the end, so the earlier ones keep their numbers; put back from the start.
        let redo = all.iter().rev().map(|&(a, b)| ops::delete_dim(sheet, rows, a, b - a)).collect();
        let mut undo = vec![];
        for &(at, end) in &all {
            undo.push(ops::insert_dim(sheet, rows, at, end - at));
            for i in at..end {
                let px = d.grid().map(|g| if rows { g.row_h(i) } else { g.col_w(i) });
                let def = if rows { DEFAULT_ROW_H } else { DEFAULT_COL_W };
                match px {
                    Some(0.0) => undo.push(ops::hide_dim(sheet, rows, i, i + 1, true)),
                    Some(px) if (px - def).abs() > 0.5 => undo.push(ops::resize_dim(sheet, rows, i, i + 1, px)),
                    _ => {}
                }
            }
            let range = if rows {
                Range { r0: at, r1: end, c0: 0, c1: used_c.max(1) }
            } else {
                Range { r0: 0, r1: used_r.max(1), c0: at, c1: end }
            };
            let Some(snap) = self.restore_op(range) else { return };
            undo.push(snap);
        }
        let first = all[0].0.min(max - total - 1);
        let d = self.doc.as_mut().unwrap();
        if rows {
            d.select(first, d.anchor.1);
        } else {
            d.select(d.anchor.0, first);
        }
        self.perform(vec![ops::together(redo)], undo, false);
    }

    /// Dragging selected row or column headers: moves [a, b) to before `dest`.
    pub fn move_dims(&mut self, rows: bool, a: usize, b: usize, dest: usize) {
        if (a..=b).contains(&dest) {
            return;
        }
        let Some(d) = self.doc.as_ref() else { return };
        let sheet = d.sheet;
        let (max_r, max_c) = d.dims();
        let at = if dest > b { dest - (b - a) } else { dest };
        self.perform(vec![ops::move_dim(sheet, rows, a, b, dest)], vec![ops::unmove_dim(sheet, rows, a, b, dest)], false);
        let d = self.doc.as_mut().unwrap();
        d.one_range();
        if rows {
            d.anchor = (at, 0);
            d.head = (at + b - a - 1, max_c - 1);
        } else {
            d.anchor = (0, at);
            d.head = (max_r - 1, at + b - a - 1);
        }
        d.scroll_to_sel = true;
    }

    /// Edit → Move: the selected rows (or columns) one step up/down (left/right), like Google.
    pub fn move_sel_dims(&mut self, rows: bool, forward: bool) {
        let Some(d) = self.doc.as_ref() else { return };
        let s = d.sel();
        let (max_r, max_c) = d.dims();
        let (a, b, max) = if rows { (s.r0, s.r1, max_r) } else { (s.c0, s.c1, max_c) };
        if forward {
            if b < max {
                self.move_dims(rows, a, b, b + 1);
            }
        } else if a > 0 {
            self.move_dims(rows, a, b, a - 1);
        }
    }

    /// Dragging a selection by its edge: moves the cells (values, formulas and formats) so the
    /// top-left lands on `to`, like cut and paste.
    pub fn move_cells(&mut self, src: Range, to: (usize, usize)) {
        let Some(d) = self.doc.as_ref() else { return };
        let sheet = d.sheet;
        let dst = Range { r0: to.0, c0: to.1, r1: to.0 + src.rows(), c1: to.1 + src.cols() };
        if dst == src {
            return;
        }
        let (max_r, max_c) = d.dims();
        if dst.r1 > max_r || dst.c1 > max_c {
            return;
        }
        let (Some(from), Some(over)) = (self.restore_op(src), self.restore_op(dst)) else { return };
        self.perform(vec![ops::copy_paste(sheet, sheet, src, dst, true, false)], vec![from, over], false);
        let d = self.doc.as_mut().unwrap();
        d.anchor = (dst.r0, dst.c0);
        d.head = (dst.r1 - 1, dst.c1 - 1);
        d.clip = None;
    }

    pub fn resize(&mut self, rows: bool, start: usize, end: usize, px: f32, old: f32) {
        let Some(d) = self.doc.as_ref() else { return };
        let sheet = d.sheet;
        self.perform(vec![ops::resize_dim(sheet, rows, start, end, px)], vec![ops::resize_dim(sheet, rows, start, end, old)], false);
    }

    fn measurer(&self) -> egui::Painter {
        egui::Painter::new(self.ctx.clone(), egui::LayerId::background(), egui::Rect::EVERYTHING)
    }

    /// Widths that fit the content of columns a..b, for columns that hold anything.
    fn fit_widths(&self, a: usize, b: usize) -> Vec<(usize, f32, f32)> {
        let Some(g) = self.doc.as_ref().and_then(|d| d.grid()) else { return vec![] };
        let p = self.measurer();
        let formulas = self.settings.show_formulas;
        (a..b)
            .filter(|&c| g.col_w(c) > 0.0)
            .filter_map(|c| {
                let w = g.cells.iter().enumerate()
                    .filter_map(|(r, row)| row.get(c).filter(|_| g.merge_at(r, c).is_none_or(|m| m.c1 - m.c0 == 1)).map(|cell| (r, cell)))
                    .map(|(r, cell)| {
                        // room for the filter button in the filter's header row
                        let button = g.filter.as_ref().is_some_and(|f| f.range.r0 == r && f.range.c0 <= c && c < f.range.c1);
                        crate::grid::content_size(&p, cell, formulas, f32::INFINITY).x + if button { 22.0 } else { 0.0 }
                    })
                    .fold(0.0, f32::max);
                (w > 0.0).then(|| (c, w.clamp(24.0, 1500.0).ceil(), g.col_w(c)))
            })
            .collect()
    }

    /// Heights that fit the content of rows a..b (never below the default height).
    /// With `grow_only`, only rows whose text no longer fits.
    fn fit_heights(&self, a: usize, b: usize, grow_only: bool) -> Vec<(usize, f32, f32)> {
        let Some(g) = self.doc.as_ref().and_then(|d| d.grid()) else { return vec![] };
        let p = self.measurer();
        let formulas = self.settings.show_formulas;
        let b = if grow_only { b.min(g.cells.len()) } else { b };
        (a..b)
            .filter(|&r| g.row_h(r) > 0.0)
            .filter_map(|r| {
                let need = g.cells.get(r).map(|row| {
                    row.iter().enumerate()
                        .filter(|(c, _)| g.col_w(*c) > 0.0 && g.merge_at(r, *c).is_none_or(|m| m.r1 - m.r0 == 1))
                        .map(|(c, cell)| crate::grid::content_size(&p, cell, formulas, g.col_w(c)).y)
                        .fold(0.0, f32::max)
                }).unwrap_or(0.0);
                let h = need.clamp(DEFAULT_ROW_H, 2000.0).ceil();
                let old = g.row_h(r);
                let change = if grow_only { h > old + 0.5 } else { (h - old).abs() > 0.5 };
                change.then_some((r, h, old))
            })
            .collect()
    }

    /// Resize ops (redo, undo) for (index, new, old) sizes; runs of equal sizes share one request.
    fn size_ops(&self, rows: bool, sizes: &[(usize, f32, f32)]) -> (Vec<Op>, Vec<Op>) {
        let Some(d) = self.doc.as_ref() else { return (vec![], vec![]) };
        let mut redo = vec![];
        let mut i = 0;
        while i < sizes.len() {
            let mut j = i + 1;
            while j < sizes.len() && sizes[j].0 == sizes[j - 1].0 + 1 && sizes[j].1 == sizes[i].1 {
                j += 1;
            }
            redo.push(ops::resize_dim(d.sheet, rows, sizes[i].0, sizes[j - 1].0 + 1, sizes[i].1));
            i = j;
        }
        let undo = sizes.iter().map(|&(k, _, old)| ops::resize_dim(d.sheet, rows, k, k + 1, old)).collect();
        (redo, undo)
    }

    /// Fit these columns (or rows) to their content: double-click an edge, or "Fit to data".
    pub fn fit(&mut self, rows: bool, spans: &[(usize, usize)]) {
        let sizes: Vec<_> = spans.iter().flat_map(|&(a, b)| if rows { self.fit_heights(a, b, false) } else { self.fit_widths(a, b) }).collect();
        let (redo, undo) = self.size_ops(rows, &sizes);
        if !redo.is_empty() {
            self.perform(redo, undo, false);
        }
    }

    /// Every selected row (or column) gets this size, kept as set (not stretched to fit).
    pub fn resize_to(&mut self, rows: bool, px: f32) {
        let Some(d) = self.doc.as_mut() else { return };
        let all = spans(&d.ranges(), rows);
        let sheet = d.sheet;
        let Some(g) = d.grid() else { return };
        let sizes: Vec<(usize, f32, f32)> = all.iter().flat_map(|&(a, b)| (a..b).map(|i| (i, px, if rows { g.row_h(i) } else { g.col_w(i) }))).collect();
        for &(i, _, _) in &sizes {
            d.fixed.insert((sheet, rows, i));
        }
        let (redo, undo) = self.size_ops(rows, &sizes);
        if !redo.is_empty() {
            self.perform(redo, undo, false);
        }
    }

    pub fn fit_selected(&mut self, rows: bool) {
        let Some(all) = self.doc.as_ref().map(|d| spans(&d.ranges(), rows)) else { return };
        self.fit(rows, &all);
    }

    /// After an edit, make rows a..b taller where their text no longer fits, as part of the same
    /// undo step. Never makes a row shorter, so heights set by hand stay.
    fn grow_rows(&mut self, a: usize, b: usize) {
        let sizes = self.fit_heights(a, b, true);
        let (redo, undo) = self.size_ops(true, &sizes);
        if redo.is_empty() {
            return;
        }
        if let Some(step) = self.doc.as_mut().and_then(|d| d.undo.last_mut()) {
            step.redo.extend(redo.clone());
            step.undo.extend(undo);
        }
        self.run_ops(redo, false);
    }

    /// Hides the rows (or columns) of every selected range.
    pub fn hide(&mut self, rows: bool) {
        let Some(d) = self.doc.as_ref() else { return };
        let sheet = d.sheet;
        let all = spans(&d.ranges(), rows);
        let ops = |hide| ops::together(all.iter().map(|&(a, b)| ops::hide_dim(sheet, rows, a, b, hide)).collect());
        // undo shows them again at the sizes they had, not the default
        let sizes: Vec<Local> = d
            .grid()
            .map(|g| {
                let v = if rows { &g.row_h } else { &g.col_w };
                all.iter()
                    .flat_map(|&(a, b)| (a..b.min(v.len())).filter(|&i| v[i] > 0.0).map(move |i| (i, v[i])))
                    .map(|(i, px)| if rows { Local::RowHeight(sheet, i, i + 1, px) } else { Local::ColWidth(sheet, i, i + 1, px) })
                    .collect()
            })
            .unwrap_or_default();
        let (redo, undo) = (ops(true), ops(false));
        self.perform(vec![redo], vec![undo, Op::Batch { requests: vec![], local: Local::Many(sizes) }], false);
    }

    /// Shows hidden rows (or columns) start..end again, undoable (Google's arrows at a hidden run).
    pub fn unhide(&mut self, rows: bool, start: usize, end: usize) {
        let Some(d) = self.doc.as_ref() else { return };
        let sheet = d.sheet;
        self.perform(vec![ops::hide_dim(sheet, rows, start, end, false)], vec![ops::hide_dim(sheet, rows, start, end, true)], false);
    }

    pub fn unhide_all(&mut self, rows: bool) {
        let Some(d) = self.doc.as_ref() else { return };
        let sheet = d.sheet;
        let runs = d.grid().map(|g| hidden_runs(g, rows)).unwrap_or_default();
        if runs.is_empty() {
            return;
        }
        let ops = |hide| ops::together(runs.iter().map(|&(a, b)| ops::hide_dim(sheet, rows, a, b, hide)).collect());
        let (redo, undo) = (ops(false), ops(true));
        self.perform(vec![redo], vec![undo], false);
    }

    /// Format → Alternating colors with one of Google's styles: (header, first, second).
    pub fn alternate_colors(&mut self, style: (u32, u32, u32)) {
        if !self.one_only("Alternating colors") {
            return;
        }
        let Some(d) = self.doc.as_ref() else { return };
        let sheet = d.sheet;
        let mut range = d.sel();
        if range.is_cell() {
            // one cell: the block of data around it, as Google does
            let (ur, uc) = d.grid().map(|g| g.used()).unwrap_or((1, 1));
            range = Range { r0: 0, c0: 0, r1: ur.max(1), c1: uc.max(1) };
        }
        let range = d.used_part(range);
        let mut ops_redo = vec![];
        let mut ops_undo = vec![];
        // a range already banded gets the new colors instead
        for b in d.grid().map(|g| g.bands.clone()).unwrap_or_default().into_iter().filter(|b| b.range.intersects(&range)) {
            ops_redo.push(ops::remove_band(sheet, b.id));
            ops_undo.push(ops::add_band(sheet, &b));
        }
        let hex = |v: u32| Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8);
        let id = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|t| t.as_micros()).unwrap_or(1) % 2_000_000_000) as i64 + 1;
        let band = crate::model::Band { id, range, header: Some(hex(style.0)), first: Some(hex(style.1)), second: Some(hex(style.2)), footer: None };
        ops_redo.push(ops::add_band(sheet, &band));
        ops_undo.insert(0, ops::remove_band(sheet, id));
        self.perform(ops_redo, ops_undo, false);
    }

    pub fn remove_alternating(&mut self) {
        let Some(d) = self.doc.as_ref() else { return };
        let sheet = d.sheet;
        let sel = d.sel();
        let bands: Vec<_> = d.grid().map(|g| g.bands.iter().filter(|b| b.range.intersects(&sel)).cloned().collect()).unwrap_or_default();
        if bands.is_empty() {
            self.notify("The selected cells have no alternating colors.".into());
            return;
        }
        let redo = bands.iter().map(|b| ops::remove_band(sheet, b.id)).collect();
        let undo = bands.iter().map(|b| ops::add_band(sheet, b)).collect();
        self.perform(redo, undo, false);
    }

    pub fn toggle_gridlines(&mut self) {
        let Some(s) = self.doc.as_ref().and_then(|d| d.cur()) else { return };
        let (id, hide) = (s.id, s.hide_grid);
        self.perform(vec![ops::gridlines(id, !hide)], vec![ops::gridlines(id, hide)], false);
    }

    pub fn freeze(&mut self, rows: Option<usize>, cols: Option<usize>) {
        // like Google: the freeze line can't cut a merged cell in two
        let cuts = self.doc.as_ref().and_then(|d| d.grid()).is_some_and(|g| {
            g.merges.iter().any(|m| rows.is_some_and(|n| n > 0 && m.r0 < n && n < m.r1) || cols.is_some_and(|n| n > 0 && m.c0 < n && n < m.c1))
        });
        if cuts {
            let what = if cols.is_some() { "columns" } else { "rows" };
            self.notify(format!("You can't freeze {what} that contain only part of a merged cell."));
            return;
        }
        let Some(s) = self.doc.as_ref().and_then(|d| d.cur()) else { return };
        let (id, fr, fc) = (s.id, s.frozen_rows, s.frozen_cols);
        self.perform(vec![ops::freeze(id, rows, cols)], vec![ops::freeze(id, rows.map(|_| fr), cols.map(|_| fc))], false);
    }

    pub fn merge(&mut self, kind: &str) {
        if !self.one_only("Merging") {
            return;
        }
        let Some(d) = self.doc.as_ref() else { return };
        let range = d.sel();
        let sheet = d.sheet;
        if range.is_cell() {
            return;
        }
        let Some(snap) = self.restore_op(range) else { return };
        let merge = Op::Batch {
            requests: vec![json!({"mergeCells": {"range": range.grid(sheet), "mergeType": kind}})],
            local: if kind == "MERGE_ALL" { Local::Merge(sheet, range) } else { Local::None },
        };
        let unmerge = Op::Batch {
            requests: vec![json!({"unmergeCells": {"range": range.grid(sheet)}})],
            local: Local::Unmerge(sheet, range),
        };
        self.perform(vec![merge], vec![unmerge, snap], false);
    }

    pub fn unmerge(&mut self) {
        if !self.one_only("Unmerging") {
            return;
        }
        let Some(d) = self.doc.as_ref() else { return };
        let range = d.sel();
        let sheet = d.sheet;
        let merges: Vec<Range> = d.grid().map(|g| g.merges.iter().filter(|m| m.intersects(&range)).copied().collect()).unwrap_or_default();
        if merges.is_empty() {
            return;
        }
        let redo = Op::Batch {
            requests: vec![json!({"unmergeCells": {"range": range.grid(sheet)}})],
            local: Local::Unmerge(sheet, range),
        };
        let undo = merges
            .iter()
            .map(|m| Op::Batch {
                requests: vec![json!({"mergeCells": {"range": m.grid(sheet), "mergeType": "MERGE_ALL"}})],
                local: Local::Merge(sheet, *m),
            })
            .collect();
        self.perform(vec![redo], undo, false);
    }

    pub fn borders(&mut self, kind: &str) {
        use crate::ops::{BORDER_BOTTOM as B, BORDER_INNER_H as H, BORDER_INNER_V as V, BORDER_LEFT as L, BORDER_RIGHT as R, BORDER_TOP as T};
        let Some(d) = self.doc.as_ref() else { return };
        let ranges = d.ranges();
        let sheet = d.sheet;
        let Some(snaps) = self.restore_all(&ranges) else { return };
        let mask = match kind {
            "all" => T | B | L | R | H | V,
            "outer" => T | B | L | R,
            "inner" => H | V,
            "horizontal" => H,
            "vertical" => V,
            "top" => T,
            "bottom" => B,
            "left" => L,
            "right" => R,
            _ => T | B | L | R | H | V,
        };
        let clear = !matches!(kind, "all" | "outer" | "inner" | "horizontal" | "vertical" | "top" | "bottom" | "left" | "right");
        let style = self.border_style;
        let color = self.border_color;
        let line = if clear { json!({"style": "NONE"}) } else { json!({"style": style, "colorStyle": {"rgbColor": api::color_json(color)}}) };
        let border = (!clear).then(|| crate::model::Border {
            color,
            width: match style {
                "SOLID_MEDIUM" => 2.0,
                "SOLID_THICK" => 3.0,
                _ => 1.0,
            },
            dashed: matches!(style, "DOTTED" | "DASHED"),
            double: style == "DOUBLE",
        });
        let mut req = json!({});
        for (bit, k) in [(T, "top"), (B, "bottom"), (L, "left"), (R, "right"), (H, "innerHorizontal"), (V, "innerVertical")] {
            if mask & bit != 0 {
                req[k] = line.clone();
            }
        }
        let mut locals = vec![];
        let requests = ranges
            .iter()
            .map(|r| {
                locals.push(Local::Borders(sheet, *r, mask, border));
                let mut req = req.clone();
                req["range"] = r.grid(sheet);
                json!({"updateBorders": req})
            })
            .collect();
        self.perform(vec![Op::Batch { requests, local: Local::Many(locals) }], snaps, false);
    }

    pub fn sort(&mut self, col: usize, asc: bool, whole_sheet: bool) {
        if !whole_sheet && !self.one_only("Sorting a range") {
            return;
        }
        let Some(d) = self.doc.as_ref() else { return };
        let (used_r, used_c) = d.grid().map(|g| g.used()).unwrap_or((0, 0));
        let fr = d.cur().map(|s| s.frozen_rows).unwrap_or(0);
        let range = if whole_sheet { Range { r0: fr, r1: used_r.max(fr + 1), c0: 0, c1: used_c.max(col + 1) } } else { d.sel_used() };
        self.sort_range(range, col, asc);
    }

    /// Sorts the rows of `range` by column `col`.
    pub fn sort_range(&mut self, range: Range, col: usize, asc: bool) {
        let Some(d) = self.doc.as_ref() else { return };
        let sheet = d.sheet;
        if range.rows() < 2 {
            return;
        }
        let Some(snap) = self.restore_op(range) else { return };
        let op = Op::Batch {
            requests: vec![json!({"sortRange": {"range": range.grid(sheet), "sortSpecs": [{"dimensionIndex": col, "sortOrder": if asc { "ASCENDING" } else { "DESCENDING" }}]}})],
            local: Local::None,
        };
        // a filter shows the rows that match it after the sort (and its undo) too, as in Google
        let refilter = d.grid().and_then(|g| g.filter.clone()).map(|f| Op::Batch { requests: vec![], local: Local::Filter(sheet, Some(Box::new(f))) });
        let (mut redo, mut undo) = if self.demo {
            // sorted here
            let Some(before) = d.grid().map(|g| ops::snapshot(g, range)) else { return };
            let mut after = before.clone();
            sort_rows(&mut after, col.saturating_sub(range.c0), asc);
            (vec![Op::Restore { sheet, range, cells: after }], vec![Op::Restore { sheet, range, cells: before }])
        } else {
            (vec![op], vec![snap])
        };
        if let Some(r) = refilter {
            redo.push(r.clone());
            undo.push(r);
        }
        self.perform(redo, undo, false);
    }

    /// Fill handle / Ctrl+D / Ctrl+R: extends the source cells into `dst` (which contains `src`).
    pub fn autofill(&mut self, src: Range, dst: Range, series: bool) {
        let Some(d) = self.doc.as_ref() else { return };
        let sheet = d.sheet;
        if dst == src {
            return;
        }
        let Some(snap) = self.restore_op(dst) else { return };
        let (dim, len, mut source) = if dst.rows() != src.rows() {
            ("ROWS", dst.rows() as i64 - src.rows() as i64, src)
        } else {
            ("COLUMNS", dst.cols() as i64 - src.cols() as i64, src)
        };
        // filling up / left: Google wants a negative length from the source
        let up = dst.r0 < src.r0 || dst.c0 < src.c0;
        source = Range { ..source };
        let req = if series {
            json!({"autoFill": {"useAlternateSeries": false, "sourceAndDestination": {
                "source": source.grid(sheet), "dimension": dim, "fillLength": if up { -len } else { len }}}})
        } else {
            json!({"copyPaste": {"source": src.grid(sheet), "destination": dst.grid(sheet), "pasteType": "PASTE_NORMAL"}})
        };
        let local = if series { Local::Fill(sheet, src, dst) } else { Local::Copy(sheet, src, dst, false) };
        let op = Op::Batch { requests: vec![req], local };
        self.perform(vec![op], vec![snap], false);
    }

    /// Paste from a menu: asks Windows for the clipboard's text, which arrives as a paste event.
    pub fn menu_paste(&mut self, values_only: bool) {
        self.paste_req = Some(values_only);
        self.ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
    }

    pub fn paste(&mut self, text: &str, values_only: bool) {
        if !self.one_only("Pasting") {
            return;
        }
        let Some(d) = self.doc.as_ref() else { return };
        let sel = d.sel();
        let sheet = d.sheet;
        // copied inside this app: let Google paste it (keeps formulas, adjusts references, formats)
        if let Some(clip) = d.clip.clone().filter(|c| c.text == text.trim_end_matches('\n') && d.book.sheet(c.sheet).is_some()) {
            let src = clip.range;
            let mut dst = Range { r0: sel.r0, c0: sel.c0, r1: sel.r0 + src.rows(), c1: sel.c0 + src.cols() };
            // pasting into a bigger selection that's a multiple of the copy repeats it
            if !clip.cut && sel.rows() % src.rows() == 0 && sel.cols() % src.cols() == 0 {
                dst = sel;
            }
            let (max_r, max_c) = d.dims();
            if dst.r1 > max_r || dst.c1 > max_c {
                // grow the sheet first via a values write of the overflow, then paste
                self.set_values(dst.r1 - 1, dst.c1 - 1, vec![vec![String::new()]]);
            }
            let Some(mut snap) = self.restore_op(dst) else { return };
            let mut undo = vec![];
            if clip.cut
                && let Some(Op::Restore { cells, .. }) = self.doc.as_ref().and_then(|d| {
                    d.book.sheet(clip.sheet).and_then(|s| s.grid.as_ref()).map(|g| Op::Restore { sheet: clip.sheet, range: src, cells: ops::snapshot(g, src) })
                }) {
                    undo.push(Op::Restore { sheet: clip.sheet, range: src, cells });
                }
            if let Op::Restore { .. } = &mut snap {
                undo.push(snap);
            }
            let op = ops::copy_paste(sheet, clip.sheet, src, dst, clip.cut, values_only);
            self.perform(vec![op], undo, false);
            let d = self.doc.as_mut().unwrap();
            d.anchor = (dst.r0, dst.c0);
            d.head = (dst.r1 - 1, dst.c1 - 1);
            if clip.cut {
                d.clip = None;
            }
            return;
        }
        let mut rows = ops::parse_tsv(text);
        // one value into a bigger selection: fill every selected cell
        if rows.len() == 1 && rows[0].len() == 1 && !sel.is_cell() && sel.rows() * sel.cols() <= 50_000 {
            let v = rows[0][0].clone();
            rows = vec![vec![v; sel.cols()]; sel.rows()];
        }
        let (h, w) = (rows.len(), rows.iter().map(|r| r.len()).max().unwrap_or(1));
        for r in &mut rows {
            r.resize(w, String::new());
        }
        self.set_values(sel.r0, sel.c0, rows);
        let d = self.doc.as_mut().unwrap();
        d.anchor = (sel.r0, sel.c0);
        d.head = (sel.r0 + h - 1, sel.c0 + w - 1);
    }

    pub fn copy(&mut self, cut: bool) {
        if !self.one_only("Copying") {
            return;
        }
        let Some(d) = self.doc.as_mut() else { return };
        let range = d.sel_used().union(&Range::cell(d.sel().r0, d.sel().c0));
        let show_formulas = self.settings.show_formulas;
        let Some(g) = d.grid() else { return };
        let rows: Vec<Vec<String>> = (range.r0..range.r1)
            .map(|r| {
                (range.c0..range.c1)
                    .map(|c| g.get(r, c).map(|x| if show_formulas { x.input.clone() } else { x.shown.clone() }).unwrap_or_default())
                    .collect()
            })
            .collect();
        let text = ops::to_tsv(&rows);
        self.ctx.copy_text(text.clone());
        d.clip = Some(Clip { sheet: d.sheet, range, cut, text });
    }

    // ------------------------------------------------------------------ tabs

    pub fn switch_sheet(&mut self, id: i64) {
        let Some(d) = self.doc.as_mut() else { return };
        commit_edit(d, false);
        self.flush_pending_edit();
        let d = self.doc.as_mut().unwrap();
        if d.sheet == id {
            return;
        }
        d.sheet = id;
        d.tab_run = None;
        d.one_range();
        d.anchor = (0, 0);
        d.head = (0, 0);
        d.scroll = egui::Vec2::ZERO;
        d.find = None;
        let stale = d.fetched_gen.get(&id) != Some(&d.edit_gen) || d.grid().is_none();
        self.remember_tab();
        if stale {
            self.load_grid(id);
        }
    }

    pub fn add_sheet(&mut self) {
        let Some(d) = self.doc.as_ref() else { return };
        let mut n = d.book.sheets.len() + 1;
        while d.book.sheets.iter().any(|s| s.title == format!("Sheet{n}")) {
            n += 1;
        }
        let title = format!("Sheet{n}");
        if self.demo {
            let d = self.doc.as_mut().unwrap();
            let id = d.book.sheets.iter().map(|s| s.id).max().unwrap_or(0) + 1;
            d.book.sheets.push(Sheet { id, title, rows: 1000, cols: 26, kind: "GRID".into(), grid: Some(Grid::default()), index: n as i64, ..Default::default() });
            self.switch_sheet(id);
            return;
        }
        let book = d.book.id.clone();
        let index = d.book.sheets.len();
        self.spawn(move |api| {
            let r = api.batch(&book, vec![json!({"addSheet": {"properties": {"title": title, "index": index}}})]);
            match r {
                Ok(v) => {
                    let _ = v;
                    match api.book(&book) {
                        Ok(b) => Msg::Meta(book, Ok(b)),
                        Err(e) => Msg::Meta(book, Err(e)),
                    }
                }
                Err(e) => Msg::Meta(book, Err(e)),
            }
        });
    }

    /// Tab operations that change the list of tabs (rename, move, delete, duplicate, color).
    pub fn sheet_request(&mut self, req: serde_json::Value, local: impl FnOnce(&mut Book)) {
        let Some(d) = self.doc.as_mut() else { return };
        local(&mut d.book);
        if self.demo {
            return;
        }
        self.run_ops(vec![Op::Batch { requests: vec![req], local: Local::None }], true);
    }

    pub fn rename_sheet(&mut self, id: i64, title: String) {
        let t = title.clone();
        self.sheet_request(
            json!({"updateSheetProperties": {"properties": {"sheetId": id, "title": title}, "fields": "title"}}),
            move |b| {
                if let Some(s) = b.sheet_mut(id) {
                    s.title = t;
                }
            },
        );
    }

    pub fn delete_sheet(&mut self, id: i64) {
        let Some(d) = self.doc.as_ref() else { return };
        if d.book.sheets.iter().filter(|s| !s.hidden).count() <= 1 {
            self.notify("A spreadsheet needs at least one visible sheet.".into());
            return;
        }
        let next = d.book.sheets.iter().filter(|s| !s.hidden && s.id != id).map(|s| s.id).next().unwrap();
        self.switch_sheet(next);
        self.sheet_request(json!({"deleteSheet": {"sheetId": id}}), move |b| b.sheets.retain(|s| s.id != id));
    }

    pub fn duplicate_sheet(&mut self, id: i64) {
        let Some(d) = self.doc.as_ref() else { return };
        let Some(s) = d.book.sheet(id) else { return };
        let mut name = format!("Copy of {}", s.title);
        let mut k = 2;
        while d.book.sheets.iter().any(|x| x.title == name) {
            name = format!("Copy of {} {k}", s.title);
            k += 1;
        }
        let pos = d.book.sheets.iter().position(|x| x.id == id).unwrap_or(0) + 1;
        if self.demo {
            let mut copy = s.clone();
            copy.id = d.book.sheets.iter().map(|s| s.id).max().unwrap_or(0) + 1;
            copy.title = name;
            let nid = copy.id;
            self.doc.as_mut().unwrap().book.sheets.insert(pos, copy);
            self.switch_sheet(nid);
            return;
        }
        self.sheet_request(
            json!({"duplicateSheet": {"sourceSheetId": id, "insertSheetIndex": pos, "newSheetName": name}}),
            |_| {},
        );
    }

    /// Moves a tab one place left or right, skipping hidden tabs.
    pub fn move_sheet(&mut self, id: i64, delta: i64) {
        let Some(d) = self.doc.as_ref() else { return };
        let Some(pos) = d.book.sheets.iter().position(|s| s.id == id) else { return };
        let mut new = pos as i64 + delta;
        while new >= 0 && (new as usize) < d.book.sheets.len() && d.book.sheets[new as usize].hidden {
            new += delta;
        }
        if new < 0 || new >= d.book.sheets.len() as i64 {
            return;
        }
        self.move_sheet_to(id, new as usize);
    }

    /// Moves a tab so it ends up at position `new` among all tabs.
    pub fn move_sheet_to(&mut self, id: i64, new: usize) {
        let Some(d) = self.doc.as_ref() else { return };
        let Some(pos) = d.book.sheets.iter().position(|s| s.id == id) else { return };
        if pos == new || new >= d.book.sheets.len() {
            return;
        }
        // Google's index counts positions before the move
        let idx = if new > pos { new + 1 } else { new };
        self.sheet_request(
            json!({"updateSheetProperties": {"properties": {"sheetId": id, "index": idx}, "fields": "index"}}),
            move |b| {
                let s = b.sheets.remove(pos);
                b.sheets.insert(new, s);
                for (i, s) in b.sheets.iter_mut().enumerate() {
                    s.index = i as i64;
                }
            },
        );
    }

    pub fn tab_color(&mut self, id: i64, c: Option<Color32>) {
        let style = match c {
            Some(c) => json!({"rgbColor": api::color_json(c)}),
            None => serde_json::Value::Null,
        };
        self.sheet_request(
            json!({"updateSheetProperties": {"properties": {"sheetId": id, "tabColorStyle": style}, "fields": "tabColorStyle"}}),
            move |b| {
                if let Some(s) = b.sheet_mut(id) {
                    s.tab_color = c;
                }
            },
        );
    }

    pub fn hide_sheet(&mut self, id: i64, hide: bool) {
        let Some(d) = self.doc.as_ref() else { return };
        if hide && d.book.sheets.iter().filter(|s| !s.hidden).count() <= 1 {
            self.notify("A spreadsheet needs at least one visible sheet.".into());
            return;
        }
        if hide && d.sheet == id
            && let Some(next) = d.book.sheets.iter().find(|s| !s.hidden && s.id != id).map(|s| s.id) {
                self.switch_sheet(next);
            }
        self.sheet_request(
            json!({"updateSheetProperties": {"properties": {"sheetId": id, "hidden": hide}, "fields": "hidden"}}),
            move |b| {
                if let Some(s) = b.sheet_mut(id) {
                    s.hidden = hide;
                }
            },
        );
        if !hide {
            self.switch_sheet(id);
        }
    }

    pub fn rename_book(&mut self, title: String) {
        let Some(d) = self.doc.as_mut() else { return };
        d.book.title = title.clone();
        if self.demo {
            return;
        }
        self.run_ops(
            vec![Op::Batch {
                requests: vec![json!({"updateSpreadsheetProperties": {"properties": {"title": title}, "fields": "title"}})],
                local: Local::None,
            }],
            false,
        );
    }

    /// Commits a cell edit that was left open (e.g. when switching tabs).
    pub fn flush_pending_edit(&mut self) {
        let Some(d) = self.doc.as_mut() else { return };
        if let Some((r, c, text)) = d.edit.take().and_then(|e| (e.text != e.orig && e.sheet == d.sheet).then_some((e.r, e.c, e.text))) {
            self.set_values(r, c, vec![vec![text]]);
        }
    }

    // ------------------------------------------------------------------ screens

    fn login_ui(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        egui::CentralPanel::no_frame().frame(Frame::new().fill(pal.side)).show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space((ui.available_height() * 0.16).max(20.0));
                logo(ui, 72.0);
                ui.add_space(12.0);
                ui.label(RichText::new("Sheets").size(30.0).color(pal.text));
                ui.label(RichText::new("A lightweight, native Google Sheets client").color(pal.dim));
                ui.add_space(28.0);
                match &self.auth {
                    AuthState::NoClient => self.setup_card(ui),
                    AuthState::SignedOut => {
                        let b = Button::new(RichText::new("Sign in with Google").size(15.0).color(pal.on_accent))
                            .fill(pal.accent)
                            .corner_radius(CornerRadius::same(20))
                            .min_size(vec2(220.0, 42.0));
                        if ui.add(b).clicked() {
                            self.start_sign_in();
                        }
                        ui.add_space(10.0);
                        ui.label(RichText::new("Opens your default browser. Nothing else is installed or embedded.").size(12.0).color(pal.dim));
                    }
                    AuthState::SigningIn(cancel) => {
                        let cancel = cancel.clone();
                        ui.add(egui::Spinner::new().size(28.0).color(pal.accent));
                        ui.add_space(10.0);
                        ui.label("Finish signing in in your browser…");
                        ui.add_space(10.0);
                        if ui.button("Cancel").clicked() {
                            cancel.store(true, Ordering::Relaxed);
                        }
                    }
                    AuthState::Ready => {}
                }
            });
        });
    }

    fn setup_card(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let dir = config::data_dir();
        Frame::new()
            .fill(pal.bg)
            .corner_radius(CornerRadius::same(16))
            .stroke(Stroke::new(1.0, pal.line))
            .inner_margin(Margin::same(24))
            .show(ui, |ui| {
                ui.set_max_width(560.0);
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.label(RichText::new("One-time setup: connect your own Google API client").font(bold(16.0)));
                    ui.add_space(6.0);
                    ui.label(RichText::new("Google requires every desktop app to have an OAuth client. It's free and takes about 3 minutes.").color(pal.dim));
                    ui.add_space(10.0);
                    let steps = [
                        "Open Google Cloud Console and create (or pick) a project.",
                        "APIs & Services → Library → enable \"Google Sheets API\" and \"Google Drive API\".",
                        "OAuth consent screen → External → add your Gmail address as a test user.",
                        "Credentials → Create credentials → OAuth client ID → Application type \"Desktop app\" → Download JSON.",
                        "Put the downloaded client_secret_….json file in the folder below, then click Continue.",
                    ];
                    for (i, s) in steps.iter().enumerate() {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(format!("{}.", i + 1)).font(bold(14.0)).color(pal.accent));
                            ui.label(*s);
                        });
                    }
                    ui.add_space(8.0);
                    ui.add(egui::Label::new(RichText::new(dir.display().to_string()).monospace().color(pal.dim)).selectable(true));
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if ui.button("Open Google Cloud Console").clicked() {
                            let _ = open::that_detached("https://console.cloud.google.com/apis/credentials");
                        }
                        if ui.button("Open folder").clicked() {
                            let _ = open::that_detached(&dir);
                        }
                        let b = Button::new(RichText::new("Continue").color(pal.on_accent)).fill(pal.accent);
                        if ui.add(b).clicked() {
                            self.client = config::load_client();
                            if self.client.is_some() {
                                self.auth = AuthState::SignedOut;
                            } else {
                                self.notify("No client_secret*.json found in that folder yet.".into());
                            }
                        }
                    });
                });
            });
    }

    fn toast_ui(&mut self, ctx: &egui::Context) {
        let Some(t) = &self.toast else { return };
        let life = Duration::from_secs(if t.undo.is_some() { 8 } else { 6 });
        if t.at.elapsed() > life {
            self.toast = None;
            return;
        }
        ctx.request_repaint_after(life - t.at.elapsed());
        let pal = self.pal;
        let (msg, undo) = (t.msg.clone(), t.undo.clone());
        let mut close = false;
        egui::Area::new(Id::unique("toast"))
            .anchor(egui::Align2::LEFT_BOTTOM, vec2(20.0, -52.0))
            .order(egui::Order::Tooltip)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(if pal.dark { Color32::from_rgb(0xe3, 0xe3, 0xe3) } else { Color32::from_rgb(0x30, 0x30, 0x30) })
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin { left: 16, right: 8, top: 8, bottom: 8 })
                    .show(ui, |ui| {
                        ui.set_max_width(520.0);
                        let fg = if pal.dark { Color32::from_rgb(0x1f, 0x1f, 0x1f) } else { Color32::WHITE };
                        ui.horizontal(|ui| {
                            ui.scope(|ui| {
                                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                                crate::bidi::label(ui, RichText::new(&msg).color(fg));
                            });
                            if let Some(u) = &undo {
                                let b = Button::new(RichText::new("Undo").color(if pal.dark { Color32::from_rgb(0x0b, 0x57, 0xd0) } else { Color32::from_rgb(0xa8, 0xc7, 0xfa) })).frame(false);
                                if ui.add(b).clicked() {
                                    let FileUndo::Untrash(id) = u.clone();
                                    self.spawn(move |api| Msg::FileDone(api.untrash_file(&id).map(|_| "Restored.".to_string()), None));
                                    close = true;
                                }
                            }
                            if ui.add(Button::new(RichText::new(icon::CLOSE).size(11.0).color(fg)).frame(false)).clicked() {
                                close = true;
                            }
                        });
                    });
            });
        if close {
            self.toast = None;
        }
    }

    /// Once a day, if allowed in Settings: is there a newer release on GitHub?
    fn check_for_update(&mut self) {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        if !self.settings.check_updates || now.saturating_sub(self.settings.update_checked) < 24 * 3600 {
            return;
        }
        self.settings.update_checked = now;
        self.settings.save();
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            if let Some((v, url)) = crate::update::latest() {
                let _ = tx.send(Msg::Update(v, url));
                ctx.request_repaint();
            }
        });
    }

    /// "Version X is available": a small note in the bottom-right corner until closed.
    fn update_ui(&mut self, ctx: &egui::Context) {
        let Some((v, url)) = self.update.clone() else { return };
        let pal = self.pal;
        let mut close = false;
        egui::Area::new(Id::unique("update"))
            .anchor(egui::Align2::RIGHT_BOTTOM, vec2(-20.0, -52.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                Frame::popup(ui.style()).corner_radius(CornerRadius::same(8)).inner_margin(Margin { left: 14, right: 8, top: 8, bottom: 8 }).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("Sheets {v} is available")).color(pal.text));
                        if ui.add(Button::new(RichText::new("Download").color(pal.on_accent)).fill(pal.accent)).clicked() {
                            let _ = open::that_detached(&url);
                            close = true;
                        }
                        if ui.add(Button::new(RichText::new(icon::CLOSE).size(11.0).color(pal.dim)).frame(false)).on_hover_text("Not now").clicked() {
                            close = true;
                        }
                    });
                });
            });
        if close {
            self.update = None;
        }
    }

    fn notice_ui(&mut self, ctx: &egui::Context) {
        let Some(n) = self.api_notice.clone() else { return };
        let pal = self.pal;
        let msg = n.trim_start_matches(api::API_OFF).to_string();
        let script_api = msg.contains("script.googleapis.com");
        let which = if msg.contains("drive.googleapis.com") {
            "Google Drive API"
        } else if script_api {
            "Apps Script API"
        } else {
            "Google Sheets API"
        };
        let link = msg
            .split_whitespace()
            .find(|w| w.starts_with("https://"))
            .map(|w| w.trim_end_matches(['.', ',', ')']).to_string())
            .unwrap_or_else(|| "https://console.cloud.google.com/apis/library".into());
        let mut close = false;
        egui::Area::new(Id::unique("api_notice"))
            .anchor(egui::Align2::CENTER_TOP, vec2(0.0, 64.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(pal.bg)
                    .stroke(Stroke::new(1.0, pal.line))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(16))
                    .show(ui, |ui| {
                        ui.set_max_width(520.0);
                        ui.label(RichText::new(format!("The {which} is turned off in your Google Cloud project")).font(bold(15.0)));
                        ui.add_space(4.0);
                        ui.label(RichText::new("Turn it on (it's free), wait a minute, then press Retry.").color(pal.dim));
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui.add(Button::new(RichText::new("Enable it").color(pal.on_accent)).fill(pal.accent)).clicked() {
                                let _ = open::that_detached(&link);
                            }
                            if ui.button("Retry").clicked() {
                                close = true;
                            }
                        });
                    });
            });
        if close {
            self.api_notice = None;
            if script_api {
                self.load_script(true);
            } else if self.doc.is_some() {
                self.reload();
            } else {
                self.load_files();
            }
        }
    }

    fn modal_ui(&mut self, ctx: &egui::Context) {
        let Some(mut m) = self.modal.take() else { return };
        let pal = self.pal;
        let mut keep = true;
        let mut action: crate::app::Action = None;
        let frame = Frame::new().fill(pal.bg).corner_radius(CornerRadius::same(14)).inner_margin(Margin::same(22));
        let enter = ctx.input(|i| i.key_pressed(Key::Enter) && !i.modifiers.shift);
        let rename_sheet = matches!(m, Modal::RenameSheet(..));
        let resp = egui::Modal::new(Id::unique("modal")).frame(frame).show(ctx, |ui| {
            ui.set_min_width(380.0);
            match &mut m {
                Modal::RenameBook(t) | Modal::RenameSheet(_, t) | Modal::RenameFile(_, t) => {
                    let title = if rename_sheet { "Rename sheet" } else { "Rename" };
                    ui.label(RichText::new(title).font(bold(18.0)));
                    ui.add_space(10.0);
                    let r = crate::bidi::text_edit(ui, t, font(14.0), false, "rename", |te| te.desired_width(340.0).margin(Margin::symmetric(10, 7)));
                    if !r.has_focus() && ui.memory(|m| m.focused().is_none()) {
                        r.request_focus();
                    }
                    ui.add_space(14.0);
                    let ok = dialog_buttons(ui, pal, "OK", &mut keep) || enter;
                    if ok {
                        let m2 = std::mem::replace(&mut m, Modal::Help);
                        keep = false;
                        action = Some(Box::new(move |app: &mut App| match m2 {
                            Modal::RenameBook(t) if !t.trim().is_empty() => app.rename_book(t.trim().to_string()),
                            Modal::RenameSheet(id, t) if !t.trim().is_empty() => app.rename_sheet(id, t.trim().to_string()),
                            Modal::RenameFile(id, t) if !t.trim().is_empty() => {
                                let t = t.trim().to_string();
                                app.spawn(move |api| Msg::FileDone(api.rename_file(&id, &t).map(|_| "Renamed.".into()), None));
                            }
                            _ => {}
                        }));
                    }
                }
                Modal::Resize { rows, px } => {
                    let what = if *rows { "rows" } else { "columns" };
                    ui.label(RichText::new(format!("Resize {what}")).font(bold(18.0)));
                    ui.add_space(8.0);
                    let dim = if *rows { "Height" } else { "Width" };
                    ui.label(RichText::new(format!("{dim} of the selected {what} in pixels (default {}):", if *rows { 21 } else { 100 })).color(pal.dim));
                    ui.add_space(6.0);
                    let r = ui.add(egui::TextEdit::singleline(px).desired_width(120.0).margin(Margin::symmetric(10, 7)));
                    if !r.has_focus() && ui.memory(|m| m.focused().is_none()) {
                        r.request_focus();
                    }
                    ui.add_space(14.0);
                    if (dialog_buttons(ui, pal, "OK", &mut keep) || enter)
                        && let Ok(n) = px.trim().parse::<f32>()
                        && (2.0..=2000.0).contains(&n) {
                            keep = false;
                            let rows = *rows;
                            action = Some(Box::new(move |app: &mut App| app.resize_to(rows, n.round())));
                        }
                }
                Modal::Cf(e, err) => {
                    let rules = self.doc.as_ref().and_then(|d| d.grid().map(|g| g.cf_rules.clone())).unwrap_or_default();
                    let dims = self.doc.as_ref().map(|d| d.dims()).unwrap_or((1000, 26));
                    match crate::cf::cf_ui(ui, pal, e, &rules, dims, &mut self.settings.custom_colors, err) {
                        Some(crate::cf::CfAction::Close) => keep = false,
                        Some(crate::cf::CfAction::Delete(i)) => self.delete_cf_rule(i),
                        Some(crate::cf::CfAction::Add) => match self.add_cf_rule(e) {
                            Ok(()) => {
                                *err = None;
                                e.v1.clear();
                                e.v2.clear();
                            }
                            Err(m) => *err = Some(m),
                        },
                        None => {}
                    }
                }
                Modal::Commands(q, sel) => {
                    ui.label(RichText::new("Search the menus").font(bold(18.0)));
                    ui.add_space(8.0);
                    let (down, up) = ui.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, Key::ArrowDown), i.consume_key(egui::Modifiers::NONE, Key::ArrowUp)));
                    let r = ui.add(egui::TextEdit::singleline(q).desired_width(380.0).margin(Margin::symmetric(10, 7)).hint_text("Bold, freeze, borders…"));
                    if !r.has_focus() && ui.memory(|m| m.focused().is_none()) {
                        r.request_focus();
                    }
                    if r.changed() {
                        *sel = 0;
                    }
                    let found = crate::menus::search_commands(q);
                    if !found.is_empty() {
                        if down {
                            *sel = (*sel + 1).min(found.len() - 1);
                        }
                        if up {
                            *sel = sel.saturating_sub(1);
                        }
                    }
                    ui.add_space(6.0);
                    let mut run: Option<fn(&mut App)> = None;
                    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                        for (i, (name, keys, f)) in found.iter().enumerate() {
                            let b = ui.add(Button::selectable(i == *sel, *name).shortcut_text(RichText::new(*keys).color(pal.dim)).min_size(vec2(380.0, 26.0)));
                            if i == *sel && (down || up) {
                                b.scroll_to_me(None);
                            }
                            if b.clicked() {
                                run = Some(*f);
                            }
                        }
                        if found.is_empty() {
                            ui.label(RichText::new("No matching commands").color(pal.dim));
                        }
                    });
                    if enter && let Some((_, _, f)) = found.get(*sel) {
                        run = Some(*f);
                    }
                    if ui.input(|i| i.key_pressed(Key::Escape)) {
                        keep = false;
                    }
                    if let Some(f) = run {
                        keep = false;
                        action = Some(Box::new(move |app: &mut App| f(app)));
                    }
                }
                Modal::NumberFormat(p) => {
                    ui.label(RichText::new("Custom number format").font(bold(18.0)));
                    ui.add_space(8.0);
                    let r = crate::bidi::text_edit(ui, p, font(14.0), false, "numfmt", |t| t.desired_width(340.0).margin(Margin::symmetric(10, 7)).hint_text("#,##0.00"));
                    if !r.has_focus() && ui.memory(|m| m.focused().is_none()) {
                        r.request_focus();
                    }
                    // a preview with the active cell's number, like Google's
                    let n = self.doc.as_ref().and_then(|d| d.grid().and_then(|g| g.get(d.anchor.0, d.anchor.1)).and_then(crate::visuals::cell_number)).unwrap_or(1235.5);
                    let kind = if p.chars().any(|c| matches!(c.to_ascii_lowercase(), 'y' | 'd' | 'h' | 's')) { "DATE" } else { "NUMBER" };
                    let prev = crate::numfmt::format(n, kind, p).unwrap_or_default();
                    ui.add_space(6.0);
                    crate::bidi::label(ui, RichText::new(format!("Preview: {}", crate::bidi::isolate(&prev))).color(pal.dim));
                    ui.add_space(8.0);
                    egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                        for ex in ["#,##0.00", "0.00%", "\"$\"#,##0.00", "#,##0.00;(#,##0.00)", "0.00E+00", "M/d/yyyy", "dddd, mmmm d, yyyy", "h:mm am/pm", "[h]:mm:ss", "0000"] {
                            let shown = crate::numfmt::format(n, if ex.contains('y') || ex.contains('h') { "DATE" } else { "NUMBER" }, ex).unwrap_or_default();
                            if ui.add(Button::new(ex).frame(false).shortcut_text(RichText::new(shown).color(pal.dim)).min_size(vec2(ui.available_width(), 24.0))).clicked() {
                                *p = ex.to_string();
                            }
                        }
                    });
                    ui.add_space(14.0);
                    if (dialog_buttons(ui, pal, "Apply", &mut keep) || enter) && !p.trim().is_empty() {
                        keep = false;
                        let pat = p.trim().to_string();
                        let kind = kind.to_string();
                        action = Some(Box::new(move |app: &mut App| app.format(crate::ops::FmtChange::Number(kind, pat))));
                    }
                }
                Modal::DeleteSheet(id) => {
                    let id = *id;
                    let name = self.doc.as_ref().and_then(|d| d.book.sheet(id)).map(|s| s.title.clone()).unwrap_or_default();
                    ui.label(RichText::new("Delete sheet?").font(bold(18.0)));
                    ui.add_space(8.0);
                    crate::bidi::label(ui, format!("\"{}\" and everything in it will be deleted. You can't undo this here.", crate::bidi::isolate(&name)));
                    ui.add_space(14.0);
                    if dialog_buttons(ui, pal, "Delete", &mut keep) || enter {
                        keep = false;
                        action = Some(Box::new(move |app: &mut App| app.delete_sheet(id)));
                    }
                }
                Modal::TrashFile(id, name) => {
                    ui.label(RichText::new("Move to trash?").font(bold(18.0)));
                    ui.add_space(8.0);
                    crate::bidi::label(ui, format!("\"{}\" will be moved to your Google Drive trash.", crate::bidi::isolate(name)));
                    ui.add_space(14.0);
                    if dialog_buttons(ui, pal, "Move to trash", &mut keep) || enter {
                        keep = false;
                        let id = id.clone();
                        action = Some(Box::new(move |app: &mut App| {
                            let id2 = id.clone();
                            app.home.files.retain(|f| f.id != id);
                            app.spawn(move |api| {
                                Msg::FileDone(api.trash_file(&id2).map(|_| "Moved to trash.".into()), Some(FileUndo::Untrash(id2)))
                            });
                        }));
                    }
                }
                Modal::Note { r, c, text } => {
                    ui.label(RichText::new(format!("Note on {}{}", col_name(*c), *r + 1)).font(bold(18.0)));
                    ui.add_space(10.0);
                    let resp = crate::bidi::text_edit(ui, text, font(14.0), true, "note", |te| te.desired_width(360.0).desired_rows(5).margin(Margin::symmetric(10, 7)));
                    if ui.memory(|m| m.focused().is_none()) {
                        resp.request_focus();
                    }
                    ui.add_space(14.0);
                    let mut remove = false;
                    ui.horizontal(|ui| {
                        if ui.button("Remove note").clicked() {
                            remove = true;
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add(Button::new(RichText::new("Save").color(pal.on_accent)).fill(pal.accent)).clicked() {
                                keep = false;
                            }
                            if ui.button("Cancel").clicked() {
                                keep = false;
                                remove = false;
                                *text = String::from("\u{0}");
                            }
                        });
                    });
                    if remove {
                        text.clear();
                        keep = false;
                    }
                    if !keep && text.as_str() != "\u{0}" {
                        let (r, c, t) = (*r, *c, text.clone());
                        action = Some(Box::new(move |app: &mut App| app.set_note(r, c, t)));
                    }
                }
                Modal::Link { text, url } => {
                    ui.label(RichText::new("Insert link").font(bold(18.0)));
                    ui.add_space(10.0);
                    ui.label(RichText::new("Text").color(pal.dim));
                    crate::bidi::text_edit(ui, text, font(14.0), false, "ltext", |te| te.desired_width(360.0).margin(Margin::symmetric(10, 7)));
                    ui.label(RichText::new("Link").color(pal.dim));
                    let r = ui.add(egui::TextEdit::singleline(url).desired_width(360.0).margin(Margin::symmetric(10, 7)).hint_text("https://"));
                    if ui.memory(|m| m.focused().is_none()) {
                        r.request_focus();
                    }
                    ui.add_space(14.0);
                    if dialog_buttons(ui, pal, "Apply", &mut keep) || enter {
                        keep = false;
                        let (t, u) = (text.clone(), url.trim().to_string());
                        action = Some(Box::new(move |app: &mut App| app.insert_link(t, u)));
                    }
                }
                Modal::Replace { find, replace, match_case, whole, formulas } => {
                    ui.label(RichText::new("Find and replace").font(bold(18.0)));
                    ui.add_space(10.0);
                    egui::Grid::new("fr").num_columns(2).spacing(vec2(10.0, 8.0)).show(ui, |ui| {
                        ui.label("Find");
                        let r = crate::bidi::text_edit(ui, find, font(14.0), false, "find_r", |te| te.desired_width(280.0).margin(Margin::symmetric(10, 7)));
                        if ui.memory(|m| m.focused().is_none()) {
                            r.request_focus();
                        }
                        ui.end_row();
                        ui.label("Replace with");
                        crate::bidi::text_edit(ui, replace, font(14.0), false, "repl", |te| te.desired_width(280.0).margin(Margin::symmetric(10, 7)));
                        ui.end_row();
                    });
                    ui.add_space(6.0);
                    ui.checkbox(match_case, "Match case");
                    ui.checkbox(whole, "Match entire cell contents");
                    ui.checkbox(formulas, "Also search within formulas");
                    ui.label(RichText::new("Replaces in the current sheet. Undo (Ctrl+Z) works.").size(12.0).color(pal.dim));
                    ui.add_space(14.0);
                    if dialog_buttons(ui, pal, "Replace all", &mut keep) && !find.is_empty() {
                        keep = false;
                        let (f, r, mc, w, fo) = (find.clone(), replace.clone(), *match_case, *whole, *formulas);
                        action = Some(Box::new(move |app: &mut App| app.replace_all(f, r, mc, w, fo)));
                    }
                }
                Modal::Settings => self.settings_ui(ui, &mut keep),
                Modal::Script(sm) => {
                    let (k, a) = self.script_modal(ui, sm, enter);
                    keep = k;
                    action = a;
                }
                Modal::Dropdown { items, range, use_range } => {
                    let (k, a) = self.dropdown_modal(ui, items, range, use_range);
                    keep = k;
                    action = a;
                }
                Modal::Unsaved => {
                    let n = self.sync.queued.load(Ordering::Relaxed);
                    ui.label(RichText::new("Some changes aren't saved yet").font(bold(18.0)));
                    ui.add_space(8.0);
                    ui.label(format!(
                        "You're offline, so {} waiting to be saved to Google. Keep the app open and they'll be saved as soon as the connection is back.",
                        if n == 1 { "1 change is".to_string() } else { format!("{n} changes are") }
                    ));
                    ui.add_space(14.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(Button::new(RichText::new("Keep open").color(pal.on_accent)).fill(pal.accent)).clicked() {
                            keep = false;
                        }
                        if ui.button("Close and lose them").clicked() {
                            keep = false;
                            action = Some(Box::new(|app: &mut App| {
                                app.quit = true;
                                app.ctx.request_repaint();
                            }));
                        }
                    });
                    if self.sync.queued.load(Ordering::Relaxed) == 0 {
                        keep = false; // everything got saved meanwhile
                    }
                }
                Modal::Help => {
                    help_ui(ui, pal);
                    ui.add_space(10.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Close").clicked() {
                            keep = false;
                        }
                    });
                }
            }
        });
        if resp.should_close() || ctx.input(|i| i.key_pressed(Key::Escape)) {
            keep = false;
            action = None;
            if matches!(m, Modal::Script(crate::extensions::ScriptModal::Granting { .. })) {
                self.cancel_grant();
            }
        }
        if keep {
            self.modal = Some(m);
        }
        if let Some(a) = action {
            a(self);
        }
    }

    fn settings_ui(&mut self, ui: &mut egui::Ui, keep: &mut bool) {
        let pal = self.pal;
        ui.label(RichText::new("Settings").font(bold(18.0)));
        ui.add_space(10.0);
        let before = self.settings.clone();
        ui.horizontal(|ui| {
            ui.label("Theme");
            for (t, l) in [(ThemePref::System, "System"), (ThemePref::Light, "Light"), (ThemePref::Dark, "Dark")] {
                if ui.selectable_label(self.settings.theme == t, l).clicked() {
                    self.settings.theme = t;
                    apply_theme(&self.ctx, t);
                }
            }
        });
        ui.add_space(4.0);
        ui.checkbox(&mut self.settings.show_formulas, "Show formulas instead of results (Ctrl+`)");
        ui.checkbox(&mut self.settings.auto_fit, "Stretch columns and rows to fit their text");
        ui.checkbox(&mut self.settings.web_images, "Show pictures in IMAGE() cells").on_hover_text("Downloads them straight from the web address in the cell. Addresses on your PC or local network are never contacted.");
        ui.checkbox(&mut self.settings.check_updates, "Tell me when a new version is out").on_hover_text("Checks GitHub once a day. Nothing about you or your spreadsheets is sent.");
        self.start_setting(ui);
        ui.horizontal(|ui| {
            ui.label("Check for other people's changes every");
            egui::ComboBox::from_id_salt("refresh")
                .selected_text(match self.settings.auto_refresh_secs {
                    0 => "never".to_string(),
                    s => format!("{s} s"),
                })
                .show_ui(ui, |ui| {
                    for s in [10, 30, 60, 300, 0] {
                        let l = if s == 0 { "never".into() } else { format!("{s} s") };
                        ui.selectable_value(&mut self.settings.auto_refresh_secs, s, l);
                    }
                });
        });
        ui.add_space(10.0);
        ui.label(RichText::new(format!("Settings are stored in {}", config::data_dir().display())).size(12.0).color(pal.dim));
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if !self.demo && matches!(self.auth, AuthState::Ready) && ui.button("Sign out").clicked() {
                *keep = false;
                self.modal = None;
                self.sign_out();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(Button::new(RichText::new("Done").color(pal.on_accent)).fill(pal.accent)).clicked() {
                    *keep = false;
                }
            });
        });
        if before.theme != self.settings.theme || before.show_formulas != self.settings.show_formulas || before.auto_fit != self.settings.auto_fit || before.start != self.settings.start || before.auto_refresh_secs != self.settings.auto_refresh_secs || before.web_images != self.settings.web_images || before.check_updates != self.settings.check_updates {
            self.settings.save();
        }
    }

    pub fn set_note(&mut self, r: usize, c: usize, text: String) {
        let Some(d) = self.doc.as_ref() else { return };
        let sheet = d.sheet;
        let Some(snap) = self.restore_op(Range::cell(r, c)) else { return };
        let req = json!({"updateCells": {
            "range": Range::cell(r, c).grid(sheet),
            "rows": [{"values": [{"note": text}]}],
            "fields": "note",
        }});
        let d = self.doc.as_mut().unwrap();
        if let Some(g) = d.book.sheet_mut(sheet).and_then(|s| s.grid.as_mut()) {
            g.get_mut(r, c).note = if text.is_empty() { None } else { Some(text.clone()) };
        }
        self.perform(vec![Op::Batch { requests: vec![req], local: Local::None }], vec![snap], false);
    }

    pub fn insert_link(&mut self, text: String, url: String) {
        let Some(d) = self.doc.as_ref() else { return };
        let (r, c) = d.anchor;
        if url.is_empty() {
            return;
        }
        let url = url.trim().to_string();
        let url = if url.contains("://") || url.starts_with("mailto:") || url.starts_with('#') { url } else { format!("https://{url}") };
        let label = if text.trim().is_empty() { url.clone() } else { text };
        let f = format!("=HYPERLINK(\"{}\",\"{}\")", url.replace('"', "\"\""), label.replace('"', "\"\""));
        self.set_values(r, c, vec![vec![f]]);
        if let Some(cell) = self.doc.as_mut().and_then(|d| {
            let s = d.sheet;
            d.book.sheet_mut(s).and_then(|s| s.grid.as_mut())
        }) {
            let cell = cell.get_mut(r, c);
            cell.shown = label;
            cell.link = Some(url);
        }
    }

    pub fn replace_all(&mut self, find: String, replacement: String, match_case: bool, whole: bool, formulas: bool) {
        let Some(d) = self.doc.as_ref() else { return };
        let sheet = d.sheet;
        let (rows, cols) = d.grid().map(|g| g.used()).unwrap_or((0, 0));
        if self.demo {
            // done here, with the same options Google's findReplace takes, as one undo step
            let range = Range { r0: 0, c0: 0, r1: rows.max(1), c1: cols.max(1) };
            let Some(before) = d.grid().map(|g| ops::snapshot(g, range)) else { return };
            let mut after = before.clone();
            let mut n = 0;
            for c in after.iter_mut().flatten() {
                let text = if c.input.is_empty() { c.shown.clone() } else { c.input.clone() };
                if text.starts_with('=') && !formulas {
                    continue;
                }
                let (t, k) = crate::cleanup::replace_text(&text, &find, &replacement, match_case, whole);
                if k > 0 {
                    n += k;
                    c.input = t.clone();
                    c.shown = t.clone();
                    c.uval = Some(json!({"stringValue": t}));
                    c.runs = None;
                }
            }
            if n == 0 {
                self.notify("Nothing found to replace.".into());
                return;
            }
            self.perform(vec![Op::Restore { sheet, range, cells: after }], vec![Op::Restore { sheet, range, cells: before }], false);
            self.notify(format!("Replaced {n} occurrence{}.", if n == 1 { "" } else { "s" }));
            return;
        }
        let Some(snap) = self.restore_op(Range { r0: 0, c0: 0, r1: rows.max(1), c1: cols.max(1) }) else { return };
        let req = json!({"findReplace": {
            "find": find, "replacement": replacement, "matchCase": match_case, "matchEntireCell": whole,
            "includeFormulas": formulas, "sheetId": sheet,
        }});
        let d = self.doc.as_mut().unwrap();
        d.undo.push(Step { undo: vec![snap], redo: vec![Op::Batch { requests: vec![req.clone()], local: Local::None }], sheet, sel: d.sel(), reload_meta: false });
        d.redo.clear();
        d.edit_gen += 1;
        let book = d.book.id.clone();
        self.spawn(move |api| {
            Msg::Replaced(api.batch(&book, vec![req]).map(|v| {
                let n = v["replies"][0]["findReplace"]["occurrencesChanged"].as_i64().unwrap_or(0);
                if n == 0 { "Nothing found to replace.".to_string() } else { format!("Replaced {n} occurrence{}.", if n == 1 { "" } else { "s" }) }
            }))
        });
    }
}

/// Ends the cell edit. `save` = keep the typed text (caller then writes it).
pub fn commit_edit(d: &mut Doc, save: bool) -> Option<(usize, usize, String)> {
    let e = d.edit.take()?;
    if save && e.text != e.orig && e.sheet == d.sheet {
        Some((e.r, e.c, e.text))
    } else {
        None
    }
}

/// The runs (start..end) of rows or columns hidden by hand; rows a filter hides don't count.
pub fn hidden_runs(g: &Grid, rows: bool) -> Vec<(usize, usize)> {
    let filtered: Vec<usize> = if rows { g.filter.as_ref().map(|f| f.hidden_rows.iter().map(|h| h.0).collect()).unwrap_or_default() } else { vec![] };
    let v = if rows { &g.row_h } else { &g.col_w };
    let mut out: Vec<(usize, usize)> = vec![];
    for (i, px) in v.iter().enumerate() {
        if *px == 0.0 && !filtered.contains(&i) {
            match out.last_mut() {
                Some(last) if last.1 == i => last.1 = i + 1,
                _ => out.push((i, i + 1)),
            }
        }
    }
    out
}

/// Sorts rows by their `k`th cell the way Google does: numbers (by value) before text, text
/// without regard to case, and empty cells always last, whichever the direction.
pub fn sort_rows(rows: &mut [Vec<Cell>], k: usize, asc: bool) {
    use std::cmp::Ordering;
    fn num(c: &Cell) -> Option<f64> {
        let raw = |s: &str| s.trim().replace([',', '$', '€', '£', '₪', '%'], "").parse::<f64>().ok();
        let v = raw(&c.input).or_else(|| raw(&c.shown))?;
        // "15%" typed shows as 15% but is 0.15
        Some(if c.input.trim_end().ends_with('%') { v / 100.0 } else { v })
    }
    rows.sort_by(|a, b| {
        let (x, y) = (a.get(k), b.get(k));
        let empty = |c: Option<&Cell>| c.is_none_or(|c| c.shown.trim().is_empty());
        match (empty(x), empty(y)) {
            (true, true) => return Ordering::Equal,
            (true, false) => return Ordering::Greater,
            (false, true) => return Ordering::Less,
            _ => {}
        }
        let (x, y) = (x.unwrap(), y.unwrap());
        let o = match (num(x), num(y)) {
            (Some(p), Some(q)) => p.partial_cmp(&q).unwrap_or(Ordering::Equal),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            _ => x.shown.to_lowercase().cmp(&y.shown.to_lowercase()),
        };
        if asc { o } else { o.reverse() }
    });
}

pub fn dialog_buttons(ui: &mut egui::Ui, pal: Pal, ok: &str, keep: &mut bool) -> bool {
    let mut clicked = false;
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), Layout::right_to_left(Align::Center), |ui| {
        if ui.add(Button::new(RichText::new(ok).color(pal.on_accent)).fill(pal.accent)).clicked() {
            clicked = true;
        }
        if ui.button("Cancel").clicked() {
            *keep = false;
        }
    });
    clicked
}

fn help_ui(ui: &mut egui::Ui, pal: Pal) {
    ui.label(RichText::new("Keyboard shortcuts").font(bold(18.0)));
    ui.add_space(8.0);
    let rows = [
        ("Arrows / Tab / Enter", "Move · Enter edits the cell"),
        ("Shift + arrows", "Extend the selection"),
        ("Ctrl + click / drag", "Select more cells or ranges"),
        ("Tab, Tab… then Enter", "Next row, back in the column you started"),
        ("Ctrl + arrows", "Jump to the edge of the data"),
        ("Ctrl + Home / End", "First / last cell"),
        ("Type / F2 / double-click", "Edit (Esc cancels, Alt+Enter new line)"),
        ("Delete", "Clear contents"),
        ("Ctrl + C / X / V", "Copy / cut / paste (Ctrl+Shift+V: values only, Ctrl+Alt+V: format only)"),
        ("Ctrl + Backspace", "Show the active cell"),
        ("Drag a selection's edge", "Move the cells"),
        ("Drag selected row / column headers", "Move the rows / columns"),
        ("Ctrl + Alt + = / −", "Insert / delete rows (columns if whole columns are selected)"),
        ("Alt + ↓", "Open a cell's dropdown list"),
        ("Ctrl + Z / Y", "Undo / redo"),
        ("Ctrl + B / I / U", "Bold / italic / underline"),
        ("Alt + Shift + 5", "Strikethrough"),
        ("Ctrl + Shift + L / E / R", "Align left / center / right"),
        ("Ctrl + Shift + 1 / 2 / 3 / 4 / 5 / 6", "Number / time / date / currency / percent / scientific"),
        ("Ctrl + Shift + 7", "Outer border"),
        ("Alt + Shift + 1 / 2 / 3 / 4", "Top / right / bottom / left border"),
        ("Alt + Shift + 6", "Clear borders"),
        ("Ctrl + \\", "Clear formatting"),
        ("Ctrl + D / R", "Fill down / right"),
        ("Ctrl + A", "Select all"),
        ("Shift + Space / Ctrl + Space", "Select row / column"),
        ("Ctrl + F / H", "Find / find and replace"),
        ("Ctrl + K · Shift + F2", "Insert link · note"),
        ("Ctrl + ; / Ctrl + Shift + ;", "Insert today's date / the time"),
        ("Tab / Enter (typing a formula)", "Insert the suggested function"),
        ("F4 (typing a formula)", "Switch the reference between A1, $A$1, A$1 and $A1"),
        ("Ctrl + Shift + Enter (typing a formula)", "Make it an ARRAYFORMULA"),
        ("Alt + /", "Search the menus"),
        ("Ctrl + `", "Show formulas"),
        ("Ctrl + PgUp / PgDn", "Previous / next sheet"),
        ("Shift + F11", "New sheet"),
        ("Ctrl + + / − / 0, Ctrl + wheel", "Zoom"),
        ("F5", "Reload from Google"),
    ];
    egui::ScrollArea::vertical().max_height((ui.ctx().content_rect().height() - 200.0).max(200.0)).show(ui, |ui| {
        egui::Grid::new("help").num_columns(2).spacing(vec2(24.0, 6.0)).show(ui, |ui| {
            for (k, v) in rows {
                ui.label(RichText::new(k).font(bold(13.0)));
                ui.label(RichText::new(v).color(pal.dim));
                ui.end_row();
            }
        });
    });
}

pub fn apply_theme(ctx: &egui::Context, t: ThemePref) {
    ctx.set_theme(match t {
        ThemePref::System => egui::ThemePreference::System,
        ThemePref::Light => egui::ThemePreference::Light,
        ThemePref::Dark => egui::ThemePreference::Dark,
    });
}

/// Wrapped text that shows Hebrew / mixed lines in the right order.
pub fn bidi_label(ui: &mut egui::Ui, text: &str, color: Color32) {
    let w = ui.available_width().max(40.0);
    crate::bidi::Reading { width: w, rows: 30, ..crate::bidi::Reading::new(text, egui::TextFormat::simple(font(13.0), color)) }.show(ui);
}

pub fn icon_button(ui: &mut egui::Ui, ic: &str, tip: &str) -> egui::Response {
    ui.add(Button::new(RichText::new(ic).size(15.0)).frame(false).corner_radius(CornerRadius::same(18)).min_size(vec2(34.0, 34.0)))
        .on_hover_text(tip)
}

/// The link if it's safe to hand to Windows: http(s) or mailto only. Anything else (a local path,
/// a `\\server\share`, `file:`, or a protocol handler that starts a program) could start a program.
pub fn safe_link(link: &str) -> Option<&str> {
    let link = link.trim();
    let lower = link.to_ascii_lowercase();
    let ok = (lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("mailto:"))
        && !link.chars().any(|c| c.is_control());
    ok.then_some(link)
}

/// The app logo: the window icon, drawn at the logo's exact pixel size so it stays sharp.
pub fn logo(ui: &mut egui::Ui, size: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), egui::Sense::click());
    let px = (size * ui.ctx().pixels_per_point()).round().max(1.0) as usize;
    let id = egui::Id::unique(("sheets-logo", px));
    let tex = ui.ctx().data_mut(|d| d.get_temp::<egui::TextureHandle>(id)).unwrap_or_else(|| {
        let (rgba, w, h) = crate::icon::rgba(px);
        let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
        let t = ui.ctx().load_texture(format!("sheets-logo-{px}"), img, egui::TextureOptions::LINEAR);
        ui.ctx().data_mut(|d| d.insert_temp(id, t.clone()));
        t
    });
    ui.painter().image(tex.id(), rect, egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    resp
}

impl crate::backend::App for App {
    fn logic(&mut self, ctx: &egui::Context) {
        while let Ok(m) = self.rx.try_recv() {
            self.handle(m);
        }
        self.focused = ctx.input(|i| i.focused);
        // pick up other people's edits
        let secs = self.settings.auto_refresh_secs;
        if secs > 0 && !self.demo && self.focused {
            if let Some(d) = self.doc.as_ref()
                && d.writes == 0 && d.edit.is_none() && d.drag.is_none() && d.loading.is_empty() && d.last_fetch.elapsed() > Duration::from_secs(secs as u64) {
                    self.reload();
                }
            ctx.request_repaint_after(Duration::from_secs(secs as u64));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.pal = theme::pal(ctx.global_style().visuals.dark_mode);
        if theme::sync_cell_fonts(&ctx) {
            // sizes worked out with the stand-in font
            self.measure_cache.clear();
            if let Some(d) = self.doc.as_mut() {
                for s in d.book.sheets.iter_mut() {
                    if let Some(g) = s.grid.as_mut() {
                        g.fit = None;
                    }
                }
            }
        }
        // the spreadsheet's name on the window and its taskbar button
        let title = match &self.doc {
            Some(d) if !d.book.title.is_empty() => format!("{} - Sheets", d.book.title),
            _ => "Sheets".into(),
        };
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
        match self.auth {
            AuthState::Ready => {
                if self.doc.is_some() {
                    self.book_ui(ui);
                } else if let Some(id) = self.opening.clone().filter(|id| !id.is_empty()) {
                    self.opening_ui(ui, &id);
                } else {
                    self.home_ui(ui);
                }
            }
            _ => self.login_ui(ui),
        }
        self.notice_ui(&ctx);
        self.modal_ui(&ctx);
        self.toast_ui(&ctx);
        self.update_ui(&ctx);
    }

    fn placement(&self) -> Option<crate::backend::Placement> {
        self.settings.window
    }

    fn save_placement(&mut self, p: crate::backend::Placement) {
        self.settings.window = Some(p);
    }

    fn on_exit(&mut self) {
        self.remember_tab();
        self.flush_pending_edit();
        self.settings.save();
        if self.quit {
            return;
        }
        // give queued writes a moment to reach Google
        let deadline = Instant::now() + Duration::from_secs(15);
        while self.sync.queued.load(Ordering::Relaxed) > 0 && !self.sync.offline.load(Ordering::Relaxed) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn can_close(&mut self) -> bool {
        if let Some(d) = self.doc.as_mut() {
            commit_edit(d, false);
        }
        self.flush_pending_edit();
        if self.quit || self.sync.queued.load(Ordering::Relaxed) == 0 || !self.sync.offline.load(Ordering::Relaxed) {
            return true;
        }
        self.modal = Some(Modal::Unsaved);
        false
    }

    fn wants_exit(&self) -> bool {
        self.quit
    }
}
