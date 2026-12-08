use crate::autostart::is_autostart_enabled;
use crate::config::{AppConfig, ThemeKind};
use crate::renderer::{make_wide, pcwstr};
use std::cell::RefCell;
use windows::core::w;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{CreateFontW, DeleteObject, HFONT, COLOR_WINDOW, HBRUSH};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::EM_SETPASSWORDCHAR;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetSystemMetrics, GetWindowRect,
    GetWindowTextLengthW, GetWindowTextW, LoadCursorW, LoadImageW, MessageBoxW, PostMessageW,
    RegisterClassExW, SendMessageW, SetForegroundWindow, SetWindowPos, ShowWindow,
    SystemParametersInfoW, BM_GETCHECK, BM_SETCHECK, BS_AUTOCHECKBOX, BS_AUTORADIOBUTTON,
    BS_DEFPUSHBUTTON,
    BS_PUSHBUTTON, CS_HREDRAW, CS_VREDRAW, ES_AUTOHSCROLL, ES_PASSWORD, HICON, HMENU,
    HWND_TOPMOST, IDC_ARROW, IMAGE_ICON, LR_DEFAULTCOLOR, MB_ICONWARNING, MB_OK, SM_CXSMICON,
    SM_CYSMICON, SPI_GETWORKAREA, SWP_NOSIZE, SWP_SHOWWINDOW, SW_SHOW, WINDOW_STYLE, WM_APP,
    WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_SETFONT, WNDCLASSEXW, WS_BORDER, WS_CAPTION, WS_CHILD,
    WS_EX_DLGMODALFRAME, WS_EX_TOPMOST, WS_GROUP, WS_POPUP, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
};

pub const WM_APP_SETTINGS_SAVED: u32 = WM_APP + 20;
pub const WM_APP_SETTINGS_PREVIEW_THEME: u32 = WM_APP + 21;
pub const WM_APP_SETTINGS_CLOSED: u32 = WM_APP + 22;

const SETTINGS_CLASS: windows::core::PCWSTR = w!("BianxieSettingsWindowClass");

const ID_EDIT_URL: isize = 7001;
const ID_EDIT_TOKEN: isize = 7002;
const ID_BTN_TOGGLE_TOKEN: isize = 7003;
const ID_EDIT_SPACE: isize = 7004;
const ID_EDIT_HOTKEY: isize = 7005;
const ID_RADIO_THEME_BASE: isize = 7010; // 7010..=7013
const ID_CHK_AUTOSTART: isize = 7015;
const ID_CHK_AUTOHIDE: isize = 7016;
const ID_BTN_SAVE: isize = 7020;
const ID_BTN_CANCEL: isize = 7021;

#[derive(Clone)]
pub struct SettingsResult {
    pub base_url: String,
    pub api_token: String,
    pub space_uid: String,
    pub hotkey: String,
    pub theme: ThemeKind,
    pub autostart: bool,
    pub auto_hide_edge: bool,
}

struct SettingsState {
    owner: HWND,
    hwnd: HWND,
    font: HFONT,
    font_bold: HFONT,
    edit_url: HWND,
    edit_token: HWND,
    btn_toggle_token: HWND,
    edit_space: HWND,
    edit_hotkey: HWND,
    radios: [HWND; 4],
    chk_autostart: HWND,
    chk_autohide: HWND,
    token_visible: bool,
    original_theme: ThemeKind,
    selected_theme: ThemeKind,
    saved: bool,
}

thread_local! {
    static SETTINGS_STATE: RefCell<Option<SettingsState>> = const { RefCell::new(None) };
    static PENDING_RESULT: RefCell<Option<SettingsResult>> = const { RefCell::new(None) };
    static CLASS_REGISTERED: RefCell<bool> = const { RefCell::new(false) };
}

pub fn take_saved_result() -> Option<SettingsResult> {
    PENDING_RESULT.with(|c| c.borrow_mut().take())
}

pub fn open_settings_window(owner: HWND, cfg: &AppConfig) {
    // If already open, bring to front
    let already_open = SETTINGS_STATE.with(|cell| {
        if let Some(ref st) = *cell.borrow() {
            unsafe {
                let _ = ShowWindow(st.hwnd, SW_SHOW);
                let _ = SetForegroundWindow(st.hwnd);
            }
            true
        } else {
            false
        }
    });
    if already_open {
        return;
    }

    unsafe {
        let Ok(hmod) = GetModuleHandleW(None) else {
            return;
        };
        let hinstance: HINSTANCE = hmod.into();

        CLASS_REGISTERED.with(|reg| {
            if !*reg.borrow() {
                let sm_icon = LoadImageW(
                    hinstance,
                    windows::core::PCWSTR(1usize as *const u16),
                    IMAGE_ICON,
                    GetSystemMetrics(SM_CXSMICON).max(16),
                    GetSystemMetrics(SM_CYSMICON).max(16),
                    LR_DEFAULTCOLOR,
                )
                .map(|h| HICON(h.0))
                .unwrap_or_default();
                let wc = WNDCLASSEXW {
                    cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                    style: CS_HREDRAW | CS_VREDRAW,
                    lpfnWndProc: Some(settings_wnd_proc),
                    hInstance: hinstance,
                    hIcon: sm_icon,
                    hIconSm: sm_icon,
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                    hbrBackground: HBRUSH((COLOR_WINDOW.0 + 1) as *mut _),
                    lpszClassName: SETTINGS_CLASS,
                    ..Default::default()
                };
                if RegisterClassExW(&wc) != 0 {
                    *reg.borrow_mut() = true;
                }
            }
        });

        let dpi = GetDpiForWindow(owner).max(96);
        let s = |v: i32| -> i32 { ((v as f32) * (dpi as f32 / 96.0)).round() as i32 };

        let win_w = s(420);
        let win_h = s(456);

        // Center over owner window (clamped to screen work area)
        let mut or = RECT::default();
        let _ = GetWindowRect(owner, &mut or);
        let mut wa = RECT::default();
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut wa as *mut RECT as *mut _),
            Default::default(),
        );
        let mut x = or.left + ((or.right - or.left) - win_w) / 2;
        let mut y = or.top + 30;
        x = x.clamp(wa.left + 8, (wa.right - win_w - 8).max(wa.left + 8));
        y = y.clamp(wa.top + 8, (wa.bottom - win_h - 8).max(wa.top + 8));

        let Ok(hwnd) = CreateWindowExW(
            WS_EX_DLGMODALFRAME | WS_EX_TOPMOST,
            SETTINGS_CLASS,
            w!("工作速记 - 设置"),
            WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
            x,
            y,
            win_w,
            win_h,
            owner,
            None,
            hinstance,
            None,
        ) else {
            return;
        };

        let corner_pref = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner_pref as *const _ as *const _,
            std::mem::size_of_val(&corner_pref) as u32,
        );

        let font = CreateFontW(
            -s(13),
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            w!("Microsoft YaHei UI"),
        );
        let font_bold = CreateFontW(
            -s(13),
            0,
            0,
            0,
            600,
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            w!("Microsoft YaHei UI"),
        );

        let pad_x = s(18);
        let field_w = s(368);
        let mut cur_y = s(14);

        // 1. Server URL
        create_label(hwnd, hinstance, font_bold, "Memos 服务器地址", pad_x, cur_y, field_w, s(20));
        cur_y += s(22);
        let edit_url = create_edit(
            hwnd,
            hinstance,
            font,
            &cfg.base_url,
            pad_x,
            cur_y,
            field_w,
            s(26),
            ID_EDIT_URL,
            false,
        );
        cur_y += s(34);

        // 2. API Token
        create_label(hwnd, hinstance, font_bold, "API 访问令牌 (PAT)", pad_x, cur_y, field_w, s(20));
        cur_y += s(22);
        let toggle_w = s(54);
        let edit_token = create_edit(
            hwnd,
            hinstance,
            font,
            &cfg.api_token,
            pad_x,
            cur_y,
            field_w - toggle_w - s(6),
            s(26),
            ID_EDIT_TOKEN,
            true,
        );
        let btn_toggle_token = create_button(
            hwnd,
            hinstance,
            font,
            "显示",
            pad_x + field_w - toggle_w,
            cur_y,
            toggle_w,
            s(26),
            ID_BTN_TOGGLE_TOKEN,
            false,
        );
        cur_y += s(34);

        // 3. Space UID
        create_label(hwnd, hinstance, font_bold, "目标空间 UID（例如工作笔记空间）", pad_x, cur_y, field_w, s(20));
        cur_y += s(22);
        let edit_space = create_edit(
            hwnd,
            hinstance,
            font,
            &cfg.raw_space_uid(),
            pad_x,
            cur_y,
            field_w,
            s(26),
            ID_EDIT_SPACE,
            false,
        );
        cur_y += s(34);

        // 4. Global Hotkey
        create_label(hwnd, hinstance, font_bold, "全局呼出快捷键（如 Alt+M 或 Ctrl+Shift+M）", pad_x, cur_y, field_w, s(20));
        cur_y += s(22);
        let edit_hotkey = create_edit(
            hwnd,
            hinstance,
            font,
            &cfg.hotkey,
            pad_x,
            cur_y,
            s(160),
            s(26),
            ID_EDIT_HOTKEY,
            false,
        );
        cur_y += s(36);

        // 5. 4 Theme Style Radios (2x2 grid)
        create_label(hwnd, hinstance, font_bold, "界面主题风格（点选可实时预览）", pad_x, cur_y, field_w, s(20));
        cur_y += s(24);

        let theme_labels = [
            "清爽浅色（Fluent 蓝白）",
            "暖白纸感（Warm 便利贴）",
            "极客深色（Dark 暗黑）",
            "极光深蓝（Nord 护眼）",
        ];
        let col_w = s(180);
        let mut radios = [HWND::default(); 4];
        for (i, label) in theme_labels.iter().enumerate() {
            let rx = pad_x + if i % 2 == 1 { col_w + s(8) } else { 0 };
            let ry = cur_y + if i >= 2 { s(26) } else { 0 };
            let extra = if i == 0 { WS_GROUP } else { WINDOW_STYLE(0) };
            let wide = make_wide(label);
            let r = CreateWindowExW(
                Default::default(),
                w!("BUTTON"),
                pcwstr(&wide),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | extra | WINDOW_STYLE(BS_AUTORADIOBUTTON as u32),
                rx,
                ry,
                col_w,
                s(22),
                hwnd,
                HMENU((ID_RADIO_THEME_BASE + i as isize) as *mut _),
                hinstance,
                None,
            )
            .unwrap_or_default();
            SendMessageW(r, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
            radios[i] = r;
        }

        let cur_theme = cfg.theme_kind();
        SendMessageW(radios[cur_theme.index()], BM_SETCHECK, WPARAM(1), LPARAM(0));
        cur_y += s(58);

        // 5.5 Launch at Windows startup checkbox
        let auto_lbl = make_wide("开机自动启动（登录 Windows 后静默驻留托盘）");
        let chk_autostart = CreateWindowExW(
            Default::default(),
            w!("BUTTON"),
            pcwstr(&auto_lbl),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_GROUP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
            pad_x,
            cur_y,
            field_w,
            s(24),
            hwnd,
            HMENU(ID_CHK_AUTOSTART as *mut _),
            hinstance,
            None,
        )
        .unwrap_or_default();
        SendMessageW(chk_autostart, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
        if is_autostart_enabled() {
            SendMessageW(chk_autostart, BM_SETCHECK, WPARAM(1), LPARAM(0));
        }
        cur_y += s(28);

        let edge_lbl = make_wide("靠边自动吸附，且未输入内容时自动收起");
        let chk_autohide = CreateWindowExW(
            Default::default(),
            w!("BUTTON"),
            pcwstr(&edge_lbl),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
            pad_x,
            cur_y,
            field_w,
            s(24),
            hwnd,
            HMENU(ID_CHK_AUTOHIDE as *mut _),
            hinstance,
            None,
        )
        .unwrap_or_default();
        SendMessageW(chk_autohide, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
        if cfg.auto_hide_edge {
            SendMessageW(chk_autohide, BM_SETCHECK, WPARAM(1), LPARAM(0));
        }
        cur_y += s(34);

        // 6. Save / Cancel buttons
        let btn_w = s(106);
        let cancel_w = s(76);
        let btn_h = s(30);
        let _btn_cancel = create_button(
            hwnd,
            hinstance,
            font,
            "取消",
            pad_x + field_w - btn_w - s(8) - cancel_w,
            cur_y,
            cancel_w,
            btn_h,
            ID_BTN_CANCEL,
            false,
        );
        let _btn_save = create_button(
            hwnd,
            hinstance,
            font_bold,
            "保存并连接",
            pad_x + field_w - btn_w,
            cur_y,
            btn_w,
            btn_h,
            ID_BTN_SAVE,
            true,
        );

        let state = SettingsState {
            owner,
            hwnd,
            font,
            font_bold,
            edit_url,
            edit_token,
            btn_toggle_token,
            edit_space,
            edit_hotkey,
            radios,
            chk_autostart,
            chk_autohide,
            token_visible: false,
            original_theme: cur_theme,
            selected_theme: cur_theme,
            saved: false,
        };

        SETTINGS_STATE.with(|cell| {
            *cell.borrow_mut() = Some(state);
        });

        let _ = EnableWindow(owner, false);
        let _ = SetWindowPos(hwnd, HWND_TOPMOST, x, y, 0, 0, SWP_NOSIZE | SWP_SHOWWINDOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(edit_url);
    }
}

unsafe extern "system" fn settings_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as isize;
            match id {
                ID_BTN_TOGGLE_TOKEN => {
                    SETTINGS_STATE.with(|cell| {
                        if let Some(ref mut st) = *cell.borrow_mut() {
                            st.token_visible = !st.token_visible;
                            let mask = if st.token_visible { 0usize } else { '●' as usize };
                            SendMessageW(st.edit_token, EM_SETPASSWORDCHAR, WPARAM(mask), LPARAM(0));
                            let lbl = make_wide(if st.token_visible { "隐藏" } else { "显示" });
                            let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowTextW(
                                st.btn_toggle_token,
                                pcwstr(&lbl),
                            );
                            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(st.edit_token, None, true);
                        }
                    });
                    return LRESULT(0);
                }
                i if (ID_RADIO_THEME_BASE..ID_RADIO_THEME_BASE + 4).contains(&i) => {
                    let idx = (i - ID_RADIO_THEME_BASE) as usize;
                    let chosen = ThemeKind::ALL[idx];
                    SETTINGS_STATE.with(|cell| {
                        if let Some(ref mut st) = *cell.borrow_mut() {
                            if SendMessageW(st.radios[idx], BM_GETCHECK, WPARAM(0), LPARAM(0)).0 == 1 {
                                st.selected_theme = chosen;
                                let _ = PostMessageW(
                                    st.owner,
                                    WM_APP_SETTINGS_PREVIEW_THEME,
                                    WPARAM(idx),
                                    LPARAM(0),
                                );
                            }
                        }
                    });
                    return LRESULT(0);
                }
                ID_BTN_SAVE => {
                    let mut maybe_err: Option<String> = None;
                    let mut close_now = false;
                    SETTINGS_STATE.with(|cell| {
                        if let Some(ref mut st) = *cell.borrow_mut() {
                            let base_url = read_ctrl_text(st.edit_url).trim().trim_end_matches('/').to_string();
                            let api_token = read_ctrl_text(st.edit_token).trim().to_string();
                            let space_uid = read_ctrl_text(st.edit_space)
                                .trim()
                                .trim_start_matches("spaces/")
                                .to_string();
                            let hotkey = read_ctrl_text(st.edit_hotkey).trim().to_string();
                            let hotkey = if hotkey.is_empty() {
                                "Alt+M".to_string()
                            } else {
                                hotkey
                            };

                            if !(base_url.starts_with("http://") || base_url.starts_with("https://")) {
                                maybe_err = Some("服务器地址需以 http:// 或 https:// 开头".to_string());
                                return;
                            }
                            if api_token.is_empty() {
                                maybe_err = Some("请填写 Memos API Token（PAT）".to_string());
                                return;
                            }
                            if space_uid.is_empty() {
                                maybe_err = Some("请填写目标空间 UID".to_string());
                                return;
                            }

                            let autostart =
                                SendMessageW(st.chk_autostart, BM_GETCHECK, WPARAM(0), LPARAM(0)).0 == 1;
                            let auto_hide_edge =
                                SendMessageW(st.chk_autohide, BM_GETCHECK, WPARAM(0), LPARAM(0)).0 == 1;

                            PENDING_RESULT.with(|p| {
                                *p.borrow_mut() = Some(SettingsResult {
                                    base_url,
                                    api_token,
                                    space_uid,
                                    hotkey,
                                    theme: st.selected_theme,
                                    autostart,
                                    auto_hide_edge,
                                });
                            });
                            st.saved = true;
                            let _ = PostMessageW(st.owner, WM_APP_SETTINGS_SAVED, WPARAM(0), LPARAM(0));
                            close_now = true;
                        }
                    });

                    if let Some(err) = maybe_err {
                        let wmsg = make_wide(&err);
                        let wtitle = make_wide("请检查配置");
                        MessageBoxW(hwnd, pcwstr(&wmsg), pcwstr(&wtitle), MB_OK | MB_ICONWARNING);
                    } else if close_now {
                        let _ = DestroyWindow(hwnd);
                    }
                    return LRESULT(0);
                }
                ID_BTN_CANCEL => {
                    let _ = DestroyWindow(hwnd);
                    return LRESULT(0);
                }
                _ => {}
            }
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            return LRESULT(0);
        }
        WM_DESTROY => {
            SETTINGS_STATE.with(|cell| {
                if let Some(st) = cell.borrow_mut().take() {
                    if !st.saved && st.selected_theme != st.original_theme {
                        let _ = PostMessageW(
                            st.owner,
                            WM_APP_SETTINGS_PREVIEW_THEME,
                            WPARAM(st.original_theme.index()),
                            LPARAM(0),
                        );
                    }
                    let _ = EnableWindow(st.owner, true);
                    let _ = SetForegroundWindow(st.owner);
                    let _ = PostMessageW(st.owner, WM_APP_SETTINGS_CLOSED, WPARAM(0), LPARAM(0));
                    if !st.font.is_invalid() {
                        let _ = DeleteObject(st.font);
                    }
                    if !st.font_bold.is_invalid() {
                        let _ = DeleteObject(st.font_bold);
                    }
                }
            });
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe fn create_label(
    parent: HWND,
    hinst: HINSTANCE,
    font: HFONT,
    text: &str,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
) {
    let wide = make_wide(text);
    if let Ok(ctrl) = CreateWindowExW(
        Default::default(),
        w!("STATIC"),
        pcwstr(&wide),
        WS_CHILD | WS_VISIBLE,
        x,
        y,
        w,
        h,
        parent,
        None,
        hinst,
        None,
    ) {
        SendMessageW(ctrl, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn create_edit(
    parent: HWND,
    hinst: HINSTANCE,
    font: HFONT,
    initial: &str,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: isize,
    password: bool,
) -> HWND {
    let wide = make_wide(initial);
    let mut style = WS_CHILD | WS_VISIBLE | WS_BORDER | WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32);
    if password {
        style |= WINDOW_STYLE(ES_PASSWORD as u32);
    }
    let ctrl = CreateWindowExW(
        Default::default(),
        w!("EDIT"),
        pcwstr(&wide),
        style,
        x,
        y,
        w,
        h,
        parent,
        HMENU(id as *mut _),
        hinst,
        None,
    )
    .unwrap_or_default();
    SendMessageW(ctrl, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
    if password {
        SendMessageW(ctrl, EM_SETPASSWORDCHAR, WPARAM('●' as usize), LPARAM(0));
    }
    ctrl
}

#[allow(clippy::too_many_arguments)]
unsafe fn create_button(
    parent: HWND,
    hinst: HINSTANCE,
    font: HFONT,
    text: &str,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: isize,
    default_btn: bool,
) -> HWND {
    let wide = make_wide(text);
    let bstyle = if default_btn {
        BS_DEFPUSHBUTTON as u32
    } else {
        BS_PUSHBUTTON as u32
    };
    let ctrl = CreateWindowExW(
        Default::default(),
        w!("BUTTON"),
        pcwstr(&wide),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(bstyle),
        x,
        y,
        w,
        h,
        parent,
        HMENU(id as *mut _),
        hinst,
        None,
    )
    .unwrap_or_default();
    SendMessageW(ctrl, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
    ctrl
}

unsafe fn read_ctrl_text(hwnd: HWND) -> String {
    let len = GetWindowTextLengthW(hwnd);
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; (len + 1) as usize];
    let n = GetWindowTextW(hwnd, &mut buf);
    String::from_utf16_lossy(&buf[..n as usize])
}
