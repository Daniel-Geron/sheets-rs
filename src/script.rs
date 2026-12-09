//! Apps Script projects: reads a script's source (from the Apps Script API) and finds what
//! the browser would show for it: custom menus built in `onOpen`, macros from the manifest,
//! the functions you can run, and the Google permissions the script needs to run.
//!
//! This is a small JavaScript tokenizer plus pattern matching, not a JS engine: it understands
//! the usual ways menus are written (`ui.createMenu('X').addItem('Label', 'fn')…addToUi()`,
//! a menu kept in a variable, inline or variable submenus) and skips anything computed at runtime.

use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq)]
pub enum MenuItem {
    Item { label: String, func: String },
    Sep,
    Sub { label: String, items: Vec<MenuItem> },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Menu {
    pub title: String,
    pub items: Vec<MenuItem>,
    /// `createAddonMenu`: shown under Extensions → <project name> in the browser
    pub addon: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Func {
    pub name: String,
    /// marked `@customfunction` (used in cell formulas, computed by Google)
    pub custom: bool,
    /// shows a dialog, sidebar, alert or toast (directly or through functions it calls):
    /// that only works in the browser
    pub uses_ui: bool,
    /// reads the selection / active sheet, which is just the first sheet when run from here
    pub uses_active: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Script {
    pub id: String,
    pub title: String,
    /// the file this script is bound to
    pub parent: Option<String>,
    pub menus: Vec<Menu>,
    /// (menu name, function) from the manifest's `sheets.macros`
    pub macros: Vec<(String, String)>,
    /// runnable top-level functions (private ones ending in `_` are left out), in source order
    pub funcs: Vec<Func>,
    /// OAuth scopes the script needs to run
    pub scopes: Vec<String>,
}

impl Script {
    pub fn func(&self, name: &str) -> Option<&Func> {
        self.funcs.iter().find(|f| f.name == name)
    }
    /// Functions to offer in "Run a function": not triggers, not custom formula functions.
    pub fn runnable(&self) -> impl Iterator<Item = &Func> {
        self.funcs.iter().filter(|f| !f.custom && !is_trigger(&f.name))
    }
    pub fn editor_url(&self) -> String {
        format!("https://script.google.com/d/{}/edit", self.id)
    }
}

pub fn is_trigger(name: &str) -> bool {
    matches!(name, "onOpen" | "onEdit" | "onInstall" | "onSelectionChange" | "onChange" | "onFormSubmit" | "doGet" | "doPost")
}

/// Script ID from a pasted Apps Script editor link or a bare ID.
pub fn id_from_input(s: &str) -> Option<String> {
    let s = s.trim();
    for marker in ["/projects/", "/d/"] {
        if let Some(i) = s.find(marker) {
            let id: String = s[i + marker.len()..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
            if id.len() >= 20 {
                return Some(id);
            }
        }
    }
    (s.len() >= 20 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).then(|| s.to_string())
}

/// The project number of a Cloud project, from its OAuth client ID ("123456789012-abc….apps.googleusercontent.com").
pub fn project_number(client_id: &str) -> Option<String> {
    let n = client_id.split('-').next()?;
    (n.len() >= 6 && n.chars().all(|c| c.is_ascii_digit())).then(|| n.to_string())
}

// ---------------------------------------------------------------------------------- parsing

/// Builds a [`Script`] from `projects.get` and `projects.getContent` responses.
pub fn parse(id: &str, project: &Value, content: &Value) -> Script {
    let files = content["files"].as_array().cloned().unwrap_or_default();
    let mut code = String::new();
    let mut manifest = Value::Null;
    for f in &files {
        let src = f["source"].as_str().unwrap_or("");
        match f["type"].as_str() {
            Some("SERVER_JS") => {
                code.push_str(src);
                code.push_str("\n;\n");
            }
            Some("JSON") if f["name"].as_str() == Some("appsscript") => {
                manifest = serde_json::from_str(src).unwrap_or(Value::Null);
            }
            _ => {}
        }
    }
    let toks = tokenize(&code);
    let funcs = functions(&toks);
    let menus = menus(&toks);
    let macros = manifest["sheets"]["macros"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|m| Some((m["menuName"].as_str()?.to_string(), m["functionName"].as_str()?.to_string())))
                .collect()
        })
        .unwrap_or_default();
    Script {
        id: id.to_string(),
        title: project["title"].as_str().unwrap_or("Apps Script").to_string(),
        parent: project["parentId"].as_str().map(String::from),
        menus,
        macros,
        funcs,
        scopes: scopes(&toks, &manifest),
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Ident(String),
    Str(String),
    Punct(char),
    /// a `/** … */` comment, kept to find `@customfunction`
    Doc(String),
    Other,
}

fn tokenize(src: &str) -> Vec<Tok> {
    let c: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    // a `/` starts a regex literal unless it follows something that ends a value
    let regex_ok = |out: &Vec<Tok>| match out.iter().rev().find(|t| !matches!(t, Tok::Doc(_))) {
        None => true,
        Some(Tok::Punct(p)) => !matches!(p, ')' | ']' | '}'),
        Some(Tok::Ident(w)) => matches!(w.as_str(), "return" | "typeof" | "case" | "in" | "of" | "new" | "delete" | "void"),
        _ => false,
    };
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() {
            i += 1;
        } else if ch == '/' && c.get(i + 1) == Some(&'/') {
            while i < c.len() && c[i] != '\n' {
                i += 1;
            }
        } else if ch == '/' && c.get(i + 1) == Some(&'*') {
            let start = i;
            i += 2;
            while i + 1 < c.len() && !(c[i] == '*' && c[i + 1] == '/') {
                i += 1;
            }
            i = (i + 2).min(c.len());
            out.push(Tok::Doc(c[start..i].iter().collect()));
        } else if ch == '\'' || ch == '"' || ch == '`' {
            let q = ch;
            let mut s = String::new();
            let mut plain = true;
            i += 1;
            while i < c.len() && c[i] != q {
                if c[i] == '\\' && i + 1 < c.len() {
                    i += 1;
                    s.push(match c[i] {
                        'n' => '\n',
                        't' => '\t',
                        x => x,
                    });
                } else {
                    if q == '`' && c[i] == '$' && c.get(i + 1) == Some(&'{') {
                        plain = false;
                    }
                    s.push(c[i]);
                }
                i += 1;
            }
            i += 1;
            out.push(if plain { Tok::Str(s) } else { Tok::Other });
        } else if ch == '/' && regex_ok(&out) {
            i += 1;
            let mut class = false;
            while i < c.len() && c[i] != '\n' && (c[i] != '/' || class) {
                match c[i] {
                    '\\' => i += 1,
                    '[' => class = true,
                    ']' => class = false,
                    _ => {}
                }
                i += 1;
            }
            i += 1;
            while i < c.len() && c[i].is_ascii_alphabetic() {
                i += 1;
            }
            out.push(Tok::Other);
        } else if ch.is_alphabetic() || ch == '_' || ch == '$' {
            let start = i;
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_' || c[i] == '$') {
                i += 1;
            }
            out.push(Tok::Ident(c[start..i].iter().collect()));
        } else if ch.is_ascii_digit() {
            while i < c.len() && (c[i].is_ascii_alphanumeric() || c[i] == '.') {
                i += 1;
            }
            out.push(Tok::Other);
        } else {
            out.push(Tok::Punct(ch));
            i += 1;
        }
    }
    out
}

fn is_p(t: Option<&Tok>, ch: char) -> bool {
    matches!(t, Some(Tok::Punct(p)) if *p == ch)
}
fn ident(t: Option<&Tok>) -> Option<&str> {
    match t {
        Some(Tok::Ident(s)) => Some(s),
        _ => None,
    }
}
fn string(t: Option<&Tok>) -> Option<&str> {
    match t {
        Some(Tok::Str(s)) => Some(s),
        _ => None,
    }
}

/// Index just past the bracket that closes the one at `i`.
fn close(toks: &[Tok], i: usize) -> usize {
    let mut depth = 0i32;
    let mut j = i;
    while j < toks.len() {
        match toks[j] {
            Tok::Punct('(' | '[' | '{') => depth += 1,
            Tok::Punct(')' | ']' | '}') => {
                depth -= 1;
                if depth == 0 {
                    return j + 1;
                }
            }
            _ => {}
        }
        j += 1;
    }
    toks.len()
}

/// Top-level functions with their bodies' token ranges.
fn function_spans(toks: &[Tok]) -> Vec<(String, bool, std::ops::Range<usize>)> {
    let mut out = vec![];
    let mut depth = 0i32;
    let mut doc_custom = false;
    let mut i = 0;
    while i < toks.len() {
        match &toks[i] {
            Tok::Doc(d) => doc_custom = d.contains("@customfunction"),
            Tok::Punct('{' | '(' | '[') => depth += 1,
            Tok::Punct('}' | ')' | ']') => depth -= 1,
            Tok::Ident(w) if depth == 0 => {
                // function name(…) { … }   |   async function name …
                let decl = if w == "function" {
                    ident(toks.get(i + 1)).map(|n| (n.to_string(), i + 2))
                } else if matches!(w.as_str(), "var" | "let" | "const") && is_p(toks.get(i + 2), '=') {
                    // const name = function (…) {…}  |  const name = (…) => {…}  |  const name = x => …
                    let n = ident(toks.get(i + 1)).map(String::from);
                    let mut j = i + 3;
                    if ident(toks.get(j)) == Some("async") {
                        j += 1;
                    }
                    let is_fn = ident(toks.get(j)) == Some("function")
                        || (is_p(toks.get(j), '(') && is_p(toks.get(close(toks, j)), '=') && is_p(toks.get(close(toks, j) + 1), '>'))
                        || (ident(toks.get(j)).is_some() && is_p(toks.get(j + 1), '=') && is_p(toks.get(j + 2), '>'));
                    n.filter(|_| is_fn).map(|n| (n, j))
                } else {
                    None
                };
                if let Some((name, from)) = decl {
                    // the body is the first {…} after the parameters
                    let mut j = from;
                    while j < toks.len() && !is_p(toks.get(j), '{') && !is_p(toks.get(j), ';') {
                        if is_p(toks.get(j), '(') {
                            j = close(toks, j);
                        } else {
                            j += 1;
                        }
                    }
                    let end = if is_p(toks.get(j), '{') { close(toks, j) } else { j };
                    out.push((name, doc_custom, from..end));
                    doc_custom = false;
                    i = end;
                    continue;
                }
                doc_custom = false;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

fn functions(toks: &[Tok]) -> Vec<Func> {
    let spans = function_spans(toks);
    let names: HashSet<&str> = spans.iter().map(|s| s.0.as_str()).collect();
    let mut calls: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut ui_direct: HashSet<&str> = HashSet::new();
    let mut active_direct: HashSet<&str> = HashSet::new();
    for (name, _, span) in &spans {
        let body = &toks[span.clone()];
        let mut cs = vec![];
        for (k, t) in body.iter().enumerate() {
            let Tok::Ident(w) = t else { continue };
            if is_p(body.get(k + 1), '(') && names.contains(w.as_str()) && w != name {
                cs.push(w.as_str());
            }
            if matches!(w.as_str(), "getUi" | "HtmlService" | "showSidebar" | "showModalDialog" | "showModelessDialog" | "Browser")
                || (w == "toast" && k > 0 && is_p(body.get(k - 1), '.'))
            {
                ui_direct.insert(name.as_str());
            }
            if matches!(w.as_str(), "getActiveRange" | "getActiveCell" | "getSelection" | "getActiveSheet" | "getCurrentCell" | "getActiveRangeList") {
                active_direct.insert(name.as_str());
            }
        }
        calls.insert(name.as_str(), cs);
    }
    let reaches = |start: &str, set: &HashSet<&str>| {
        let mut seen = HashSet::new();
        let mut stack = vec![start];
        while let Some(f) = stack.pop() {
            if set.contains(f) {
                return true;
            }
            if seen.insert(f) {
                stack.extend(calls.get(f).into_iter().flatten().copied());
            }
        }
        false
    };
    let mut seen = HashSet::new();
    spans
        .iter()
        .filter(|(n, _, _)| !n.ends_with('_') && seen.insert(n.clone()))
        .map(|(n, custom, _)| Func {
            name: n.clone(),
            custom: *custom,
            uses_ui: reaches(n, &ui_direct),
            uses_active: reaches(n, &active_direct),
        })
        .collect()
}

#[derive(Default, Clone)]
struct Builder {
    title: String,
    items: Vec<MenuItem>,
    addon: bool,
    shown: bool,
    used_as_sub: bool,
}

/// Finds menus added to the spreadsheet UI.
fn menus(toks: &[Tok]) -> Vec<Menu> {
    let mut builders: Vec<Builder> = vec![];
    let mut vars: HashMap<String, usize> = HashMap::new();
    let mut i = 0;
    while i < toks.len() {
        // `name = <menu expression>` / `name.addItem(…)…` / a bare `….createMenu(…)…`
        if let Some(w) = ident(toks.get(i)) {
            let assign = is_p(toks.get(i + 1), '=') && !is_p(toks.get(i + 2), '=');
            if assign {
                if let Some(start) = find_create(toks, i + 2) {
                    let (b, end) = menu_expr(toks, start, &mut builders, &vars);
                    vars.insert(w.to_string(), b);
                    i = end;
                    continue;
                }
            }
            if let Some(&b) = vars.get(w) {
                if is_p(toks.get(i + 1), '.') {
                    i = chain(toks, i + 1, b, &mut builders, &vars);
                    continue;
                }
            }
            if (w == "createMenu" || w == "createAddonMenu") && is_p(toks.get(i + 1), '(') {
                let (_, end) = menu_expr(toks, i, &mut builders, &vars);
                i = end;
                continue;
            }
        }
        i += 1;
    }
    builders
        .into_iter()
        .filter(|b| b.shown && !b.used_as_sub)
        .map(|b| Menu { title: b.title, items: b.items, addon: b.addon })
        .collect()
}

/// `SpreadsheetApp.getUi().createMenu(` within one expression starting at `i`: index of `createMenu`.
fn find_create(toks: &[Tok], mut i: usize) -> Option<usize> {
    while i < toks.len() {
        match &toks[i] {
            Tok::Ident(w) if (w == "createMenu" || w == "createAddonMenu") && is_p(toks.get(i + 1), '(') => return Some(i),
            Tok::Ident(_) | Tok::Punct('.') | Tok::Doc(_) => i += 1,
            Tok::Punct('(') => i = close(toks, i),
            _ => return None,
        }
    }
    None
}

/// Parses `createMenu('Title')` plus its call chain; returns the builder index and the end.
fn menu_expr(toks: &[Tok], i: usize, builders: &mut Vec<Builder>, vars: &HashMap<String, usize>) -> (usize, usize) {
    let addon = ident(toks.get(i)) == Some("createAddonMenu");
    let title = string(toks.get(i + 2)).unwrap_or("").to_string();
    builders.push(Builder { title, addon, ..Default::default() });
    let b = builders.len() - 1;
    let end = close(toks, i + 1);
    (b, chain(toks, end, b, builders, vars))
}

/// `.addItem(…).addSeparator().addSubMenu(…).addToUi()` starting at a `.`; returns the end.
fn chain(toks: &[Tok], mut i: usize, b: usize, builders: &mut Vec<Builder>, vars: &HashMap<String, usize>) -> usize {
    while is_p(toks.get(i), '.') && is_p(toks.get(i + 2), '(') {
        let Some(m) = ident(toks.get(i + 1)) else { break };
        let args = i + 2;
        let end = close(toks, args);
        match m {
            "addItem" => {
                let label = string(toks.get(args + 1));
                let func = string(toks.get(args + 3)).filter(|_| is_p(toks.get(args + 2), ','));
                if let (Some(label), Some(func)) = (label, func) {
                    builders[b].items.push(MenuItem::Item { label: label.to_string(), func: func.to_string() });
                }
            }
            "addSeparator" => builders[b].items.push(MenuItem::Sep),
            "addSubMenu" => {
                let sub = if let Some(start) = find_create(toks, args + 1).filter(|s| *s < end) {
                    Some(menu_expr(toks, start, builders, vars).0)
                } else {
                    ident(toks.get(args + 1)).and_then(|v| vars.get(v).copied())
                };
                if let Some(s) = sub {
                    builders[s].used_as_sub = true;
                    let sb = builders[s].clone();
                    builders[b].items.push(MenuItem::Sub { label: sb.title, items: sb.items });
                }
            }
            "addToUi" => builders[b].shown = true,
            _ => break,
        }
        i = end;
    }
    i
}

/// OAuth scopes the script needs: the manifest's list when it has one, otherwise worked out from
/// the services the code uses (the way Apps Script does it).
fn scopes(toks: &[Tok], manifest: &Value) -> Vec<String> {
    const G: &str = "https://www.googleapis.com/auth/";
    let mut out: Vec<String> = vec![];
    let mut add = |s: &str| {
        let s = if s.starts_with("https://") { s.to_string() } else { format!("{G}{s}") };
        if !out.contains(&s) {
            out.push(s);
        }
    };
    if let Some(list) = manifest["oauthScopes"].as_array() {
        for s in list.iter().filter_map(|s| s.as_str()) {
            add(s);
        }
        return out;
    }
    let idents: HashSet<&str> = toks.iter().filter_map(|t| ident(Some(t))).collect();
    let map: &[(&str, &str)] = &[
        ("SpreadsheetApp", "spreadsheets"),
        ("DriveApp", "drive"),
        ("DocumentApp", "documents"),
        ("SlidesApp", "presentations"),
        ("FormApp", "forms"),
        ("CalendarApp", "calendar"),
        ("GmailApp", "https://mail.google.com/"),
        ("MailApp", "script.send_mail"),
        ("UrlFetchApp", "script.external_request"),
        ("ScriptApp", "script.scriptapp"),
        ("ContactsApp", "https://www.google.com/m8/feeds"),
        ("getUi", "script.container.ui"),
        ("HtmlService", "script.container.ui"),
        ("getActiveUser", "userinfo.email"),
        ("getEffectiveUser", "userinfo.email"),
    ];
    for (k, s) in map {
        if idents.contains(k) {
            add(s);
        }
    }
    for svc in manifest["dependencies"]["enabledAdvancedServices"].as_array().into_iter().flatten() {
        match svc["serviceId"].as_str().unwrap_or("") {
            "drive" => add("drive"),
            "sheets" => add("spreadsheets"),
            "calendar" => add("calendar"),
            "gmail" => add("https://mail.google.com/"),
            "docs" => add("documents"),
            "slides" => add("presentations"),
            "tasks" => add("tasks"),
            "people" => add("contacts"),
            "youtube" => add("youtube"),
            _ => {}
        }
    }
    out
}

/// What `scripts.run` returned.
pub enum RunOutcome {
    Done(Option<String>),
    Failed { message: String, trace: Vec<(String, i64)> },
}

pub fn parse_run(v: &Value) -> RunOutcome {
    if !v["error"].is_null() {
        let d = &v["error"]["details"][0];
        let message = d["errorMessage"].as_str().or(v["error"]["message"].as_str()).unwrap_or("The script failed.").to_string();
        let trace = d["scriptStackTraceElements"]
            .as_array()
            .map(|a| a.iter().map(|e| (e["function"].as_str().unwrap_or("").to_string(), e["lineNumber"].as_i64().unwrap_or(0))).collect())
            .unwrap_or_default();
        return RunOutcome::Failed { message, trace };
    }
    let r = &v["response"]["result"];
    RunOutcome::Done(match r {
        Value::Null => None,
        Value::String(s) if s.is_empty() => None,
        Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    })
}

/// The script tried to show something only the browser can show.
pub fn needs_browser(message: &str) -> bool {
    message.contains("getUi") || message.contains("from this context") || message.contains("HtmlService") || message.contains("Browser.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn script(code: &str, manifest: &str) -> Script {
        let content = json!({"files": [
            {"name": "Code", "type": "SERVER_JS", "source": code},
            {"name": "appsscript", "type": "JSON", "source": manifest},
        ]});
        parse("abc", &json!({"title": "My tools", "parentId": "sheet1"}), &content)
    }

    #[test]
    fn chained_menu() {
        let s = script(
            r#"
            /** runs on open */
            function onOpen() {
              var ui = SpreadsheetApp.getUi();
              ui.createMenu('Tools')
                .addItem('Clean up', 'cleanUp')
                .addSeparator()
                .addSubMenu(ui.createMenu("Export").addItem('As CSV', 'exportCsv'))
                .addToUi();
              SpreadsheetApp.getUi().createMenu('Unused').addItem('x', 'y'); // never added
            }
            function cleanUp() { var r = /[a-z]+\//g; helper_(); }
            function helper_() { SpreadsheetApp.getActive().toast('done'); }
            function exportCsv() {}
            "#,
            "{}",
        );
        assert_eq!(s.menus.len(), 1);
        assert_eq!(s.menus[0].title, "Tools");
        assert_eq!(
            s.menus[0].items,
            vec![
                MenuItem::Item { label: "Clean up".into(), func: "cleanUp".into() },
                MenuItem::Sep,
                MenuItem::Sub { label: "Export".into(), items: vec![MenuItem::Item { label: "As CSV".into(), func: "exportCsv".into() }] },
            ]
        );
        let names: Vec<&str> = s.funcs.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, vec!["onOpen", "cleanUp", "exportCsv"]);
        assert!(s.func("cleanUp").unwrap().uses_ui, "toast through a helper");
        assert!(!s.func("exportCsv").unwrap().uses_ui);
        assert_eq!(s.runnable().map(|f| f.name.as_str()).collect::<Vec<_>>(), vec!["cleanUp", "exportCsv"]);
        assert!(s.scopes.iter().any(|x| x.ends_with("/spreadsheets")));
        assert!(s.scopes.iter().any(|x| x.ends_with("script.container.ui")));
        assert_eq!(s.parent.as_deref(), Some("sheet1"));
    }

    #[test]
    fn menu_in_variable_and_macros() {
        let s = script(
            r#"
            const onOpen = () => {
              const menu = SpreadsheetApp.getUi().createMenu('תפריט');
              const sub = SpreadsheetApp.getUi().createMenu('More');
              sub.addItem('Two', 'two');
              menu.addItem('One', 'one');
              menu.addSubMenu(sub);
              menu.addToUi();
              SpreadsheetApp.getUi().createAddonMenu().addItem('Start', 'start').addToUi();
            };
            /**
             * Doubles.
             * @customfunction
             */
            function DOUBLE(x) { return x * 2; }
            const one = function () { SpreadsheetApp.getActiveRange().setValue(1); };
            async function two() { GmailApp.getInboxThreads(); }
            "#,
            r#"{"sheets": {"macros": [{"menuName": "Bold it", "functionName": "boldIt"}]}}"#,
        );
        assert_eq!(s.menus.len(), 2);
        assert_eq!(s.menus[0].title, "תפריט");
        assert_eq!(s.menus[0].items.len(), 2);
        assert!(matches!(&s.menus[0].items[1], MenuItem::Sub { label, items } if label == "More" && items.len() == 1));
        assert!(s.menus[1].addon);
        assert_eq!(s.macros, vec![("Bold it".to_string(), "boldIt".to_string())]);
        assert!(s.func("DOUBLE").unwrap().custom);
        assert!(s.func("one").unwrap().uses_active);
        assert!(s.func("two").is_some());
        assert!(s.scopes.iter().any(|x| x == "https://mail.google.com/"));
    }

    #[test]
    fn manifest_scopes_win() {
        let s = script("function a(){ GmailApp.x(); }", r#"{"oauthScopes": ["https://www.googleapis.com/auth/spreadsheets.currentonly"]}"#);
        assert_eq!(s.scopes, vec!["https://www.googleapis.com/auth/spreadsheets.currentonly".to_string()]);
    }

    #[test]
    fn ids() {
        let id = "1AbCdEfGhIjKlMnOpQrStUvWxYz0123456789_-abcdEFGH";
        assert_eq!(id_from_input(&format!("https://script.google.com/home/projects/{id}/edit")).as_deref(), Some(id));
        assert_eq!(id_from_input(&format!("https://script.google.com/d/{id}/edit?x=1")).as_deref(), Some(id));
        assert_eq!(id_from_input(id).as_deref(), Some(id));
        assert_eq!(id_from_input("hello"), None);
        assert_eq!(project_number("123456789012-abc.apps.googleusercontent.com").as_deref(), Some("123456789012"));
    }

    #[test]
    fn run_results() {
        assert!(matches!(parse_run(&json!({"done": true, "response": {"result": "ok"}})), RunOutcome::Done(Some(s)) if s == "ok"));
        let e = json!({"done": true, "error": {"code": 3, "message": "ScriptError", "details": [
            {"errorMessage": "Exception: Cannot call SpreadsheetApp.getUi() from this context.", "errorType": "ScriptError",
             "scriptStackTraceElements": [{"function": "go", "lineNumber": 4}]}]}});
        match parse_run(&e) {
            RunOutcome::Failed { message, trace, .. } => {
                assert!(needs_browser(&message));
                assert_eq!(trace, vec![("go".to_string(), 4)]);
            }
            _ => panic!(),
        }
    }
}
