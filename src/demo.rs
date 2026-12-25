//! `--demo`: sample spreadsheets so the UI can be tried without a Google account.

use crate::app::{App, Doc};
use crate::model::*;
use egui::Color32;
use serde_json::json;

fn text(s: &str) -> Cell {
    Cell { shown: s.into(), input: s.into(), kind: Kind::Text, uval: Some(json!({"stringValue": s})), ..Default::default() }
}

fn num(n: f64, shown: &str) -> Cell {
    Cell { shown: shown.into(), input: plain_number(n), kind: Kind::Number, uval: Some(json!({"numberValue": n})), ..Default::default() }
}

fn formula(f: &str, shown: &str) -> Cell {
    Cell { shown: shown.into(), input: f.into(), kind: Kind::Number, uval: Some(json!({"formulaValue": f})), ..Default::default() }
}

fn with(mut c: Cell, f: impl FnOnce(&mut Fmt)) -> Cell {
    let mut fmt = c.fmt.take().map(|b| *b).unwrap_or_default();
    f(&mut fmt);
    c.fmt = Some(Box::new(fmt));
    c
}

fn check(on: bool) -> Cell {
    Cell {
        shown: if on { "TRUE" } else { "FALSE" }.into(),
        input: if on { "TRUE" } else { "FALSE" }.into(),
        kind: Kind::Bool,
        validation: Some(Validation::Checkbox),
        ..Default::default()
    }
}

fn pick(v: &str, opts: &[&str]) -> Cell {
    Cell { validation: Some(Validation::List(opts.iter().map(|s| s.to_string()).collect())), ..text(v) }
}

fn money(n: f64) -> String {
    let s = format!("{:.2}", n.abs());
    let (int, dec) = s.split_once('.').unwrap();
    let mut out = String::new();
    for (i, ch) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    format!("{}${out}.{dec}", if n < 0.0 { "-" } else { "" })
}

fn budget() -> Grid {
    let green = Color32::from_rgb(0x18, 0x80, 0x38);
    let head = |s: &str| with(text(s), |f| {
        f.bold = true;
        f.bg = Some(Color32::from_rgb(0x18, 0x80, 0x38));
        f.fg = Some(Color32::WHITE);
    });
    let items = [
        ("Rent", "Housing", 4200.0, 4200.0, true),
        ("Groceries", "Food", 1800.0, 1932.4, true),
        ("Electricity", "Utilities", 350.0, 298.15, true),
        ("Internet", "Utilities", 120.0, 120.0, true),
        ("Gym", "Health", 250.0, 250.0, false),
        ("סופר שכונתי", "Food", 400.0, 455.9, false),
        ("Car insurance", "Transport", 310.0, 310.0, true),
        ("Fuel", "Transport", 600.0, 541.3, false),
        ("Restaurants", "Food", 500.0, 688.0, false),
        ("Savings", "Savings", 2000.0, 2000.0, true),
    ];
    let cats = ["Housing", "Food", "Utilities", "Health", "Transport", "Savings"];
    let mut cells: Vec<Vec<Cell>> = vec![];
    cells.push(vec![with(text("Monthly budget · December"), |f| {
        f.bold = true;
        f.size = 16.0;
        f.fg = Some(green);
        f.valign = VAlign::Middle;
    })]);
    cells.push(vec![head("Item"), head("Category"), head("Planned"), head("Actual"), head("Difference"), head("Paid"), head("Notes")]);
    let mut tp = 0.0;
    let mut ta = 0.0;
    for (i, (name, cat, p, a, paid)) in items.iter().enumerate() {
        let r = i + 3;
        tp += p;
        ta += a;
        let diff = p - a;
        let mut row = vec![
            text(name),
            pick(cat, &cats),
            with(num(*p, &money(*p)), |f| f.num_type = "CURRENCY".into()),
            with(num(*a, &money(*a)), |f| f.num_type = "CURRENCY".into()),
            with(formula(&format!("=C{r}-D{r}"), &money(diff)), |f| {
                f.num_type = "CURRENCY".into();
                if diff < 0.0 {
                    f.fg = Some(Color32::from_rgb(0xd9, 0x30, 0x25));
                }
            }),
            check(*paid),
            text(""),
        ];
        if *name == "Groceries" {
            row[0].note = Some("Includes the holiday dinner shopping.".into());
            // rich text: one bold red word and a link inside the text
            let s = "Pay by Friday, see receipt";
            let mut c = text(s);
            c.runs = Some(Box::new(Runs {
                runs: vec![
                    Run::default(),
                    Run { start: 7, bold: Some(true), color: Some(Color32::from_rgb(0xd9, 0x30, 0x25)), ..Default::default() },
                    Run { start: 13, ..Default::default() },
                    Run { start: 19, link: Some("https://example.com/receipt".into()), ..Default::default() },
                ],
                raw: json!([]),
            }));
            c.link = Some("https://example.com/receipt".into());
            row[6] = c;
        }
        if *name == "Internet" {
            row[6] = Cell { link: Some("https://example.com/isp-bill".into()), ..text("Bill") };
        }
        if *name == "סופר שכונתי" {
            row[6] = text("קניות של סוף שבוע");
        }
        cells.push(row);
    }
    let last = items.len() + 2;
    let total = |c: Cell| with(c, |f| {
        f.bold = true;
        f.borders[0] = Some(Border { color: Color32::BLACK, width: 2.0, dashed: false, double: false });
    });
    cells.push(vec![
        total(text("Total")),
        total(text("")),
        total(with(formula(&format!("=SUM(C3:C{last})"), &money(tp)), |f| f.num_type = "CURRENCY".into())),
        total(with(formula(&format!("=SUM(D3:D{last})"), &money(ta)), |f| f.num_type = "CURRENCY".into())),
        total(with(formula(&format!("=SUM(E3:E{last})"), &money(tp - ta)), |f| f.num_type = "CURRENCY".into())),
        total(formula(&format!("=COUNTIF(F3:F{last},TRUE)"), &format!("{}", items.iter().filter(|x| x.4).count()))),
    ]);
    cells.push(vec![]);
    cells.push(vec![text("Spent so far"), text(""), with(formula(&format!("=D{}/C{}", last + 1, last + 1), &format!("{:.1}%", ta / tp * 100.0)), |f| {
        f.num_type = "PERCENT".into();
        f.bold = true;
    })]);
    cells.push(vec![Cell { kind: Kind::Error, ..formula("=VLOOKUP(\"Rent\",Z1:Z2,2,0)", "#N/A") }]);
    // cells Google sends no value for: the app draws them from the formula
    let pic = |f: &str| Cell { input: f.into(), uval: Some(json!({"formulaValue": f})), ..Default::default() };
    cells.push(vec![]);
    cells.push(vec![text("Actual by item"), text(""), pic(&format!("=SPARKLINE(D3:D{last},{{\"charttype\",\"column\";\"highcolor\",\"#d93025\"}})"))]);
    cells.push(vec![text("Over / under plan"), text(""), pic(&format!("=SPARKLINE(E3:E{last},{{\"charttype\",\"winloss\";\"color\",\"#188038\";\"negcolor\",\"#d93025\"}})"))]);
    cells.push(vec![text("Spending by month"), text(""), pic("=SPARKLINE({9800,10150,9900,10400,10250,10795},{\"linewidth\",2})")]);
    cells.push(vec![text("Savings goal"), text(""), pic("=SPARKLINE({14000},{\"charttype\",\"bar\";\"max\",20000})")]);
    let n = cells.len();
    cells[n - 4].resize_with(7, Cell::default);
    cells[n - 4][6] = pic("=IMAGE(\"https://raw.githubusercontent.com/Daniel-Geron/sheets-rs/main/docs/icon.png\")");
    let mut col_w = vec![DEFAULT_COL_W; 26];
    col_w[0] = 160.0;
    col_w[1] = 120.0;
    col_w[5] = 60.0;
    col_w[6] = 180.0;
    let mut row_h = vec![DEFAULT_ROW_H; 1000];
    row_h[0] = 40.0;
    for h in &mut row_h[n - 4..n] {
        *h = 28.0;
    }
    Grid {
        cells,
        row_h,
        col_w,
        merges: vec![Range { r0: 0, c0: 0, r1: 1, c1: 4 }],
        bands: vec![Band {
            id: 1,
            range: Range { r0: 2, c0: 0, r1: last, c1: 7 },
            header: None,
            first: Some(Color32::WHITE),
            second: Some(Color32::from_rgb(0xe8, 0xf0, 0xfe)),
            footer: None,
        }],
        filter: Some(Filter {
            range: Range { r0: 1, c0: 0, r1: last, c1: 7 },
            raw: json!({"range": {"sheetId": 0, "startRowIndex": 1, "endRowIndex": last, "startColumnIndex": 0, "endColumnIndex": 7}, "filterSpecs": []}),
            hidden_rows: vec![],
        }),
        fit: None,
        // what turns the overspent differences red
        cf_rules: vec![json!({
            "ranges": [{"sheetId": 0, "startRowIndex": 2, "endRowIndex": last, "startColumnIndex": 4, "endColumnIndex": 5}],
            "booleanRule": {"condition": {"type": "NUMBER_LESS", "values": [{"userEnteredValue": "0"}]}, "format": {"textFormat": {"foregroundColorStyle": {"rgbColor": {"red": 0.85, "green": 0.19, "blue": 0.15}}}}}
        })],
        charts: 0,
        hidden_px: Default::default(),
    }
}

fn tasks() -> Grid {
    let head = |s: &str| with(text(s), |f| {
        f.bold = true;
        f.bg = Some(Color32::from_rgb(0xfc, 0xe8, 0xb2));
    });
    let rows = [("לבדוק עבודות", "גבוהה", true), ("להכין תיק לראשון שני", "בינונית", false), ("לקנות מתנה", "נמוכה", false), ("Call the bank", "גבוהה", false)];
    let mut cells = vec![vec![head("משימה"), head("עדיפות"), head("בוצע")]];
    for (t, p, d) in rows {
        cells.push(vec![text(t), pick(p, &["גבוהה", "בינונית", "נמוכה"]), check(d)]);
    }
    let mut col_w = vec![DEFAULT_COL_W; 26];
    col_w[0] = 200.0;
    Grid { cells, col_w, ..Default::default() }
}

pub fn fill(app: &mut App) {
    let book = Book {
        id: "demo".into(),
        title: "Household budget 2026".into(),
        url: String::new(),
        sheets: vec![
            Sheet { id: 0, title: "Budget".into(), rows: 1000, cols: 26, frozen_rows: 2, kind: "GRID".into(), grid: Some(budget()), tab_color: Some(Color32::from_rgb(0x34, 0xa8, 0x53)), ..Default::default() },
            Sheet { id: 1, title: "משימות".into(), index: 1, rows: 1000, cols: 26, rtl: true, kind: "GRID".into(), grid: Some(tasks()), ..Default::default() },
            Sheet { id: 2, title: "Empty".into(), index: 2, rows: 1000, cols: 26, kind: "GRID".into(), grid: Some(Grid::default()), ..Default::default() },
        ],
    };
    let now = time::OffsetDateTime::now_utc().format(&time::format_description::well_known::Rfc3339).unwrap_or_default();
    app.home.files = vec![
        FileInfo { id: "demo".into(), name: "Household budget 2026".into(), modified: now.clone(), viewed: Some(now.clone()), owner: "me".into(), owned_by_me: true, starred: true },
        FileInfo { id: "x2".into(), name: "תכנון חופשה".into(), modified: "2026-11-20T10:00:00Z".into(), viewed: None, owner: "me".into(), owned_by_me: true, starred: false },
        FileInfo { id: "x3".into(), name: "Team roster".into(), modified: "2026-10-02T10:00:00Z".into(), viewed: None, owner: "Dana Levi".into(), owned_by_me: false, starred: false },
    ];
    app.home.loaded_once = true;
    let screen = std::env::args().skip_while(|a| a != "--demo").nth(1).unwrap_or_default();
    if screen != "home" {
        let mut doc = Doc::new_pub(book, Default::default(), None);
        if screen == "rtl" {
            doc.sheet = 1;
        }
        doc.anchor = (4, 3);
        doc.head = (4, 3);
        doc.script = crate::extensions::ScriptState::Ready(demo_script());
        app.doc = Some(doc);
    }
}

/// A sample bound script, read by the same parser as real ones.
fn demo_script() -> crate::script::Script {
    let code = r#"
function onOpen() {
  const ui = SpreadsheetApp.getUi();
  ui.createMenu('Budget tools')
    .addItem('Recalculate totals', 'recalcTotals')
    .addItem('Mark selected as paid', 'markPaid')
    .addSeparator()
    .addSubMenu(ui.createMenu('Export')
      .addItem('Email summary to me', 'emailSummary')
      .addItem('Save as PDF in Drive', 'savePdf'))
    .addToUi();
  ui.createMenu('דוחות').addItem('דוח חודשי', 'monthlyReport').addToUi();
}
function recalcTotals() { SpreadsheetApp.getActive().getSheetByName('Budget'); }
function markPaid() { SpreadsheetApp.getActiveRange().setValue(true); }
function emailSummary() { MailApp.sendEmail(Session.getActiveUser().getEmail(), 'Budget', 'x'); }
function savePdf() { DriveApp.createFile(SpreadsheetApp.getActive().getAs('application/pdf')); }
function monthlyReport() { SpreadsheetApp.getUi().showSidebar(HtmlService.createHtmlOutput('<b>hi</b>')); }
function archiveOld_() {}
/** Converts shekels to dollars. @customfunction */
function TO_USD(ils) { return ils / 3.7; }
"#;
    let content = serde_json::json!({"files": [
        {"name": "Code", "type": "SERVER_JS", "source": code},
        {"name": "appsscript", "type": "JSON", "source": r#"{"sheets": {"macros": [{"menuName": "Format header", "functionName": "formatHeader"}]}}"#},
    ]});
    crate::script::parse("demo-script", &serde_json::json!({"title": "Budget helpers", "parentId": "demo"}), &content)
}
