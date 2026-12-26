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
use windows_sys::Win32::Graphics::GdiPlus::{
    GdipCreateFromHDC, GdipDeleteGraphics, GdipDrawImageRectI, GdipLoadImageFromStream, GdipSetInterpolationMode,
    GdipSetPixelOffsetMode, GdiplusStartup, GdiplusStartupInput, GpImage, InterpolationModeHighQualityBicubic,
    PixelOffsetModeHighQuality,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows_sys::Win32::System::SystemServices::SS_OWNERDRAW;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, IsWindowEnabled, SetFocus};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SHCreateMemStream, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::{PCWSTR, w};

const APPLY: i32 = 100;
const REVERT: i32 = 101;
const REFRESH: i32 = 102;
const CLEAR_CACHE: i32 = 103;
// For tests/gui.ps1.
const PICKED_LABEL: i32 = 104;
const PICKED: i32 = 105;

const SHOW_PICKED: u32 = WM_APP + 1;

const NO_CHANGE: &[u8] = include_bytes!("../../assets/preview/lod-off.jpg");
/// LOD bias in eighths, its name in the list, its preview picture.
const LOD_CHOICES: [(i32, PCWSTR, &[u8]); 4] = [
    (VEGA_LOD, w!("+0.500 (VEGA Patch)"), include_bytes!("../../assets/preview/lod-0.5.jpg")),
    (8, w!("+1.000"), include_bytes!("../../assets/preview/lod-1.jpg")),
    (16, w!("+2.000"), include_bytes!("../../assets/preview/lod-2.jpg")),
    (24, w!("+3.000 (very blurry; shows the setting works)"), include_bytes!("../../assets/preview/lod-3.jpg")),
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
    no_change_label: HWND,
    no_change: HWND,
    picked_label: HWND,
    picked: HWND,
    preview_note: HWND,
    log: HWND,
    /// One per list entry; `None` when GDI+ failed, and then the window has no preview.
    pictures: Option<[*mut GpImage; 4]>,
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
        let buttons = [ui.apply, ui.revert, ui.refresh, ui.clear_cache];
        let texts = [ui.intro, ui.lod_label, ui.lod, ui.no_change_label, ui.picked_label, ui.preview_note];
        for control in buttons.into_iter().chain(texts) {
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

    // The preview takes the height the log can spare. When that leaves only tiny pictures, the log keeps all of it.
    let (line, gap) = (scaled(20), scaled(12));
    let spare = client.bottom - margin - y - scaled(160) - line * 2 - gap;
    let picture_width = ((width - gap) / 2).min(spare * 8 / 5).min(scaled(640));
    let picture_height = picture_width * 5 / 8;
    let show = ui.pictures.is_some() && picture_height >= scaled(90);
    for control in [ui.no_change_label, ui.no_change, ui.picked_label, ui.picked, ui.preview_note] {
        unsafe { ShowWindow(control, if show { SW_SHOWNA } else { SW_HIDE }) };
    }
    if show {
        let right = margin + picture_width + gap;
        place(ui.no_change_label, margin, y, picture_width, line);
        place(ui.picked_label, right, y, margin + width - right, line);
        y += line;
        for (picture, x) in [(ui.no_change, margin), (ui.picked, right)] {
            place(picture, x, y, picture_width, picture_height);
            unsafe { InvalidateRect(picture, std::ptr::null(), 0) }; // a move alone keeps the old, differently scaled pixels
        }
        y += picture_height;
        place(ui.preview_note, margin, y + scaled(4), width, line);
        y += line + gap;
    }
    place(ui.log, margin, y, width, client.bottom - y - margin);
}

/// Starts GDI+ and opens the built-in pictures: "No change", then one per list entry. `None` when any of it fails.
fn load_pictures() -> Option<(*mut GpImage, [*mut GpImage; 4])> {
    // GDI+ loads this DLL by its bare name, which would pick up one planted next to the executable. Loaded here first,
    // it is the one GDI+ gets.
    if unsafe { LoadLibraryExW(w!("WindowsCodecs.dll"), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) }.is_null() {
        return None;
    }
    let input = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
    if unsafe { GdiplusStartup(&mut 0, &input, null_mut()) } != 0 {
        return None;
    }
    // Nothing is released: the window uses the pictures, and they their streams, until the process ends.
    let load = |jpeg: &[u8]| unsafe {
        let stream = SHCreateMemStream(jpeg.as_ptr(), jpeg.len() as u32);
        let mut picture = null_mut();
        (!stream.is_null() && GdipLoadImageFromStream(stream, &mut picture) == 0).then_some(picture)
    };
    let mut pictures = [null_mut(); 4];
    for (picture, (_, _, jpeg)) in pictures.iter_mut().zip(LOD_CHOICES) {
        *picture = load(jpeg)?;
    }
    Some((load(NO_CHANGE)?, pictures))
}

/// Draws a preview control: the picture in its user data, scaled to the control.
fn draw_picture(item: &DRAWITEMSTRUCT) {
    let mut graphics = null_mut();
    unsafe {
        let picture = GetWindowLongPtrW(item.hwndItem, GWLP_USERDATA) as *mut GpImage;
        if GdipCreateFromHDC(item.hDC, &mut graphics) == 0 {
            GdipSetInterpolationMode(graphics, InterpolationModeHighQualityBicubic);
            GdipSetPixelOffsetMode(graphics, PixelOffsetModeHighQuality);
            GdipDrawImageRectI(graphics, picture, 0, 0, item.rcItem.right, item.rcItem.bottom);
            GdipDeleteGraphics(graphics);
        }
    }
}

/// The picked entry of `LOD_CHOICES`; the first one, VEGA Patch's, when the list has none picked.
fn picked_index() -> usize {
    let index = unsafe { SendMessageW(UI.get().lod, CB_GETCURSEL, 0, 0) };
    usize::try_from(index).ok().filter(|index| *index < LOD_CHOICES.len()).unwrap_or(0)
}

/// Shows the picked value in the preview. Call it after CB_SETCURSEL, which sends no CBN_SELCHANGE.
fn show_picked() {
    let ui = UI.get();
    let index = picked_index();
    if let Some(pictures) = ui.pictures {
        unsafe {
            SetWindowTextW(ui.picked_label, LOD_CHOICES[index].1);
            SetWindowLongPtrW(ui.picked, GWLP_USERDATA, pictures[index] as isize);
            InvalidateRect(ui.picked, std::ptr::null(), 0);
        }
    }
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
    let listed = LOD_CHOICES.iter().position(|(eighths, ..)| Some(*eighths) == summary.lod_eighths);
    unsafe {
        // Not after an action: a cancelled Apply would lose the value the user picked.
        if clear && let Some(index) = listed {
            SendMessageW(ui.lod, CB_SETCURSEL, index, 0);
            show_picked();
        }
        EnableWindow(ui.apply, summary.driver_available.into());
        EnableWindow(ui.revert, summary.backup_present.into());
    }
}

fn apply_selected(ctx: &Context) -> bool {
    actions::apply_preset(ctx, LOD_CHOICES[picked_index()].0)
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
    let picture = |id| child(WC_STATICW, w!(""), SS_OWNERDRAW, id, 0);
    let pictures = load_pictures();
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
        no_change_label: child(WC_STATICW, w!("No change"), 0, 0, 0),
        no_change: picture(0),
        picked_label: child(WC_STATICW, w!(""), 0, PICKED_LABEL, 0),
        picked: picture(PICKED),
        preview_note: child(
            WC_STATICW,
            w!("These pictures are a simulation made in another 3D engine, not the game."),
            0,
            0,
            0,
        ),
        pictures: pictures.map(|(_, picked)| picked),
        log: {
            child(WC_STATICW, w!("Log"), 0, 0, 0); // the log's name for screen readers; never placed, so not visible
            child(WC_EDITW, w!(""), edit, 0, WS_EX_CLIENTEDGE)
        },
        ..Ui::default()
    };
    UI.set(ui);
    unsafe {
        for (_, label, _) in LOD_CHOICES {
            SendMessageW(ui.lod, CB_ADDSTRING, 0, label as isize);
        }
        SendMessageW(ui.lod, CB_SETCURSEL, 0, 0);
        if let Some((no_change, _)) = pictures {
            SetWindowLongPtrW(ui.no_change, GWLP_USERDATA, no_change as isize);
        }
        show_picked();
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
            WM_DRAWITEM => {
                draw_picture(&*(l as *const DRAWITEMSTRUCT));
                return 1;
            }
            // Posted, so it reads the value after the list has settled; a list that closes can still change it.
            WM_COMMAND if matches!((w >> 16) as u32, CBN_SELCHANGE | CBN_CLOSEUP) => {
                PostMessageW(window, SHOW_PICKED, 0, 0);
            }
            SHOW_PICKED => show_picked(),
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
        let (width, height) = (scaled(860).min(area.right - area.left), scaled(760).min(area.bottom - area.top));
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
