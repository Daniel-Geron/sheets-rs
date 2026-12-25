//! Extensions: the spreadsheet's Apps Script project (custom menus, macros, running functions),
//! asking Google for extra permissions, and desktop shortcuts.

use crate::api::{self, API_OFF, NEED_SCOPE, SCRIPT_SETUP, SCRIPT_USER_OFF};
use crate::app::{App, Modal, Msg};
use crate::auth::{self, Grant};
use crate::bidi;
use crate::script::{self, MenuItem, RunOutcome, Script};
use crate::theme::{bold, icon};
use egui::{self, Align, Button, Layout, RichText};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

pub const PLAY: &str = "\u{E768}";
pub const CODE: &str = "\u{E943}";

#[derive(Default)]
pub enum ScriptState {
    /// no script connected to this spreadsheet
    #[default]
    None,
    /// connected, but the sign-in can't read scripts yet
    NeedsAccess,
    Loading,
    Ready(Script),
    Failed(String),
}

/// What to do once Google grants the extra permissions.
pub enum AfterGrant {
    LoadScript,
    Run(String),
}

pub enum ScriptModal {
    Connect { text: String },
    /// one-time setup Google requires before an outside app can run a script
    Setup,
    UserOff,
    /// a function that shows dialogs: offer the browser
    ConfirmRun { func: String },
    Failed { func: String, message: String, trace: Vec<(String, i64)> },
    Result { func: String, text: String },
    Granting { why: String },
}

/// Script runs and loads, as background messages.
pub enum ScriptMsg {
    Loaded { book: String, result: Result<Script, String> },
    Ran { book: String, func: String, result: Result<RunOutcome, String> },
    Granted(Result<Grant, String>),
}

impl App {
    // ------------------------------------------------------------------ permissions

    pub fn has_scope(&self, s: &str) -> bool {
        auth::BASE_SCOPES.contains(&s) || self.settings.scopes.iter().any(|x| x == s)
    }

    /// Opens the browser to ask Google for more permissions, then continues with `then`.
    pub fn grant(&mut self, extra: Vec<String>, why: String, then: AfterGrant) {
        let Some(client) = self.client.clone() else { return };
        let mut all = self.settings.scopes.clone();
        for s in extra {
            if !all.contains(&s) {
                all.push(s);
            }
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let c2 = cancel.clone();
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        let api = self.api.clone();
        std::thread::spawn(move || {
            let email = api.and_then(|a| a.email().ok());
            let r = auth::sign_in(&client, &c2, &all, email.as_deref());
            let _ = tx.send(Msg::Script(ScriptMsg::Granted(r)));
            ctx.request_repaint();
        });
        self.regrant = Some(cancel);
        self.after_grant = Some(then);
        self.modal = Some(Modal::Script(ScriptModal::Granting { why }));
    }

    pub fn cancel_grant(&mut self) {
        if let Some(c) = self.regrant.take() {
            c.store(true, Ordering::Relaxed);
        }
        self.after_grant = None;
    }

    /// Remembers what Google granted and keeps the new sign-in.
    pub fn accept_grant(&mut self, g: Grant) {
        if let Err(e) = auth::store_refresh_token(&g.refresh) {
            self.notify(e);
        }
        if !g.scopes.is_empty() {
            self.settings.scopes = g.scopes.clone();
            self.settings.save();
        }
        if let Some(client) = self.client.clone() {
            crate::auth::store_access(&g.access, g.expires_in);
            self.api = Some(Arc::new(api::Api::new(client, g.refresh, Some((g.access, g.expires_in)))));
        }
    }

    // ------------------------------------------------------------------ loading

    pub fn connect_script(&mut self, input: &str) -> bool {
        let Some(id) = script::id_from_input(input) else {
            self.notify("That doesn't look like an Apps Script link or script ID.".into());
            return false;
        };
        let Some(d) = self.doc.as_ref() else { return false };
        self.settings.scripts.insert(d.book.id.clone(), id);
        self.settings.save();
        self.load_script(true);
        true
    }

    pub fn disconnect_script(&mut self) {
        let Some(d) = self.doc.as_mut() else { return };
        self.settings.scripts.remove(&d.book.id);
        self.settings.save();
        d.script = ScriptState::None;
    }

    /// Reads the connected script. `ask`: open the browser for permission if needed
    /// (otherwise just show "needs access").
    pub fn load_script(&mut self, ask: bool) {
        if self.demo {
            return;
        }
        let can_read = self.has_scope(auth::SCRIPT_READ_SCOPE);
        let Some(d) = self.doc.as_mut() else { return };
        let Some(id) = self.settings.scripts.get(&d.book.id).cloned() else {
            d.script = ScriptState::None;
            return;
        };
        if !can_read {
            d.script = ScriptState::NeedsAccess;
            if ask {
                self.grant(
                    vec![auth::SCRIPT_READ_SCOPE.into()],
                    "Allow this app to read your Apps Script projects, so it can show your custom menus and macros.".into(),
                    AfterGrant::LoadScript,
                );
            }
            return;
        }
        d.script = ScriptState::Loading;
        let book = d.book.id.clone();
        self.spawn(move |api| Msg::Script(ScriptMsg::Loaded { book, result: api.script(&id) }));
    }

    // ------------------------------------------------------------------ running

    /// Runs a function from a menu, after checking it can work outside the browser.
    pub fn run_function(&mut self, func: &str) {
        if self.demo {
            self.notify(format!("Demo mode: with your Google account, this would run {func}() in Apps Script."));
            return;
        }
        let Some(d) = self.doc.as_ref() else { return };
        let ScriptState::Ready(s) = &d.script else { return };
        if s.func(func).is_some_and(|f| f.uses_ui) {
            self.modal = Some(Modal::Script(ScriptModal::ConfirmRun { func: func.to_string() }));
            return;
        }
        self.run_now(func.to_string());
    }

    pub fn run_now(&mut self, func: String) {
        let Some(d) = self.doc.as_ref() else { return };
        let ScriptState::Ready(s) = &d.script else { return };
        let mut missing: Vec<String> = s.scopes.iter().filter(|x| !self.has_scope(x)).cloned().collect();
        if !self.has_scope(auth::SCRIPT_READ_SCOPE) {
            missing.push(auth::SCRIPT_READ_SCOPE.into());
        }
        if !missing.is_empty() {
            let names: Vec<String> = missing.iter().map(|m| scope_name(m)).collect();
            self.grant(
                missing,
                format!("{}() needs permission to use: {}.", func, names.join(", ")),
                AfterGrant::Run(func),
            );
            return;
        }
        // save what's being typed and wait for queued edits, so the script sees them
        self.flush_pending_edit();
        let Some(d) = self.doc.as_mut() else { return };
        d.pending_run = Some(func);
        self.start_pending_run();
    }

    /// Starts a queued run once every edit has reached Google.
    pub fn start_pending_run(&mut self) {
        let Some(d) = self.doc.as_mut() else { return };
        if d.writes > 0 || d.running.is_some() {
            return;
        }
        let Some(func) = d.pending_run.take() else { return };
        let Some(id) = self.settings.scripts.get(&d.book.id).cloned() else { return };
        d.running = Some((func.clone(), Instant::now()));
        let book = d.book.id.clone();
        self.spawn(move |api| {
            let result = api.run_script(&id, &func);
            Msg::Script(ScriptMsg::Ran { book, func, result })
        });
    }

    pub fn handle_script(&mut self, m: ScriptMsg) {
        match m {
            ScriptMsg::Granted(r) => {
                self.regrant = None;
                if matches!(self.modal, Some(Modal::Script(ScriptModal::Granting { .. }))) {
                    self.modal = None;
                }
                let then = self.after_grant.take();
                match r {
                    Ok(g) => {
                        self.accept_grant(g);
                        match then {
                            Some(AfterGrant::LoadScript) => self.load_script(false),
                            Some(AfterGrant::Run(f)) => {
                                if !self.has_scope(auth::SCRIPT_READ_SCOPE) {
                                    self.notify("Google didn't grant every permission, so the script can't run.".into());
                                } else {
                                    self.run_now(f);
                                }
                            }
                            None => {}
                        }
                    }
                    Err(e) => self.notify(e),
                }
            }
            ScriptMsg::Loaded { book, result } => {
                let Some(d) = self.doc.as_mut().filter(|d| d.book.id == book) else { return };
                match result {
                    Ok(s) => {
                        let other = s.parent.as_deref().is_some_and(|p| p != book);
                        let (n_menus, title) = (s.menus.len() + usize::from(!s.macros.is_empty()), s.title.clone());
                        d.script = ScriptState::Ready(s);
                        if other {
                            self.notify(format!("\"{title}\" belongs to a different file. Its menus are shown anyway."));
                        } else if n_menus == 0 {
                            self.notify(format!("Connected \"{title}\". It has no custom menus; its functions are under Extensions."));
                        }
                    }
                    Err(e) => {
                        d.script = ScriptState::Failed(e.clone());
                        self.script_error(e, None);
                    }
                }
            }
            ScriptMsg::Ran { book, func, result } => {
                let Some(d) = self.doc.as_mut().filter(|d| d.book.id == book) else { return };
                d.running = None;
                // the script may have changed any tab: drop what's cached and reload
                d.edit_gen += 1;
                d.fetched_gen.clear();
                self.reload();
                match result {
                    Ok(RunOutcome::Done(None)) => self.notify(format!("{func} finished.")),
                    Ok(RunOutcome::Done(Some(text))) => {
                        if text.chars().count() <= 80 && !text.contains('\n') {
                            self.notify(format!("{func} finished: {text}"));
                        } else {
                            self.modal = Some(Modal::Script(ScriptModal::Result { func, text }));
                        }
                    }
                    Ok(RunOutcome::Failed { message, trace, .. }) => {
                        self.modal = Some(Modal::Script(ScriptModal::Failed { func, message, trace }));
                    }
                    Err(e) => self.script_error(e, Some(func)),
                }
                self.start_pending_run();
            }
        }
    }

    fn script_error(&mut self, e: String, func: Option<String>) {
        if e == SCRIPT_SETUP {
            self.modal = Some(Modal::Script(ScriptModal::Setup));
        } else if e == SCRIPT_USER_OFF {
            self.modal = Some(Modal::Script(ScriptModal::UserOff));
        } else if e == NEED_SCOPE {
            let msg = "Google says the script needs a permission this app didn't ask for. Add the script's scopes to \
                       \"oauthScopes\" in its appsscript.json (Project Settings → Show manifest), then try again."
                .to_string();
            match func {
                Some(func) => self.modal = Some(Modal::Script(ScriptModal::Failed { func, message: msg, trace: vec![] })),
                None => self.grant(
                    vec![auth::SCRIPT_READ_SCOPE.into()],
                    "Allow this app to read your Apps Script projects.".into(),
                    AfterGrant::LoadScript,
                ),
            }
        } else if e.starts_with(API_OFF) {
            self.api_notice = Some(e);
        } else {
            self.on_error(e);
        }
    }

    // ------------------------------------------------------------------ menus

    /// The script's own menus, shown next to the title like the browser's menu bar.
    /// Extensions and Help, then the script's own menus (Google puts custom menus after Help).
    pub fn script_menus(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let Some(d) = self.doc.as_ref() else { return };
        let menus = match &d.script {
            ScriptState::Ready(s) => s.menus.iter().filter(|m| !m.addon).cloned().collect::<Vec<_>>(),
            _ => vec![],
        };
        let mut run = None;
        self.extensions_menu(ui, &mut run);
        self.help_menu(ui);
        for m in &menus {
            crate::menus::bar_menu(ui, pal, &m.title, |ui| {
                ui.set_min_width(200.0);
                menu_items(ui, &m.items, &mut run);
            });
        }
        if let Some(f) = run {
            self.run_function(&f);
        }
    }

    fn extensions_menu(&mut self, ui: &mut egui::Ui, run: &mut Option<String>) {
        let pal = self.pal;
        let Some(d) = self.doc.as_ref() else { return };
        let url = d.book.url.clone();
        let mut action: crate::app::Action = None;
        let state = &d.script;
        crate::menus::bar_menu(ui, pal, "Extensions", |ui| {
            match state {
                ScriptState::None => {
                    if ui.button(format!("{CODE}  Connect Apps Script…")).clicked() {
                        action = Some(Box::new(|app: &mut App| app.modal = Some(Modal::Script(ScriptModal::Connect { text: String::new() }))));
                    }
                    ui.label(RichText::new("Shows the script's custom menus and macros\nhere, and runs them.").size(12.0).color(pal.dim));
                }
                ScriptState::NeedsAccess => {
                    if ui.button(format!("{}  Allow access to the script…", icon::LOCK)).clicked() {
                        action = Some(Box::new(|app: &mut App| app.load_script(true)));
                    }
                }
                ScriptState::Loading => {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().size(14.0));
                        ui.label("Loading the script…");
                    });
                }
                ScriptState::Failed(e) => {
                    ui.label(RichText::new(format!("Couldn't load the script:\n{e}")).size(12.0).color(pal.dim));
                    if ui.button(format!("{}  Try again", icon::REFRESH)).clicked() {
                        action = Some(Box::new(|app: &mut App| app.load_script(true)));
                    }
                }
                ScriptState::Ready(s) => {
                    bidi::label(ui, RichText::new(&s.title).font(bold(13.0)).color(pal.dim));
                    // add-on menus live here in the browser too
                    for m in s.menus.iter().filter(|m| m.addon) {
                        let title = if m.title.is_empty() { s.title.clone() } else { m.title.clone() };
                        ui.menu_button(bidi::wt(ui, title), |ui| menu_items(ui, &m.items, run));
                    }
                    if !s.macros.is_empty() {
                        ui.menu_button("Macros", |ui| {
                            for (name, f) in &s.macros {
                                if ui.button(bidi::wt(ui, name)).clicked() {
                                    *run = Some(f.clone());
                                }
                            }
                        });
                    }
                    let funcs: Vec<_> = s.runnable().cloned().collect();
                    ui.menu_button(format!("{PLAY}  Run a function"), |ui| {
                        ui.set_min_width(220.0);
                        if funcs.is_empty() {
                            ui.label(RichText::new("No functions found").color(pal.dim));
                        }
                        egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                            for f in &funcs {
                                let mut b = ui.button(bidi::wt(ui, format!("{}()", bidi::isolate(&f.name))));
                                if f.uses_ui {
                                    b = b.on_hover_text("Opens a dialog or sidebar, which only works in the browser");
                                } else if f.uses_active {
                                    b = b.on_hover_text("Uses the selected cells. Run from here, the selection is the top-left cell of the first sheet.");
                                }
                                if b.clicked() {
                                    *run = Some(f.name.clone());
                                }
                            }
                        });
                    });
                    let custom: Vec<String> = s.funcs.iter().filter(|f| f.custom).map(|f| f.name.clone()).collect();
                    if !custom.is_empty() {
                        ui.menu_button("Custom functions", |ui| {
                            ui.label(RichText::new("Click to type one into the cell").size(12.0).color(pal.dim));
                            for name in custom {
                                if ui.button(bidi::wt(ui, format!("{}(…)", bidi::isolate(&name)))).clicked() {
                                    action = Some(Box::new(move |app: &mut App| {
                                        if let Some(d) = app.doc.as_mut() {
                                            crate::grid::start_edit(d, Some(format!("={name}(")), false);
                                        }
                                    }));
                                }
                            }
                        });
                    }
                    ui.separator();
                    let editor = s.editor_url();
                    if ui.button(format!("{}  Open Apps Script editor", icon::OPEN)).clicked() {
                        let _ = open::that_detached(&editor);
                    }
                    if ui.button(format!("{}  Reload the script", icon::REFRESH)).clicked() {
                        action = Some(Box::new(|app: &mut App| app.load_script(true)));
                    }
                    if ui.button(format!("{}  Set up running from this app…", icon::SETTINGS)).clicked() {
                        action = Some(Box::new(|app: &mut App| app.modal = Some(Modal::Script(ScriptModal::Setup))));
                    }
                }
            }
            if !matches!(state, ScriptState::None)
                && ui.button(format!("{}  Disconnect the script", icon::CLOSE)).clicked() {
                    action = Some(Box::new(|app: &mut App| app.disconnect_script()));
                }
            ui.separator();
            if !url.is_empty() && ui.button(format!("{}  Open in browser (sidebars, add-ons)", icon::LINK)).clicked() {
                let _ = open::that_detached(&url);
            }
        });
        if let Some(a) = action {
            a(self);
        }
    }

    // ------------------------------------------------------------------ dialogs

    /// Draws a script dialog. Returns false to close it.
    pub fn script_modal(&mut self, ui: &mut egui::Ui, m: &mut ScriptModal, enter: bool) -> (bool, crate::app::Action) {
        let pal = self.pal;
        let mut keep = true;
        let mut action: crate::app::Action = None;
        let book_url = self.doc.as_ref().map(|d| d.book.url.clone()).unwrap_or_default();
        let script_url = self.doc.as_ref().and_then(|d| match &d.script {
            ScriptState::Ready(s) => Some(s.editor_url()),
            _ => None,
        });
        let accent = |t: &str| Button::new(RichText::new(t).color(pal.on_accent)).fill(pal.accent);
        ui.set_max_width(520.0);
        match m {
            ScriptModal::Connect { text } => {
                ui.label(RichText::new("Connect Apps Script").font(bold(18.0)));
                ui.add_space(8.0);
                ui.label("Google doesn't let apps look up a spreadsheet's script, so paste it once:");
                ui.add_space(4.0);
                ui.label("1.  Open this spreadsheet in your browser and choose Extensions → Apps Script.");
                ui.label("2.  Copy the address of the Apps Script tab that opens (or the Script ID from\n     ⚙ Project Settings) and paste it here.");
                ui.add_space(8.0);
                let r = ui.add(
                    egui::TextEdit::singleline(text)
                        .hint_text("https://script.google.com/home/projects/…/edit")
                        .desired_width(480.0)
                        .margin(egui::Margin::symmetric(10, 7)),
                );
                if ui.memory(|m| m.focused().is_none()) {
                    r.request_focus();
                }
                ui.add_space(4.0);
                ui.label(
                    RichText::new("The app then asks Google for permission to read your scripts (read-only).")
                        .size(12.0)
                        .color(pal.dim),
                );
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if !book_url.is_empty() && ui.button(format!("{}  Open in browser", icon::OPEN)).clicked() {
                        let _ = open::that_detached(&book_url);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add_enabled(!text.trim().is_empty(), accent("Connect")).clicked() || (enter && !text.trim().is_empty()) {
                            let t = text.clone();
                            keep = false;
                            action = Some(Box::new(move |app: &mut App| {
                                if !app.connect_script(&t) {
                                    app.modal = Some(Modal::Script(ScriptModal::Connect { text: t }));
                                }
                            }));
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                });
            }
            ScriptModal::Setup => {
                let number = self.client.as_ref().and_then(|c| script::project_number(&c.id)).unwrap_or_else(|| "(see Cloud Console)".into());
                ui.label(RichText::new("Run your script from this app").font(bold(18.0)));
                ui.add_space(8.0);
                ui.label("Google only lets an outside app run a script after two one-time changes in the script project. Nothing changes for the browser.");
                ui.add_space(10.0);
                ui.label(RichText::new("1.  Use this app's Cloud project").font(bold(14.0)));
                ui.label("In the Apps Script editor: ⚙ Project Settings → Google Cloud Platform (GCP) Project → Change project, and enter:");
                ui.horizontal(|ui| {
                    ui.add_space(18.0);
                    ui.label(RichText::new(&number).font(bold(16.0)).color(pal.accent));
                    if ui.button(format!("{}  Copy", icon::COPY)).clicked() {
                        ui.ctx().copy_text(number.clone());
                    }
                });
                ui.add_space(8.0);
                ui.label(RichText::new("2.  Deploy it as an API executable").font(bold(14.0)));
                ui.label("Deploy → New deployment → ⚙ Select type → API Executable. Set \"Who has access\" to Only myself, then Deploy.");
                ui.add_space(8.0);
                ui.label(RichText::new("3.  Turn on the Apps Script API").font(bold(14.0)));
                ui.horizontal_wrapped(|ui| {
                    ui.label("In the same Cloud project");
                    if ui.link("enable the Apps Script API").clicked() {
                        let _ = open::that_detached(format!("https://console.cloud.google.com/apis/library/script.googleapis.com?project={number}"));
                    }
                    ui.label("and turn it on for your account in");
                    if ui.link("Apps Script settings").clicked() {
                        let _ = open::that_detached("https://script.google.com/home/usersettings");
                    }
                    ui.label(".");
                });
                ui.add_space(8.0);
                ui.label(
                    RichText::new("Your latest saved code always runs; there's no need to deploy again after editing.")
                        .size(12.0)
                        .color(pal.dim),
                );
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if let Some(u) = &script_url
                        && ui.button(format!("{}  Open Apps Script editor", icon::OPEN)).clicked() {
                            let _ = open::that_detached(u);
                        }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(accent("Done")).clicked() {
                            keep = false;
                        }
                    });
                });
            }
            ScriptModal::UserOff => {
                ui.label(RichText::new("Turn on the Apps Script API").font(bold(18.0)));
                ui.add_space(8.0);
                ui.label("Your Google account has the Apps Script API switched off. Open Apps Script settings and set \"Google Apps Script API\" to On, then try again.");
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui.add(accent("Open Apps Script settings")).clicked() {
                        let _ = open::that_detached("https://script.google.com/home/usersettings");
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Try again").clicked() {
                            keep = false;
                            action = Some(Box::new(|app: &mut App| app.load_script(true)));
                        }
                        if ui.button("Close").clicked() {
                            keep = false;
                        }
                    });
                });
            }
            ScriptModal::ConfirmRun { func } => {
                bidi::label(ui, RichText::new(format!("Run {}()?", bidi::isolate(func))).font(bold(18.0)));
                ui.add_space(8.0);
                ui.label("This function shows a dialog, sidebar, alert or toast. Google only allows those in the browser, so run from here it will probably stop with an error at that point.");
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if !book_url.is_empty() && ui.add(accent("Open in browser")).clicked() {
                        let _ = open::that_detached(&book_url);
                        keep = false;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Run anyway").clicked() {
                            keep = false;
                            let f = func.clone();
                            action = Some(Box::new(move |app: &mut App| app.run_now(f)));
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                });
            }
            ScriptModal::Failed { func, message, trace } => {
                let browser = script::needs_browser(message);
                bidi::label(ui, RichText::new(format!("{}() stopped with an error", bidi::isolate(func))).font(bold(18.0)));
                ui.add_space(8.0);
                crate::app::bidi_label(ui, message, pal.text);
                if !trace.is_empty() {
                    ui.add_space(6.0);
                    let t: Vec<String> = trace.iter().map(|(f, l)| format!("at {} (line {l})", bidi::isolate(f))).collect();
                    bidi::label(ui, RichText::new(t.join("\n")).monospace().size(12.0).color(pal.dim));
                }
                if browser {
                    ui.add_space(8.0);
                    ui.label("Dialogs, sidebars and alerts only work in the browser. Run this one from the browser.");
                }
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if browser && !book_url.is_empty() && ui.add(accent("Open in browser")).clicked() {
                        let _ = open::that_detached(&book_url);
                        keep = false;
                    }
                    if let Some(u) = &script_url
                        && ui.button(format!("{}  Open editor", icon::OPEN)).clicked() {
                            let _ = open::that_detached(u);
                        }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Close").clicked() || enter {
                            keep = false;
                        }
                    });
                });
            }
            ScriptModal::Result { func, text } => {
                bidi::label(ui, RichText::new(format!("{}() returned", bidi::isolate(func))).font(bold(18.0)));
                ui.add_space(8.0);
                egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                    crate::app::bidi_label(ui, text, pal.text);
                });
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui.button(format!("{}  Copy", icon::COPY)).clicked() {
                        ui.ctx().copy_text(text.clone());
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(accent("Close")).clicked() || enter {
                            keep = false;
                        }
                    });
                });
            }
            ScriptModal::Granting { why } => {
                ui.label(RichText::new("Continue in your browser").font(bold(18.0)));
                ui.add_space(8.0);
                ui.label(why.as_str());
                ui.add_space(4.0);
                ui.label(RichText::new("Google opened a page in your browser to ask. Come back here when you're done.").color(pal.dim));
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(16.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Cancel").clicked() {
                            keep = false;
                            action = Some(Box::new(|app: &mut App| app.cancel_grant()));
                        }
                    });
                });
            }
        }
        (keep, action)
    }
}

/// A flat menu-bar button (like the browser's File / Edit / … menus).
fn menu_items(ui: &mut egui::Ui, items: &[MenuItem], run: &mut Option<String>) {
    for it in items {
        match it {
            MenuItem::Item { label, func } => {
                if ui.button(bidi::wt(ui, label)).clicked() {
                    *run = Some(func.clone());
                    ui.close();
                }
            }
            MenuItem::Sep => {
                ui.separator();
            }
            MenuItem::Sub { label, items } => {
                ui.menu_button(bidi::wt(ui, label), |ui| {
                    ui.set_min_width(180.0);
                    menu_items(ui, items, run);
                });
            }
        }
    }
}

/// A readable name for an OAuth scope.
pub fn scope_name(s: &str) -> String {
    let short = s.trim_start_matches("https://www.googleapis.com/auth/");
    match short {
        "spreadsheets" | "spreadsheets.currentonly" => "Google Sheets",
        "drive" | "drive.file" | "drive.readonly" => "Google Drive",
        "documents" => "Google Docs",
        "presentations" => "Google Slides",
        "forms" => "Google Forms",
        "calendar" => "Google Calendar",
        "https://mail.google.com/" => "Gmail",
        "script.send_mail" => "sending email as you",
        "script.external_request" => "connecting to outside services",
        "script.scriptapp" => "managing triggers",
        "script.container.ui" => "showing dialogs in the spreadsheet",
        "userinfo.email" => "your email address",
        "script.projects.readonly" => "reading your scripts",
        other => other,
    }
    .to_string()
}

// ---------------------------------------------------------------------- desktop shortcut

/// Puts a shortcut on the desktop that opens this spreadsheet directly.
pub fn create_shortcut(id: &str, name: &str) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let clean = crate::tools::file_name(name, ' ');
    // values go through environment variables, so no quoting problems with any name
    let script = "$d=[Environment]::GetFolderPath('Desktop'); \
        $s=(New-Object -ComObject WScript.Shell).CreateShortcut((Join-Path $d ($env:SHEETS_LNK + '.lnk'))); \
        $s.TargetPath=$env:SHEETS_EXE; $s.Arguments=$env:SHEETS_ARG; $s.IconLocation=$env:SHEETS_EXE + ',0'; \
        $s.WorkingDirectory=(Split-Path $env:SHEETS_EXE); $s.Description='Open in Sheets'; $s.Save()";
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("SHEETS_LNK", &clean)
        .env("SHEETS_EXE", &exe)
        .env("SHEETS_ARG", id)
        .creation_flags(0x0800_0000) // no console window
        .output()
        .map_err(|e| format!("Couldn't create the shortcut: {e}"))?;
    if out.status.success() {
        Ok(format!("Added \"{clean}\" to your desktop."))
    } else {
        Err(format!("Couldn't create the shortcut: {}", String::from_utf8_lossy(&out.stderr).trim()))
    }
}

impl App {
    /// "When the app starts" in Settings.
    pub fn start_setting(&mut self, ui: &mut egui::Ui) {
        use crate::config::StartWith;
        let pal = self.pal;
        ui.add_space(4.0);
        ui.label("When the app starts");
        ui.indent("start", |ui| {
            ui.radio_value(&mut self.settings.start, StartWith::Home, "Show my spreadsheets");
            ui.radio_value(&mut self.settings.start, StartWith::Last, "Reopen the last spreadsheet");
            let current = match &self.settings.start {
                StartWith::Book(_, t) => Some(t.clone()),
                _ => None,
            };
            ui.horizontal(|ui| {
                let mut on = current.is_some();
                if ui.radio(on, "Open").clicked() && !on {
                    on = true;
                    let pick = self
                        .doc
                        .as_ref()
                        .map(|d| (d.book.id.clone(), d.book.title.clone()))
                        .or_else(|| self.home.files.first().map(|f| (f.id.clone(), f.name.clone())));
                    if let Some((id, t)) = pick {
                        self.settings.start = StartWith::Book(id, t);
                    }
                }
                let files: Vec<(String, String)> = self.home.files.iter().map(|f| (f.id.clone(), f.name.clone())).collect();
                ui.add_enabled_ui(on, |ui| {
                    let now = bidi::wt(ui, current.unwrap_or_else(|| "a spreadsheet…".into()));
                    egui::ComboBox::from_id_salt("start_book")
                        .selected_text(now)
                        .width(240.0)
                        .show_ui(ui, |ui| {
                            if let Some(d) = self.doc.as_ref() {
                                let (id, t) = (d.book.id.clone(), d.book.title.clone());
                                if ui.selectable_label(false, bidi::wt(ui, format!("This one ({})", bidi::isolate(&t)))).clicked() {
                                    self.settings.start = StartWith::Book(id.clone(), t);
                                }
                                ui.separator();
                            }
                            for (id, name) in files {
                                let sel = matches!(&self.settings.start, StartWith::Book(x, _) if *x == id);
                                if ui.selectable_label(sel, bidi::wt(ui, &name)).clicked() {
                                    self.settings.start = StartWith::Book(id, name);
                                }
                            }
                        });
                });
            });
            ui.label(
                RichText::new("Tip: File → Create desktop shortcut, or run\nsheets.exe <link> to open one directly.")
                    .size(12.0)
                    .color(pal.dim),
            );
        });
    }
}

/// A spreadsheet link or ID given on the command line: (id, tab from `#gid=`).
pub fn launch_target() -> Option<(String, Option<i64>)> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--demo") {
        return None;
    }
    args.iter().filter(|a| !a.starts_with("--")).find_map(|a| {
        let id = crate::home::id_from_link(a)?;
        Some((id, crate::home::gid_from_link(a)))
    })
}
