//! VegaZero.exe: small window around the same actions as vegazero-cli.
#![windows_subsystem = "windows"]

use std::cell::Cell;
use std::ptr::null_mut;
use vegazero::core::engine::Level;
use vegazero::core::preset::VEGA_LOD;
use vegazero::win::actions::{self, Context, with_prefix};
use vegazero::win::win_util::wide;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, IsWindowEnabled, SetFocus};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::{PCWSTR, w};

const APPLY: i32 = 100;
const REVERT: i32 = 101;
const REFRESH: i32 = 102;
const CLEAR_CACHE: i32 = 103;

const LOD_CHOICES: [(i32, PCWSTR); 4] = [
    (VEGA_LOD, w!("+0.500 (VEGA Patch)")),
    (8, w!("+1.000")),
    (16, w!("+2.000")),
    (24, w!("+3.000 (very blurry; shows the setting works)")),
];

#[derive(Clone, Copy, Default)]
struct Ui {
    window: HWND,
    intro: HWND,
    lod_label: HWND,
    lod: HWND,
    apply: HWND,
    revert: HWND,
    refresh: HWND,
    clear_cache: HWND,
    log: HWND,
    font: HFONT,
    mono: HFONT,
    /// The control that had the keyboard when the window was last deactivated.
    focus: HWND,
    dpi: i32,
    busy: bool,
}

thread_local! {
    // Copied in and out, because message boxes and SendMessage re-enter window_proc.
    static UI: Cell<Ui> = Cell::new(Ui { dpi: 96, ..Ui::default() });
}

fn scaled(value: i32) -> i32 {
    (value * UI.get().dpi + 48) / 96
}

fn make_fonts() {
    let mut ui = UI.get();
    unsafe {
        DeleteObject(ui.font);
        DeleteObject(ui.mono);
        let font = |family: u8, face| {
            let quality = u32::from(CLEARTYPE_QUALITY);
            CreateFontW(-scaled(12), 0, 0, 0, FW_NORMAL as i32, 0, 0, 0, 1, 0, 0, quality, family.into(), face)
        };
        ui.font = font(DEFAULT_PITCH | FF_SWISS, w!("Segoe UI"));
        ui.mono = font(FIXED_PITCH | FF_MODERN, w!("Consolas"));
        UI.set(ui);
        for control in [ui.intro, ui.lod_label, ui.lod, ui.apply, ui.revert, ui.refresh, ui.clear_cache] {
            SendMessageW(control, WM_SETFONT, ui.font as usize, 1);
        }
        SendMessageW(ui.log, WM_SETFONT, ui.mono as usize, 1);
    }
}

fn layout() {
    let ui = UI.get();
    let mut client = RECT::default();
    unsafe { GetClientRect(ui.window, &mut client) };
    let place = |control, x, y, width, height| unsafe { MoveWindow(control, x, y, width, height, 1) };
    let margin = scaled(12);
    let width = client.right - margin * 2;
    let mut y = margin;
    place(ui.intro, margin, y, width, scaled(36));
    y += scaled(44);
    place(ui.lod_label, margin, y + scaled(4), scaled(64), scaled(20));
    place(ui.lod, margin + scaled(68), y, scaled(300), scaled(200));
    y += scaled(34);
    let mut x = margin;
    let height = scaled(28);
    for (button, width) in [(ui.apply, 96), (ui.revert, 96), (ui.refresh, 96), (ui.clear_cache, 150)] {
        place(button, x, y, scaled(width), height);
        x += scaled(width) + scaled(8);
    }
    y += height + scaled(12);
    place(ui.log, margin, y, width, client.bottom - y - margin);
}

fn append(text: &str) {
    let log = UI.get().log;
    let text = wide(text.replace('\n', "\r\n"));
    unsafe {
        let end = GetWindowTextLengthW(log);
        SendMessageW(log, EM_SETSEL, end as usize, end as isize);
        SendMessageW(log, EM_REPLACESEL, 0, text.as_ptr() as isize);
    }
}

fn log_message(level: Level, message: &str) {
    append(&(with_prefix(level, message) + "\n"));
}

fn confirm(question: &str) -> bool {
    let style = MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2;
    unsafe { MessageBoxW(UI.get().window, wide(question).as_ptr(), w!("VegaZero"), style) == IDYES }
}

fn set_busy(busy: bool) {
    let ui = Ui { busy, ..UI.get() };
    UI.set(ui);
    unsafe {
        for control in [ui.lod, ui.apply, ui.revert, ui.refresh, ui.clear_cache] {
            EnableWindow(control, i32::from(!busy));
        }
        SetCursor(LoadCursorW(null_mut(), if busy { IDC_WAIT } else { IDC_ARROW }));
    }
}

const CONTEXT: Context = Context { out: &log_message, confirm: &confirm, game_exes: &[] };

type Action = fn(&Context) -> bool;

fn show_status(clear: bool) {
    let ui = UI.get();
    if clear {
        unsafe { SetWindowTextW(ui.log, w!("")) };
    } else {
        append("\n---- Status ----\n");
    }
    let summary = actions::show_status(&CONTEXT);
    let listed = LOD_CHOICES.iter().position(|(eighths, _)| Some(*eighths) == summary.lod_eighths);
    unsafe {
        // Not after an action: a cancelled Apply would lose the value the user picked.
        if clear && let Some(index) = listed {
            SendMessageW(ui.lod, CB_SETCURSEL, index, 0);
        }
        EnableWindow(ui.apply, summary.driver_available.into());
        EnableWindow(ui.revert, summary.backup_present.into());
    }
}

fn apply_selected(ctx: &Context) -> bool {
    let index = unsafe { SendMessageW(UI.get().lod, CB_GETCURSEL, 0, 0) };
    let choice = usize::try_from(index).ok().and_then(|index| LOD_CHOICES.get(index));
    actions::apply_preset(ctx, choice.map_or(VEGA_LOD, |(eighths, _)| *eighths))
}

fn run(title: &str, action: Action) {
    if UI.get().busy {
        return;
    }
    let focused = unsafe { GetFocus() }; // disabling the focused button would otherwise leave nothing focused
    set_busy(true);
    append(&format!("\n---- {title} ----\n"));
    action(&CONTEXT);
    set_busy(false);
    show_status(false);
    unsafe {
        let keep = !focused.is_null() && IsWindowEnabled(focused) != 0;
        SetFocus(if keep { focused } else { UI.get().refresh });
    }
}

/// Puts the keyboard back where it was; Windows gives it to the window itself, where keys do nothing.
/// `lost_by` is the window that had it: a control of ours when the window was minimized with no other window to go to.
fn restore_focus(lost_by: HWND) {
    let ui = UI.get();
    unsafe {
        let usable = |control: &HWND| IsChild(ui.window, *control) != 0 && IsWindowEnabled(*control) != 0;
        if let Some(control) = [lost_by, ui.focus, ui.lod].into_iter().find(usable) {
            SetFocus(control);
        }
    }
}

/// Multiline edit controls have no Ctrl+A of their own. The read-only log also asks for all keys by default, which in
/// a dialog-style window turns Esc into "close" and traps Tab. Let the window handle those like in a dialog.
unsafe extern "system" fn log_proc(window: HWND, message: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    if message == WM_CHAR && w == 1 {
        // Ctrl+A
        unsafe { SendMessageW(window, EM_SETSEL, 0, -1) };
        return 0;
    }
    let result = unsafe { DefSubclassProc(window, message, w, l) };
    if message == WM_GETDLGCODE { result & !(DLGC_WANTALLKEYS as isize) } else { result }
}

fn create_controls(window: HWND) {
    let child = |class: PCWSTR, text: PCWSTR, style: u32, id: i32, ex_style: u32| unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let style = WS_CHILD | WS_VISIBLE | style;
        CreateWindowExW(ex_style, class, text, style, 0, 0, 0, 0, window, id as isize as HMENU, instance, null_mut())
    };
    let button = |text, id| child(WC_BUTTONW, text, BS_PUSHBUTTON as u32 | WS_TABSTOP, id, 0);
    let edit = (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32 | WS_VSCROLL | WS_TABSTOP;
    let ui = Ui {
        window,
        dpi: unsafe { GetDpiForWindow(window) } as i32,
        intro: child(
            WC_STATICW,
            w!(
                "Applies the NVIDIA driver settings VEGA Patch used for Lone Echo II (LOD bias +0.5, \"High performance\" \
                 texture filtering) and keeps a backup, so Revert restores your original values. Restart the game after \
                 a change."
            ),
            0,
            0,
            0,
        ),
        lod_label: child(WC_STATICW, w!("LOD bias:"), 0, 0, 0),
        lod: child(WC_COMBOBOXW, w!(""), CBS_DROPDOWNLIST as u32 | WS_TABSTOP | WS_VSCROLL, 0, 0),
        apply: button(w!("Apply"), APPLY),
        revert: button(w!("Revert"), REVERT),
        refresh: button(w!("Refresh"), REFRESH),
        clear_cache: button(w!("Clear shader cache"), CLEAR_CACHE),
        log: {
            child(WC_STATICW, w!("Log"), 0, 0, 0); // the log's name for screen readers; never placed, so not visible
            child(WC_EDITW, w!(""), edit, 0, WS_EX_CLIENTEDGE)
        },
        ..Ui::default()
    };
    UI.set(ui);
    unsafe {
        for (_, label) in LOD_CHOICES {
            SendMessageW(ui.lod, CB_ADDSTRING, 0, label as isize);
        }
        SendMessageW(ui.lod, CB_SETCURSEL, 0, 0);
        SendMessageW(ui.log, EM_SETLIMITTEXT, 4 << 20, 0);
        SetWindowSubclass(ui.log, Some(log_proc), 1, 0);
    }
}

unsafe extern "system" fn window_proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match message {
            WM_CREATE => {
                create_controls(window);
                make_fonts();
            }
            WM_SIZE => layout(),
            WM_DPICHANGED => {
                UI.set(Ui { dpi: (w >> 16 & 0xFFFF) as i32, ..UI.get() });
                let r = *(l as *const RECT);
                let flags = SWP_NOZORDER | SWP_NOACTIVATE;
                SetWindowPos(window, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, flags);
                make_fonts();
                layout();
            }
            WM_GETMINMAXINFO => (*(l as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: scaled(640), y: scaled(360) },
            WM_CTLCOLORSTATIC => {
                // Labels and the read-only log in the window's colours instead of dialog grey.
                SetTextColor(w as HDC, GetSysColor(COLOR_WINDOWTEXT));
                SetBkColor(w as HDC, GetSysColor(COLOR_WINDOW));
                return GetSysColorBrush(COLOR_WINDOW) as LRESULT;
            }
            WM_ACTIVATE if (w & 0xFFFF) as u32 == WA_INACTIVE => {
                UI.set(Ui { focus: GetFocus(), ..UI.get() });
                return DefWindowProcW(window, message, w, l);
            }
            WM_SETFOCUS => restore_focus(w as HWND),
            WM_SETCURSOR if UI.get().busy => {
                SetCursor(LoadCursorW(null_mut(), IDC_WAIT));
                return 1;
            }
            WM_APP => show_status(true),
            WM_COMMAND if (w >> 16) as u32 == BN_CLICKED => match (w & 0xFFFF) as i32 {
                APPLY => run("Apply", apply_selected),
                REVERT => run("Revert", actions::revert_preset),
                REFRESH if UI.get().busy => {}
                REFRESH => show_status(true),
                CLEAR_CACHE => run("Clear shader cache", actions::clear_shader_cache),
                _ => return DefWindowProcW(window, message, w, l),
            },
            WM_DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(window, message, w, l),
        }
    }
    0
}

fn main() {
    unsafe {
        let icc =
            INITCOMMONCONTROLSEX { dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: ICC_STANDARD_CLASSES };
        InitCommonControlsEx(&icc);
        let instance = GetModuleHandleW(std::ptr::null());
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hIcon: LoadIconW(null_mut(), IDI_APPLICATION),
            hbrBackground: GetSysColorBrush(COLOR_WINDOW),
            lpszClassName: w!("VegaZeroWindow"),
            ..Default::default()
        };
        RegisterClassExW(&class);
        let title = wide(concat!("VegaZero ", env!("VEGAZERO_VERSION"), " - Lone Echo II"));
        let at = CW_USEDEFAULT;
        let window = CreateWindowExW(
            WS_EX_CONTROLPARENT,
            class.lpszClassName,
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            at,
            at,
            0,
            0,
            null_mut(),
            null_mut(),
            instance,
            null_mut(),
        );
        if window.is_null() {
            std::process::exit(1);
        }
        // At high scaling the wanted size does not fit a 1080p screen.
        let mut at = RECT::default();
        GetWindowRect(window, &mut at);
        let mut monitor = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut monitor);
        let area = monitor.rcWork;
        let (width, height) = (scaled(860).min(area.right - area.left), scaled(600).min(area.bottom - area.top));
        let (left, top) = (at.left.min(area.right - width), at.top.min(area.bottom - height));
        SetWindowPos(window, null_mut(), left, top, width, height, SWP_NOZORDER);
        ShowWindow(window, SW_SHOWDEFAULT);
        UpdateWindow(window);
        PostMessageW(window, WM_APP, 0, 0);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if IsDialogMessageW(window, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}
