use crate::clipboard::PendingImage;
use crate::config::ThemeKind;
use crate::memos::MemoItem;
use crate::timeutil::{today_local, yesterday_local};
use std::collections::{HashMap, HashSet};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F,
    D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1DCRenderTarget, ID2D1Factory, ID2D1SolidColorBrush,
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, SelectObject,
    HBITMAP, HDC, HGDIOBJ, SRCCOPY,
};

pub const MIN_WINDOW_WIDTH_DIP: f32 = 360.0;
pub const MAX_WINDOW_WIDTH_DIP: f32 = 960.0;
pub const MIN_EDITOR_HEIGHT_DIP: f32 = 72.0;
pub const MAX_EDITOR_HEIGHT_DIP: f32 = 520.0;
pub const HEADER_HEIGHT_DIP: f32 = 42.0;
pub const DRAWER_BAR_HEIGHT_DIP: f32 = 42.0;
pub const DEFAULT_LIST_HEIGHT_DIP: f32 = 316.0;
pub const MIN_LIST_HEIGHT_DIP: f32 = 160.0;
pub const DOCK_STRIP_THICKNESS_DIP: f32 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockEdge {
    None,
    Left,
    Right,
    Top,
}

impl DockEdge {
    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "left" => Self::Left,
            "right" => Self::Right,
            "top" => Self::Top,
            _ => Self::None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Left => "left",
            Self::Right => "right",
            Self::Top => "top",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DayFilter {
    Today,
    Yesterday,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HitAction {
    TitleBarDrag,
    OpenSettings,
    CycleTheme,
    ToggleDock,
    TogglePin,
    Refresh,
    HideToTray,
    PickImage,
    InsertTag(String),
    SendMemo,
    CancelEdit,
    RemovePendingImage(u64),
    ToggleDrawer,
    SelectDay(DayFilter),
    ToggleExpandMemo(String),
    EditMemo(String),
    CopyMemo(String),
    DeleteMemo(String),
    OpenAttachment {
        memo_name: String,
        att_name: String,
    },
    DeleteAttachment {
        memo_name: String,
        att_name: String,
    },
}

#[derive(Debug, Clone)]
pub struct HitRegion {
    pub rect: D2D_RECT_F,
    pub action: HitAction,
    pub pointer_cursor: bool,
}

pub struct CachedThumb {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

pub struct RenderState<'a> {
    pub theme: ThemeKind,
    pub space_title: &'a str,
    pub connected: bool,
    pub hotkey_label: &'a str,
    pub pinned: bool,
    pub dock_edge: DockEdge,
    pub dock_retracted: bool,
    pub editor_height_dip: f32,
    pub list_height_dip: f32,
    pub sending: bool,
    pub loading: bool,
    pub editing_memo: Option<(&'a str, &'a str)>,
    pub toast: Option<(&'a str, bool)>, // (message, is_error)
    pub quick_tags: &'a [String],
    pub pending_images: &'a [PendingImage],
    pub drawer_expanded: bool,
    pub day_filter: DayFilter,
    pub memos: &'a [MemoItem],
    pub expanded_memos: &'a HashSet<String>,
    pub thumbs: &'a HashMap<String, CachedThumb>,
    pub confirm_delete_att: Option<(&'a str, &'a str)>, // (memo_name, att_name)
    pub confirm_delete_memo: Option<&'a str>,
    pub scroll_y: f32,
    pub hover_point: Option<(f32, f32)>,
}

pub struct LayoutMetrics {
    pub timeline_viewport_rect: D2D_RECT_F,
    pub max_scroll_y: f32,
    pub hits: Vec<HitRegion>,
    pub dblclick_hits: Vec<(D2D_RECT_F, String)>,
}

#[derive(Clone, Copy)]
pub struct ThemePalette {
    pub window_bg: D2D1_COLOR_F,
    pub window_border: D2D1_COLOR_F,
    pub header_bg: D2D1_COLOR_F,
    pub card_bg: D2D1_COLOR_F,
    pub card_border: D2D1_COLOR_F,
    pub divider: D2D1_COLOR_F,
    pub text_primary: D2D1_COLOR_F,
    pub text_secondary: D2D1_COLOR_F,
    pub text_muted: D2D1_COLOR_F,
    pub accent: D2D1_COLOR_F,
    pub accent_hover: D2D1_COLOR_F,
    pub accent_soft: D2D1_COLOR_F,
    pub chip_bg: D2D1_COLOR_F,
    pub chip_hover: D2D1_COLOR_F,
    pub chip_text: D2D1_COLOR_F,
    pub danger: D2D1_COLOR_F,
    pub danger_soft: D2D1_COLOR_F,
    pub success: D2D1_COLOR_F,
    pub pin_active_bg: D2D1_COLOR_F,
    pub pin_active_fg: D2D1_COLOR_F,
    pub edit_bg_rgb: u32,
    pub edit_fg_rgb: u32,
}

impl ThemePalette {
    pub fn get(theme: ThemeKind) -> Self {
        match theme {
            ThemeKind::Light => Self {
                window_bg: rgba(0xF6, 0xF8, 0xFB, 1.0),
                window_border: rgba(0xD8, 0xE0, 0xEA, 1.0),
                header_bg: rgba(0xFF, 0xFF, 0xFF, 1.0),
                card_bg: rgba(0xFF, 0xFF, 0xFF, 1.0),
                card_border: rgba(0xDD, 0xE4, 0xEE, 1.0),
                divider: rgba(0xE6, 0xEC, 0xF3, 1.0),
                text_primary: rgba(0x0F, 0x17, 0x2A, 1.0),
                text_secondary: rgba(0x33, 0x41, 0x55, 1.0),
                text_muted: rgba(0x64, 0x74, 0x8B, 1.0),
                accent: rgba(0x25, 0x63, 0xEB, 1.0),
                accent_hover: rgba(0x1D, 0x4E, 0xD8, 1.0),
                accent_soft: rgba(0xEF, 0xF6, 0xFF, 1.0),
                chip_bg: rgba(0xF1, 0xF5, 0xF9, 1.0),
                chip_hover: rgba(0xE2, 0xE8, 0xF0, 1.0),
                chip_text: rgba(0x33, 0x41, 0x55, 1.0),
                danger: rgba(0xDC, 0x26, 0x26, 1.0),
                danger_soft: rgba(0xFE, 0xE2, 0xE2, 1.0),
                success: rgba(0x10, 0xB9, 0x81, 1.0),
                pin_active_bg: rgba(0xDB, 0xEA, 0xFE, 1.0),
                pin_active_fg: rgba(0x1D, 0x4E, 0xD8, 1.0),
                edit_bg_rgb: rgb_win32(0xFF, 0xFF, 0xFF),
                edit_fg_rgb: rgb_win32(0x0F, 0x17, 0x2A),
            },
            ThemeKind::Warm => Self {
                window_bg: rgba(0xFA, 0xF8, 0xF3, 1.0),
                window_border: rgba(0xE4, 0xDC, 0xCE, 1.0),
                header_bg: rgba(0xF4, 0xF0, 0xE7, 1.0),
                card_bg: rgba(0xFF, 0xFE, 0xFB, 1.0),
                card_border: rgba(0xE6, 0xDF, 0xD2, 1.0),
                divider: rgba(0xEB, 0xE4, 0xD8, 1.0),
                text_primary: rgba(0x29, 0x25, 0x24, 1.0),
                text_secondary: rgba(0x57, 0x53, 0x4E, 1.0),
                text_muted: rgba(0x8A, 0x81, 0x78, 1.0),
                accent: rgba(0xC2, 0x41, 0x0C, 1.0),
                accent_hover: rgba(0x9A, 0x34, 0x12, 1.0),
                accent_soft: rgba(0xFF, 0xED, 0xE2, 1.0),
                chip_bg: rgba(0xF3, 0xEE, 0xE5, 1.0),
                chip_hover: rgba(0xE9, 0xE2, 0xD5, 1.0),
                chip_text: rgba(0x57, 0x53, 0x4E, 1.0),
                danger: rgba(0xDC, 0x26, 0x26, 1.0),
                danger_soft: rgba(0xFE, 0xE2, 0xE2, 1.0),
                success: rgba(0x15, 0x80, 0x3D, 1.0),
                pin_active_bg: rgba(0xFF, 0xE6, 0xD5, 1.0),
                pin_active_fg: rgba(0xC2, 0x41, 0x0C, 1.0),
                edit_bg_rgb: rgb_win32(0xFF, 0xFE, 0xFB),
                edit_fg_rgb: rgb_win32(0x29, 0x25, 0x24),
            },
            ThemeKind::Dark => Self {
                window_bg: rgba(0x18, 0x1A, 0x1F, 1.0),
                window_border: rgba(0x31, 0x37, 0x44, 1.0),
                header_bg: rgba(0x1E, 0x21, 0x28, 1.0),
                card_bg: rgba(0x22, 0x26, 0x2F, 1.0),
                card_border: rgba(0x32, 0x38, 0x46, 1.0),
                divider: rgba(0x2A, 0x2F, 0x3A, 1.0),
                text_primary: rgba(0xEC, 0xF0, 0xF5, 1.0),
                text_secondary: rgba(0xB3, 0xBC, 0xCC, 1.0),
                text_muted: rgba(0x7E, 0x87, 0x98, 1.0),
                accent: rgba(0x3B, 0x82, 0xF6, 1.0),
                accent_hover: rgba(0x60, 0xA5, 0xFA, 1.0),
                accent_soft: rgba(0x1E, 0x3A, 0x5F, 0.75),
                chip_bg: rgba(0x2B, 0x31, 0x3D, 1.0),
                chip_hover: rgba(0x37, 0x3F, 0x4F, 1.0),
                chip_text: rgba(0xD0, 0xD7, 0xE2, 1.0),
                danger: rgba(0xEF, 0x44, 0x44, 1.0),
                danger_soft: rgba(0x7F, 0x1D, 0x1D, 0.85),
                success: rgba(0x10, 0xB9, 0x81, 1.0),
                pin_active_bg: rgba(0x45, 0x34, 0x18, 1.0),
                pin_active_fg: rgba(0xFB, 0xBF, 0x24, 1.0),
                edit_bg_rgb: rgb_win32(0x22, 0x26, 0x2F),
                edit_fg_rgb: rgb_win32(0xEC, 0xF0, 0xF5),
            },
            ThemeKind::Nord => Self {
                window_bg: rgba(0x1D, 0x24, 0x30, 1.0),
                window_border: rgba(0x35, 0x42, 0x56, 1.0),
                header_bg: rgba(0x22, 0x2B, 0x3A, 1.0),
                card_bg: rgba(0x26, 0x30, 0x41, 1.0),
                card_border: rgba(0x38, 0x46, 0x5C, 1.0),
                divider: rgba(0x30, 0x3C, 0x4F, 1.0),
                text_primary: rgba(0xEC, 0xEF, 0xF4, 1.0),
                text_secondary: rgba(0xC2, 0xCD, 0xDE, 1.0),
                text_muted: rgba(0x88, 0x99, 0xB2, 1.0),
                accent: rgba(0x38, 0xBD, 0xF8, 1.0),
                accent_hover: rgba(0x7D, 0xD3, 0xFC, 1.0),
                accent_soft: rgba(0x16, 0x4E, 0x63, 0.72),
                chip_bg: rgba(0x2E, 0x3A, 0x4E, 1.0),
                chip_hover: rgba(0x3B, 0x4A, 0x63, 1.0),
                chip_text: rgba(0xD8, 0xDE, 0xE9, 1.0),
                danger: rgba(0xF8, 0x71, 0x71, 1.0),
                danger_soft: rgba(0x7F, 0x1D, 0x1D, 0.85),
                success: rgba(0x34, 0xD3, 0x99, 1.0),
                pin_active_bg: rgba(0x1E, 0x42, 0x5B, 1.0),
                pin_active_fg: rgba(0x7D, 0xD3, 0xFC, 1.0),
                edit_bg_rgb: rgb_win32(0x26, 0x30, 0x41),
                edit_fg_rgb: rgb_win32(0xEC, 0xEF, 0xF4),
            },
        }
    }
}

fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

fn rgb_win32(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

pub fn rect_contains(r: &D2D_RECT_F, x: f32, y: f32) -> bool {
    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}

pub struct Renderer {
    _d2d_factory: ID2D1Factory,
    dwrite: IDWriteFactory,
    target: ID2D1DCRenderTarget,
    fmt_title: IDWriteTextFormat,
    fmt_body: IDWriteTextFormat,
    fmt_small_bold: IDWriteTextFormat,
    fmt_tiny: IDWriteTextFormat,
    fmt_center_small: IDWriteTextFormat,
    fmt_center_tiny: IDWriteTextFormat,
    fmt_right_small: IDWriteTextFormat,
    // Offscreen double-buffer GDI objects (released when hidden to minimize memory!)
    mem_dc: HDC,
    mem_bmp: HBITMAP,
    old_bmp: HGDIOBJ,
    buf_w: i32,
    buf_h: i32,
}

impl Renderer {
    pub fn new() -> Result<Self, String> {
        unsafe {
            let d2d_factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                    .map_err(|e| format!("创建 Direct2D Factory 失败: {}", e))?;

            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                .map_err(|e| format!("创建 DirectWrite Factory 失败: {}", e))?;

            let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };

            let target = d2d_factory
                .CreateDCRenderTarget(&rt_props)
                .map_err(|e| format!("创建 DCRenderTarget 失败: {}", e))?;

            let fmt_title = make_fmt(&dwrite, 13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, false, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let fmt_body = make_fmt(&dwrite, 12.5, DWRITE_FONT_WEIGHT_NORMAL, true, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let fmt_small_bold = make_fmt(&dwrite, 11.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, false, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let fmt_tiny = make_fmt(&dwrite, 10.5, DWRITE_FONT_WEIGHT_NORMAL, false, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let fmt_center_small = make_fmt(&dwrite, 11.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, false, DWRITE_TEXT_ALIGNMENT_CENTER)?;
            let fmt_center_tiny = make_fmt(&dwrite, 10.0, DWRITE_FONT_WEIGHT_BOLD, false, DWRITE_TEXT_ALIGNMENT_CENTER)?;
            let fmt_right_small = make_fmt(&dwrite, 11.0, DWRITE_FONT_WEIGHT_NORMAL, false, DWRITE_TEXT_ALIGNMENT_TRAILING)?;

            Ok(Self {
                _d2d_factory: d2d_factory,
                dwrite,
                target,
                fmt_title,
                fmt_body,
                fmt_small_bold,
                fmt_tiny,
                fmt_center_small,
                fmt_center_tiny,
                fmt_right_small,
                mem_dc: HDC::default(),
                mem_bmp: HBITMAP::default(),
                old_bmp: HGDIOBJ::default(),
                buf_w: 0,
                buf_h: 0,
            })
        }
    }

    pub fn release_backbuffer(&mut self) {
        unsafe {
            if !self.mem_dc.is_invalid() {
                if !self.old_bmp.is_invalid() {
                    SelectObject(self.mem_dc, self.old_bmp);
                    self.old_bmp = HGDIOBJ::default();
                }
                if !self.mem_bmp.is_invalid() {
                    let _ = DeleteObject(self.mem_bmp);
                    self.mem_bmp = HBITMAP::default();
                }
                let _ = DeleteDC(self.mem_dc);
                self.mem_dc = HDC::default();
            }
            self.buf_w = 0;
            self.buf_h = 0;
        }
    }

    fn ensure_backbuffer(&mut self, hdc: HDC, w: i32, h: i32) {
        if w <= 0 || h <= 0 {
            return;
        }
        if !self.mem_dc.is_invalid() && self.buf_w == w && self.buf_h == h {
            return;
        }
        self.release_backbuffer();
        unsafe {
            let mem_dc = CreateCompatibleDC(hdc);
            let bmp = CreateCompatibleBitmap(hdc, w, h);
            let old = SelectObject(mem_dc, bmp);
            self.mem_dc = mem_dc;
            self.mem_bmp = bmp;
            self.old_bmp = old;
            self.buf_w = w;
            self.buf_h = h;
        }
    }

    /// Computes non-editor fixed height overhead in DIPs (header + toast + composer chrome + thumbs + drawer bar).
    pub fn compute_base_overhead_dip(state: &RenderState<'_>) -> f32 {
        let toast_h = if state.toast.is_some() { 26.0 } else { 0.0 };
        let thumbs_h = if state.pending_images.is_empty() { 0.0 } else { 54.0 };
        // composer: top pad 12 + hint 24 + edit_h + bottom gap 6 + thumbs_h + toolbar 38 + bottom pad 12
        let composer_chrome = 12.0 + 24.0 + 6.0 + thumbs_h + 38.0 + 12.0;
        HEADER_HEIGHT_DIP + toast_h + composer_chrome + DRAWER_BAR_HEIGHT_DIP + 2.0
    }

    /// Computes exact target window height in DIPs.
    pub fn compute_desired_height_dip(state: &RenderState<'_>) -> f32 {
        let base_h = Self::compute_base_overhead_dip(state) + state.editor_height_dip;
        if state.drawer_expanded {
            base_h + state.list_height_dip
        } else {
            base_h
        }
    }

    /// Computes edit box rect in DIPs without painting.
    pub fn compute_edit_rect_dip(state: &RenderState<'_>, width_dip: f32) -> D2D_RECT_F {
        let toast_h = if state.toast.is_some() { 26.0 } else { 0.0 };
        let top = HEADER_HEIGHT_DIP + toast_h + 12.0 + 24.0;
        D2D_RECT_F {
            left: 12.0 + 10.0,
            top,
            right: (width_dip - 12.0 - 10.0).max(120.0),
            bottom: top + state.editor_height_dip,
        }
    }

    pub fn paint(
        &mut self,
        hdc: HDC,
        px_w: i32,
        px_h: i32,
        dpi: u32,
        state: &RenderState<'_>,
    ) -> LayoutMetrics {
        let scale = dpi as f32 / 96.0;
        let width_dip = px_w as f32 / scale;
        let height_dip = px_h as f32 / scale;
        let palette = ThemePalette::get(state.theme);

        let mut hits: Vec<HitRegion> = Vec::with_capacity(48);
        let mut dblclick_hits: Vec<(D2D_RECT_F, String)> = Vec::with_capacity(16);

        self.ensure_backbuffer(hdc, px_w, px_h);
        if self.mem_dc.is_invalid() {
            return LayoutMetrics {
                timeline_viewport_rect: D2D_RECT_F::default(),
                max_scroll_y: 0.0,
                hits,
                dblclick_hits,
            };
        }

        let mut timeline_viewport_rect = D2D_RECT_F::default();
        let mut max_scroll_y = 0.0f32;

        unsafe {
            let bind_rect = RECT {
                left: 0,
                top: 0,
                right: px_w,
                bottom: px_h,
            };
            self.target.SetDpi(dpi as f32, dpi as f32);
            if self.target.BindDC(self.mem_dc, &bind_rect).is_err() {
                return LayoutMetrics {
                    timeline_viewport_rect,
                    max_scroll_y,
                    hits,
                    dblclick_hits,
                };
            }

            self.target.BeginDraw();
            self.target.Clear(Some(&palette.window_bg));

            let brush = |color: D2D1_COLOR_F| -> Option<ID2D1SolidColorBrush> {
                self.target.CreateSolidColorBrush(&color, None).ok()
            };

            // If retracted to a screen edge, paint a sleek accent-colored edge handle strip!
            if state.dock_retracted {
                let b_acc = brush(palette.accent);
                let b_w = brush(rgba(255, 255, 255, 0.85));
                let full_rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: 0.5,
                        top: 0.5,
                        right: (width_dip - 0.5).max(2.0),
                        bottom: (height_dip - 0.5).max(2.0),
                    },
                    radiusX: 3.5,
                    radiusY: 3.5,
                };
                if let Some(ref b) = b_acc {
                    self.target.FillRoundedRectangle(&full_rr, b);
                }
                if let Some(ref b) = b_w {
                    let cx = width_dip * 0.5;
                    let cy = height_dip * 0.5;
                    match state.dock_edge {
                        DockEdge::Top => {
                            for dx in [-10.0f32, 0.0, 10.0] {
                                self.target.FillEllipse(
                                    &D2D1_ELLIPSE {
                                        point: D2D_POINT_2F { x: cx + dx, y: cy },
                                        radiusX: 1.5,
                                        radiusY: 1.5,
                                    },
                                    b,
                                );
                            }
                        }
                        _ => {
                            for dy in [-12.0f32, 0.0, 12.0] {
                                self.target.FillEllipse(
                                    &D2D1_ELLIPSE {
                                        point: D2D_POINT_2F { x: cx, y: cy + dy },
                                        radiusX: 1.5,
                                        radiusY: 1.5,
                                    },
                                    b,
                                );
                            }
                        }
                    }
                }
                let _ = self.target.EndDraw(None, None);
                let _ = BitBlt(hdc, 0, 0, px_w, px_h, self.mem_dc, 0, 0, SRCCOPY);
                return LayoutMetrics {
                    timeline_viewport_rect,
                    max_scroll_y,
                    hits,
                    dblclick_hits,
                };
            }

            let b_header = brush(palette.header_bg);
            let b_card = brush(palette.card_bg);
            let b_border = brush(palette.card_border);
            let b_divider = brush(palette.divider);
            let b_text = brush(palette.text_primary);
            let b_text_sec = brush(palette.text_secondary);
            let b_muted = brush(palette.text_muted);
            let b_accent = brush(palette.accent);
            let b_accent_hover = brush(palette.accent_hover);
            let b_accent_soft = brush(palette.accent_soft);
            let b_chip = brush(palette.chip_bg);
            let b_chip_hover = brush(palette.chip_hover);
            let b_chip_text = brush(palette.chip_text);
            let b_danger = brush(palette.danger);
            let b_danger_soft = brush(palette.danger_soft);
            let b_success = brush(palette.success);
            let b_pin_bg = brush(palette.pin_active_bg);
            let b_pin_fg = brush(palette.pin_active_fg);
            let b_white = brush(rgba(255, 255, 255, 1.0));
            let b_win_border = brush(palette.window_border);

            let is_hovered = |r: &D2D_RECT_F| -> bool {
                state
                    .hover_point
                    .map(|(hx, hy)| rect_contains(r, hx, hy))
                    .unwrap_or(false)
            };

            // 1. Header Bar
            let header_rect = D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: width_dip,
                bottom: HEADER_HEIGHT_DIP,
            };
            if let Some(ref b) = b_header {
                self.target.FillRectangle(&header_rect, b);
            }
            if let Some(ref b) = b_divider {
                self.target.DrawLine(
                    D2D_POINT_2F { x: 0.0, y: HEADER_HEIGHT_DIP },
                    D2D_POINT_2F { x: width_dip, y: HEADER_HEIGHT_DIP },
                    b,
                    1.0,
                    None,
                );
            }

            // Connection dot
            let dot_brush = if state.connected { &b_success } else { &b_muted };
            if let Some(ref b) = dot_brush {
                self.target.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: 18.0, y: 21.0 },
                        radiusX: 4.0,
                        radiusY: 4.0,
                    },
                    b,
                );
            }

            // Title "工作速记"
            if let Some(ref b) = b_text {
                draw_text(
                    &self.target,
                    "工作速记",
                    &self.fmt_title,
                    D2D_RECT_F { left: 28.0, top: 0.0, right: 92.0, bottom: HEADER_HEIGHT_DIP },
                    b,
                );
            }

            // Space badge pill
            let space_label = format!("空间 · {}", state.space_title);
            let badge_w = (measure_single_line(&self.dwrite, &self.fmt_tiny, &space_label) + 16.0).min(130.0);
            let badge_rect = D2D_RECT_F {
                left: 90.0,
                top: 10.0,
                right: 90.0 + badge_w,
                bottom: 32.0,
            };
            if let Some(ref b) = b_accent_soft {
                self.target.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: badge_rect, radiusX: 6.0, radiusY: 6.0 },
                    b,
                );
            }
            if let Some(ref b) = b_accent {
                draw_text(
                    &self.target,
                    &space_label,
                    &self.fmt_tiny,
                    D2D_RECT_F {
                        left: badge_rect.left + 8.0,
                        top: badge_rect.top,
                        right: badge_rect.right - 6.0,
                        bottom: badge_rect.bottom,
                    },
                    b,
                );
            }

            // Right header buttons: [Settings] [Theme] [Dock] [Pin] [Refresh] [Hide]
            let btn_size = 24.0;
            let btn_y = (HEADER_HEIGHT_DIP - btn_size) / 2.0;
            let mut rx = width_dip - 10.0;

            let hide_rect = D2D_RECT_F { left: rx - btn_size, top: btn_y, right: rx, bottom: btn_y + btn_size };
            rx -= btn_size + 3.0;
            let refresh_rect = D2D_RECT_F { left: rx - btn_size, top: btn_y, right: rx, bottom: btn_y + btn_size };
            rx -= btn_size + 3.0;
            let pin_rect = D2D_RECT_F { left: rx - btn_size, top: btn_y, right: rx, bottom: btn_y + btn_size };
            rx -= btn_size + 3.0;
            let dock_rect = D2D_RECT_F { left: rx - btn_size, top: btn_y, right: rx, bottom: btn_y + btn_size };
            rx -= btn_size + 3.0;
            let theme_rect = D2D_RECT_F { left: rx - btn_size, top: btn_y, right: rx, bottom: btn_y + btn_size };
            rx -= btn_size + 3.0;
            let settings_rect = D2D_RECT_F { left: rx - btn_size, top: btn_y, right: rx, bottom: btn_y + btn_size };
            rx -= btn_size + 6.0;

            // Hotkey subtle badge
            if rx > badge_rect.right + 38.0 {
                if let Some(ref b) = b_muted {
                    draw_text(
                        &self.target,
                        state.hotkey_label,
                        &self.fmt_right_small,
                        D2D_RECT_F { left: badge_rect.right + 4.0, top: 0.0, right: rx, bottom: HEADER_HEIGHT_DIP },
                        b,
                    );
                }
            }

            // Drag area covers left part of header
            hits.push(HitRegion {
                rect: D2D_RECT_F { left: 0.0, top: 0.0, right: settings_rect.left - 2.0, bottom: HEADER_HEIGHT_DIP },
                action: HitAction::TitleBarDrag,
                pointer_cursor: false,
            });

            // Draw header icon buttons
            draw_icon_button(
                &self.target,
                &self.fmt_center_small,
                settings_rect,
                "⚙",
                is_hovered(&settings_rect),
                false,
                &b_chip_hover,
                &b_pin_bg,
                &b_text_sec,
                &b_pin_fg,
            );
            hits.push(HitRegion { rect: settings_rect, action: HitAction::OpenSettings, pointer_cursor: true });

            draw_icon_button(
                &self.target,
                &self.fmt_center_small,
                theme_rect,
                "◐",
                is_hovered(&theme_rect),
                false,
                &b_chip_hover,
                &b_pin_bg,
                &b_text_sec,
                &b_pin_fg,
            );
            hits.push(HitRegion { rect: theme_rect, action: HitAction::CycleTheme, pointer_cursor: true });

            draw_icon_button(
                &self.target,
                &self.fmt_center_small,
                dock_rect,
                "靠",
                is_hovered(&dock_rect),
                state.dock_edge != DockEdge::None,
                &b_chip_hover,
                &b_pin_bg,
                &b_text_sec,
                &b_pin_fg,
            );
            hits.push(HitRegion { rect: dock_rect, action: HitAction::ToggleDock, pointer_cursor: true });

            draw_icon_button(
                &self.target,
                &self.fmt_center_small,
                pin_rect,
                "顶",
                is_hovered(&pin_rect),
                state.pinned,
                &b_chip_hover,
                &b_pin_bg,
                &b_text_sec,
                &b_pin_fg,
            );
            hits.push(HitRegion { rect: pin_rect, action: HitAction::TogglePin, pointer_cursor: true });

            draw_icon_button(
                &self.target,
                &self.fmt_center_small,
                refresh_rect,
                if state.loading { "…" } else { "↻" },
                is_hovered(&refresh_rect),
                false,
                &b_chip_hover,
                &b_pin_bg,
                &b_text_sec,
                &b_pin_fg,
            );
            hits.push(HitRegion { rect: refresh_rect, action: HitAction::Refresh, pointer_cursor: true });

            draw_icon_button(
                &self.target,
                &self.fmt_center_small,
                hide_rect,
                "—",
                is_hovered(&hide_rect),
                false,
                &b_chip_hover,
                &b_pin_bg,
                &b_text_sec,
                &b_pin_fg,
            );
            hits.push(HitRegion { rect: hide_rect, action: HitAction::HideToTray, pointer_cursor: true });

            let mut cur_y = HEADER_HEIGHT_DIP;

            // 2. Optional Toast Banner
            if let Some((msg, is_err)) = state.toast {
                let toast_rect = D2D_RECT_F {
                    left: 0.0,
                    top: cur_y,
                    right: width_dip,
                    bottom: cur_y + 26.0,
                };
                let bg = if is_err { &b_danger } else { &b_success };
                if let Some(ref b) = bg {
                    self.target.FillRectangle(&toast_rect, b);
                }
                if let Some(ref b) = b_white {
                    draw_text(
                        &self.target,
                        msg,
                        &self.fmt_tiny,
                        D2D_RECT_F {
                            left: 14.0,
                            top: toast_rect.top,
                            right: width_dip - 14.0,
                            bottom: toast_rect.bottom,
                        },
                        b,
                    );
                }
                cur_y += 26.0;
            }

            // 3. Composer Card
            let thumbs_h = if state.pending_images.is_empty() { 0.0 } else { 54.0 };
            let edit_area_h = 24.0 + state.editor_height_dip + 6.0;
            let composer_rect = D2D_RECT_F {
                left: 12.0,
                top: cur_y + 12.0,
                right: width_dip - 12.0,
                bottom: cur_y + 12.0 + edit_area_h + thumbs_h + 38.0,
            };
            let composer_rr = D2D1_ROUNDED_RECT {
                rect: composer_rect,
                radiusX: 10.0,
                radiusY: 10.0,
            };
            if let Some(ref b) = b_card {
                self.target.FillRoundedRectangle(&composer_rr, b);
            }
            let composer_border_brush = if state.editing_memo.is_some() {
                &b_accent
            } else {
                &b_border
            };
            if let Some(ref b) = composer_border_brush {
                self.target.DrawRoundedRectangle(
                    &composer_rr,
                    b,
                    if state.editing_memo.is_some() { 1.5 } else { 1.0 },
                    None,
                );
            }
            if let Some((_, time_hhmm)) = state.editing_memo {
                let edit_banner = format!("✎ 正在编辑 {} 的记录（Ctrl+Enter 保存 / Esc 取消）", time_hhmm);
                let cancel_rect = D2D_RECT_F {
                    left: composer_rect.right - 56.0,
                    top: composer_rect.top + 3.0,
                    right: composer_rect.right - 8.0,
                    bottom: composer_rect.top + 21.0,
                };
                if let Some(ref b) = b_accent {
                    draw_text(
                        &self.target,
                        &edit_banner,
                        &self.fmt_tiny,
                        D2D_RECT_F {
                            left: composer_rect.left + 10.0,
                            top: composer_rect.top + 3.0,
                            right: cancel_rect.left - 4.0,
                            bottom: composer_rect.top + 21.0,
                        },
                        b,
                    );
                }
                draw_text_action(
                    &self.target,
                    &self.fmt_center_tiny,
                    cancel_rect,
                    "取消编辑",
                    is_hovered(&cancel_rect),
                    &b_danger_soft,
                    &b_danger,
                );
                hits.push(HitRegion {
                    rect: cancel_rect,
                    action: HitAction::CancelEdit,
                    pointer_cursor: true,
                });
            } else if let Some(ref b) = b_muted {
                draw_text(
                    &self.target,
                    "粘贴文字或截图 (Ctrl+V) · 双击下方记录可编辑 · 边缘可拉宽拉长",
                    &self.fmt_tiny,
                    D2D_RECT_F {
                        left: composer_rect.left + 10.0,
                        top: composer_rect.top + 4.0,
                        right: composer_rect.right - 10.0,
                        bottom: composer_rect.top + 22.0,
                    },
                    b,
                );
            }

            // Pending images strip (above composer toolbar)
            if !state.pending_images.is_empty() {
                let strip_top = composer_rect.top + edit_area_h;
                let mut tx = composer_rect.left + 10.0;
                for img in state.pending_images {
                    if tx + 64.0 > composer_rect.right - 8.0 {
                        break;
                    }
                    let img_rect = D2D_RECT_F {
                        left: tx,
                        top: strip_top + 4.0,
                        right: tx + 64.0,
                        bottom: strip_top + 48.0,
                    };
                    draw_bgra_thumb(&self.target, img.thumb_w, img.thumb_h, &img.thumb_bgra, img_rect, &b_border);

                    let del_rect = D2D_RECT_F {
                        left: img_rect.right - 16.0,
                        top: img_rect.top + 2.0,
                        right: img_rect.right - 2.0,
                        bottom: img_rect.top + 16.0,
                    };
                    if let Some(ref b) = b_danger {
                        self.target.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT { rect: del_rect, radiusX: 7.0, radiusY: 7.0 },
                            b,
                        );
                    }
                    if let Some(ref b) = b_white {
                        draw_text(&self.target, "×", &self.fmt_center_tiny, del_rect, b);
                    }
                    hits.push(HitRegion {
                        rect: del_rect,
                        action: HitAction::RemovePendingImage(img.id),
                        pointer_cursor: true,
                    });
                    tx += 72.0;
                }
            }

            // Composer Bottom Toolbar
            let tb_top = composer_rect.bottom - 34.0;
            let tb_bottom = composer_rect.bottom - 8.0;
            let mut lx = composer_rect.left + 10.0;

            // "+ 图片" button
            let pick_w = 54.0;
            let pick_rect = D2D_RECT_F { left: lx, top: tb_top, right: lx + pick_w, bottom: tb_bottom };
            draw_pill_button(
                &self.target,
                &self.fmt_center_small,
                pick_rect,
                "+ 图片",
                is_hovered(&pick_rect),
                &b_chip,
                &b_chip_hover,
                &b_chip_text,
            );
            hits.push(HitRegion { rect: pick_rect, action: HitAction::PickImage, pointer_cursor: true });
            lx += pick_w + 6.0;

            // Quick tag pills
            for tag in state.quick_tags.iter().take(3) {
                let tw = (measure_single_line(&self.dwrite, &self.fmt_tiny, tag) + 14.0).clamp(42.0, 92.0);
                if lx + tw > composer_rect.right - 102.0 {
                    break;
                }
                let tr = D2D_RECT_F { left: lx, top: tb_top, right: lx + tw, bottom: tb_bottom };
                draw_pill_button(
                    &self.target,
                    &self.fmt_center_tiny,
                    tr,
                    tag,
                    is_hovered(&tr),
                    &b_chip,
                    &b_chip_hover,
                    &b_chip_text,
                );
                hits.push(HitRegion {
                    rect: tr,
                    action: HitAction::InsertTag(tag.clone()),
                    pointer_cursor: true,
                });
                lx += tw + 6.0;
            }

            // Primary Send / Save Edit button
            let is_editing = state.editing_memo.is_some();
            let send_w = if is_editing { 96.0 } else { 88.0 };
            let send_rect = D2D_RECT_F {
                left: composer_rect.right - 10.0 - send_w,
                top: tb_top,
                right: composer_rect.right - 10.0,
                bottom: tb_bottom,
            };
            let send_bg = if is_hovered(&send_rect) && !state.sending {
                &b_accent_hover
            } else {
                &b_accent
            };
            if let Some(ref b) = send_bg {
                self.target.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: send_rect, radiusX: 7.0, radiusY: 7.0 },
                    b,
                );
            }
            if let Some(ref b) = b_white {
                let btn_lbl = if state.sending {
                    if is_editing { "保存中…" } else { "发送中…" }
                } else if is_editing {
                    "保存修改 ↵"
                } else {
                    "发送 ↵"
                };
                draw_text(&self.target, btn_lbl, &self.fmt_center_small, send_rect, b);
            }
            if !state.sending {
                hits.push(HitRegion { rect: send_rect, action: HitAction::SendMemo, pointer_cursor: true });
            }

            cur_y = composer_rect.bottom + 12.0;

            // 4. Collapsible "今日记录" Drawer Bar (Hidden by default!)
            let today = today_local();
            let yesterday = yesterday_local();
            let today_count = state.memos.iter().filter(|m| m.local_date == today).count();
            let yesterday_count = state.memos.iter().filter(|m| m.local_date == yesterday).count();

            let drawer_bar = D2D_RECT_F {
                left: 0.0,
                top: cur_y,
                right: width_dip,
                bottom: cur_y + DRAWER_BAR_HEIGHT_DIP,
            };
            if let Some(ref b) = b_divider {
                self.target.DrawLine(
                    D2D_POINT_2F { x: 0.0, y: cur_y },
                    D2D_POINT_2F { x: width_dip, y: cur_y },
                    b,
                    1.0,
                    None,
                );
            }

            let toggle_area = D2D_RECT_F {
                left: 0.0,
                top: cur_y,
                right: if state.drawer_expanded { width_dip - 116.0 } else { width_dip },
                bottom: drawer_bar.bottom,
            };
            if is_hovered(&toggle_area) {
                if let Some(ref b) = b_chip {
                    self.target.FillRectangle(&toggle_area, b);
                }
            }

            let drawer_label = if state.drawer_expanded {
                let date_str = match state.day_filter {
                    DayFilter::Today => format!("▾ 今天 ({}) · {} 条", today.mm_dd(), today_count),
                    DayFilter::Yesterday => format!("▾ 昨天 ({}) · {} 条", yesterday.mm_dd(), yesterday_count),
                };
                date_str
            } else {
                format!("▸ 今日记录（共 {} 条） · 点击展开查看", today_count)
            };

            if let Some(ref b) = b_text {
                draw_text(
                    &self.target,
                    &drawer_label,
                    &self.fmt_small_bold,
                    D2D_RECT_F {
                        left: 14.0,
                        top: drawer_bar.top,
                        right: toggle_area.right - 8.0,
                        bottom: drawer_bar.bottom,
                    },
                    b,
                );
            }
            hits.push(HitRegion {
                rect: toggle_area,
                action: HitAction::ToggleDrawer,
                pointer_cursor: true,
            });

            // Day switcher pills when expanded
            if state.drawer_expanded {
                let yest_rect = D2D_RECT_F {
                    left: width_dip - 112.0,
                    top: cur_y + 9.0,
                    right: width_dip - 64.0,
                    bottom: cur_y + 33.0,
                };
                let today_rect = D2D_RECT_F {
                    left: width_dip - 60.0,
                    top: cur_y + 9.0,
                    right: width_dip - 12.0,
                    bottom: cur_y + 33.0,
                };
                draw_tab_pill(
                    &self.target,
                    &self.fmt_center_tiny,
                    yest_rect,
                    "昨天",
                    state.day_filter == DayFilter::Yesterday,
                    is_hovered(&yest_rect),
                    &b_accent_soft,
                    &b_chip_hover,
                    &b_accent,
                    &b_muted,
                );
                hits.push(HitRegion {
                    rect: yest_rect,
                    action: HitAction::SelectDay(DayFilter::Yesterday),
                    pointer_cursor: true,
                });

                draw_tab_pill(
                    &self.target,
                    &self.fmt_center_tiny,
                    today_rect,
                    "今天",
                    state.day_filter == DayFilter::Today,
                    is_hovered(&today_rect),
                    &b_accent_soft,
                    &b_chip_hover,
                    &b_accent,
                    &b_muted,
                );
                hits.push(HitRegion {
                    rect: today_rect,
                    action: HitAction::SelectDay(DayFilter::Today),
                    pointer_cursor: true,
                });
            }

            cur_y = drawer_bar.bottom;

            // 5. Scrollable Timeline List (Only when drawer_expanded)
            if state.drawer_expanded && height_dip > cur_y + 20.0 {
                let target_date = match state.day_filter {
                    DayFilter::Today => today,
                    DayFilter::Yesterday => yesterday,
                };
                let filtered: Vec<&MemoItem> = state
                    .memos
                    .iter()
                    .filter(|m| m.local_date == target_date)
                    .collect();

                let viewport = D2D_RECT_F {
                    left: 0.0,
                    top: cur_y,
                    right: width_dip,
                    bottom: height_dip - 2.0,
                };
                timeline_viewport_rect = viewport;

                self.target.PushAxisAlignedClip(&viewport, windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

                if filtered.is_empty() {
                    if let Some(ref b) = b_muted {
                        let empty_msg = if state.loading {
                            "正在同步工作空间记录…"
                        } else if state.day_filter == DayFilter::Today {
                            "今天还没有记录，在上方写点什么吧"
                        } else {
                            "昨天没有记录"
                        };
                        draw_text(
                            &self.target,
                            empty_msg,
                            &self.fmt_center_small,
                            D2D_RECT_F {
                                left: 16.0,
                                top: cur_y + 40.0,
                                right: width_dip - 16.0,
                                bottom: cur_y + 80.0,
                            },
                            b,
                        );
                    }
                } else {
                    let card_left = 62.0;
                    let card_right = width_dip - 16.0;
                    let text_max_w = (card_right - card_left - 20.0).max(100.0);

                    let mut content_y = cur_y + 8.0 - state.scroll_y;
                    let start_content_y = content_y;

                    for (idx, memo) in filtered.iter().enumerate() {
                        let expanded = state.expanded_memos.contains(&memo.name);
                        let is_long = memo.content.chars().count() > 86 || memo.content.lines().count() > 3;
                        let display_text = if is_long && !expanded {
                            truncate_preview(&memo.content, 86)
                        } else if memo.content.is_empty() {
                            "（图片记录）".to_string()
                        } else {
                            memo.content.clone()
                        };

                        let layout_opt = create_text_layout(&self.dwrite, &self.fmt_body, &display_text, text_max_w);
                        let text_h = layout_opt
                            .as_ref()
                            .and_then(|l| {
                                let mut m = DWRITE_TEXT_METRICS::default();
                                l.GetMetrics(&mut m).ok().map(|_| m.height.ceil())
                            })
                            .unwrap_or(18.0)
                            .max(18.0);

                        let img_atts: Vec<_> = memo.attachments.iter().filter(|a| a.is_image()).collect();
                        let img_rows = if img_atts.is_empty() {
                            0
                        } else {
                            let per_row = ((text_max_w + 8.0) / 86.0).floor().max(1.0) as usize;
                            (img_atts.len() + per_row - 1) / per_row
                        };
                        let imgs_h = if img_rows > 0 {
                            img_rows as f32 * 60.0 + 4.0
                        } else {
                            0.0
                        };

                        let footer_h = 24.0;
                        let card_h = 10.0 + text_h + imgs_h + footer_h + 6.0;
                        let card_rect = D2D_RECT_F {
                            left: card_left,
                            top: content_y,
                            right: card_right,
                            bottom: content_y + card_h,
                        };

                        // Only draw & register hit regions if intersecting viewport
                        if card_rect.bottom >= viewport.top - 10.0 && card_rect.top <= viewport.bottom + 10.0 {
                            // Left timestamp + timeline dot + rail
                            if let Some(ref b) = b_accent {
                                draw_text(
                                    &self.target,
                                    &memo.local_time_hhmm,
                                    &self.fmt_small_bold,
                                    D2D_RECT_F {
                                        left: 12.0,
                                        top: content_y + 4.0,
                                        right: 54.0,
                                        bottom: content_y + 22.0,
                                    },
                                    b,
                                );
                                self.target.FillEllipse(
                                    &D2D1_ELLIPSE {
                                        point: D2D_POINT_2F { x: 52.0, y: content_y + 13.0 },
                                        radiusX: 3.5,
                                        radiusY: 3.5,
                                    },
                                    b,
                                );
                            }
                            if idx + 1 < filtered.len() {
                                if let Some(ref b) = b_divider {
                                    self.target.DrawLine(
                                        D2D_POINT_2F { x: 52.0, y: content_y + 20.0 },
                                        D2D_POINT_2F { x: 52.0, y: content_y + card_h + 10.0 },
                                        b,
                                        1.2,
                                        None,
                                    );
                                }
                            }

                            // Card box (highlight border if currently being edited!)
                            let is_card_editing = state
                                .editing_memo
                                .map(|(n, _)| n == memo.name.as_str())
                                .unwrap_or(false);
                            let card_rr = D2D1_ROUNDED_RECT { rect: card_rect, radiusX: 9.0, radiusY: 9.0 };
                            if let Some(ref b) = b_card {
                                self.target.FillRoundedRectangle(&card_rr, b);
                            }
                            let cborder = if is_card_editing { &b_accent } else { &b_border };
                            if let Some(ref b) = cborder {
                                self.target.DrawRoundedRectangle(
                                    &card_rr,
                                    b,
                                    if is_card_editing { 1.5 } else { 1.0 },
                                    None,
                                );
                            }
                            if let Some(clipped) = clip_rect(card_rect, viewport) {
                                dblclick_hits.push((clipped, memo.name.clone()));
                            }

                            // Memo body text
                            if let (Some(ref layout), Some(ref b)) = (&layout_opt, &b_text) {
                                self.target.DrawTextLayout(
                                    D2D_POINT_2F { x: card_left + 10.0, y: content_y + 9.0 },
                                    layout,
                                    b,
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                );
                            }

                            // Image thumbnails with click-to-open & "删图" / "确认删?" button
                            if !img_atts.is_empty() {
                                let img_start_y = content_y + 10.0 + text_h + 6.0;
                                let per_row = ((text_max_w + 8.0) / 86.0).floor().max(1.0) as usize;
                                for (i, att) in img_atts.iter().enumerate() {
                                    let col = i % per_row;
                                    let row = i / per_row;
                                    let ix = card_left + 10.0 + col as f32 * 86.0;
                                    let iy = img_start_y + row as f32 * 60.0;
                                    let thumb_rect = D2D_RECT_F {
                                        left: ix,
                                        top: iy,
                                        right: ix + 78.0,
                                        bottom: iy + 52.0,
                                    };

                                    if let Some(cached) = state.thumbs.get(&att.name) {
                                        draw_bgra_thumb(
                                            &self.target,
                                            cached.width,
                                            cached.height,
                                            &cached.bgra,
                                            thumb_rect,
                                            &b_border,
                                        );
                                    } else {
                                        if let Some(ref b) = b_chip {
                                            self.target.FillRoundedRectangle(
                                                &D2D1_ROUNDED_RECT { rect: thumb_rect, radiusX: 6.0, radiusY: 6.0 },
                                                b,
                                            );
                                        }
                                        if let Some(ref b) = b_muted {
                                            draw_text(&self.target, "加载中", &self.fmt_center_tiny, thumb_rect, b);
                                        }
                                    }

                                    // Delete image badge in top-right corner
                                    let confirming = state.confirm_delete_att == Some((memo.name.as_str(), att.name.as_str()));
                                    let del_w = if confirming { 44.0 } else { 26.0 };
                                    let del_rect = D2D_RECT_F {
                                        left: thumb_rect.right - del_w - 2.0,
                                        top: thumb_rect.top + 2.0,
                                        right: thumb_rect.right - 2.0,
                                        bottom: thumb_rect.top + 18.0,
                                    };
                                    let del_bg = if confirming || is_hovered(&del_rect) {
                                        &b_danger
                                    } else {
                                        &b_danger_soft
                                    };
                                    let del_fg = if confirming || is_hovered(&del_rect) {
                                        &b_white
                                    } else {
                                        &b_danger
                                    };
                                    if let Some(ref b) = del_bg {
                                        self.target.FillRoundedRectangle(
                                            &D2D1_ROUNDED_RECT { rect: del_rect, radiusX: 4.0, radiusY: 4.0 },
                                            b,
                                        );
                                    }
                                    if let Some(ref b) = del_fg {
                                        draw_text(
                                            &self.target,
                                            if confirming { "确认删?" } else { "删图" },
                                            &self.fmt_center_tiny,
                                            del_rect,
                                            b,
                                        );
                                    }

                                    // Register delete badge hit BEFORE open-image hit so delete wins on click
                                    if let Some(clipped) = clip_rect(del_rect, viewport) {
                                        hits.push(HitRegion {
                                            rect: clipped,
                                            action: HitAction::DeleteAttachment {
                                                memo_name: memo.name.clone(),
                                                att_name: att.name.clone(),
                                            },
                                            pointer_cursor: true,
                                        });
                                    }
                                    if let Some(clipped) = clip_rect(thumb_rect, viewport) {
                                        hits.push(HitRegion {
                                            rect: clipped,
                                            action: HitAction::OpenAttachment {
                                                memo_name: memo.name.clone(),
                                                att_name: att.name.clone(),
                                            },
                                            pointer_cursor: true,
                                        });
                                    }
                                }
                            }

                            // Card footer actions: [展开/收起] [复制] ... [删除记录]
                            let ft_top = card_rect.bottom - 24.0;
                            let ft_bot = card_rect.bottom - 5.0;
                            let mut fx = card_left + 8.0;

                            if is_long {
                                let exp_rect = D2D_RECT_F { left: fx, top: ft_top, right: fx + 48.0, bottom: ft_bot };
                                draw_text_action(
                                    &self.target,
                                    &self.fmt_center_tiny,
                                    exp_rect,
                                    if expanded { "收起" } else { "展开全文" },
                                    is_hovered(&exp_rect),
                                    &b_chip_hover,
                                    &b_accent,
                                );
                                if let Some(clipped) = clip_rect(exp_rect, viewport) {
                                    hits.push(HitRegion {
                                        rect: clipped,
                                        action: HitAction::ToggleExpandMemo(memo.name.clone()),
                                        pointer_cursor: true,
                                    });
                                }
                                fx += 52.0;
                            }

                            let edit_btn_rect = D2D_RECT_F { left: fx, top: ft_top, right: fx + 34.0, bottom: ft_bot };
                            draw_text_action(
                                &self.target,
                                &self.fmt_center_tiny,
                                edit_btn_rect,
                                "编辑",
                                is_hovered(&edit_btn_rect) || is_card_editing,
                                &b_accent_soft,
                                &b_accent,
                            );
                            if let Some(clipped) = clip_rect(edit_btn_rect, viewport) {
                                hits.push(HitRegion {
                                    rect: clipped,
                                    action: HitAction::EditMemo(memo.name.clone()),
                                    pointer_cursor: true,
                                });
                            }
                            fx += 38.0;

                            let copy_rect = D2D_RECT_F { left: fx, top: ft_top, right: fx + 34.0, bottom: ft_bot };
                            draw_text_action(
                                &self.target,
                                &self.fmt_center_tiny,
                                copy_rect,
                                "复制",
                                is_hovered(&copy_rect),
                                &b_chip_hover,
                                &b_muted,
                            );
                            if let Some(clipped) = clip_rect(copy_rect, viewport) {
                                hits.push(HitRegion {
                                    rect: clipped,
                                    action: HitAction::CopyMemo(memo.name.clone()),
                                    pointer_cursor: true,
                                });
                            }

                            let del_memo_confirm = state.confirm_delete_memo == Some(memo.name.as_str());
                            let dm_w = if del_memo_confirm { 54.0 } else { 34.0 };
                            let dm_rect = D2D_RECT_F {
                                left: card_right - 8.0 - dm_w,
                                top: ft_top,
                                right: card_right - 8.0,
                                bottom: ft_bot,
                            };
                            draw_text_action(
                                &self.target,
                                &self.fmt_center_tiny,
                                dm_rect,
                                if del_memo_confirm { "确认删除?" } else { "删除" },
                                is_hovered(&dm_rect) || del_memo_confirm,
                                &b_danger_soft,
                                &b_danger,
                            );
                            if let Some(clipped) = clip_rect(dm_rect, viewport) {
                                hits.push(HitRegion {
                                    rect: clipped,
                                    action: HitAction::DeleteMemo(memo.name.clone()),
                                    pointer_cursor: true,
                                });
                            }
                        }

                        content_y += card_h + 10.0;
                    }

                    let total_content_h = (content_y - start_content_y) + 12.0;
                    let view_h = (viewport.bottom - viewport.top).max(1.0);
                    max_scroll_y = (total_content_h - view_h).max(0.0);

                    // Subtle scrollbar thumb
                    if max_scroll_y > 1.0 {
                        let ratio = view_h / total_content_h;
                        let thumb_h = (view_h * ratio).clamp(24.0, view_h - 8.0);
                        let scroll_frac = (state.scroll_y / max_scroll_y).clamp(0.0, 1.0);
                        let thumb_top = viewport.top + 4.0 + scroll_frac * (view_h - thumb_h - 8.0);
                        let sb_rect = D2D_RECT_F {
                            left: width_dip - 6.0,
                            top: thumb_top,
                            right: width_dip - 2.0,
                            bottom: thumb_top + thumb_h,
                        };
                        if let Some(ref b) = b_muted {
                            self.target.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT { rect: sb_rect, radiusX: 2.0, radiusY: 2.0 },
                                b,
                            );
                        }
                    }
                }

                self.target.PopAxisAlignedClip();
            }

            // Crisp outer 1px window border
            if let Some(ref b) = b_win_border {
                self.target.DrawRectangle(
                    &D2D_RECT_F {
                        left: 0.5,
                        top: 0.5,
                        right: width_dip - 0.5,
                        bottom: height_dip - 0.5,
                    },
                    b,
                    1.0,
                    None,
                );
            }

            let _ = self.target.EndDraw(None, None);
            let _ = BitBlt(hdc, 0, 0, px_w, px_h, self.mem_dc, 0, 0, SRCCOPY);
        }

        LayoutMetrics {
            timeline_viewport_rect,
            max_scroll_y,
            hits,
            dblclick_hits,
        }
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        self.release_backbuffer();
    }
}

unsafe fn make_fmt(
    dwrite: &IDWriteFactory,
    size: f32,
    weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT,
    wrap: bool,
    align: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT,
) -> Result<IDWriteTextFormat, String> {
    let fmt = dwrite
        .CreateTextFormat(
            w!("Microsoft YaHei UI"),
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!("zh-CN"),
        )
        .map_err(|e| format!("创建字体格式失败: {}", e))?;
    let _ = fmt.SetTextAlignment(align);
    let _ = fmt.SetParagraphAlignment(if wrap {
        DWRITE_PARAGRAPH_ALIGNMENT_NEAR
    } else {
        DWRITE_PARAGRAPH_ALIGNMENT_CENTER
    });
    let _ = fmt.SetWordWrapping(if wrap {
        DWRITE_WORD_WRAPPING_WRAP
    } else {
        DWRITE_WORD_WRAPPING_NO_WRAP
    });
    Ok(fmt)
}

unsafe fn draw_text(
    target: &ID2D1DCRenderTarget,
    text: &str,
    fmt: &IDWriteTextFormat,
    rect: D2D_RECT_F,
    brush: &ID2D1SolidColorBrush,
) {
    let wide: Vec<u16> = text.encode_utf16().collect();
    target.DrawText(
        &wide,
        fmt,
        &rect,
        brush,
        D2D1_DRAW_TEXT_OPTIONS_CLIP,
        DWRITE_MEASURING_MODE_NATURAL,
    );
}

unsafe fn create_text_layout(
    dwrite: &IDWriteFactory,
    fmt: &IDWriteTextFormat,
    text: &str,
    max_width: f32,
) -> Option<IDWriteTextLayout> {
    let wide: Vec<u16> = text.encode_utf16().collect();
    dwrite.CreateTextLayout(&wide, fmt, max_width, 4000.0).ok()
}

unsafe fn measure_single_line(dwrite: &IDWriteFactory, fmt: &IDWriteTextFormat, text: &str) -> f32 {
    let wide: Vec<u16> = text.encode_utf16().collect();
    dwrite
        .CreateTextLayout(&wide, fmt, 1000.0, 40.0)
        .ok()
        .and_then(|l| {
            let mut m = DWRITE_TEXT_METRICS::default();
            l.GetMetrics(&mut m)
                .ok()
                .map(|_| m.widthIncludingTrailingWhitespace.ceil())
        })
        .unwrap_or(40.0)
}

unsafe fn draw_bgra_thumb(
    target: &ID2D1DCRenderTarget,
    w: u32,
    h: u32,
    bgra: &[u8],
    dest: D2D_RECT_F,
    border_brush: &Option<ID2D1SolidColorBrush>,
) {
    if w == 0 || h == 0 || bgra.len() < (w * h * 4) as usize {
        return;
    }
    let props = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
    };
    let bmp_res: windows::core::Result<ID2D1Bitmap> = target.CreateBitmap(
        D2D_SIZE_U { width: w, height: h },
        Some(bgra.as_ptr() as *const _),
        w * 4,
        &props,
    );
    if let Ok(bmp) = bmp_res {
        // Aspect-fit / fill neatly inside dest rect
        let box_w = dest.right - dest.left;
        let box_h = dest.bottom - dest.top;
        let img_ratio = w as f32 / h as f32;
        let box_ratio = box_w / box_h;
        let src_rect = if img_ratio > box_ratio {
            let crop_w = h as f32 * box_ratio;
            let x0 = (w as f32 - crop_w) * 0.5;
            D2D_RECT_F { left: x0, top: 0.0, right: x0 + crop_w, bottom: h as f32 }
        } else {
            let crop_h = w as f32 / box_ratio;
            let y0 = (h as f32 - crop_h) * 0.5;
            D2D_RECT_F { left: 0.0, top: y0, right: w as f32, bottom: y0 + crop_h }
        };
        target.DrawBitmap(
            &bmp,
            Some(&dest),
            1.0,
            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            Some(&src_rect),
        );
    }
    if let Some(ref b) = border_brush {
        target.DrawRectangle(&dest, b, 1.0, None);
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_icon_button(
    target: &ID2D1DCRenderTarget,
    fmt: &IDWriteTextFormat,
    rect: D2D_RECT_F,
    label: &str,
    hovered: bool,
    active: bool,
    hover_bg: &Option<ID2D1SolidColorBrush>,
    active_bg: &Option<ID2D1SolidColorBrush>,
    fg: &Option<ID2D1SolidColorBrush>,
    active_fg: &Option<ID2D1SolidColorBrush>,
) {
    let rr = D2D1_ROUNDED_RECT { rect, radiusX: 6.0, radiusY: 6.0 };
    if active {
        if let Some(ref b) = active_bg {
            target.FillRoundedRectangle(&rr, b);
        }
    } else if hovered {
        if let Some(ref b) = hover_bg {
            target.FillRoundedRectangle(&rr, b);
        }
    }
    let txt_brush = if active { active_fg } else { fg };
    if let Some(ref b) = txt_brush {
        draw_text(target, label, fmt, rect, b);
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_pill_button(
    target: &ID2D1DCRenderTarget,
    fmt: &IDWriteTextFormat,
    rect: D2D_RECT_F,
    label: &str,
    hovered: bool,
    bg: &Option<ID2D1SolidColorBrush>,
    hover_bg: &Option<ID2D1SolidColorBrush>,
    fg: &Option<ID2D1SolidColorBrush>,
) {
    let rr = D2D1_ROUNDED_RECT { rect, radiusX: 6.0, radiusY: 6.0 };
    if let Some(ref b) = if hovered { hover_bg } else { bg } {
        target.FillRoundedRectangle(&rr, b);
    }
    if let Some(ref b) = fg {
        draw_text(target, label, fmt, rect, b);
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_tab_pill(
    target: &ID2D1DCRenderTarget,
    fmt: &IDWriteTextFormat,
    rect: D2D_RECT_F,
    label: &str,
    active: bool,
    hovered: bool,
    active_bg: &Option<ID2D1SolidColorBrush>,
    hover_bg: &Option<ID2D1SolidColorBrush>,
    active_fg: &Option<ID2D1SolidColorBrush>,
    idle_fg: &Option<ID2D1SolidColorBrush>,
) {
    let rr = D2D1_ROUNDED_RECT { rect, radiusX: 6.0, radiusY: 6.0 };
    if active {
        if let Some(ref b) = active_bg {
            target.FillRoundedRectangle(&rr, b);
        }
    } else if hovered {
        if let Some(ref b) = hover_bg {
            target.FillRoundedRectangle(&rr, b);
        }
    }
    let fg = if active { active_fg } else { idle_fg };
    if let Some(ref b) = fg {
        draw_text(target, label, fmt, rect, b);
    }
}

unsafe fn draw_text_action(
    target: &ID2D1DCRenderTarget,
    fmt: &IDWriteTextFormat,
    rect: D2D_RECT_F,
    label: &str,
    hovered: bool,
    hover_bg: &Option<ID2D1SolidColorBrush>,
    fg: &Option<ID2D1SolidColorBrush>,
) {
    if hovered {
        if let Some(ref b) = hover_bg {
            target.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT { rect, radiusX: 4.0, radiusY: 4.0 },
                b,
            );
        }
    }
    if let Some(ref b) = fg {
        draw_text(target, label, fmt, rect, b);
    }
}

fn clip_rect(r: D2D_RECT_F, clip: D2D_RECT_F) -> Option<D2D_RECT_F> {
    let left = r.left.max(clip.left);
    let top = r.top.max(clip.top);
    let right = r.right.min(clip.right);
    let bottom = r.bottom.min(clip.bottom);
    if right > left && bottom > top {
        Some(D2D_RECT_F { left, top, right, bottom })
    } else {
        None
    }
}

fn truncate_preview(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut line_count = 0usize;
    let mut char_count = 0usize;
    for ch in text.chars() {
        if ch == '\n' {
            line_count += 1;
            if line_count >= 3 {
                out.push('…');
                return out;
            }
        }
        char_count += 1;
        if char_count > max_chars {
            out.push('…');
            return out;
        }
        out.push(ch);
    }
    out
}

pub fn make_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn pcwstr(wide: &[u16]) -> PCWSTR {
    PCWSTR(wide.as_ptr())
}
