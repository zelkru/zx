//! The launcher window: input, results, and what happens on Enter.

use super::files::Files;
use super::paint::{Painter, Picture, RowView, View};
use super::shell::{self, App, Shell};
use super::tray::{self, Command};
use super::*;
use crate::config::{Config, Hotkey, TEMPLATE};
use crate::edit::{Edit, Step};
use crate::query::{self, Choose, Query};
use crate::usage::Usage;
use crate::{calc, pattern, text};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::mem::size_of;
use std::time::{SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::{HINSTANCE, LRESULT, POINT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;

/// How long after closing to free what drawing and searching used.
const REST_AFTER_MS: u32 = 30_000;
const REST_TIMER: usize = 1;
const PLACEHOLDER: &str = "Search...";
const HINT: &str = "? help";
const RELEASES: &str = "https://github.com/zelkru/zx/releases/latest";

enum Action {
    Open(String),
    App {
        target: String,
        id: String,
    },
    Copy(String),
    /// Puts text in the search box.
    Fill(String),
    ChangeHotkey,
    None,
}

struct Row {
    picture: Picture,
    /// What to load the icon from.
    source: String,
    title: String,
    positions: Vec<usize>,
    detail: String,
    action: Action,
}

struct Launcher {
    hwnd: HWND,
    config: Config,
    config_time: Option<SystemTime>,
    /// A problem with the config, shown instead of the placeholder.
    problem: Option<String>,
    /// Shown instead of the placeholder until zx closes.
    notice: Option<String>,
    /// Exists while zx is open and a little longer. It holds most of the memory.
    painter: Option<Painter>,
    shell: Shell,
    files: Files,
    apps: Vec<App>,
    usage: Usage,
    edit: Edit,
    rows: Vec<Row>,
    selected: usize,
    first: usize,
    generation: u64,
    asked_icons: HashSet<String>,
    position: POINT,
    /// Rows that fit between the bar and the bottom of the screen.
    fits: usize,
    mouse: Option<(i32, i32)>,
    surrogate: Option<u16>,
}

thread_local! {
    static LAUNCHER: RefCell<Option<Launcher>> = const { RefCell::new(None) };
    static VISIBLE: Cell<bool> = const { Cell::new(false) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
}

/// Runs something with the launcher. Does nothing when Windows calls back into the window
/// while the launcher is already busy.
fn with<R>(f: impl FnOnce(&mut Launcher) -> R) -> Option<R> {
    LAUNCHER.with(|l| l.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn fatal(message: &str) {
    let message = wide(message);
    unsafe {
        MessageBoxW(None, PCWSTR(message.as_ptr()), w!("zx"), MB_ICONERROR);
    }
}

pub unsafe fn run(background: bool) -> Result<()> {
    unsafe {
        tray::allow_dark_menus();
        let instance = HINSTANCE::from(GetModuleHandleW(None)?);
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(on_message),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&class);
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            CLASS,
            PCWSTR(wide(&instance_name()).as_ptr()),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )?;
        WINDOW.store(hwnd.0 as isize, Ordering::Release);
        TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));

        let (config, problem) = match Config::load() {
            Ok(config) => (config, None),
            Err(problem) => (Config::default(), Some(problem)),
        };
        hook::set(Hotkey::parse(&config.hotkey).unwrap_or_default());
        let launcher = Launcher {
            hwnd,
            config_time: Config::modified(),
            problem,
            notice: None,
            painter: None,
            shell: Shell::start(),
            files: Files::start(&config.exclude, background),
            apps: Vec::new(),
            usage: Usage::load(&data_dir().join("usage.tsv")),
            edit: Edit::default(),
            rows: Vec::new(),
            selected: 0,
            first: 0,
            generation: 0,
            asked_icons: HashSet::new(),
            position: POINT::default(),
            fits: 0,
            mouse: None,
            surrogate: None,
            config,
        };
        launcher.shell.list_apps();
        tray::add(hwnd, &launcher.config.hotkey);
        LAUNCHER.set(Some(launcher));
        hook::start();
        tray::update_autostart();
        if !background {
            show();
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        tray::remove(hwnd);
        // Direct2D has threads of its own, so it has to go while the process is still whole.
        LAUNCHER.take();
        Ok(())
    }
}

fn show() {
    let Some(hwnd) = with(|l| {
        l.prepare();
        l.hwnd
    }) else {
        return;
    };
    VISIBLE.set(true);
    unsafe {
        let _ = KillTimer(Some(hwnd), REST_TIMER);
        let _ = ShowWindow(hwnd, SW_SHOW);
        hook::tap_dummy_key();
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
    }
}

fn hide() {
    if VISIBLE.replace(false)
        && let Some(hwnd) = with(|l| l.hwnd)
    {
        hook::record(false);
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
            SetTimer(Some(hwnd), REST_TIMER, REST_AFTER_MS, None);
        }
    }
}

unsafe extern "system" fn on_message(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let x = i32::from(lparam.0 as i16);
    let y = i32::from((lparam.0 >> 16) as i16);
    match msg {
        WM_INBOX => {
            let events = std::mem::take(&mut *INBOX.lock().unwrap());
            for event in events {
                match event {
                    Event::Toggle if VISIBLE.get() => hide(),
                    Event::Toggle => show(),
                    other => {
                        with(|l| l.receive(other));
                    }
                }
            }
        }
        WM_OPEN => show(),
        // Posted rather than handled here: this arrives in the middle of other calls.
        WM_ACTIVATE if wparam.0 as u32 & 0xffff == WA_INACTIVE => unsafe {
            let _ = PostMessageW(Some(hwnd), WM_LOST_FOCUS, WPARAM(0), LPARAM(0));
        },
        WM_LOST_FOCUS if unsafe { GetForegroundWindow() } != hwnd => hide(),
        WM_TIMER => unsafe {
            let _ = KillTimer(Some(hwnd), REST_TIMER);
            with(|l| l.rest());
        },
        WM_CLOSE => hide(),
        WM_KEYDOWN => on_key(VIRTUAL_KEY(wparam.0 as u16)),
        WM_CHAR => {
            with(|l| l.on_char(wparam.0 as u16));
        }
        WM_MOUSEMOVE => {
            with(|l| l.on_mouse_move(x, y));
        }
        WM_LBUTTONUP => {
            if with(|l| l.click(y)) == Some(true) {
                activate(Mode::Open);
            }
        }
        WM_MOUSEWHEEL => {
            let up = (wparam.0 >> 16) as u16 as i16 > 0;
            with(|l| l.scroll(up));
        }
        WM_TRAY => match lparam.0 as u32 & 0xffff {
            WM_LBUTTONUP => show(),
            WM_RBUTTONUP => on_tray_menu(hwnd),
            _ => {}
        },
        WM_QUIT_ZX => unsafe {
            let _ = DestroyWindow(hwnd);
        },
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        _ if msg != 0 && msg == TASKBAR_CREATED.get() => {
            with(|l| tray::add(l.hwnd, &l.config.hotkey));
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
    LRESULT(0)
}

fn on_tray_menu(hwnd: HWND) {
    let files = with(|l| l.files.count()).unwrap_or_default();
    let hotkey = with(|l| query::shown(&l.config.hotkey)).unwrap_or_default();
    match tray::menu(hwnd, files, &hotkey) {
        Some(Command::Open) => show(),
        Some(Command::Hotkey) => {
            show();
            with(|l| l.change_hotkey());
        }
        Some(Command::Config) => {
            if let Some(path) = Config::path() {
                if !path.exists() {
                    let _ = path.parent().map(std::fs::create_dir_all);
                    let _ = std::fs::write(&path, TEMPLATE);
                }
                shell::open_text_file(path.to_string_lossy().into_owned());
            }
        }
        Some(Command::Reindex) => {
            with(|l| l.files.scan());
        }
        Some(Command::Updates) => shell::open(RELEASES.into(), false),
        Some(Command::Autostart) => tray::set_autostart(!tray::autostart()),
        Some(Command::Quit) => unsafe {
            let _ = DestroyWindow(hwnd);
        },
        None => {}
    }
}

fn pressed(key: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(i32::from(key.0)) < 0 }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Open,
    Admin,
    Reveal,
}

fn on_key(key: VIRTUAL_KEY) {
    let (ctrl, shift) = (pressed(VK_CONTROL), pressed(VK_SHIFT));
    match key {
        VK_ESCAPE => hide(),
        VK_RETURN => activate(match (ctrl, shift) {
            (true, true) => Mode::Admin,
            (true, false) => Mode::Reveal,
            _ => Mode::Open,
        }),
        _ => {
            with(|l| l.on_key(key, ctrl, shift));
        }
    }
}

/// Runs the selected row, then closes.
fn activate(mode: Mode) {
    if with(|l| l.activate(mode)) == Some(true) {
        hide();
    }
}

impl Launcher {
    /// Gets a clean, current launcher ready to be shown.
    fn prepare(&mut self) {
        self.reload_config();
        self.shell.list_apps();
        self.files.refresh();
        self.edit.clear();
        self.notice = None;
        self.mouse = None;
        self.place();
        self.search();
    }

    fn rest(&mut self) {
        if !VISIBLE.get() {
            self.painter = None;
            self.files.rest();
        }
    }

    fn reload_config(&mut self) {
        let time = Config::modified();
        if time == self.config_time {
            return;
        }
        self.config_time = time;
        match Config::load() {
            Ok(config) => {
                self.problem = None;
                hook::set(Hotkey::parse(&config.hotkey).unwrap_or_default());
                tray::add(self.hwnd, &config.hotkey);
                if config.exclude != self.config.exclude {
                    self.files.set_exclude(&config.exclude);
                }
                self.painter = None;
                self.config = config;
            }
            Err(problem) => self.problem = Some(problem),
        }
    }

    /// Waits for a new hotkey, which arrives as `Event::Recorded`.
    fn change_hotkey(&mut self) {
        self.edit.clear();
        self.notice = Some("Press the new hotkey, or Esc to cancel".into());
        hook::record(true);
        self.search();
    }

    fn set_hotkey(&mut self, hotkey: Hotkey) {
        self.notice = Some(match hotkey.name() {
            None => "Use Win, Ctrl or Alt with a letter, digit, F key or Space".into(),
            Some(name) => {
                hook::record(false);
                let saved = Config::save_hotkey(&name);
                self.reload_config();
                self.place();
                match saved {
                    Ok(()) => format!("{} opens zx now", query::shown(&name)),
                    Err(problem) => format!("Not saved: {problem}"),
                }
            }
        });
        self.draw();
    }

    /// Centers the bar on the screen with the mouse, leaving room below for results.
    fn place(&mut self) {
        let mut mouse = POINT::default();
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let (mut dpi, mut dpi_y) = (96, 96);
        unsafe {
            let _ = GetCursorPos(&mut mouse);
            let monitor = MonitorFromPoint(mouse, MONITOR_DEFAULTTONEAREST);
            let _ = GetMonitorInfoW(monitor, &mut info);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
        }
        if self.painter.is_none() {
            self.painter = Painter::new(&self.config).ok();
        }
        let Some(painter) = &mut self.painter else { return };
        painter.set_scale(dpi as f32 / 96.0);
        let area = info.rcWork;
        let (width, full) = painter.size(self.config.rows);
        self.position = POINT {
            x: area.left + (area.right - area.left - width) / 2,
            y: area.top + ((area.bottom - area.top - full) / 2).max(0),
        };
        let below = area.bottom - self.position.y;
        self.fits = (1..=50).take_while(|&rows| painter.size(rows).1 <= below).count();
    }

    fn receive(&mut self, event: Event) {
        match event {
            Event::Recorded(hotkey) if VISIBLE.get() => self.set_hotkey(hotkey),
            Event::Apps(apps) => {
                self.apps = apps;
                if VISIBLE.get() && matches!(query::parse(&self.edit.text(), &self.config), Query::Main(_)) {
                    self.refresh_rows();
                }
            }
            Event::Icon(icon) => {
                if let Some(painter) = &mut self.painter
                    && icon.size == painter.icon_size()
                    && let Some((width, height, pixels)) = icon.image
                {
                    painter.add_icon(icon.key, width, height, &pixels);
                    self.draw();
                }
            }
            Event::Files { generation, hits } if generation == self.generation && VISIBLE.get() => {
                let text = self.edit.text();
                let Query::Files(wanted) = query::parse(&text, &self.config) else {
                    return;
                };
                let now = now();
                let mut hits = hits;
                // Files opened before come first. The sort keeps the order of the rest.
                hits.sort_by_key(|hit| std::cmp::Reverse(self.usage.bonus(&hit.path, now)));
                self.rows = hits.into_iter().map(|hit| file_row(hit, wanted)).collect();
                if self.rows.is_empty() {
                    self.rows.push(note(if self.files.is_ready() {
                        "No files found"
                    } else {
                        "Indexing files..."
                    }));
                }
                self.keep_selection();
            }
            Event::IndexChanged if VISIBLE.get() => {
                if let Query::Files(_) = query::parse(&self.edit.text(), &self.config) {
                    self.refresh_rows();
                }
            }
            _ => {}
        }
    }

    /// Searches for new text, starting from the top.
    fn search(&mut self) {
        self.selected = 0;
        self.first = 0;
        self.refresh_rows();
    }

    fn refresh_rows(&mut self) {
        self.generation += 1;
        self.asked_icons.clear();
        let text = self.edit.text();
        match query::parse(&text, &self.config) {
            Query::Empty => self.rows.clear(),
            Query::Help => self.rows = query::help(&self.config).into_iter().map(help_row).collect(),
            Query::Main(text) => self.rows = self.main_rows(text),
            Query::Web("") | Query::Files("") => self.rows.clear(),
            Query::Web(text) => self.rows = vec![self.web_row(text)],
            Query::Files(text) => {
                // The previous results stay until the new ones arrive, which avoids flicker.
                self.files.search(self.generation, text);
                if !self
                    .rows
                    .iter()
                    .all(|r| matches!(r.action, Action::Open(_)) && r.picture != WEB)
                {
                    self.rows.clear();
                }
            }
        }
        self.keep_selection();
    }

    fn main_rows(&self, wanted: &str) -> Vec<Row> {
        let mut rows = Vec::new();
        if let Some(value) = calc::eval(wanted) {
            let result = calc::format(value);
            rows.push(Row {
                picture: Picture::Glyph("="),
                source: String::new(),
                title: result.clone(),
                positions: Vec::new(),
                detail: "copy".into(),
                action: Action::Copy(result),
            });
        }
        let now = now();
        let mut found: Vec<_> = self
            .apps
            .iter()
            .filter_map(|app| {
                let m = text::fuzzy(wanted, &app.name)?;
                Some((m.score + self.usage.bonus(&app.id, now), m.positions, app))
            })
            .collect();
        // Scattered letters only help when nothing matches better.
        if found.iter().any(|(score, ..)| *score >= text::CLEAR_MATCH) {
            found.retain(|(score, ..)| *score >= text::CLEAR_MATCH);
        }
        found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.2.name.cmp(&b.2.name)));
        rows.extend(found.into_iter().map(|(_, positions, app)| Row {
            picture: Picture::Icon(app.id.clone()),
            source: app.target(),
            title: app.name.clone(),
            positions,
            detail: String::new(),
            action: Action::App {
                target: app.target(),
                id: app.id.clone(),
            },
        }));
        if rows.is_empty() {
            rows.push(self.web_row(wanted));
        }
        rows
    }

    fn web_row(&self, text: &str) -> Row {
        Row {
            picture: WEB,
            source: String::new(),
            title: text.to_owned(),
            positions: Vec::new(),
            detail: if query::is_address(text) {
                "open"
            } else {
                "search the web"
            }
            .into(),
            action: Action::Open(query::web_url(text, &self.config.search_url)),
        }
    }

    fn keep_selection(&mut self) {
        let last = self.rows.len().saturating_sub(1);
        self.selected = self.selected.min(last);
        self.first = self.first.min(self.rows.len().saturating_sub(self.room()));
        self.draw();
    }

    /// How many rows are shown at most. The help shows everything that fits on the screen.
    fn room(&self) -> usize {
        let help = matches!(query::parse(&self.edit.text(), &self.config), Query::Help);
        if help {
            self.fits.max(self.config.rows)
        } else {
            self.config.rows
        }
    }

    fn visible_rows(&self) -> usize {
        self.rows.len().min(self.room())
    }

    fn draw(&mut self) {
        let shown = self.first..self.first + self.visible_rows();
        let Some(painter) = &mut self.painter else { return };
        for row in &self.rows[shown.clone()] {
            if let Picture::Icon(key) = &row.picture
                && !painter.has_icon(key)
                && self.asked_icons.insert(key.clone())
            {
                self.shell
                    .load_icon(self.generation, key.clone(), row.source.clone(), painter.icon_size());
            }
        }
        let text = self.edit.text();
        let problem = self.problem.as_ref().map(|p| format!("config: {p}"));
        let notice = problem.or_else(|| self.notice.clone());
        let view = View {
            text: &text,
            caret: self.edit.caret(),
            selection: self.edit.selection(),
            placeholder: notice.as_deref().unwrap_or(PLACEHOLDER),
            hint: if notice.is_some() { "" } else { HINT },
            rows: self.rows[shown]
                .iter()
                .map(|r| RowView {
                    picture: &r.picture,
                    title: &r.title,
                    positions: &r.positions,
                    detail: &r.detail,
                })
                .collect(),
            selected: self.selected - self.first,
        };
        let _ = painter.draw(self.hwnd, self.position, &view);
    }

    fn select(&mut self, row: usize) {
        let room = self.room();
        self.selected = row.min(self.rows.len().saturating_sub(1));
        if self.selected < self.first {
            self.first = self.selected;
        } else if self.selected >= self.first + room {
            self.first = self.selected + 1 - room;
        }
        self.draw();
    }

    fn on_key(&mut self, key: VIRTUAL_KEY, ctrl: bool, shift: bool) {
        let step = if ctrl { Step::Word } else { Step::Char };
        let count = self.rows.len().max(1);
        match key {
            VK_F1 => {
                self.edit.clear();
                self.edit.insert("?");
                return self.search();
            }
            VK_DOWN => return self.select((self.selected + 1) % count),
            VK_UP => return self.select((self.selected + count - 1) % count),
            VK_TAB if shift => return self.select((self.selected + count - 1) % count),
            VK_TAB => return self.select((self.selected + 1) % count),
            VK_NEXT => return self.select(self.selected + self.config.rows),
            VK_PRIOR => return self.select(self.selected.saturating_sub(self.config.rows)),
            VK_LEFT => self.edit.left(step, shift),
            VK_RIGHT => self.edit.right(step, shift),
            VK_HOME => self.edit.left(Step::All, shift),
            VK_END => self.edit.right(Step::All, shift),
            VK_A if ctrl => self.edit.select_all(),
            VK_C if ctrl => {
                let text = self.edit.selected_text();
                if !text.is_empty() {
                    copy_text(self.hwnd, &text);
                }
                return;
            }
            VK_BACK => {
                self.edit.backspace(step);
                return self.search();
            }
            VK_DELETE => {
                self.edit.delete(step);
                return self.search();
            }
            VK_X if ctrl => {
                let text = self.edit.selected_text();
                if !text.is_empty() {
                    copy_text(self.hwnd, &text);
                    self.edit.insert("");
                    self.search();
                }
                return;
            }
            VK_V if ctrl => {
                if let Some(text) = paste_text(self.hwnd) {
                    self.edit.insert(&text);
                    self.search();
                }
                return;
            }
            _ => return,
        }
        self.draw();
    }

    fn on_char(&mut self, unit: u16) {
        // Characters outside the basic plane, like most emoji, arrive in two halves.
        let units = match unit {
            0xd800..=0xdbff => {
                self.surrogate = Some(unit);
                return;
            }
            _ => self.surrogate.take().into_iter().chain(Some(unit)),
        };
        let typed: String = char::decode_utf16(units)
            .flatten()
            .filter(|c| !c.is_control())
            .collect();
        if !typed.is_empty() {
            self.edit.insert(&typed);
            self.search();
        }
    }

    fn on_mouse_move(&mut self, x: i32, y: i32) {
        // Opening under a still mouse also sends this message. Only real movement selects.
        if self.mouse.replace((x, y)).is_none_or(|last| last == (x, y)) {
            return;
        }
        if let Some(row) = self.row_at(y)
            && self.first + row != self.selected
        {
            self.select(self.first + row);
        }
    }

    fn row_at(&self, y: i32) -> Option<usize> {
        self.painter.as_ref()?.row_at(y, self.visible_rows())
    }

    fn click(&mut self, y: i32) -> bool {
        let row = self.row_at(y);
        if let Some(row) = row {
            self.selected = self.first + row;
        }
        row.is_some()
    }

    fn scroll(&mut self, up: bool) {
        let to = if up {
            self.selected.saturating_sub(1)
        } else {
            self.selected + 1
        };
        self.select(to);
    }

    /// Returns true when zx should close.
    fn activate(&mut self, mode: Mode) -> bool {
        let Some(row) = self.rows.get(self.selected) else {
            return false;
        };
        match &row.action {
            Action::None => return false,
            Action::Copy(text) => copy_text(self.hwnd, text),
            Action::ChangeHotkey => {
                self.change_hotkey();
                return false;
            }
            Action::Fill(text) => {
                let text = text.clone();
                self.edit.clear();
                self.edit.insert(&text);
                self.search();
                return false;
            }
            Action::Open(target) if mode == Mode::Reveal && row.picture != WEB => shell::reveal(target.clone()),
            Action::Open(target) if row.picture == WEB => shell::open(target.clone(), false),
            Action::Open(target) => {
                shell::open(target.clone(), mode == Mode::Admin);
                self.usage.record(target, now());
                self.usage.save(&data_dir().join("usage.tsv"));
            }
            Action::App { target, .. } if mode == Mode::Reveal => shell::reveal(target.clone()),
            Action::App { target, id } => {
                shell::open(target.clone(), mode == Mode::Admin);
                self.usage.record(id, now());
                self.usage.save(&data_dir().join("usage.tsv"));
            }
        }
        true
    }
}

const WEB: Picture = Picture::Glyph("↗");

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn help_row(tip: query::Tip) -> Row {
    let action = match tip.choose {
        Choose::Nothing => Action::None,
        Choose::Try(example) => Action::Fill(example),
        Choose::ChangeHotkey => Action::ChangeHotkey,
    };
    Row {
        picture: Picture::Glyph(if matches!(action, Action::None) { " " } else { "›" }),
        source: String::new(),
        positions: (0..tip.keys.chars().count()).collect(),
        title: tip.keys,
        detail: tip.meaning.to_owned(),
        action,
    }
}

fn note(text: &str) -> Row {
    Row {
        picture: Picture::Glyph(" "),
        source: String::new(),
        title: text.to_owned(),
        positions: Vec::new(),
        detail: String::new(),
        action: Action::None,
    }
}

fn file_row(hit: crate::index::Hit, wanted: &str) -> Row {
    let pattern = pattern::parse(wanted);
    let words: Vec<&str> = pattern.iter().filter(|w| !w.exclude).map(|w| w.text.as_str()).collect();
    let folder = hit
        .path
        .strip_suffix(&hit.name)
        .unwrap_or_default()
        .trim_end_matches('\\');
    let folder = if folder.ends_with(':') {
        format!("{folder}\\")
    } else {
        folder.to_owned()
    };
    let extension = hit
        .name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    // Files of a type share an icon, except the ones that carry their own.
    let key = match extension.as_str() {
        _ if hit.is_dir => "folder".to_owned(),
        "exe" | "lnk" | "ico" | "url" => hit.path.clone(),
        other => format!("type:{other}"),
    };
    Row {
        picture: Picture::Icon(key),
        source: hit.path.clone(),
        positions: text::highlight(&words, &hit.name),
        title: hit.name,
        detail: folder,
        action: Action::Open(hit.path),
    }
}
