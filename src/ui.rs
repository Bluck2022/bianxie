use crate::autostart::{is_autostart_enabled, set_autostart_enabled};
use crate::clipboard::{
    copy_text_to_clipboard, load_image_from_path, pick_image_files, try_read_clipboard_images,
    PendingImage,
};
use crate::config::{AppConfig, ThemeKind};
use crate::memos::{MemoItem, MemosClient};
use crate::renderer::{
    make_wide, pcwstr, rect_contains, CachedThumb, DayFilter, DockEdge, HitAction, HitRegion,
    RenderState, Renderer, ThemePalette, DEFAULT_LIST_HEIGHT_DIP, DOCK_STRIP_THICKNESS_DIP,
    MAX_EDITOR_HEIGHT_DIP, MAX_WINDOW_WIDTH_DIP, MIN_EDITOR_HEIGHT_DIP, MIN_LIST_HEIGHT_DIP,
    MIN_WINDOW_WIDTH_DIP,
};
use crate::settings_ui::{
    open_settings_window, take_saved_result, WM_APP_SETTINGS_CLOSED,
    WM_APP_SETTINGS_PREVIEW_THEME, WM_APP_SETTINGS_SAVED,
};
use crate::timeutil::{today_local, yesterday_local};
use crate::worker::{spawn_worker, WorkerCommand, WorkerEvent, WorkerHandle, WM_APP_WORKER};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateBitmap, CreateFontW, CreateSolidBrush, DeleteObject, EndPaint,
    GetMonitorInfoW, InvalidateRect, MonitorFromWindow, SetBkColor, SetTextColor, HBRUSH, HDC,
    HFONT, MONITORINFO, MONITOR_DEFAULTTONEAREST, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{EM_REPLACESEL, EM_SETSEL, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, RegisterHotKey, ReleaseCapture, SetFocus, TrackMouseEvent,
    UnregisterHotKey, TME_LEAVE, TRACKMOUSEEVENT, VK_CONTROL, VK_ESCAPE, VK_RETURN,
};
use windows::Win32::UI::Shell::{
    DefSubclassProc, DragAcceptFiles, DragFinish, DragQueryFileW, SetWindowSubclass,
    ShellExecuteW, Shell_NotifyIconW, HDROP, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, FindWindowW, GetClientRect,
    GetCursorPos, GetForegroundWindow, GetMessageW, GetSystemMetrics, GetWindowRect,
    GetWindowTextLengthW, GetWindowTextW, KillTimer, LoadCursorW, LoadImageW, MessageBoxW,
    MoveWindow, PostMessageW, PostQuitMessage, RegisterClassExW, SendMessageW, SetCursor,
    SetForegroundWindow, SetTimer, SetWindowPos, SetWindowTextW, ShowWindow,
    SystemParametersInfoW, TrackPopupMenu, TranslateMessage, CS_DBLCLKS, CS_DROPSHADOW,
    CS_HREDRAW, CS_VREDRAW, ES_AUTOVSCROLL, ES_MULTILINE, ES_WANTRETURN, HICON, HTBOTTOM,
    HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT,
    HTTOPRIGHT, HWND_NOTOPMOST, HWND_TOPMOST, ICONINFO, IDC_ARROW, IDC_HAND, IMAGE_ICON,
    LR_DEFAULTCOLOR, MB_ICONERROR, MB_OK, MF_CHECKED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED,
    MINMAXINFO, MSG, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON, SPI_GETWORKAREA,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOW, TPM_BOTTOMALIGN,
    TPM_LEFTALIGN, WA_INACTIVE, WM_ACTIVATE, WM_APP, WM_CLOSE, WM_COMMAND, WM_CREATE,
    WM_CTLCOLOREDIT, WM_DESTROY, WM_DPICHANGED, WM_DROPFILES, WM_ENTERSIZEMOVE, WM_ERASEBKGND,
    WM_EXITSIZEMOVE, WM_GETMINMAXINFO, WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCHITTEST, WM_NCLBUTTONDOWN, WM_PAINT,
    WM_PASTE, WM_RBUTTONUP, WM_SETCURSOR, WM_SETFONT, WM_SIZE, WM_TIMER,
    WNDCLASSEXW, WS_CHILD, WS_CLIPCHILDREN, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
    WS_VSCROLL,
};

pub const WINDOW_CLASS_NAME: windows::core::PCWSTR = w!("BianxieMemosQuickNoteClass");
pub const WM_APP_SHOW: u32 = WM_APP + 1;
const WM_APP_TRAY: u32 = WM_APP + 2;
const WM_APP_SEND: u32 = WM_APP + 3;
const WM_APP_PASTE_IMG: u32 = WM_APP + 4;
const WM_APP_ESC: u32 = WM_APP + 5;
const WM_APP_EDIT_ACTIVE: u32 = WM_APP + 6;

const HOTKEY_ID: i32 = 1001;
const TRAY_ICON_ID: u32 = 2001;
const TIMER_TOAST: usize = 3001;
const TIMER_CONFIRM: usize = 3002;
const TIMER_DOCK_CHECK: usize = 3003;

const MENU_TOGGLE: usize = 4001;
const MENU_DRAWER: usize = 4002;
const MENU_REFRESH: usize = 4003;
const MENU_AUTOSTART: usize = 4004;
const MENU_AUTOHIDE: usize = 4005;
const MENU_DOCK_RIGHT: usize = 4006;
const MENU_SETTINGS: usize = 4007;
const MENU_OPEN_CONFIG: usize = 4008;
const MENU_EXIT: usize = 4009;

const EDIT_SUBCLASS_ID: usize = 5001;
const EDIT_CTRL_ID: isize = 6001;

thread_local! {
    static APP_STATE: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

struct AppState {
    config: AppConfig,
    config_path: PathBuf,
    hwnd: HWND,
    edit_hwnd: HWND,
    edit_font: HFONT,
    edit_bg_brush: HBRUSH,
    tray_icon: HICON,
    dpi: u32,
    renderer: Renderer,
    worker: WorkerHandle,

    // UI State
    visible: bool,
    connected: bool,
    space_title: String,
    sending: bool,
    loading: bool,
    toast: Option<(String, bool)>,
    pending_images: Vec<PendingImage>,
    next_pending_id: u64,

    // Drawer is collapsed by default per user preference!
    drawer_expanded: bool,
    day_filter: DayFilter,
    memos: Vec<MemoItem>,
    expanded_memos: HashSet<String>,
    thumbs: HashMap<String, CachedThumb>,
    requested_thumbs: HashSet<String>,

    // Confirm states (2-click safety for deleting images/memos)
    confirm_delete_att: Option<(String, String)>,
    confirm_delete_memo: Option<String>,

    // Edit mode for modifying published memos in place
    editing_memo: Option<(String, String)>, // (memo_name, local_time_hhmm)
    stashed_draft_text: String,
    stashed_pending_images: Vec<PendingImage>,

    // Scroll & Hit-test
    scroll_y: f32,
    max_scroll_y: f32,
    timeline_viewport_rect: D2D_RECT_F,
    hits: Vec<HitRegion>,
    dblclick_hits: Vec<(D2D_RECT_F, String)>,
    hover_point: Option<(f32, f32)>,
    tracking_mouse: bool,
    last_refresh: Instant,
    hotkey_registered: bool,

    // Dynamic window sizing & edge auto-dock/retract
    window_width_dip: f32,
    editor_height_dip: f32,
    list_height_dip: f32,
    dock_edge: DockEdge,
    dock_retracted: bool,
    unretracted_pos: (i32, i32),
    in_size_move: bool,
    settings_open: bool,
    modal_dialog_open: bool,
    internal_resize: bool,
    mouse_outside_ticks: u32,
    user_touched_edit: bool,
    last_edit_activity: Instant,
}

impl AppState {
    fn sync_edit_style(&mut self) {
        unsafe {
            if !self.edit_bg_brush.is_invalid() {
                let _ = DeleteObject(self.edit_bg_brush);
            }
            let palette = ThemePalette::get(self.config.theme_kind());
            self.edit_bg_brush = CreateSolidBrush(COLORREF(palette.edit_bg_rgb));

            if !self.edit_font.is_invalid() {
                let _ = DeleteObject(self.edit_font);
            }
            let font_h = -((13.0 * self.dpi as f32 / 96.0).round() as i32);
            self.edit_font = CreateFontW(
                font_h,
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
                5, // CLEARTYPE_QUALITY
                0,
                w!("Microsoft YaHei UI"),
            );
            if !self.edit_hwnd.is_invalid() {
                SendMessageW(
                    self.edit_hwnd,
                    WM_SETFONT,
                    WPARAM(self.edit_font.0 as usize),
                    LPARAM(1),
                );
                let _ = InvalidateRect(self.edit_hwnd, None, true);
            }
        }
    }

    fn make_render_state(&self) -> RenderState<'_> {
        RenderState {
            theme: self.config.theme_kind(),
            space_title: &self.space_title,
            connected: self.connected,
            hotkey_label: &self.config.hotkey,
            pinned: self.config.always_on_top,
            dock_edge: self.dock_edge,
            dock_retracted: self.dock_retracted,
            editor_height_dip: self.editor_height_dip,
            list_height_dip: self.list_height_dip,
            sending: self.sending,
            loading: self.loading,
            editing_memo: self
                .editing_memo
                .as_ref()
                .map(|(n, t)| (n.as_str(), t.as_str())),
            toast: self.toast.as_ref().map(|(s, e)| (s.as_str(), *e)),
            quick_tags: &self.config.quick_tags,
            pending_images: &self.pending_images,
            drawer_expanded: self.drawer_expanded,
            day_filter: self.day_filter,
            memos: &self.memos,
            expanded_memos: &self.expanded_memos,
            thumbs: &self.thumbs,
            confirm_delete_att: self
                .confirm_delete_att
                .as_ref()
                .map(|(m, a)| (m.as_str(), a.as_str())),
            confirm_delete_memo: self.confirm_delete_memo.as_deref(),
            scroll_y: self.scroll_y,
            hover_point: self.hover_point,
        }
    }

    fn desired_window_px(&self) -> (i32, i32) {
        let scale = self.dpi as f32 / 96.0;
        let rs = self.make_render_state();
        let h_dip = Renderer::compute_desired_height_dip(&rs);
        (
            (self.window_width_dip * scale).round() as i32,
            (h_dip * scale).round() as i32,
        )
    }

    fn current_monitor_work_area(&self) -> RECT {
        unsafe {
            let hmon = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                return mi.rcWork;
            }
            let mut wa = RECT::default();
            let _ = SystemParametersInfoW(
                SPI_GETWORKAREA,
                0,
                Some(&mut wa as *mut RECT as *mut _),
                Default::default(),
            );
            wa
        }
    }

    fn sync_window_size_and_edit(&mut self) {
        if self.dock_retracted {
            return;
        }
        let (target_w, target_h) = self.desired_window_px();
        unsafe {
            let mut wr = RECT::default();
            let _ = GetWindowRect(self.hwnd, &mut wr);
            let cur_w = wr.right - wr.left;
            let cur_h = wr.bottom - wr.top;

            if cur_w != target_w || cur_h != target_h {
                let wa = self.current_monitor_work_area();
                let mut new_x = match self.dock_edge {
                    DockEdge::Left => wa.left,
                    DockEdge::Right => wa.right - target_w,
                    _ => wr.left,
                };
                let mut new_y = match self.dock_edge {
                    DockEdge::Top => wa.top,
                    _ => wr.top,
                };
                if new_y + target_h > wa.bottom - 4 {
                    new_y = (wa.bottom - 4 - target_h).max(wa.top);
                }
                if new_x + target_w > wa.right {
                    new_x = (wa.right - target_w).max(wa.left);
                }
                let z = if self.config.always_on_top {
                    HWND_TOPMOST
                } else {
                    HWND_NOTOPMOST
                };
                self.internal_resize = true;
                let _ = SetWindowPos(self.hwnd, z, new_x, new_y, target_w, target_h, SWP_NOACTIVATE);
                self.internal_resize = false;
            }

            self.reposition_edit();
        }
    }

    fn reposition_edit(&self) {
        if self.dock_retracted {
            return;
        }
        let scale = self.dpi as f32 / 96.0;
        let rs = self.make_render_state();
        let er = Renderer::compute_edit_rect_dip(&rs, self.window_width_dip);
        unsafe {
            if !self.edit_hwnd.is_invalid() {
                let _ = MoveWindow(
                    self.edit_hwnd,
                    (er.left * scale).round() as i32,
                    (er.top * scale).round() as i32,
                    ((er.right - er.left) * scale).round() as i32,
                    ((er.bottom - er.top) * scale).round() as i32,
                    true,
                );
            }
        }
    }

    fn has_unsaved_input(&self) -> bool {
        if !self.pending_images.is_empty() {
            return true;
        }
        unsafe { GetWindowTextLengthW(self.edit_hwnd) > 0 }
    }

    fn update_dock_timer(&mut self) {
        unsafe {
            if self.visible
                && !self.dock_retracted
                && self.dock_edge != DockEdge::None
                && self.config.auto_hide_edge
            {
                SetTimer(self.hwnd, TIMER_DOCK_CHECK, 180, None);
            } else {
                let _ = KillTimer(self.hwnd, TIMER_DOCK_CHECK);
            }
        }
    }

    fn set_dock_edge_and_persist(&mut self, edge: DockEdge) {
        self.dock_edge = edge;
        let new_str = edge.as_str();
        if self.config.dock_edge != new_str {
            self.config.dock_edge = new_str.to_string();
            let _ = self.config.save(&self.config_path);
        }
    }

    fn snap_to_edge_if_close(&mut self, notify: bool) {
        if !self.config.auto_hide_edge || self.dock_retracted {
            return;
        }
        unsafe {
            let mut wr = RECT::default();
            let _ = GetWindowRect(self.hwnd, &mut wr);
            let w = wr.right - wr.left;
            let h = wr.bottom - wr.top;
            let wa = self.current_monitor_work_area();
            let snap_margin = ((44.0 * self.dpi as f32) / 96.0).round() as i32;

            let prev_edge = self.dock_edge;
            let (new_edge, nx, ny) = if wr.left <= wa.left + snap_margin {
                (DockEdge::Left, wa.left, wr.top.clamp(wa.top, (wa.bottom - h).max(wa.top)))
            } else if wr.right >= wa.right - snap_margin {
                (DockEdge::Right, wa.right - w, wr.top.clamp(wa.top, (wa.bottom - h).max(wa.top)))
            } else if wr.top <= wa.top + snap_margin {
                (DockEdge::Top, wr.left.clamp(wa.left, (wa.right - w).max(wa.left)), wa.top)
            } else {
                (DockEdge::None, wr.left, wr.top)
            };

            self.set_dock_edge_and_persist(new_edge);
            self.mouse_outside_ticks = 0;

            if new_edge != DockEdge::None && (nx != wr.left || ny != wr.top) {
                let z = if self.config.always_on_top {
                    HWND_TOPMOST
                } else {
                    HWND_NOTOPMOST
                };
                self.internal_resize = true;
                let _ = SetWindowPos(self.hwnd, z, nx, ny, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
                self.internal_resize = false;
            }
            self.update_dock_timer();

            if notify && new_edge != DockEdge::None && new_edge != prev_edge {
                let side = match new_edge {
                    DockEdge::Left => "左侧",
                    DockEdge::Right => "右侧",
                    DockEdge::Top => "顶部",
                    DockEdge::None => "",
                };
                self.show_toast(format!("已靠{}吸附（离开区域或未点输入框自动收起）", side), false);
            }
        }
    }

    fn dock_to_right_now(&mut self) {
        if self.dock_retracted {
            self.unretract_from_edge(false);
        }
        let wa = self.current_monitor_work_area();
        let (w, h) = self.desired_window_px();
        let nx = wa.right - w;
        let ny = wa.top + ((wa.bottom - wa.top) - h) / 3;
        self.config.auto_hide_edge = true;
        self.set_dock_edge_and_persist(DockEdge::Right);
        unsafe {
            let z = if self.config.always_on_top {
                HWND_TOPMOST
            } else {
                HWND_NOTOPMOST
            };
            self.internal_resize = true;
            let _ = SetWindowPos(self.hwnd, z, nx, ny, w, h, SWP_SHOWWINDOW);
            self.internal_resize = false;
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.hwnd);
        }
        self.visible = true;
        self.user_touched_edit = false;
        self.mouse_outside_ticks = 0;
        self.reposition_edit();
        self.update_dock_timer();
        self.show_toast("已靠右吸附（未点输入框或离开窗口自动收起）", false);
    }

    fn undock_from_edge(&mut self) {
        if self.dock_retracted {
            self.unretract_from_edge(true);
        }
        self.set_dock_edge_and_persist(DockEdge::None);
        self.update_dock_timer();
        self.show_toast("已取消靠边吸附（自由悬浮模式）", false);
    }

    fn retract_to_edge(&mut self) {
        if self.dock_retracted || self.dock_edge == DockEdge::None {
            return;
        }
        unsafe {
            let mut wr = RECT::default();
            let _ = GetWindowRect(self.hwnd, &mut wr);
            let cur_w = wr.right - wr.left;
            let cur_h = wr.bottom - wr.top;
            self.unretracted_pos = (wr.left, wr.top);

            let wa = self.current_monitor_work_area();
            let scale = self.dpi as f32 / 96.0;
            let thick = (DOCK_STRIP_THICKNESS_DIP * scale).round() as i32;
            let strip_len = (140.0 * scale).round() as i32;

            let (sx, sy, sw, sh) = match self.dock_edge {
                DockEdge::Left => {
                    let sh = strip_len.min(cur_h);
                    let sy = (wr.top + (cur_h - sh) / 2).clamp(wa.top, (wa.bottom - sh).max(wa.top));
                    (wa.left, sy, thick, sh)
                }
                DockEdge::Right => {
                    let sh = strip_len.min(cur_h);
                    let sy = (wr.top + (cur_h - sh) / 2).clamp(wa.top, (wa.bottom - sh).max(wa.top));
                    (wa.right - thick, sy, thick, sh)
                }
                DockEdge::Top => {
                    let sw = strip_len.min(cur_w);
                    let sx = (wr.left + (cur_w - sw) / 2).clamp(wa.left, (wa.right - sw).max(wa.left));
                    (sx, wa.top, sw, thick)
                }
                DockEdge::None => return,
            };

            self.dock_retracted = true;
            self.hover_point = None;
            self.clear_confirm();
            let _ = KillTimer(self.hwnd, TIMER_DOCK_CHECK);
            let _ = ShowWindow(self.edit_hwnd, SW_HIDE);

            self.internal_resize = true;
            let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, sx, sy, sw, sh, SWP_NOACTIVATE);
            self.internal_resize = false;
            self.invalidate();
        }
    }

    fn unretract_from_edge(&mut self, activate_focus: bool) {
        if !self.dock_retracted {
            return;
        }
        self.dock_retracted = false;
        self.mouse_outside_ticks = 0;
        self.user_touched_edit = activate_focus;
        if activate_focus {
            self.last_edit_activity = Instant::now();
        }

        let wa = self.current_monitor_work_area();
        let (w, h) = self.desired_window_px();
        let (ux, uy) = self.unretracted_pos;

        let (nx, ny) = match self.dock_edge {
            DockEdge::Left => (wa.left, uy.clamp(wa.top, (wa.bottom - h).max(wa.top))),
            DockEdge::Right => (wa.right - w, uy.clamp(wa.top, (wa.bottom - h).max(wa.top))),
            DockEdge::Top => (ux.clamp(wa.left, (wa.right - w).max(wa.left)), wa.top),
            DockEdge::None => (ux, uy),
        };

        unsafe {
            let z = if self.config.always_on_top {
                HWND_TOPMOST
            } else {
                HWND_NOTOPMOST
            };
            self.internal_resize = true;
            let flags = if activate_focus { SWP_SHOWWINDOW } else { SWP_NOACTIVATE | SWP_SHOWWINDOW };
            let _ = SetWindowPos(self.hwnd, z, nx, ny, w, h, flags);
            self.internal_resize = false;
            let _ = ShowWindow(self.edit_hwnd, SW_SHOW);
            self.reposition_edit();
            if activate_focus {
                let _ = SetForegroundWindow(self.hwnd);
                let _ = SetFocus(self.edit_hwnd);
            }
        }
        self.update_dock_timer();
        self.invalidate();

        if self.last_refresh.elapsed().as_secs() > 45 && !self.loading {
            self.trigger_refresh();
        }
    }

    fn on_dock_check_tick(&mut self) {
        if !self.visible
            || self.dock_retracted
            || self.dock_edge == DockEdge::None
            || !self.config.auto_hide_edge
            || self.in_size_move
            || self.settings_open
            || self.modal_dialog_open
            || self.sending
        {
            self.mouse_outside_ticks = 0;
            return;
        }

        unsafe {
            // 1. Check whether mouse cursor is inside the window region
            let mut pt = POINT::default();
            let mut wr = RECT::default();
            let cursor_inside = if GetCursorPos(&mut pt).is_ok() && GetWindowRect(self.hwnd, &mut wr).is_ok() {
                let margin = 4;
                pt.x >= wr.left - margin
                    && pt.x <= wr.right + margin
                    && pt.y >= wr.top - margin
                    && pt.y <= wr.bottom + margin
            } else {
                false
            };

            if cursor_inside {
                self.mouse_outside_ticks = 0;
                return;
            }

            // 2. Cursor is OUTSIDE the window!
            // Stay open ONLY if the user actively focused the input box AND is typing in it
            // (window is still foreground AND focus is in edit_hwnd AND touched/typed recently).
            let is_foreground = GetForegroundWindow() == self.hwnd;
            let focus_in_edit = is_foreground && GetFocus() == self.edit_hwnd;

            if focus_in_edit && self.user_touched_edit {
                // If user has typed/clicked inside the input box within the last 3s, keep open;
                // or if editing a memo / has unsaved input while actively focused in edit box.
                if self.last_edit_activity.elapsed().as_secs() < 3
                    || self.editing_memo.is_some()
                    || self.has_unsaved_input()
                {
                    self.mouse_outside_ticks = 0;
                    return;
                }
            }

            // Otherwise: mouse left window AND user is NOT actively editing in the input box
            // (e.g., clicked another app, or hovered the edge strip without clicking input box) -> retract!
            self.mouse_outside_ticks += 1;
            let threshold = if !is_foreground { 1 } else { 2 };
            if self.mouse_outside_ticks >= threshold {
                self.mouse_outside_ticks = 0;
                self.retract_to_edge();
            }
        }
    }

    fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }

    fn show_toast(&mut self, msg: impl Into<String>, is_err: bool) {
        self.toast = Some((msg.into(), is_err));
        self.sync_window_size_and_edit();
        self.invalidate();
        unsafe {
            SetTimer(self.hwnd, TIMER_TOAST, 2600, None);
        }
    }

    fn clear_confirm(&mut self) {
        self.confirm_delete_att = None;
        self.confirm_delete_memo = None;
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_CONFIRM);
        }
    }

    fn show_window(&mut self) {
        if self.dock_retracted {
            self.unretract_from_edge(true);
            self.visible = true;
            return;
        }
        unsafe {
            let z = if self.config.always_on_top {
                HWND_TOPMOST
            } else {
                HWND_NOTOPMOST
            };
            let _ = SetWindowPos(self.hwnd, z, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = ShowWindow(self.edit_hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(self.edit_hwnd);
        }
        self.visible = true;
        self.mouse_outside_ticks = 0;
        self.sync_window_size_and_edit();
        self.update_dock_timer();
        self.invalidate();

        // Silently refresh if last sync was > 45 seconds ago
        if self.last_refresh.elapsed().as_secs() > 45 && !self.loading {
            self.trigger_refresh();
        }
    }

    fn hide_window(&mut self) {
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_DOCK_CHECK);
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        self.visible = false;
        self.dock_retracted = false;
        self.hover_point = None;
        self.clear_confirm();
        // Free backbuffer bitmap while hidden to keep idle RAM ultra low (~4-7 MB)
        self.renderer.release_backbuffer();
    }

    fn toggle_window(&mut self) {
        if !self.visible {
            self.show_window();
        } else if self.dock_retracted {
            self.unretract_from_edge(true);
        } else if self.dock_edge != DockEdge::None
            && self.config.auto_hide_edge
            && !self.has_unsaved_input()
        {
            self.retract_to_edge();
        } else {
            self.hide_window();
        }
    }

    fn trigger_refresh(&mut self) {
        self.loading = true;
        self.last_refresh = Instant::now();
        let _ = self.worker.tx.send(WorkerCommand::RefreshMemos);
        self.invalidate();
    }

    fn request_visible_thumbs(&mut self) {
        if !self.drawer_expanded {
            return;
        }
        let target_date = match self.day_filter {
            DayFilter::Today => today_local(),
            DayFilter::Yesterday => yesterday_local(),
        };
        let mut to_load = Vec::new();
        for m in &self.memos {
            if m.local_date != target_date {
                continue;
            }
            for att in &m.attachments {
                if att.is_image()
                    && !self.thumbs.contains_key(&att.name)
                    && !self.requested_thumbs.contains(&att.name)
                {
                    to_load.push(att.clone());
                }
            }
        }
        for att in to_load {
            self.requested_thumbs.insert(att.name.clone());
            let _ = self.worker.tx.send(WorkerCommand::LoadThumbnail { att });
        }
    }

    fn get_edit_text(&self) -> String {
        unsafe {
            let len = GetWindowTextLengthW(self.edit_hwnd);
            if len <= 0 {
                return String::new();
            }
            let mut buf = vec![0u16; (len + 1) as usize];
            let actual = GetWindowTextW(self.edit_hwnd, &mut buf);
            String::from_utf16_lossy(&buf[..actual as usize]).replace("\r\n", "\n")
        }
    }

    fn set_edit_text(&self, text: &str) {
        let crlf = text.replace("\r\n", "\n").replace('\n', "\r\n");
        let wide = make_wide(&crlf);
        unsafe {
            let _ = SetWindowTextW(self.edit_hwnd, pcwstr(&wide));
        }
    }

    fn insert_tag_in_edit(&self, tag: &str) {
        let existing = self.get_edit_text();
        let prefix = if !existing.is_empty() && !existing.ends_with(' ') && !existing.ends_with('\n') {
            " "
        } else {
            ""
        };
        let snippet = format!("{}{} ", prefix, tag);
        let wide = make_wide(&snippet);
        unsafe {
            let _ = SetFocus(self.edit_hwnd);
            SendMessageW(
                self.edit_hwnd,
                EM_REPLACESEL,
                WPARAM(1),
                LPARAM(wide.as_ptr() as isize),
            );
        }
    }

    fn start_editing_memo(&mut self, memo_name: &str) {
        let Some(memo) = self.memos.iter().find(|m| m.name == memo_name).cloned() else {
            return;
        };
        if self.editing_memo.is_none() {
            self.stashed_draft_text = self.get_edit_text();
            self.stashed_pending_images = std::mem::take(&mut self.pending_images);
        } else {
            self.pending_images.clear();
        }

        self.editing_memo = Some((memo.name.clone(), memo.local_time_hhmm.clone()));
        self.set_edit_text(&memo.content);
        self.user_touched_edit = true;
        self.last_edit_activity = Instant::now();
        self.sync_window_size_and_edit();
        self.show_toast(
            format!("正在编辑 {} 的记录（Ctrl+Enter 保存 / Esc 取消）", memo.local_time_hhmm),
            false,
        );
        unsafe {
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(self.edit_hwnd);
            let len = GetWindowTextLengthW(self.edit_hwnd) as usize;
            SendMessageW(self.edit_hwnd, EM_SETSEL, WPARAM(len), LPARAM(len as isize));
        }
    }

    fn cancel_editing_memo(&mut self) {
        if self.editing_memo.is_none() {
            return;
        }
        self.editing_memo = None;
        let restored = std::mem::take(&mut self.stashed_draft_text);
        self.pending_images = std::mem::take(&mut self.stashed_pending_images);
        self.set_edit_text(&restored);
        self.sync_window_size_and_edit();
        self.show_toast("已取消编辑", false);
        unsafe {
            let _ = SetFocus(self.edit_hwnd);
        }
    }

    fn handle_send_memo(&mut self) {
        if self.sending {
            return;
        }
        let text = self.get_edit_text();
        let trimmed = text.trim().to_string();

        if let Some((memo_name, _)) = self.editing_memo.clone() {
            let existing_attachments = self
                .memos
                .iter()
                .find(|m| m.name == memo_name)
                .map(|m| m.attachments.clone())
                .unwrap_or_default();
            if trimmed.is_empty() && existing_attachments.is_empty() && self.pending_images.is_empty() {
                self.show_toast("内容不能为空", true);
                return;
            }
            let new_images: Vec<(String, String, Vec<u8>)> = self
                .pending_images
                .iter()
                .map(|p| (p.filename.clone(), p.mime_type.clone(), p.upload_bytes.clone()))
                .collect();
            self.sending = true;
            self.invalidate();
            let _ = self.worker.tx.send(WorkerCommand::UpdateMemo {
                memo_name,
                content: trimmed,
                existing_attachments,
                new_images,
            });
            return;
        }

        if trimmed.is_empty() && self.pending_images.is_empty() {
            self.show_toast("请先输入文字或粘贴一张图片", true);
            return;
        }

        let imgs: Vec<(String, String, Vec<u8>)> = self
            .pending_images
            .iter()
            .map(|p| (p.filename.clone(), p.mime_type.clone(), p.upload_bytes.clone()))
            .collect();

        self.sending = true;
        self.invalidate();
        let _ = self.worker.tx.send(WorkerCommand::SendMemo {
            content: trimmed,
            images: imgs,
        });
    }

    fn handle_paste_clipboard_images(&mut self) -> bool {
        match try_read_clipboard_images(self.hwnd, &mut self.next_pending_id) {
            Ok(Some(imgs)) => {
                let count = imgs.len();
                self.pending_images.extend(imgs);
                self.sync_window_size_and_edit();
                self.show_toast(format!("已粘贴 {} 张图片（发送前可点 × 移除）", count), false);
                true
            }
            Ok(None) => false,
            Err(e) => {
                self.show_toast(e, true);
                true
            }
        }
    }

    fn add_image_files(&mut self, paths: &[PathBuf]) {
        let mut added = 0usize;
        for p in paths {
            self.next_pending_id += 1;
            match load_image_from_path(p, self.next_pending_id) {
                Ok(img) => {
                    self.pending_images.push(img);
                    added += 1;
                }
                Err(e) => {
                    self.show_toast(e, true);
                }
            }
        }
        if added > 0 {
            self.sync_window_size_and_edit();
            self.show_toast(format!("已添加 {} 张图片", added), false);
        }
    }

    fn handle_action(&mut self, action: HitAction) {
        match action {
            HitAction::TitleBarDrag => unsafe {
                let _ = ReleaseCapture();
                SendMessageW(
                    self.hwnd,
                    WM_NCLBUTTONDOWN,
                    WPARAM(HTCAPTION as usize),
                    LPARAM(0),
                );
            },
            HitAction::OpenSettings => {
                self.settings_open = true;
                open_settings_window(self.hwnd, &self.config);
            }
            HitAction::CycleTheme => {
                let next = self.config.theme_kind().next();
                self.config.set_theme(next);
                let _ = self.config.save(&self.config_path);
                self.sync_edit_style();
                self.show_toast(format!("已切换主题：{}", next.display_name()), false);
            }
            HitAction::ToggleDock => {
                if self.dock_edge != DockEdge::None {
                    self.undock_from_edge();
                } else {
                    self.dock_to_right_now();
                }
            }
            HitAction::TogglePin => {
                self.config.always_on_top = !self.config.always_on_top;
                let _ = self.config.save(&self.config_path);
                unsafe {
                    let z = if self.config.always_on_top {
                        HWND_TOPMOST
                    } else {
                        HWND_NOTOPMOST
                    };
                    let _ = SetWindowPos(self.hwnd, z, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                }
                self.show_toast(
                    if self.config.always_on_top {
                        "已开启窗口置顶"
                    } else {
                        "已取消窗口置顶"
                    },
                    false,
                );
            }
            HitAction::Refresh => {
                self.trigger_refresh();
            }
            HitAction::HideToTray => {
                self.hide_window();
            }
            HitAction::PickImage => {
                self.modal_dialog_open = true;
                let paths = pick_image_files(self.hwnd);
                self.modal_dialog_open = false;
                if !paths.is_empty() {
                    self.add_image_files(&paths);
                }
                unsafe {
                    let _ = SetFocus(self.edit_hwnd);
                }
            }
            HitAction::InsertTag(tag) => {
                self.insert_tag_in_edit(&tag);
            }
            HitAction::SendMemo => {
                self.handle_send_memo();
            }
            HitAction::CancelEdit => {
                self.cancel_editing_memo();
            }
            HitAction::RemovePendingImage(id) => {
                self.pending_images.retain(|p| p.id != id);
                self.sync_window_size_and_edit();
                self.invalidate();
            }
            HitAction::ToggleDrawer => {
                self.drawer_expanded = !self.drawer_expanded;
                self.scroll_y = 0.0;
                self.clear_confirm();
                self.sync_window_size_and_edit();
                if self.drawer_expanded {
                    self.request_visible_thumbs();
                }
                self.invalidate();
            }
            HitAction::SelectDay(day) => {
                if self.day_filter != day {
                    self.day_filter = day;
                    self.scroll_y = 0.0;
                    self.clear_confirm();
                    self.request_visible_thumbs();
                    self.invalidate();
                }
            }
            HitAction::ToggleExpandMemo(memo_name) => {
                if !self.expanded_memos.remove(&memo_name) {
                    self.expanded_memos.insert(memo_name);
                }
                self.invalidate();
            }
            HitAction::EditMemo(memo_name) => {
                self.start_editing_memo(&memo_name);
            }
            HitAction::CopyMemo(memo_name) => {
                if let Some(m) = self.memos.iter().find(|x| x.name == memo_name) {
                    if copy_text_to_clipboard(self.hwnd, &m.content) {
                        self.show_toast("已复制全文到剪贴板", false);
                    }
                }
            }
            HitAction::DeleteMemo(memo_name) => {
                if self.confirm_delete_memo.as_deref() == Some(memo_name.as_str()) {
                    self.clear_confirm();
                    let _ = self.worker.tx.send(WorkerCommand::DeleteMemo { memo_name });
                    self.show_toast("正在删除记录…", false);
                } else {
                    self.confirm_delete_att = None;
                    self.confirm_delete_memo = Some(memo_name);
                    unsafe {
                        SetTimer(self.hwnd, TIMER_CONFIRM, 3200, None);
                    }
                    self.invalidate();
                }
            }
            HitAction::OpenAttachment { memo_name, att_name } => {
                if let Some(att) = self
                    .memos
                    .iter()
                    .find(|m| m.name == memo_name)
                    .and_then(|m| m.attachments.iter().find(|a| a.name == att_name))
                    .cloned()
                {
                    let _ = self.worker.tx.send(WorkerCommand::OpenFullImage { att });
                    self.show_toast("正在打开原图…", false);
                }
            }
            HitAction::DeleteAttachment { memo_name, att_name } => {
                let is_confirming = self
                    .confirm_delete_att
                    .as_ref()
                    .map(|(m, a)| m == &memo_name && a == &att_name)
                    .unwrap_or(false);
                if is_confirming {
                    self.clear_confirm();
                    if let Some(m) = self.memos.iter().find(|x| x.name == memo_name) {
                        let remaining = m
                            .attachments
                            .iter()
                            .filter(|a| a.name != att_name)
                            .cloned()
                            .collect();
                        let _ = self.worker.tx.send(WorkerCommand::DeleteAttachment {
                            memo_name,
                            remaining_attachments: remaining,
                            deleted_attachment_name: att_name,
                        });
                        self.show_toast("正在从 Memos 删除图片…", false);
                    }
                } else {
                    self.confirm_delete_memo = None;
                    self.confirm_delete_att = Some((memo_name, att_name));
                    unsafe {
                        SetTimer(self.hwnd, TIMER_CONFIRM, 3200, None);
                    }
                    self.invalidate();
                }
            }
        }
    }

    fn drain_worker_events(&mut self) {
        let mut events = Vec::new();
        while let Ok(evt) = self.worker.rx.try_recv() {
            events.push(evt);
        }
        for evt in events {
            match evt {
                WorkerEvent::SpaceConnected { title } => {
                    self.connected = true;
                    self.space_title = title;
                    self.invalidate();
                }
                WorkerEvent::MemosLoaded(list) => {
                    self.loading = false;
                    self.connected = true;
                    self.memos = list;
                    self.request_visible_thumbs();
                    self.invalidate();
                }
                WorkerEvent::MemoSent(created) => {
                    self.sending = false;
                    self.set_edit_text("");
                    // Cache thumbnails for newly uploaded images immediately
                    for (att, pending) in created.attachments.iter().zip(self.pending_images.iter()) {
                        self.thumbs.insert(
                            att.name.clone(),
                            CachedThumb {
                                width: pending.thumb_w,
                                height: pending.thumb_h,
                                bgra: pending.thumb_bgra.clone(),
                            },
                        );
                    }
                    self.pending_images.clear();
                    self.memos.insert(0, created);
                    self.sync_window_size_and_edit();
                    self.show_toast("已写入「工作笔记」空间", false);
                    unsafe {
                        let _ = SetFocus(self.edit_hwnd);
                    }
                }
                WorkerEvent::MemoUpdated(updated) => {
                    self.sending = false;
                    // Cache any newly appended images' thumbnails
                    let new_count = self.pending_images.len();
                    if new_count > 0 && updated.attachments.len() >= new_count {
                        let start = updated.attachments.len() - new_count;
                        for (att, pending) in updated.attachments[start..]
                            .iter()
                            .zip(self.pending_images.iter())
                        {
                            self.thumbs.insert(
                                att.name.clone(),
                                CachedThumb {
                                    width: pending.thumb_w,
                                    height: pending.thumb_h,
                                    bgra: pending.thumb_bgra.clone(),
                                },
                            );
                        }
                    }

                    if let Some(slot) = self.memos.iter_mut().find(|m| m.name == updated.name) {
                        *slot = updated;
                    }
                    self.editing_memo = None;
                    let restored = std::mem::take(&mut self.stashed_draft_text);
                    self.pending_images = std::mem::take(&mut self.stashed_pending_images);
                    self.set_edit_text(&restored);
                    self.sync_window_size_and_edit();
                    self.show_toast("修改已同步保存到 Memos", false);
                    unsafe {
                        let _ = SetFocus(self.edit_hwnd);
                    }
                }
                WorkerEvent::AttachmentDeleted {
                    memo_name,
                    deleted_attachment_name,
                } => {
                    if let Some(m) = self.memos.iter_mut().find(|x| x.name == memo_name) {
                        m.attachments.retain(|a| a.name != deleted_attachment_name);
                    }
                    self.thumbs.remove(&deleted_attachment_name);
                    self.show_toast("图片已从 Memos 删除", false);
                }
                WorkerEvent::MemoDeleted { memo_name } => {
                    self.memos.retain(|m| m.name != memo_name);
                    self.show_toast("记录已从 Memos 删除", false);
                }
                WorkerEvent::ThumbnailLoaded {
                    att_name,
                    width,
                    height,
                    bgra,
                } => {
                    self.thumbs.insert(att_name, CachedThumb { width, height, bgra });
                    self.invalidate();
                }
                WorkerEvent::FullImageReady { path } => {
                    open_path_with_shell(&path);
                }
                WorkerEvent::Error(msg) => {
                    self.sending = false;
                    self.loading = false;
                    self.show_toast(msg, true);
                }
            }
        }
    }
}

pub fn run(config: AppConfig, config_path: PathBuf, needs_setup: bool) -> Result<(), String> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        let hinstance: HINSTANCE = GetModuleHandleW(None)
            .map_err(|e| format!("获取模块句柄失败: {}", e))?
            .into();

        let app_icon_big = load_embedded_icon(hinstance, GetSystemMetrics(SM_CXICON), GetSystemMetrics(SM_CYICON));
        let tray_icon = load_embedded_icon(hinstance, GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));

        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DROPSHADOW | CS_DBLCLKS,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance,
            hIcon: app_icon_big,
            hIconSm: tray_icon,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: WINDOW_CLASS_NAME,
            ..Default::default()
        };

        if RegisterClassExW(&wc) == 0 {
            return Err("注册窗口类失败".to_string());
        }

        let ex_style = if config.always_on_top {
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW
        } else {
            WS_EX_TOOLWINDOW
        };

        let hwnd = CreateWindowExW(
            ex_style,
            WINDOW_CLASS_NAME,
            w!("工作速记"),
            WS_POPUP | WS_CLIPCHILDREN,
            0,
            0,
            444,
            268,
            None,
            None,
            hinstance,
            None,
        )
        .map_err(|e| format!("创建窗口失败: {}", e))?;

        // Enable Win11 native rounded corners
        let corner_pref = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner_pref as *const _ as *const _,
            std::mem::size_of_val(&corner_pref) as u32,
        );

        DragAcceptFiles(hwnd, true);

        // Native multiline EDIT control -> 100% native Windows Chinese IME!
        let edit_hwnd = CreateWindowExW(
            Default::default(),
            w!("EDIT"),
            w!(""),
            WS_CHILD | WS_VISIBLE | WS_VSCROLL | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32),
            20,
            60,
            400,
            84,
            hwnd,
            windows::Win32::UI::WindowsAndMessaging::HMENU(EDIT_CTRL_ID as *mut _),
            hinstance,
            None,
        )
        .map_err(|e| format!("创建输入框失败: {}", e))?;

        let _ = SetWindowSubclass(edit_hwnd, Some(edit_subclass_proc), EDIT_SUBCLASS_ID, hwnd.0 as usize);

        let dpi = GetDpiForWindow(hwnd).max(96);
        let renderer = Renderer::new()?;
        let client = MemosClient::new(
            config.normalized_base_url(),
            config.api_token.clone(),
            config.space_resource_name(),
        );
        let worker = spawn_worker(client, hwnd);

        // Register global hotkey (default Alt+M)
        let (hk_mods, hk_vk) = config.parse_hotkey();
        let hotkey_registered = RegisterHotKey(hwnd, HOTKEY_ID, hk_mods, hk_vk).is_ok();

        // Add System Tray icon
        add_tray_icon(hwnd, tray_icon, &config.hotkey);

        let start_minimized = config.start_minimized;

        let init_width = config
            .window_width
            .clamp(MIN_WINDOW_WIDTH_DIP, MAX_WINDOW_WIDTH_DIP);
        let init_editor_h = config
            .editor_height
            .clamp(MIN_EDITOR_HEIGHT_DIP, MAX_EDITOR_HEIGHT_DIP);
        let init_dock_edge = if config.auto_hide_edge {
            DockEdge::from_str(&config.dock_edge)
        } else {
            DockEdge::None
        };

        let mut app = AppState {
            config,
            config_path,
            hwnd,
            edit_hwnd,
            edit_font: HFONT::default(),
            edit_bg_brush: HBRUSH::default(),
            tray_icon,
            dpi,
            renderer,
            worker,
            visible: false,
            connected: false,
            space_title: "工作记录".to_string(),
            sending: false,
            loading: true,
            toast: None,
            pending_images: Vec::new(),
            next_pending_id: 1,
            drawer_expanded: false, // Default hidden per user requirement!
            day_filter: DayFilter::Today,
            memos: Vec::new(),
            expanded_memos: HashSet::new(),
            thumbs: HashMap::new(),
            requested_thumbs: HashSet::new(),
            confirm_delete_att: None,
            confirm_delete_memo: None,
            editing_memo: None,
            stashed_draft_text: String::new(),
            stashed_pending_images: Vec::new(),
            scroll_y: 0.0,
            max_scroll_y: 0.0,
            timeline_viewport_rect: D2D_RECT_F::default(),
            hits: Vec::new(),
            dblclick_hits: Vec::new(),
            hover_point: None,
            tracking_mouse: false,
            last_refresh: Instant::now(),
            hotkey_registered,
            window_width_dip: init_width,
            editor_height_dip: init_editor_h,
            list_height_dip: DEFAULT_LIST_HEIGHT_DIP,
            dock_edge: init_dock_edge,
            dock_retracted: false,
            unretracted_pos: (0, 0),
            in_size_move: false,
            settings_open: needs_setup,
            modal_dialog_open: false,
            internal_resize: false,
            mouse_outside_ticks: 0,
            user_touched_edit: false,
            last_edit_activity: Instant::now(),
        };

        app.sync_edit_style();

        // Position initial window (flush to saved dock edge if docked, otherwise centered)
        let (w_px, h_px) = app.desired_window_px();
        let mut wa = RECT::default();
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut wa as *mut RECT as *mut _),
            Default::default(),
        );
        let (init_x, init_y) = match app.dock_edge {
            DockEdge::Left => (wa.left, wa.top + ((wa.bottom - wa.top) - h_px) / 3),
            DockEdge::Right => (wa.right - w_px, wa.top + ((wa.bottom - wa.top) - h_px) / 3),
            DockEdge::Top => (wa.left + ((wa.right - wa.left) - w_px) / 2, wa.top),
            DockEdge::None => (
                wa.left + ((wa.right - wa.left) - w_px) / 2,
                wa.top + ((wa.bottom - wa.top) - h_px) / 3,
            ),
        };
        let z = if app.config.always_on_top {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        let _ = SetWindowPos(hwnd, z, init_x, init_y, w_px, h_px, SWP_NOACTIVATE);
        app.reposition_edit();

        if !app.hotkey_registered {
            app.toast = Some((
                format!("快捷键 {} 被其他程序占用，可在 config.toml 修改", app.config.hotkey),
                true,
            ));
            SetTimer(hwnd, TIMER_TOAST, 4000, None);
        }

        // Kick off initial space check + fetch memos if configured
        if !needs_setup {
            let _ = app.worker.tx.send(WorkerCommand::InitAndFetch);
        } else {
            app.loading = false;
            app.space_title = "待配置".to_string();
        }

        if !start_minimized || needs_setup {
            app.show_window();
        }

        let open_setup_cfg = if needs_setup { Some(app.config.clone()) } else { None };

        APP_STATE.with(|cell| {
            *cell.borrow_mut() = Some(app);
        });

        if let Some(ref setup_cfg) = open_setup_cfg {
            open_settings_window(hwnd, setup_cfg);
        }

        // Standard low-CPU Win32 message loop (0% CPU when idle!)
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        Ok(())
    }
}

pub fn notify_existing_instance() -> bool {
    unsafe {
        if let Ok(hwnd) = FindWindowW(WINDOW_CLASS_NAME, PCWSTR::null()) {
            if !hwnd.is_invalid() {
                let _ = PostMessageW(hwnd, WM_APP_SHOW, WPARAM(0), LPARAM(0));
                return true;
            }
        }
        false
    }
}

pub fn show_error_dialog(msg: &str) {
    let text = make_wide(msg);
    let title = make_wide("工作速记 - 提示");
    unsafe {
        MessageBoxW(None, pcwstr(&text), pcwstr(&title), MB_OK | MB_ICONERROR);
    }
}

unsafe extern "system" fn edit_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _uid: usize,
    ref_data: usize,
) -> LRESULT {
    let parent = HWND(ref_data as *mut _);
    match msg {
        WM_LBUTTONDOWN => {
            let _ = PostMessageW(parent, WM_APP_EDIT_ACTIVE, WPARAM(0), LPARAM(0));
        }
        WM_KEYDOWN => {
            let _ = PostMessageW(parent, WM_APP_EDIT_ACTIVE, WPARAM(0), LPARAM(0));
            let vk = wparam.0 as u16;
            let ctrl = (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
            if vk == VK_ESCAPE.0 {
                let _ = PostMessageW(parent, WM_APP_ESC, WPARAM(0), LPARAM(0));
                return LRESULT(0);
            }
            if ctrl && vk == VK_RETURN.0 {
                let _ = PostMessageW(parent, WM_APP_SEND, WPARAM(0), LPARAM(0));
                return LRESULT(0);
            }
            if ctrl && vk == b'A' as u16 {
                SendMessageW(hwnd, EM_SETSEL, WPARAM(0), LPARAM(-1));
                return LRESULT(0);
            }
            if ctrl && vk == b'V' as u16 {
                // Ask parent synchronously if clipboard has an image; if so, consume Ctrl+V!
                let handled = SendMessageW(parent, WM_APP_PASTE_IMG, WPARAM(0), LPARAM(0));
                if handled.0 != 0 {
                    return LRESULT(0);
                }
            }
        }
        WM_PASTE => {
            let handled = SendMessageW(parent, WM_APP_PASTE_IMG, WPARAM(0), LPARAM(0));
            if handled.0 != 0 {
                return LRESULT(0);
            }
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => LRESULT(0),
        WM_ERASEBKGND => LRESULT(1),
        WM_APP_SHOW => {
            with_app(|app| app.show_window());
            LRESULT(0)
        }
        WM_APP_WORKER => {
            with_app(|app| app.drain_worker_events());
            LRESULT(0)
        }
        WM_APP_SEND => {
            with_app(|app| app.handle_send_memo());
            LRESULT(0)
        }
        WM_APP_PASTE_IMG => {
            let mut handled = false;
            with_app(|app| {
                handled = app.handle_paste_clipboard_images();
            });
            LRESULT(if handled { 1 } else { 0 })
        }
        WM_APP_ESC => {
            with_app(|app| {
                if app.editing_memo.is_some() {
                    app.cancel_editing_memo();
                } else {
                    app.hide_window();
                }
            });
            LRESULT(0)
        }
        WM_APP_EDIT_ACTIVE => {
            with_app(|app| {
                app.user_touched_edit = true;
                app.last_edit_activity = Instant::now();
                app.mouse_outside_ticks = 0;
            });
            LRESULT(0)
        }
        WM_ACTIVATE => {
            let state = (wparam.0 & 0xFFFF) as u32;
            if state == WA_INACTIVE {
                with_app(|app| {
                    app.user_touched_edit = false;
                    if app.visible
                        && !app.dock_retracted
                        && app.dock_edge != DockEdge::None
                        && app.config.auto_hide_edge
                        && !app.in_size_move
                        && !app.settings_open
                        && !app.modal_dialog_open
                        && !app.sending
                    {
                        app.mouse_outside_ticks = 1;
                        app.update_dock_timer();
                    }
                });
            }
            LRESULT(0)
        }
        WM_APP_SETTINGS_PREVIEW_THEME => {
            let idx = wparam.0;
            if idx < ThemeKind::ALL.len() {
                with_app(|app| {
                    app.config.set_theme(ThemeKind::ALL[idx]);
                    app.sync_edit_style();
                    app.invalidate();
                });
            }
            LRESULT(0)
        }
        WM_APP_SETTINGS_SAVED => {
            if let Some(res) = take_saved_result() {
                with_app(|app| {
                    let hotkey_changed = !app.config.hotkey.eq_ignore_ascii_case(&res.hotkey);
                    app.config.base_url = res.base_url;
                    app.config.api_token = res.api_token;
                    app.config.space_uid = res.space_uid;
                    app.config.hotkey = res.hotkey;
                    app.config.auto_hide_edge = res.auto_hide_edge;
                    app.config.set_theme(res.theme);

                    if !res.auto_hide_edge {
                        app.dock_edge = DockEdge::None;
                        if app.dock_retracted {
                            app.unretract_from_edge(false);
                        }
                    }
                    app.update_dock_timer();

                    if let Err(e) = app.config.save(&app.config_path) {
                        app.show_toast(e, true);
                        return;
                    }

                    let autostart_err = set_autostart_enabled(res.autostart).err();

                    if hotkey_changed {
                        if app.hotkey_registered {
                            let _ = UnregisterHotKey(hwnd, HOTKEY_ID);
                        }
                        let (mods, vk) = app.config.parse_hotkey();
                        app.hotkey_registered = RegisterHotKey(hwnd, HOTKEY_ID, mods, vk).is_ok();
                        update_tray_tooltip(hwnd, app.tray_icon, &app.config.hotkey);
                    }

                    app.sync_edit_style();
                    app.connected = false;
                    app.loading = true;
                    app.memos.clear();
                    app.thumbs.clear();
                    app.requested_thumbs.clear();
                    app.scroll_y = 0.0;
                    app.last_refresh = Instant::now();

                    let _ = app.worker.tx.send(WorkerCommand::Reconfigure {
                        base_url: app.config.normalized_base_url(),
                        token: app.config.api_token.clone(),
                        space_name: app.config.space_resource_name(),
                    });

                    if let Some(err) = autostart_err {
                        app.show_toast(err, true);
                    } else if !app.hotkey_registered {
                        app.show_toast(
                            format!("已保存，但快捷键 {} 被占用", app.config.hotkey),
                            true,
                        );
                    } else {
                        app.show_toast(
                            format!("设置已保存（主题：{}），正在连接…", res.theme.display_name()),
                            false,
                        );
                    }
                });
            }
            LRESULT(0)
        }
        WM_APP_SETTINGS_CLOSED => {
            with_app(|app| {
                app.settings_open = false;
                let _ = SetFocus(app.edit_hwnd);
                app.invalidate();
            });
            LRESULT(0)
        }
        WM_HOTKEY => {
            if wparam.0 as i32 == HOTKEY_ID {
                with_app(|app| app.toggle_window());
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            // Closing or pressing Esc hides to system tray instead of quitting
            with_app(|app| app.hide_window());
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 as u16 == VK_ESCAPE.0 {
                with_app(|app| {
                    if app.editing_memo.is_some() {
                        app.cancel_editing_memo();
                    } else {
                        app.hide_window();
                    }
                });
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CTLCOLOREDIT => {
            let mut res = LRESULT(0);
            with_app(|app| {
                let hdc = HDC(wparam.0 as *mut _);
                let pal = ThemePalette::get(app.config.theme_kind());
                SetTextColor(hdc, COLORREF(pal.edit_fg_rgb));
                SetBkColor(hdc, COLORREF(pal.edit_bg_rgb));
                res = LRESULT(app.edit_bg_brush.0 as isize);
            });
            if res.0 != 0 {
                res
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_DPICHANGED => {
            let new_dpi = (wparam.0 & 0xFFFF) as u32;
            with_app(|app| {
                app.dpi = new_dpi.max(96);
                app.sync_edit_style();
                app.sync_window_size_and_edit();
                app.invalidate();
            });
            LRESULT(0)
        }
        WM_NCHITTEST => {
            let mut hit = HTCLIENT;
            let x_scr = (lparam.0 & 0xFFFF) as i16 as i32;
            let y_scr = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            with_app(|app| {
                if app.dock_retracted {
                    hit = HTCLIENT;
                    return;
                }
                let mut wr = RECT::default();
                if GetWindowRect(hwnd, &mut wr).is_ok() {
                    let b = ((6.0 * app.dpi as f32) / 96.0).round() as i32;
                    let on_left = x_scr >= wr.left && x_scr < wr.left + b;
                    let on_right = x_scr <= wr.right && x_scr > wr.right - b;
                    let on_top = y_scr >= wr.top && y_scr < wr.top + b;
                    let on_bottom = y_scr <= wr.bottom && y_scr > wr.bottom - b;

                    hit = match (on_left, on_right, on_top, on_bottom) {
                        (true, _, true, _) => HTTOPLEFT,
                        (_, true, true, _) => HTTOPRIGHT,
                        (true, _, _, true) => HTBOTTOMLEFT,
                        (_, true, _, true) => HTBOTTOMRIGHT,
                        (true, _, _, _) => HTLEFT,
                        (_, true, _, _) => HTRIGHT,
                        (_, _, true, _) => HTTOP,
                        (_, _, _, true) => HTBOTTOM,
                        _ => HTCLIENT,
                    };
                }
            });
            LRESULT(hit as isize)
        }
        WM_GETMINMAXINFO => {
            let mmi = lparam.0 as *mut MINMAXINFO;
            if !mmi.is_null() {
                with_app(|app| {
                    if app.dock_retracted {
                        return;
                    }
                    let scale = app.dpi as f32 / 96.0;
                    let rs = app.make_render_state();
                    let overhead = Renderer::compute_base_overhead_dip(&rs);
                    let min_h_dip = if app.drawer_expanded {
                        overhead + app.editor_height_dip + MIN_LIST_HEIGHT_DIP
                    } else {
                        overhead + MIN_EDITOR_HEIGHT_DIP
                    };
                    (*mmi).ptMinTrackSize.x = (MIN_WINDOW_WIDTH_DIP * scale).round() as i32;
                    (*mmi).ptMinTrackSize.y = (min_h_dip * scale).round() as i32;
                    (*mmi).ptMaxTrackSize.x = (MAX_WINDOW_WIDTH_DIP * scale).round() as i32;
                });
            }
            LRESULT(0)
        }
        WM_ENTERSIZEMOVE => {
            with_app(|app| {
                app.in_size_move = true;
                app.mouse_outside_ticks = 0;
            });
            LRESULT(0)
        }
        WM_EXITSIZEMOVE => {
            with_app(|app| {
                app.in_size_move = false;
                if !app.dock_retracted {
                    let changed = (app.config.window_width - app.window_width_dip).abs() > 1.0
                        || (app.config.editor_height - app.editor_height_dip).abs() > 1.0;
                    if changed {
                        app.config.window_width = app.window_width_dip;
                        app.config.editor_height = app.editor_height_dip;
                        let _ = app.config.save(&app.config_path);
                    }
                    app.snap_to_edge_if_close(true);
                }
            });
            LRESULT(0)
        }
        WM_SIZE => {
            let px_w = (lparam.0 & 0xFFFF) as i16 as i32;
            let px_h = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            with_app(|app| {
                if !app.internal_resize && !app.dock_retracted && px_w > 0 && px_h > 0 {
                    let scale = app.dpi as f32 / 96.0;
                    let w_dip = (px_w as f32 / scale).clamp(MIN_WINDOW_WIDTH_DIP, MAX_WINDOW_WIDTH_DIP);
                    let h_dip = px_h as f32 / scale;
                    app.window_width_dip = w_dip;

                    let overhead = {
                        let rs = app.make_render_state();
                        Renderer::compute_base_overhead_dip(&rs)
                    };
                    if app.drawer_expanded {
                        app.list_height_dip = (h_dip - overhead - app.editor_height_dip)
                            .clamp(MIN_LIST_HEIGHT_DIP, 720.0);
                    } else {
                        app.editor_height_dip = (h_dip - overhead)
                            .clamp(MIN_EDITOR_HEIGHT_DIP, MAX_EDITOR_HEIGHT_DIP);
                    }
                }
                app.reposition_edit();
                app.invalidate();
            });
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            with_app(|app| {
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                let px_w = rc.right - rc.left;
                let px_h = rc.bottom - rc.top;
                let dpi = app.dpi;
                let layout = paint_app_state(app, hdc, px_w, px_h, dpi);
                app.timeline_viewport_rect = layout.timeline_viewport_rect;
                app.max_scroll_y = layout.max_scroll_y;
                app.scroll_y = app.scroll_y.clamp(0.0, app.max_scroll_y);
                app.hits = layout.hits;
                app.dblclick_hits = layout.dblclick_hits;
            });
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
            let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            with_app(|app| {
                if app.dock_retracted {
                    app.unretract_from_edge(false);
                    return;
                }
                app.mouse_outside_ticks = 0;
                if !app.tracking_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    app.tracking_mouse = true;
                }
                let scale = app.dpi as f32 / 96.0;
                app.hover_point = Some((x_px / scale, y_px / scale));
                app.invalidate();
            });
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            with_app(|app| {
                app.tracking_mouse = false;
                app.hover_point = None;
                app.invalidate();
            });
            LRESULT(0)
        }
        WM_SETCURSOR => {
            if (lparam.0 & 0xFFFF) as u32 != HTCLIENT {
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            }
            let mut handled = false;
            with_app(|app| {
                if let Some((hx, hy)) = app.hover_point {
                    let pointer = app
                        .hits
                        .iter()
                        .find(|h| rect_contains(&h.rect, hx, hy))
                        .map(|h| h.pointer_cursor)
                        .unwrap_or(false);
                    if pointer {
                        if let Ok(cur) = LoadCursorW(None, IDC_HAND) {
                            SetCursor(cur);
                            handled = true;
                        }
                    }
                }
            });
            if handled {
                LRESULT(1)
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_LBUTTONDBLCLK => {
            let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
            let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            with_app(|app| {
                if app.dock_retracted {
                    app.unretract_from_edge(true);
                    return;
                }
                let scale = app.dpi as f32 / 96.0;
                let x = x_px / scale;
                let y = y_px / scale;
                // Ignore double-clicks on specific action buttons (e.g. delete/copy/expand)
                let on_button = app
                    .hits
                    .iter()
                    .any(|h| rect_contains(&h.rect, x, y) && !matches!(h.action, HitAction::EditMemo(_)));
                if !on_button {
                    let target = app
                        .dblclick_hits
                        .iter()
                        .find(|(r, _)| rect_contains(r, x, y))
                        .map(|(_, name)| name.clone());
                    if let Some(memo_name) = target {
                        app.start_editing_memo(&memo_name);
                    }
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
            let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            with_app(|app| {
                if app.dock_retracted {
                    app.unretract_from_edge(true);
                    return;
                }
                let scale = app.dpi as f32 / 96.0;
                let x = x_px / scale;
                let y = y_px / scale;
                let hit = app
                    .hits
                    .iter()
                    .find(|h| rect_contains(&h.rect, x, y))
                    .map(|h| h.action.clone());
                if let Some(action) = hit {
                    app.handle_action(action);
                } else {
                    app.clear_confirm();
                    app.invalidate();
                }
            });
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as f32;
            with_app(|app| {
                if app.drawer_expanded && app.max_scroll_y > 0.0 {
                    app.scroll_y = (app.scroll_y - (delta / 120.0) * 44.0).clamp(0.0, app.max_scroll_y);
                    app.invalidate();
                }
            });
            LRESULT(0)
        }
        WM_DROPFILES => {
            let hdrop = HDROP(wparam.0 as *mut _);
            let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
            let mut paths = Vec::new();
            for i in 0..count {
                let len = DragQueryFileW(hdrop, i, None);
                let mut buf = vec![0u16; (len + 1) as usize];
                DragQueryFileW(hdrop, i, Some(&mut buf));
                let s = String::from_utf16_lossy(&buf[..len as usize]);
                paths.push(PathBuf::from(s));
            }
            DragFinish(hdrop);
            with_app(|app| {
                if !paths.is_empty() {
                    app.add_image_files(&paths);
                }
            });
            LRESULT(0)
        }
        WM_TIMER => {
            match wparam.0 {
                TIMER_TOAST => {
                    let _ = KillTimer(hwnd, TIMER_TOAST);
                    with_app(|app| {
                        app.toast = None;
                        app.sync_window_size_and_edit();
                        app.invalidate();
                    });
                }
                TIMER_CONFIRM => {
                    with_app(|app| {
                        app.clear_confirm();
                        app.invalidate();
                    });
                }
                TIMER_DOCK_CHECK => {
                    with_app(|app| app.on_dock_check_tick());
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_APP_TRAY => {
            let evt = (lparam.0 & 0xFFFF) as u32;
            match evt {
                WM_LBUTTONUP => {
                    with_app(|app| app.toggle_window());
                }
                WM_RBUTTONUP => {
                    show_tray_menu(hwnd);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = wparam.0 & 0xFFFF;
            match id {
                MENU_TOGGLE => with_app(|app| app.toggle_window()),
                MENU_DRAWER => with_app(|app| {
                    if !app.visible {
                        app.show_window();
                    }
                    app.handle_action(HitAction::ToggleDrawer);
                }),
                MENU_REFRESH => with_app(|app| app.trigger_refresh()),
                MENU_AUTOSTART => with_app(|app| {
                    let target = !is_autostart_enabled();
                    match set_autostart_enabled(target) {
                        Ok(()) => app.show_toast(
                            if target {
                                "已开启开机自动启动（静默驻留托盘）"
                            } else {
                                "已关闭开机自动启动"
                            },
                            false,
                        ),
                        Err(e) => app.show_toast(e, true),
                    }
                }),
                MENU_AUTOHIDE => with_app(|app| {
                    app.config.auto_hide_edge = !app.config.auto_hide_edge;
                    let _ = app.config.save(&app.config_path);
                    if !app.config.auto_hide_edge {
                        app.dock_edge = DockEdge::None;
                        if app.dock_retracted {
                            app.unretract_from_edge(false);
                        }
                    } else {
                        app.snap_to_edge_if_close(false);
                    }
                    app.update_dock_timer();
                    app.show_toast(
                        if app.config.auto_hide_edge {
                            "已开启靠边自动收起"
                        } else {
                            "已关闭靠边自动收起"
                        },
                        false,
                    );
                }),
                MENU_DOCK_RIGHT => with_app(|app| {
                    app.dock_to_right_now();
                }),
                MENU_SETTINGS => with_app(|app| {
                    if !app.visible {
                        app.show_window();
                    }
                    app.settings_open = true;
                    open_settings_window(app.hwnd, &app.config);
                }),
                MENU_OPEN_CONFIG => with_app(|app| open_path_with_shell(&app.config_path)),
                MENU_EXIT => {
                    let _ = DestroyWindow(hwnd);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            with_app(|app| {
                if app.hotkey_registered {
                    let _ = UnregisterHotKey(hwnd, HOTKEY_ID);
                }
                remove_tray_icon(hwnd);
                if !app.edit_font.is_invalid() {
                    let _ = DeleteObject(app.edit_font);
                }
                if !app.edit_bg_brush.is_invalid() {
                    let _ = DeleteObject(app.edit_bg_brush);
                }
                if !app.tray_icon.is_invalid() {
                    let _ = DestroyIcon(app.tray_icon);
                }
            });
            APP_STATE.with(|cell| {
                *cell.borrow_mut() = None;
            });
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn paint_app_state(
    app: &mut AppState,
    hdc: HDC,
    px_w: i32,
    px_h: i32,
    dpi: u32,
) -> crate::renderer::LayoutMetrics {
    let rs = RenderState {
        theme: app.config.theme_kind(),
        space_title: &app.space_title,
        connected: app.connected,
        hotkey_label: &app.config.hotkey,
        pinned: app.config.always_on_top,
        dock_edge: app.dock_edge,
        dock_retracted: app.dock_retracted,
        editor_height_dip: app.editor_height_dip,
        list_height_dip: app.list_height_dip,
        sending: app.sending,
        loading: app.loading,
        editing_memo: app
            .editing_memo
            .as_ref()
            .map(|(n, t)| (n.as_str(), t.as_str())),
        toast: app.toast.as_ref().map(|(s, e)| (s.as_str(), *e)),
        quick_tags: &app.config.quick_tags,
        pending_images: &app.pending_images,
        drawer_expanded: app.drawer_expanded,
        day_filter: app.day_filter,
        memos: &app.memos,
        expanded_memos: &app.expanded_memos,
        thumbs: &app.thumbs,
        confirm_delete_att: app
            .confirm_delete_att
            .as_ref()
            .map(|(m, a)| (m.as_str(), a.as_str())),
        confirm_delete_memo: app.confirm_delete_memo.as_deref(),
        scroll_y: app.scroll_y,
        hover_point: app.hover_point,
    };
    app.renderer.paint(hdc, px_w, px_h, dpi, &rs)
}

fn with_app<F: FnOnce(&mut AppState)>(f: F) {
    APP_STATE.with(|cell| {
        if let Ok(mut borrow) = cell.try_borrow_mut() {
            if let Some(ref mut app) = *borrow {
                f(app);
            }
        }
    });
}

unsafe fn add_tray_icon(hwnd: HWND, icon: HICON, hotkey: &str) {
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ICON_ID,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_APP_TRAY,
        hIcon: icon,
        ..Default::default()
    };
    let tip = format!("工作速记 · Memos ({})", hotkey);
    for (dst, src) in nid.szTip.iter_mut().zip(tip.encode_utf16()) {
        *dst = src;
    }
    let _ = Shell_NotifyIconW(NIM_ADD, &nid);
}

unsafe fn update_tray_tooltip(hwnd: HWND, icon: HICON, hotkey: &str) {
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ICON_ID,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_APP_TRAY,
        hIcon: icon,
        ..Default::default()
    };
    let tip = format!("工作速记 · Memos ({})", hotkey);
    for (dst, src) in nid.szTip.iter_mut().zip(tip.encode_utf16()) {
        *dst = src;
    }
    let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
}

unsafe fn remove_tray_icon(hwnd: HWND) {
    let nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ICON_ID,
        ..Default::default()
    };
    let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
}

unsafe fn show_tray_menu(hwnd: HWND) {
    let Ok(menu) = CreatePopupMenu() else {
        return;
    };
    let mut hotkey_label = "Alt+M".to_string();
    let mut drawer_expanded = false;
    let mut auto_hide_edge = true;
    with_app(|app| {
        hotkey_label = app.config.hotkey.clone();
        drawer_expanded = app.drawer_expanded;
        auto_hide_edge = app.config.auto_hide_edge;
    });

    let item_toggle = make_wide(&format!("显示 / 隐藏 ({})", hotkey_label));
    let item_drawer = make_wide(if drawer_expanded {
        "收起今日记录"
    } else {
        "展开今日记录"
    });
    let item_refresh = make_wide("刷新今日记录");
    let item_dock_right = make_wide("吸附到屏幕右侧边缘");
    let item_autohide = make_wide("靠边自动收起（未输入时）");
    let item_autostart = make_wide("开机自动启动");
    let item_settings = make_wide("设置（服务器 / API / 空间 / 主题）…");
    let item_config = make_wide("打开配置文件 (config.toml)");
    let item_exit = make_wide("退出工作速记");

    let autostart_flags = MF_STRING
        | if is_autostart_enabled() {
            MF_CHECKED
        } else {
            MF_UNCHECKED
        };
    let autohide_flags = MF_STRING | if auto_hide_edge { MF_CHECKED } else { MF_UNCHECKED };

    let _ = AppendMenuW(menu, MF_STRING, MENU_TOGGLE, pcwstr(&item_toggle));
    let _ = AppendMenuW(menu, MF_STRING, MENU_DRAWER, pcwstr(&item_drawer));
    let _ = AppendMenuW(menu, MF_STRING, MENU_REFRESH, pcwstr(&item_refresh));
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(menu, MF_STRING, MENU_DOCK_RIGHT, pcwstr(&item_dock_right));
    let _ = AppendMenuW(menu, autohide_flags, MENU_AUTOHIDE, pcwstr(&item_autohide));
    let _ = AppendMenuW(menu, autostart_flags, MENU_AUTOSTART, pcwstr(&item_autostart));
    let _ = AppendMenuW(menu, MF_STRING, MENU_SETTINGS, pcwstr(&item_settings));
    let _ = AppendMenuW(menu, MF_STRING, MENU_OPEN_CONFIG, pcwstr(&item_config));
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(menu, MF_STRING, MENU_EXIT, pcwstr(&item_exit));

    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(hwnd);
    let _ = TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_BOTTOMALIGN, pt.x, pt.y, 0, hwnd, None);
    let _ = DestroyMenu(menu);
}

fn open_path_with_shell(path: &Path) {
    let wide = make_wide(&path.to_string_lossy());
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            pcwstr(&wide),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOW,
        );
    }
}

/// Loads the embedded multi-resolution notebook icon (resource ID 1) with fallback.
unsafe fn load_embedded_icon(hinstance: HINSTANCE, w: i32, h: i32) -> HICON {
    if let Ok(handle) = LoadImageW(
        hinstance,
        PCWSTR(1usize as *const u16),
        IMAGE_ICON,
        w.max(16),
        h.max(16),
        LR_DEFAULTCOLOR,
    ) {
        let icon = HICON(handle.0);
        if !icon.is_invalid() {
            return icon;
        }
    }
    create_app_icon()
}

/// Fallback 32x32 blue rounded-square memo icon in memory
unsafe fn create_app_icon() -> HICON {
    const S: usize = 32;
    let mut pixels = vec![0u8; S * S * 4]; // BGRA
    for y in 0..S {
        for x in 0..S {
            let idx = (y * S + x) * 4;
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            // Rounded square [2..30, 2..30] with radius 7
            let dx = (fx - 16.0).abs() - 7.0;
            let dy = (fy - 16.0).abs() - 7.0;
            let dist = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - 7.0;
            if dist <= 0.5 {
                let alpha = ((0.5 - dist).clamp(0.0, 1.0) * 255.0) as u8;
                // White note lines inside the blue badge
                let is_line = (y >= 9 && y <= 11 && x >= 8 && x <= 23)
                    || (y >= 15 && y <= 17 && x >= 8 && x <= 23)
                    || (y >= 21 && y <= 23 && x >= 8 && x <= 18);
                if is_line {
                    pixels[idx] = 255;     // B
                    pixels[idx + 1] = 255; // G
                    pixels[idx + 2] = 255; // R
                    pixels[idx + 3] = alpha;
                } else {
                    // Crisp royal blue (#2563EB)
                    pixels[idx] = 0xEB;     // B
                    pixels[idx + 1] = 0x63; // G
                    pixels[idx + 2] = 0x25; // R
                    pixels[idx + 3] = alpha;
                }
            }
        }
    }

    let color_bmp = CreateBitmap(S as i32, S as i32, 1, 32, Some(pixels.as_ptr() as *const _));
    let mask_bytes = vec![0u8; S * S / 8];
    let mask_bmp = CreateBitmap(S as i32, S as i32, 1, 1, Some(mask_bytes.as_ptr() as *const _));
    let info = ICONINFO {
        fIcon: true.into(),
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask_bmp,
        hbmColor: color_bmp,
    };
    let icon = CreateIconIndirect(&info).unwrap_or_default();
    let _ = DeleteObject(color_bmp);
    let _ = DeleteObject(mask_bmp);
    icon
}
