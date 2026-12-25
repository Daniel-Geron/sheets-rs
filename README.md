<p align="center"><img src="docs/icon.png" width="96" alt="sheets-rs icon"></p>

<h1 align="center">sheets-rs</h1>

<p align="center">
A fast, native Google Sheets client for Windows, written in Rust.<br>
No Electron, no browser engine, no GPU: one <code>sheets.exe</code> that uses about 15 MB of RAM.
</p>

<p align="center"><img src="docs/budget-light.png" alt="A budget spreadsheet open in sheets-rs" width="900"></p>

Your real spreadsheets, live from Google: formulas are calculated by Google, edits are saved to
Drive as you type, and your Apps Script menus show up in the menu bar. The interface follows
Google Sheets' layout so nothing feels unfamiliar, but it opens in a moment and stays tiny.

- **Fast:** opens straight into a spreadsheet, redraws only what changed, and lays out only the
  cells on screen.
- **Light:** egui drawn by a small CPU rasterizer into a plain Win32 window. No webview, no graphics driver.
- **Familiar:** menu bar, toolbar, formula bar, sheet tabs (drag to reorder), filters, find & replace,
  undo / redo, fill handle, copy / paste with Excel.
- **Your scripts work:** custom `onOpen` menus, macros and `@customfunction`s from Apps Script.
- **Right-to-left:** Hebrew and mixed-direction text, and right-to-left sheets.
- **Private:** talks to Google's APIs with your own OAuth client. No telemetry, no servers in between.

| | |
|---|---|
| ![Dark mode](docs/budget-dark.png) | ![Apps Script menus](docs/apps-script-menu.png) |
| Dark mode follows Windows | Custom menus from your Apps Script |
| ![Right-to-left sheet](docs/hebrew-rtl.png) | ![Home screen](docs/home-dark.png) |
| Right-to-left sheets and Hebrew text | Your spreadsheets from Drive |

Screenshots use the built-in demo (`sheets.exe --demo`) with made-up data.

## Download

Get `sheets.exe` from the [latest release](https://github.com/Daniel-Geron/sheets-rs/releases/latest)
(Windows 10/11 x64), then do the one-time setup below. Or build it yourself:

## Build and run

```powershell
.\build.ps1                          # -> target\release\sheets.exe
target\release\sheets.exe --demo     # try it without a Google account
target\release\sheets.exe "https://docs.google.com/spreadsheets/d/…/edit#gid=0"   # open one directly
.\build.ps1 -Command test            # unit tests
```

`build.ps1` picks a Visual Studio install that actually has the x64 C++ libraries.

## Setup (one time)

sheets-rs doesn't ship with an OAuth client or any keys. You use your own free Google Cloud
project, so your data only ever goes between your PC and Google:

1. In [Google Cloud Console](https://console.cloud.google.com/), create a project and enable the
   **Google Sheets API** and **Google Drive API** (APIs & Services → Library).
2. On the OAuth consent screen, add yourself as a test user.
3. Create an OAuth client of type **Desktop app**, download its JSON, and put the
   `client_secret_….json` file in `%APPDATA%\sheets-rs` (the app shows this folder on first start).
   Or set `SHEETS_CLIENT_ID` and `SHEETS_CLIENT_SECRET`.
4. Start the app and click **Sign in with Google**.

If you already use the sibling app gcal-rs, its client in `%APPDATA%\gcal-rs` is picked up
automatically; just enable the two APIs in that project.

Permissions asked for: Google Sheets (read and edit cells) and Google Drive (list your
spreadsheets, rename, copy, star and trash them). The refresh token is stored in Windows
Credential Manager.

## What it does

**Home screen**
- Your spreadsheets from Drive, most recent first (or A–Z), with owner and last-opened date.
- Search by name (the list narrows as you type; Enter searches all of Drive), create a blank
  spreadsheet, open any spreadsheet from its link.
- ↑ / ↓ and Enter pick and open a file.
- Right-click a file: open, open in browser, rename, make a copy, star, move to trash (with Undo).

**Opening a spreadsheet directly**
- Pass a link or ID on the command line (`sheets.exe <link>`); a `#gid=` in the link picks the tab.
- Right-click a spreadsheet → **Create desktop shortcut** (or File → Create desktop shortcut inside one).
- File → **Download**: Excel, PDF, OpenDocument, or the current sheet as CSV / TSV, saved to Downloads.
- Settings → **When the app starts**: show your spreadsheets, reopen the last one, or always open a
  specific one (also File → "Open when the app starts").

**Grid**
- Cell values exactly as Google formats them (dates, currency, percent…), computed by Google:
  formulas are calculated by Google itself, so every function works.
- Cells use Arial like Google Sheets, and each cell's own font (Calibri, Georgia, Times New Roman,
  Verdana, Courier New and the other fonts Windows has; Google-only fonts are drawn in Arial). The
  font menu shows each name in its own font.
- Formats: bold, italic, underline, strikethrough, font size, text and fill colors, horizontal
  and vertical alignment, wrap / overflow / clip, borders, merged cells, alternating colors,
  conditional formatting results, hidden rows and columns, custom row heights and column widths.
- Frozen rows and columns (drag the thick gray bars by the headers to freeze more or fewer),
  hidden gridlines, right-to-left sheets, Hebrew and mixed text in cells and editors.
- Checkboxes (click or Space to toggle), dropdown lists, notes (hover the corner marker), links
  (shown under the selected cell; Ctrl+click opens), error markers with the error on hover.
- Rich text: cells where only some words are bold, italic, colored, a different size or a link.
- `=SPARKLINE()` cells (line, column, bar and win/loss, with their color options) and `=IMAGE()`
  cells (all four sizing modes). Google sends no value for these, so the app draws them from the formula.
- Tabs with charts say so in the bottom bar (click to see them in the browser).
- Conditional formatting colors, as Google applies them.
- Zoom 50–200 % (Ctrl+wheel, Ctrl +/−/0).

**Editing**
- Type to replace, F2 / Enter / double-click (or click a selected cell again) to edit, Alt+Enter for
  a new line, Esc cancels. After typing across with Tab, Enter goes to the next row, back in the
  column you started in.
- Formula bar (drag its bottom edge, or its arrow, for more lines) and name box (type `B12` or
  `A1:C9` to jump).
- Ctrl+click or Ctrl+drag selects several ranges at once, for formatting, borders, clearing,
  checkboxes, totals, and deleting or hiding rows and columns.
- Paint format: click the brush, then click or drag over the cells to give them the same look.
- Move cells by dragging the selection's edge (the pointer turns into a hand), and move rows or
  columns by dragging their selected headers. Undo puts them back.
- AutoComplete: typing text in a cell suggests the matching entry from the same column; Enter or
  Tab takes it, Esc dismisses it.
- While typing a formula, click or drag cells (or use the arrow keys) to insert references;
  references are highlighted in color. F4 switches a reference between A1, $A$1, A$1 and $A1.
  Missing closing parentheses are added for you, and Ctrl+Shift+Enter wraps it in ARRAYFORMULA.
- Formula help: function names are suggested as you type (↑/↓ to choose, Tab or Enter to insert,
  Esc to hide), and inside a function the argument you're on is highlighted with a short
  description. Your Apps Script custom functions are suggested too.
- Alt+↓ opens a dropdown cell's list; ↑ / ↓ and Enter pick from it.
- Ctrl+Alt+= / Ctrl+Alt+− insert / delete rows (columns, when whole columns are selected).
- Checkboxes and dropdowns: right-click → Insert checkbox / Dropdown… (items you type, or the values
  of a range), and Remove checkboxes / dropdowns. Dropdowns that list a range work too.
- Ctrl+; inserts today's date, Ctrl+Shift+; the time.
- Copy / cut / paste: inside the app it pastes like Google does (formulas adjust, formats come
  along); from other programs it pastes tab-separated text (Excel, web tables). Ctrl+Shift+V
  pastes values only. A single value pasted into a selection fills every cell.
- Fill handle (drag the little square) continues series like Google; double-click it to fill down as
  far as the data beside it. Ctrl+D / Ctrl+R fill down / right.
- Toolbar: undo/redo, paint format, zoom, currency, percent, decimal places, number formats, font,
  font size, B / I / S / U, colors (with your own custom colors), borders (all ten kinds, with line
  color and style), merge, alignment, wrapping, link, note, Σ (SUM), filter. What doesn't fit in a
  narrow window moves into a ⋯ menu.
- Number formats show at once (Google's own text replaces them when saved), including custom
  patterns (Format → Number → Custom number format, with a preview).
- Format → Conditional formatting: see the tab's rules, remove them, and add new ones (empty / not
  empty, text contains / starts with / is exactly…, greater / less than, between, custom formula)
  with bold, italic, underline, strikethrough, text and fill colors. Format → Alternating colors
  with Google's styles.
- Data → Randomize range, Data cleanup (remove duplicates, trim whitespace), Split text to columns.
- Insert → Cells and Edit → Delete cells, shifting the others down / right or up / left.
- Edit → Paste special → Values only (Ctrl+Shift+V) or Format only (Ctrl+Alt+V).
- Edit → Move: the selected rows up / down or columns left / right.
- View → Show: gridlines (saved to the tab, as in Google), formula bar, formulas.
- Help → Search the menus (Alt+/): type part of a command's name and press Enter.
- Right-click menus on cells, row and column headers: insert / delete / clear / hide / unhide
  rows and columns, insert / delete cells, fit to data, resize to a size you type, sort sheet or
  range A→Z / Z→A, freeze, merge, link, note. Hidden rows and columns get Google's little arrows
  in the headers: click them to show those again.
- Sorting puts numbers before text and blank cells last, as Google does, and a filter keeps
  hiding the rows it should after a sort.
- Cells stretch to fit their text, in every spreadsheet: columns widen for text that would spill
  over (up to 600 px), rows grow for wrapped, multi-line and larger text. This only changes how the
  app shows the sheet, never the sizes saved in Google, and never makes anything smaller. Turn it
  off in View → Show → Fit cells to text (or Settings).
- Drag header edges to resize (a column or row you drag keeps your size for the rest of the
  session). Double-click a column or row edge, or right-click the header → **Fit to data**, to save
  a size that fits the content to Google. Rows you edit grow there too when wrapped or larger text
  no longer fits.
- Undo / redo (Ctrl+Z / Ctrl+Y) for all of the above, including deleting rows and columns.
- Sheet tabs: add, switch (Ctrl+PgUp/PgDn), rename (double-click), duplicate, delete, color,
  hide / unhide, move left / right.
- Find (Ctrl+F) and find & replace (Ctrl+H, undoable).
- Filters: create / remove one from the toolbar's filter button or the right-click menu. Each
  header gets a button with Sort A → Z / Z → A and a filter-by-values list (with search, Select all
  and Clear). Filtered columns show a filled button. Condition filters set in the browser are kept.
- Status line: totals of the selected cells, in the cells' number format ("Sum: $10,530.00").
  Click it to choose which show: Sum, Average, Min, Max, Count and Count numbers.

**Apps Script (Extensions)**
- Connect the spreadsheet's script once (Extensions → Connect Apps Script, paste the address of the
  script editor tab). Google has no way for apps to look this up, so it's remembered per spreadsheet.
- Custom menus your `onOpen` builds appear in the menu bar after Help, as in the browser,
  with separators and submenus. Macros, add-on menus, every runnable function, and your
  `@customfunction`s (click to type one into a cell) are under **Extensions**.
- Clicking an item runs the function in Apps Script (your latest saved code), then reloads the
  sheet. Errors show the message and the line. Permissions the script needs (Gmail, Calendar,
  external requests…) are asked for in the browser the first time.
- Custom functions in formulas need nothing: Google calculates them like any other function.
- Running needs one-time setup that Google requires for any outside app; the app walks you through it
  (Extensions → Set up running from this app): switch the script to this app's Cloud project number,
  deploy it once as an *API executable*, and turn on the Apps Script API.
- Limits (Google's, not the app's): dialogs, sidebars, alerts and toasts only work in the browser
  (the app warns before running a function that uses them and offers the browser); when run from here,
  "the active range" is A1 of the first sheet; `onEdit` triggers don't fire for edits made
  through the API (time-driven and form triggers keep working as usual).

**Sync**
- Every edit shows instantly and is saved to Google in order in the background ("Saving…" →
  "All changes saved in Drive"). If Google rejects one, the sheet reloads Google's version.
- Other people's changes are picked up every 30 seconds while the window is focused (setting),
  and F5 reloads right away.
- Offline: if the connection drops, edits stay on screen and are saved when it's back
  ("Offline: changes will be saved when you're back online"). Closing the window while edits are
  still waiting asks first. Edits that could be applied twice if repeated (inserting rows, adding a
  tab) aren't retried after an unclear network error; the sheet reloads instead.

## Not supported (open the spreadsheet in your browser for these)

Charts, drawings and pictures placed over the cells aren't drawn; sparklines that read another tab aren't either; filter views, editing condition filters, pivot tables,
data validation rules other than checkboxes and dropdowns, color-scale conditional formatting (shown, and
can be removed, but not added), protected ranges, comments, version history,
sharing, Marketplace add-ons, and script sidebars / dialogs. The **Share** button and File → Share / open in browser open the spreadsheet in the browser for these.

## How it stays small

The same approach as gcal-rs: egui draws into a CPU framebuffer (`raster.rs`) shown with GDI
through `softbuffer`, so the process never loads a graphics driver or a browser engine. Fonts and
icons come from Windows. The grid only lays out the cells that are on screen, and the app only
redraws when something changes.

## Files

| | |
|---|---|
| `src/app.rs` | state, sign-in, loading, the writer thread, undo/redo, dialogs |
| `src/grid.rs` | drawing the grid, mouse interaction, in-cell editor, context menus |
| `src/menus.rs` | menu bar: File, Edit, View, Insert, Format, Data, Help |
| `src/chrome.rs` | title bar, toolbar, formula bar, sheet tabs, find bar, keyboard shortcuts |
| `src/home.rs` | file list |
| `src/ops.rs` | edits: local apply, Google requests, undo snapshots, clipboard parsing |
| `src/api.rs` | Sheets v4 + Drive v3 REST client and JSON parsing |
| `src/model.rs` | cells, formats, ranges, A1 notation |
| `src/script.rs` | reading Apps Script code: menus, macros, functions, needed permissions |
| `src/extensions.rs` | Extensions menu, running scripts, extra permissions, desktop shortcuts |
| `src/functions.rs` | formula autocomplete and argument help (function catalog) |
| `src/tools.rs` | checkboxes / dropdowns, downloads, date and time shortcuts |
| `src/filter.rs` | filters: header buttons, sort / filter-by-values menu, create / remove |
| `src/demo.rs` | sample data for `--demo` |
| `src/backend.rs`, `src/raster.rs` | the window + CPU renderer (shared with gcal-rs) |
| `src/bidi.rs` | right-to-left text (shared with gcal-rs) |
| `src/auth.rs` | OAuth in the system browser (shared with gcal-rs) |

## Privacy

- No telemetry, analytics or crash reporting. The app talks to Google's APIs
  (`googleapis.com`, `accounts.google.com`, `docs.google.com` for downloads, `script.google.com`), and:
  - the web addresses in `=IMAGE()` cells, to show the pictures (as your browser would; Google's own
    site fetches them for you instead). Addresses on your PC or local network are never contacted, your
    Google sign-in is never sent, and Settings → "Show pictures in IMAGE() cells" turns this off;
  - GitHub, once a day, to see whether a newer version is out. Nothing about you or your spreadsheets
    is sent. Settings → "Tell me when a new version is out" turns this off.
- Links in cells only open if they're web or email links, so a shared spreadsheet can't start programs.
- Sign-in happens in your own browser. The refresh token (and a short-lived access token) are
  kept in Windows Credential Manager; settings are in `%APPDATA%\sheets-rs`.
- Your OAuth client is your own; nobody else can use it to reach your data.

## License and disclaimer

MIT licensed, see [LICENSE](LICENSE).

sheets-rs is an independent, unofficial project. It is not made, endorsed or supported by
Google LLC. Google, Google Sheets, Google Drive and Apps Script are trademarks of Google LLC
and are used here only to describe what the app works with. The app uses Google's public APIs;
using them is subject to the [Google APIs Terms of Service](https://developers.google.com/terms)
and the [Google API Services User Data Policy](https://developers.google.com/terms/api-services-user-data-policy)
for the OAuth client you create. The icon and all code are original.
