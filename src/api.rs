//! Thin Google Sheets v4 + Drive v3 REST client, and parsing of Google's JSON into the model.

use crate::auth::{self, REAUTH, agent, enc};
use crate::config::ClientCreds;
use crate::model::*;
use egui::Color32;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const SHEETS: &str = "https://sheets.googleapis.com/v4/spreadsheets";
const DRIVE: &str = "https://www.googleapis.com/drive/v3/files";
const SCRIPT: &str = "https://script.googleapis.com/v1";

/// The user switched the Apps Script API off at script.google.com/home/usersettings.
pub const SCRIPT_USER_OFF: &str = "SCRIPT_USER_OFF";
/// scripts.run refused: the script isn't deployed as an API executable, or it's in a different
/// Cloud project than this app's sign-in.
pub const SCRIPT_SETUP: &str = "SCRIPT_SETUP";

/// The sign-in doesn't include a permission this needs (signed in with an older version).
pub const NEED_SCOPE: &str = "This needs one more permission from Google. Sign out and sign in again to grant it.";
/// Prefix of errors for an API that is switched off in the user's Cloud project.
pub const API_OFF: &str = "API_OFF:";

type HttpResult = Result<ureq::http::Response<ureq::Body>, ureq::Error>;

pub struct Api {
    client: ClientCreds,
    refresh: String,
    access: Mutex<Option<(String, Instant)>>,
}

impl Api {
    pub fn new(client: ClientCreds, refresh: String, access: Option<(String, u64)>) -> Self {
        let access = access.map(|(t, exp)| (t, Instant::now() + Duration::from_secs(exp)));
        Self { client, refresh, access: Mutex::new(access) }
    }

    pub fn refresh_token(&self) -> &str {
        &self.refresh
    }

    fn token(&self) -> Result<String, String> {
        let mut guard = self.access.lock().unwrap();
        if let Some((t, exp)) = guard.as_ref()
            && Instant::now() + Duration::from_secs(60) < *exp {
                return Ok(t.clone());
            }
        let (t, exp) = auth::refresh_access(&self.client, &self.refresh)?;
        auth::store_access(&t, exp);
        *guard = Some((t.clone(), Instant::now() + Duration::from_secs(exp)));
        Ok(t)
    }

    /// Runs a request with a bearer token, retrying once on 401 and on rate limiting.
    /// Errors are (HTTP status, Google's message, raw body); status 0 = not an HTTP error.
    fn exec_raw(&self, f: impl Fn(&str) -> HttpResult) -> Result<Value, (u16, String, String)> {
        let mut attempt = 0;
        loop {
            attempt += 1;
            auth::set_fail(auth::NetFail::None);
            let tok = self.token().map_err(|e| {
                // no token: the request itself never went out
                if auth::last_fail() != auth::NetFail::None {
                    auth::set_fail(auth::NetFail::NotSent);
                }
                (0, e, String::new())
            })?;
            let mut resp = f(&format!("Bearer {tok}")).map_err(|e| (0, auth::net_error(&e), String::new()))?;
            let status = resp.status().as_u16();
            let text = resp
                .body_mut()
                .with_config()
                .limit(256 * 1024 * 1024)
                .read_to_string()
                .unwrap_or_default();
            if status == 401 && attempt == 1 {
                *self.access.lock().unwrap() = None;
                continue;
            }
            if status == 401 {
                return Err((0, REAUTH.into(), text));
            }
            if (status == 429 || status == 503) && attempt < 4 {
                std::thread::sleep(Duration::from_millis(800 * attempt as u64));
                continue;
            }
            if status >= 500 {
                auth::set_fail(auth::NetFail::MaybeSent);
            }
            if status >= 400 {
                let msg = serde_json::from_str::<Value>(&text)
                    .ok()
                    .and_then(|v| v["error"]["message"].as_str().map(String::from))
                    .unwrap_or_else(|| text.chars().take(200).collect());
                return Err((status, msg, text));
            }
            if text.trim().is_empty() {
                return Ok(Value::Null);
            }
            return serde_json::from_str(&text).map_err(|e| (0, format!("Bad response: {e}"), String::new()));
        }
    }

    /// Errors every Google API shares (missing permission, API switched off), or None.
    fn common_error(status: u16, msg: &str, text: &str) -> Option<String> {
        if status == 0 {
            return Some(msg.to_string());
        }
        if status == 403 && (msg.contains("insufficient authentication scopes") || text.contains("ACCESS_TOKEN_SCOPE_INSUFFICIENT")) {
            return Some(NEED_SCOPE.into());
        }
        if status == 403 && (msg.contains("has not been used in project") || msg.contains("is disabled")) && !msg.contains("usersettings") {
            return Some(format!("{API_OFF}{msg}"));
        }
        None
    }

    fn exec(&self, f: impl Fn(&str) -> HttpResult) -> Result<Value, String> {
        self.exec_raw(f).map_err(|(status, msg, text)| {
            Self::common_error(status, &msg, &text).unwrap_or_else(|| match status {
                403 => format!("You don't have permission to do that. ({msg})"),
                404 => "That spreadsheet wasn't found. It may have been deleted, or you don't have access.".into(),
                _ => format!("Google error {status}: {msg}"),
            })
        })
    }

    /// Apps Script API calls, with errors explained for scripts.
    fn script_exec(&self, run: bool, f: impl Fn(&str) -> HttpResult) -> Result<Value, String> {
        self.exec_raw(f).map_err(|(status, msg, text)| {
            if status == 403 && (text.contains("usersettings") || msg.contains("has not enabled the Apps Script API")) {
                return SCRIPT_USER_OFF.to_string();
            }
            if let Some(e) = Self::common_error(status, &msg, &text) {
                return e;
            }
            match status {
                403 | 404 if run => SCRIPT_SETUP.to_string(),
                403 => format!("You need edit access to the script project to use it here. ({msg})"),
                404 => "That Apps Script project wasn't found. Check the ID or link.".into(),
                _ => format!("Apps Script error {status}: {msg}"),
            }
        })
    }

    fn get(&self, url: &str) -> Result<Value, String> {
        self.exec(|auth| agent().get(url).header("Authorization", auth).call())
    }
    fn send(&self, method: &str, url: &str, body: &Value) -> Result<Value, String> {
        let body = body.to_string();
        self.exec(|auth| {
            let req = match method {
                "PUT" => agent().put(url),
                "PATCH" => agent().patch(url),
                _ => agent().post(url),
            };
            req.header("Authorization", auth).content_type("application/json").send(body.as_bytes())
        })
    }

    // ------------------------------------------------------------------ Drive

    /// Spreadsheets in the user's Drive (and shared with them), most recent first.
    pub fn list_files(&self, query: &str) -> Result<Vec<FileInfo>, String> {
        let mut q = "mimeType='application/vnd.google-apps.spreadsheet' and trashed=false".to_string();
        if !query.trim().is_empty() {
            q += &format!(" and name contains '{}'", query.trim().replace('\\', "\\\\").replace('\'', "\\'"));
        }
        let url = format!(
            "{DRIVE}?q={}&orderBy={}&pageSize=200&supportsAllDrives=true&includeItemsFromAllDrives=true&fields={}",
            enc(&q),
            enc("recency desc"),
            enc("files(id,name,modifiedTime,viewedByMeTime,owners(displayName,me),starred)")
        );
        let v = self.get(&url)?;
        Ok(v["files"]
            .as_array()
            .map(|a| a.iter().map(parse_file).collect())
            .unwrap_or_default())
    }

    pub fn rename_file(&self, id: &str, name: &str) -> Result<(), String> {
        self.send("PATCH", &format!("{DRIVE}/{}?supportsAllDrives=true", enc(id)), &json!({ "name": name }))?;
        Ok(())
    }

    pub fn trash_file(&self, id: &str) -> Result<(), String> {
        self.send("PATCH", &format!("{DRIVE}/{}?supportsAllDrives=true", enc(id)), &json!({ "trashed": true }))?;
        Ok(())
    }

    pub fn untrash_file(&self, id: &str) -> Result<(), String> {
        self.send("PATCH", &format!("{DRIVE}/{}?supportsAllDrives=true", enc(id)), &json!({ "trashed": false }))?;
        Ok(())
    }

    pub fn copy_file(&self, id: &str, name: &str) -> Result<FileInfo, String> {
        let url = format!(
            "{DRIVE}/{}/copy?supportsAllDrives=true&fields={}",
            enc(id),
            enc("id,name,modifiedTime,viewedByMeTime,owners(displayName,me),starred")
        );
        Ok(parse_file(&self.send("POST", &url, &json!({ "name": name }))?))
    }

    pub fn star_file(&self, id: &str, on: bool) -> Result<(), String> {
        self.send("PATCH", &format!("{DRIVE}/{}?supportsAllDrives=true", enc(id)), &json!({ "starred": on }))?;
        Ok(())
    }

    /// The signed-in account's email address.
    pub fn email(&self) -> Result<String, String> {
        let v = self.get("https://www.googleapis.com/drive/v3/about?fields=user(emailAddress)")?;
        v["user"]["emailAddress"].as_str().map(String::from).ok_or_else(|| "No email".into())
    }

    // ------------------------------------------------------------------ Apps Script

    /// A script project's details and source files.
    pub fn script(&self, id: &str) -> Result<crate::script::Script, String> {
        let get = |url: String| self.script_exec(false, move |auth| agent().get(&url).header("Authorization", auth).call());
        let project = get(format!("{SCRIPT}/projects/{}", enc(id)))?;
        let content = get(format!("{SCRIPT}/projects/{}/content", enc(id)))?;
        Ok(crate::script::parse(id, &project, &content))
    }

    /// Runs one function of the script (latest saved code). Can take minutes.
    pub fn run_script(&self, id: &str, function: &str) -> Result<crate::script::RunOutcome, String> {
        let url = format!("{SCRIPT}/scripts/{}:run", enc(id));
        let body = json!({ "function": function, "devMode": true }).to_string();
        let v = self.script_exec(true, |auth| {
            auth::long_agent().post(&url).header("Authorization", auth).content_type("application/json").send(body.as_bytes())
        })?;
        Ok(crate::script::parse_run(&v))
    }

    /// The spreadsheet as a file (xlsx, pdf, ods, csv, tsv). `extra` = e.g. "&gid=123".
    /// Uses the same export Google's File → Download does, and Drive's export as a fallback.
    pub fn export(&self, id: &str, format: &str, extra: &str) -> Result<Vec<u8>, String> {
        let url = format!("https://docs.google.com/spreadsheets/d/{}/export?format={format}{extra}", enc(id));
        match self.get_bytes(&url) {
            Ok(b) => Ok(b),
            Err(e) => {
                let mime = match format {
                    "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                    "pdf" => "application/pdf",
                    "ods" => "application/x-vnd.oasis.opendocument.spreadsheet",
                    "csv" => "text/csv",
                    "tsv" => "text/tab-separated-values",
                    _ => return Err(e),
                };
                self.get_bytes(&format!("{DRIVE}/{}/export?mimeType={}", enc(id), enc(mime))).map_err(|_| e)
            }
        }
    }

    fn get_bytes(&self, url: &str) -> Result<Vec<u8>, String> {
        for attempt in 0..2 {
            let tok = self.token()?;
            let mut resp = auth::long_agent()
                .get(url)
                .header("Authorization", &format!("Bearer {tok}"))
                .call()
                .map_err(|e| auth::net_error(&e))?;
            let status = resp.status().as_u16();
            if status == 401 && attempt == 0 {
                *self.access.lock().unwrap() = None;
                continue;
            }
            if status >= 400 {
                return Err(format!("Google couldn't export the spreadsheet (error {status})."));
            }
            return resp.body_mut().with_config().limit(1024 * 1024 * 1024).read_to_vec().map_err(|e| format!("Network error: {e}"));
        }
        Err(REAUTH.into())
    }

    // ------------------------------------------------------------------ Sheets

    pub fn create(&self, title: &str) -> Result<String, String> {
        let v = self.send("POST", SHEETS, &json!({ "properties": { "title": title } }))?;
        v["spreadsheetId"].as_str().map(String::from).ok_or_else(|| "No spreadsheet id returned".into())
    }

    /// Title and tabs (no cell data).
    pub fn book(&self, id: &str) -> Result<(Book, Theme), String> {
        let url = format!(
            "{SHEETS}/{}?fields={}",
            enc(id),
            enc("spreadsheetId,spreadsheetUrl,properties(title,spreadsheetTheme),sheets(properties)")
        );
        let v = self.get(&url)?;
        let theme = parse_theme(&v["properties"]["spreadsheetTheme"]);
        let sheets = v["sheets"]
            .as_array()
            .map(|a| a.iter().map(|s| parse_sheet_props(&s["properties"], &theme)).collect())
            .unwrap_or_default();
        Ok((
            Book {
                id: id.to_string(),
                title: v["properties"]["title"].as_str().unwrap_or("Untitled spreadsheet").to_string(),
                sheets,
                url: v["spreadsheetUrl"].as_str().unwrap_or("").to_string(),
            },
            theme,
        ))
    }

    /// All cells of one tab, with formats, sizes, merges and alternating colors.
    /// Fetches the spreadsheet's theme too, so it can run before `book` returns.
    pub fn grid(&self, id: &str, title: &str) -> Result<(Sheet, Grid), String> {
        let fields = "properties(spreadsheetTheme),sheets(properties,merges,bandedRanges,basicFilter,conditionalFormats,charts(chartId),data(rowMetadata(pixelSize,hiddenByUser,hiddenByFilter),\
columnMetadata(pixelSize,hiddenByUser),rowData(values(formattedValue,userEnteredValue,effectiveValue,userEnteredFormat,\
effectiveFormat(backgroundColor,backgroundColorStyle,borders,horizontalAlignment,verticalAlignment,wrapStrategy,textFormat,numberFormat),\
hyperlink,note,dataValidation,textFormatRuns))))";
        let url = format!(
            "{SHEETS}/{}?includeGridData=true&ranges={}&fields={}",
            enc(id),
            enc(&quote_sheet(title)),
            enc(fields)
        );
        let v = self.get(&url)?;
        let s = &v["sheets"][0];
        if s.is_null() {
            return Err("That tab no longer exists.".into());
        }
        let theme = &parse_theme(&v["properties"]["spreadsheetTheme"]);
        let props = parse_sheet_props(&s["properties"], theme);
        let grid = parse_grid(s, theme);
        Ok((props, grid))
    }

    /// Writes values as if typed ("USER_ENTERED": formulas, numbers and dates are parsed).
    pub fn write_values(&self, id: &str, data: &[(String, Vec<Vec<String>>)]) -> Result<(), String> {
        let data: Vec<Value> = data.iter().map(|(range, rows)| json!({ "range": range, "values": rows })).collect();
        self.send(
            "POST",
            &format!("{SHEETS}/{}/values:batchUpdate", enc(id)),
            &json!({ "valueInputOption": "USER_ENTERED", "data": data }),
        )?;
        Ok(())
    }

    pub fn batch(&self, id: &str, requests: Vec<Value>) -> Result<Value, String> {
        self.send("POST", &format!("{SHEETS}/{}:batchUpdate", enc(id)), &json!({ "requests": requests }))
    }
}

fn parse_file(f: &Value) -> FileInfo {
    let owner = &f["owners"][0];
    FileInfo {
        id: f["id"].as_str().unwrap_or("").into(),
        name: f["name"].as_str().unwrap_or("Untitled spreadsheet").into(),
        modified: f["modifiedTime"].as_str().unwrap_or("").into(),
        viewed: f["viewedByMeTime"].as_str().map(String::from),
        owner: owner["displayName"].as_str().unwrap_or("").into(),
        owned_by_me: owner["me"].as_bool().unwrap_or(true),
        starred: f["starred"].as_bool().unwrap_or(false),
    }
}

// ------------------------------------------------------------------ parsing

/// Theme color name → color (for colors given as "ACCENT1" etc.).
pub type Theme = HashMap<String, Color32>;

fn parse_theme(t: &Value) -> Theme {
    let mut m = HashMap::new();
    for c in t["themeColors"].as_array().into_iter().flatten() {
        if let (Some(name), Some(col)) = (c["colorType"].as_str(), rgb(&c["color"]["rgbColor"])) {
            m.insert(name.to_string(), col);
        }
    }
    m
}

/// Google Color JSON ({red, green, blue} in 0..1, missing = 0).
fn rgb(v: &Value) -> Option<Color32> {
    if !v.is_object() {
        return None;
    }
    let ch = |k: &str| (v[k].as_f64().unwrap_or(0.0) * 255.0).round().clamp(0.0, 255.0) as u8;
    Some(Color32::from_rgb(ch("red"), ch("green"), ch("blue")))
}

pub fn parse_rgb(v: &Value) -> Color32 {
    rgb(v).unwrap_or(Color32::BLACK)
}

/// ColorStyle JSON, falling back to a legacy Color.
fn color(style: &Value, legacy: &Value, theme: &Theme) -> Option<Color32> {
    if let Some(c) = rgb(&style["rgbColor"]) {
        return Some(c);
    }
    if let Some(t) = style["themeColor"].as_str() {
        return theme.get(t).copied();
    }
    rgb(legacy)
}

pub fn color_json(c: Color32) -> Value {
    json!({ "red": c.r() as f64 / 255.0, "green": c.g() as f64 / 255.0, "blue": c.b() as f64 / 255.0 })
}

fn idx(v: &Value) -> usize {
    v.as_u64().unwrap_or(0) as usize
}

fn grid_range(v: &Value, rows: usize, cols: usize) -> Range {
    Range {
        r0: idx(&v["startRowIndex"]),
        c0: idx(&v["startColumnIndex"]),
        r1: v["endRowIndex"].as_u64().map(|x| x as usize).unwrap_or(rows),
        c1: v["endColumnIndex"].as_u64().map(|x| x as usize).unwrap_or(cols),
    }
}

pub fn parse_sheet_props(p: &Value, theme: &Theme) -> Sheet {
    let g = &p["gridProperties"];
    Sheet {
        id: p["sheetId"].as_i64().unwrap_or(0),
        title: p["title"].as_str().unwrap_or("Sheet").into(),
        index: p["index"].as_i64().unwrap_or(0),
        hidden: p["hidden"].as_bool().unwrap_or(false),
        rtl: p["rightToLeft"].as_bool().unwrap_or(false),
        rows: g["rowCount"].as_u64().unwrap_or(1000) as usize,
        cols: g["columnCount"].as_u64().unwrap_or(26) as usize,
        frozen_rows: idx(&g["frozenRowCount"]),
        frozen_cols: idx(&g["frozenColumnCount"]),
        hide_grid: g["hideGridlines"].as_bool().unwrap_or(false),
        tab_color: color(&p["tabColorStyle"], &p["tabColor"], theme),
        kind: p["sheetType"].as_str().unwrap_or("GRID").into(),
        grid: None,
    }
}

fn border(b: &Value, theme: &Theme) -> Option<Border> {
    let style = b["style"].as_str()?;
    if style == "NONE" {
        return None;
    }
    let width = match style {
        "SOLID_MEDIUM" => 2.0,
        "SOLID_THICK" => 3.0,
        _ => 1.0,
    };
    Some(Border {
        color: color(&b["colorStyle"], &b["color"], theme).unwrap_or(Color32::BLACK),
        width,
        dashed: style == "DOTTED" || style == "DASHED",
        double: style == "DOUBLE",
    })
}

fn parse_fmt(f: &Value, theme: &Theme) -> Option<Box<Fmt>> {
    if !f.is_object() {
        return None;
    }
    let t = &f["textFormat"];
    let bg = color(&f["backgroundColorStyle"], &f["backgroundColor"], theme).filter(|c| *c != Color32::WHITE);
    let fg = color(&t["foregroundColorStyle"], &t["foregroundColor"], theme).filter(|c| *c != Color32::BLACK);
    let b = &f["borders"];
    let fmt = Fmt {
        bg,
        fg,
        bold: t["bold"].as_bool().unwrap_or(false),
        italic: t["italic"].as_bool().unwrap_or(false),
        strike: t["strikethrough"].as_bool().unwrap_or(false),
        underline: t["underline"].as_bool().unwrap_or(false),
        size: t["fontSize"].as_f64().unwrap_or(10.0) as f32,
        family: t["fontFamily"].as_str().filter(|f| !f.eq_ignore_ascii_case("arial")).unwrap_or("").to_string(),
        halign: match f["horizontalAlignment"].as_str() {
            Some("LEFT") => Some(HAlign::Left),
            Some("CENTER") => Some(HAlign::Center),
            Some("RIGHT") => Some(HAlign::Right),
            _ => None,
        },
        valign: match f["verticalAlignment"].as_str() {
            Some("TOP") => VAlign::Top,
            Some("MIDDLE") => VAlign::Middle,
            _ => VAlign::Bottom,
        },
        wrap: match f["wrapStrategy"].as_str() {
            Some("WRAP") => Wrap::Wrap,
            Some("CLIP") => Wrap::Clip,
            _ => Wrap::Overflow,
        },
        borders: [border(&b["top"], theme), border(&b["bottom"], theme), border(&b["left"], theme), border(&b["right"], theme)],
        num_type: f["numberFormat"]["type"].as_str().unwrap_or("").into(),
        num_pattern: f["numberFormat"]["pattern"].as_str().unwrap_or("").into(),
    };
    if fmt == Fmt::default() { None } else { Some(Box::new(fmt)) }
}

pub fn parse_cell(v: &Value, theme: &Theme) -> Cell {
    let shown = v["formattedValue"].as_str().unwrap_or("").to_string();
    let ev = &v["effectiveValue"];
    let kind = if ev.get("numberValue").is_some() {
        Kind::Number
    } else if ev.get("boolValue").is_some() {
        Kind::Bool
    } else if ev.get("errorValue").is_some() {
        Kind::Error
    } else if ev.get("stringValue").is_some() {
        Kind::Text
    } else {
        Kind::Empty
    };
    let fmt = parse_fmt(&v["effectiveFormat"], theme);
    let uv = &v["userEnteredValue"];
    let num_type = fmt.as_ref().map(|f| f.num_type.as_str()).unwrap_or("");
    let input = if let Some(f) = uv["formulaValue"].as_str() {
        f.to_string()
    } else if let Some(s) = uv["stringValue"].as_str() {
        s.to_string()
    } else if let Some(n) = uv["numberValue"].as_f64() {
        match num_type {
            "DATE" | "TIME" | "DATE_TIME" | "PERCENT" | "SCIENTIFIC" => shown.clone(),
            _ => plain_number(n),
        }
    } else if let Some(b) = uv["boolValue"].as_bool() {
        if b { "TRUE".into() } else { "FALSE".into() }
    } else {
        String::new()
    };
    let dv = &v["dataValidation"]["condition"];
    let validation = match dv["type"].as_str() {
        Some("BOOLEAN") => Some(Validation::Checkbox),
        Some("ONE_OF_LIST") => Some(Validation::List(
            dv["values"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|x| x["userEnteredValue"].as_str().map(String::from))
                .collect(),
        )),
        Some("ONE_OF_RANGE") => dv["values"][0]["userEnteredValue"].as_str().map(|r| Validation::Range(r.to_string())),
        _ => None,
    };
    let link = v["hyperlink"].as_str().map(String::from).or_else(|| {
        v["effectiveFormat"]["textFormat"]["link"]["uri"].as_str().map(String::from)
    });
    let runs = parse_runs(&v["textFormatRuns"], theme);
    // a link inside the text: show it under the cell like a whole-cell link
    let link = link.or_else(|| runs.as_ref().and_then(|r| r.runs.iter().find_map(|r| r.link.clone())));
    Cell {
        runs,
        shown,
        input,
        kind,
        fmt,
        uval: if uv.is_null() { None } else { Some(uv.clone()) },
        ufmt: if v["userEnteredFormat"].is_null() { None } else { Some(v["userEnteredFormat"].clone()) },
        note: v["note"].as_str().map(String::from),
        link,
        validation,
        udv: if v["dataValidation"].is_null() { None } else { Some(v["dataValidation"].clone()) },
        pending: false,
    }
}

fn parse_runs(v: &Value, theme: &Theme) -> Option<Box<Runs>> {
    let list = v.as_array().filter(|a| !a.is_empty())?;
    let runs = list
        .iter()
        .map(|r| {
            let f = &r["format"];
            Run {
                start: idx(&r["startIndex"]),
                bold: f["bold"].as_bool(),
                italic: f["italic"].as_bool(),
                strike: f["strikethrough"].as_bool(),
                underline: f["underline"].as_bool(),
                color: color(&f["foregroundColorStyle"], &f["foregroundColor"], theme),
                size: f["fontSize"].as_f64().map(|s| s as f32),
                family: f["fontFamily"].as_str().map(String::from),
                link: f["link"]["uri"].as_str().map(String::from),
            }
        })
        .collect();
    Some(Box::new(Runs { runs, raw: v.clone() }))
}

fn sizes(meta: &Value, hidden_keys: &[&str]) -> Vec<f32> {
    meta.as_array()
        .into_iter()
        .flatten()
        .map(|m| {
            if hidden_keys.iter().any(|k| m[*k].as_bool() == Some(true)) {
                0.0
            } else {
                m["pixelSize"].as_f64().unwrap_or(0.0) as f32
            }
        })
        .collect()
}

/// The sizes Google keeps for hidden rows / columns.
fn hidden_sizes(meta: &Value, rows: bool) -> impl Iterator<Item = ((bool, usize), f32)> + '_ {
    meta.as_array().into_iter().flatten().enumerate().filter_map(move |(i, m)| {
        let hidden = m["hiddenByUser"].as_bool() == Some(true);
        let px = m["pixelSize"].as_f64().filter(|p| *p > 0.0)? as f32;
        hidden.then_some(((rows, i), px))
    })
}

pub fn parse_grid(s: &Value, theme: &Theme) -> Grid {
    let d = &s["data"][0];
    let rows = s["properties"]["gridProperties"]["rowCount"].as_u64().unwrap_or(1000) as usize;
    let cols = s["properties"]["gridProperties"]["columnCount"].as_u64().unwrap_or(26) as usize;
    let mut cells: Vec<Vec<Cell>> = d["rowData"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| row["values"].as_array().into_iter().flatten().map(|c| parse_cell(c, theme)).collect())
        .collect();
    while cells.last().is_some_and(|r| r.iter().all(|c| c.is_empty() && c.fmt.is_none())) {
        cells.pop();
    }
    let merges = s["merges"].as_array().into_iter().flatten().map(|m| grid_range(m, rows, cols)).collect();
    let bands = s["bandedRanges"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|b| {
            let p = &b["rowProperties"];
            if !p.is_object() {
                return None;
            }
            Some(Band {
                id: b["bandedRangeId"].as_i64().unwrap_or(0),
                range: grid_range(&b["range"], rows, cols),
                header: color(&p["headerColorStyle"], &p["headerColor"], theme),
                first: color(&p["firstBandColorStyle"], &p["firstBandColor"], theme),
                second: color(&p["secondBandColorStyle"], &p["secondBandColor"], theme),
                footer: color(&p["footerColorStyle"], &p["footerColor"], theme),
            })
        })
        .collect();
    Grid {
        cells,
        row_h: sizes(&d["rowMetadata"], &["hiddenByUser", "hiddenByFilter"]),
        col_w: sizes(&d["columnMetadata"], &["hiddenByUser"]),
        merges,
        bands,
        filter: s.get("basicFilter").filter(|f| f.is_object()).map(|f| crate::filter::parse(f, grid_range(&f["range"], rows, cols), &d["rowMetadata"])),
        fit: None,
        charts: s["charts"].as_array().map_or(0, |a| a.len()),
        cf_rules: s["conditionalFormats"].as_array().cloned().unwrap_or_default(),
        hidden_px: hidden_sizes(&d["rowMetadata"], true).chain(hidden_sizes(&d["columnMetadata"], false)).collect(),
    }
}

/// CellData JSON that restores a cell exactly (for undo).
pub fn restore_cell_json(c: Option<&Cell>) -> Value {
    let mut o = serde_json::Map::new();
    if let Some(c) = c {
        if let Some(v) = &c.uval {
            o.insert("userEnteredValue".into(), v.clone());
        }
        if let Some(f) = &c.ufmt {
            o.insert("userEnteredFormat".into(), f.clone());
        }
        if let Some(n) = &c.note {
            o.insert("note".into(), json!(n));
        }
        if let Some(dv) = &c.udv {
            o.insert("dataValidation".into(), dv.clone());
        }
        if let Some(r) = &c.runs {
            o.insert("textFormatRuns".into(), r.raw.clone());
        }
    }
    Value::Object(o)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cells() {
        let theme = Theme::new();
        let c = parse_cell(
            &json!({
                "formattedValue": "$1,200.00",
                "userEnteredValue": {"formulaValue": "=SUM(A1:A3)"},
                "effectiveValue": {"numberValue": 1200},
                "effectiveFormat": {"textFormat": {"bold": true, "fontSize": 10}, "horizontalAlignment": "RIGHT",
                                     "backgroundColor": {"red": 1, "green": 1, "blue": 1}}
            }),
            &theme,
        );
        assert_eq!(c.kind, Kind::Number);
        assert_eq!(c.input, "=SUM(A1:A3)");
        let f = c.fmt.unwrap();
        assert!(f.bold);
        assert_eq!(f.bg, None); // white = no fill
        assert_eq!(f.halign, Some(HAlign::Right));

        let c = parse_cell(&json!({"formattedValue": "12.5", "userEnteredValue": {"numberValue": 12.5}, "effectiveValue": {"numberValue": 12.5}}), &theme);
        assert_eq!(c.input, "12.5");
        assert!(c.fmt.is_none());

        let c = parse_cell(&json!({"formattedValue": "TRUE", "userEnteredValue": {"boolValue": true}, "effectiveValue": {"boolValue": true},
            "dataValidation": {"condition": {"type": "BOOLEAN"}}}), &theme);
        assert!(c.checked());
        assert_eq!(c.validation, Some(Validation::Checkbox));
    }

    #[test]
    fn parses_grid() {
        let s = json!({
            "properties": {"sheetId": 7, "title": "Data", "gridProperties": {"rowCount": 50, "columnCount": 5, "frozenRowCount": 1}},
            "merges": [{"sheetId": 7, "startRowIndex": 0, "endRowIndex": 1, "startColumnIndex": 0, "endColumnIndex": 3}],
            "data": [{
                "rowMetadata": [{"pixelSize": 21}, {"pixelSize": 40}, {"pixelSize": 21, "hiddenByUser": true}],
                "columnMetadata": [{"pixelSize": 100}, {"pixelSize": 150}],
                "rowData": [{"values": [{"formattedValue": "a"}]}, {}, {"values": [{}]}]
            }]
        });
        let g = parse_grid(&s, &Theme::new());
        assert_eq!(g.cells.len(), 1); // trailing empty rows dropped
        assert_eq!(g.row_h, vec![21.0, 40.0, 0.0]);
        assert_eq!(g.merges[0], Range { r0: 0, c0: 0, r1: 1, c1: 3 });
        let p = parse_sheet_props(&s["properties"], &Theme::new());
        assert_eq!((p.id, p.rows, p.cols, p.frozen_rows), (7, 50, 5, 1));
    }
}
