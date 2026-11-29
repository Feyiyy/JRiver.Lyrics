use crate::d2d_util::{
    build_pure_outer_stroke, build_text_outline_geometry, cast_d2d_dc_to_rt,
    create_capsule_glass_brushes, create_round_stroke_style, create_single_line_format,
    create_text_layout, create_vertical_accent_brush, draw_karaoke_layout, draw_soft_shadow_layout,
    draw_text_vector_halo, draw_text_vector_outline, draw_vector_icon, harmonize_desktop_accent,
    lerp_rgb, rgb_to_d2d, to_wide_null, ui_d2d_factory, ui_dwrite_factory, HiResTimer, VectorIcon,
};
use crate::state::{SharedCore, WM_APP_REDRAW};
use crate::types::{
    format_secondary_line, AppConfig, DesktopBackdropMode, DesktopLayoutMode, PerfMode,
    PlaybackState, SecondaryTextMode, HOST_ACTION_NEXT, HOST_ACTION_OPEN_PANEL,
    HOST_ACTION_OPEN_SEARCH, HOST_ACTION_PLAY_PAUSE, HOST_ACTION_PREV,
};
use std::sync::{Arc, Mutex, Once};
use std::time::Instant;
use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{
    D2DERR_RECREATE_TARGET, HINSTANCE, HMODULE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIDevice, IDXGIFactory2, IDXGIOutput, IDXGISurface, IDXGISwapChain1,
    DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET, DXGI_PRESENT, DXGI_SCALING_STRETCH,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
    DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::Graphics::Gdi::{
    GetDC, GetDeviceCaps, GetMonitorInfoW, InvalidateRect, MonitorFromRect, ReleaseDC,
    ValidateRect, LOGPIXELSY, MONITORINFO, MONITOR_DEFAULTTONULL,
};
use windows::Win32::System::LibraryLoader::{
    GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
    GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
    VK_CONTROL,
};
use windows::Win32::UI::WindowsAndMessaging::*;

const WM_MOUSELEAVE: u32 = 0x02A3;
const TIMER_TICK_ID: usize = 1;

const CMD_OPEN_PANEL: u32 = 3000;
const CMD_LOCK: u32 = 3001;
const CMD_SEARCH: u32 = 3002;
const CMD_LAYOUT_NEXT: u32 = 3003;
const CMD_SEC_NEXT: u32 = 3004;
const CMD_ACCENT_NEXT: u32 = 3005;
const CMD_TOGGLE_BACKDROP: u32 = 3006;
const CMD_TOGGLE_KARAOKE: u32 = 3007;
const CMD_OFFSET_EARLIER_100: u32 = 3008;
const CMD_OFFSET_LATER_100: u32 = 3009;
const CMD_OFFSET_EARLIER_500: u32 = 3010;
const CMD_OFFSET_LATER_500: u32 = 3011;
const CMD_OFFSET_RESET: u32 = 3012;
const CMD_FONT_UP: u32 = 3013;
const CMD_FONT_DOWN: u32 = 3014;
const CMD_RESET_POS: u32 = 3015;
const CMD_HIDE: u32 = 3016;

static REGISTER_DESKTOP_CLS: Once = Once::new();

fn dll_hinstance() -> HINSTANCE {
    let mut hmod = HMODULE::default();
    unsafe {
        let _ = GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            PCWSTR(desktop_wnd_proc as *const () as *const u16),
            &mut hmod,
        );
    }
    HINSTANCE(hmod.0)
}

#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq, Eq)]
enum DeskBtnKind {
    Prev,
    PlayPause,
    Next,
    Panel,
    Search,
    Layout,
    SecMode,
    OffsetMinus,
    OffsetPlus,
    FontDown,
    FontUp,
    Color,
    MoreMenu,
    Lock,
    Hide,
}

#[derive(Clone, Copy)]
struct DeskBtn {
    kind: DeskBtnKind,
    rect: D2D_RECT_F,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DragMode {
    None,
    Move,
    ResizeLeft,
    ResizeRight,
    AdjustOffset,
}

struct DeskBrushCache {
    pill_bg: ID2D1SolidColorBrush,
    pill_border: ID2D1SolidColorBrush,
    btn_bg: ID2D1SolidColorBrush,
    btn_hover: ID2D1SolidColorBrush,
    btn_fg: ID2D1SolidColorBrush,
    white: ID2D1SolidColorBrush,
    accent: ID2D1SolidColorBrush,
    shadow_outer: ID2D1SolidColorBrush,
    shadow_inner: ID2D1SolidColorBrush,
}

impl DeskBrushCache {
    unsafe fn new(rt: &ID2D1RenderTarget) -> Option<Self> {
        Some(Self {
            pill_bg: rt.CreateSolidColorBrush(&D2D1_COLOR_F { r: 14.0 / 255.0, g: 18.0 / 255.0, b: 28.0 / 255.0, a: 0.88 }, None).ok()?,
            pill_border: rt.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.14 }, None).ok()?,
            btn_bg: rt.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.08 }, None).ok()?,
            btn_hover: rt.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.22 }, None).ok()?,
            btn_fg: rt.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.95, g: 0.97, b: 1.0, a: 0.96 }, None).ok()?,
            white: rt.CreateSolidColorBrush(&rgb_to_d2d(0xF6F8FC, 1.0), None).ok()?,
            accent: rt.CreateSolidColorBrush(&rgb_to_d2d(0x5CE1E6, 1.0), None).ok()?,
            shadow_outer: rt.CreateSolidColorBrush(&rgb_to_d2d(0x0A0D16, 1.0), None).ok()?,
            shadow_inner: rt.CreateSolidColorBrush(&rgb_to_d2d(0x04060A, 1.0), None).ok()?,
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
struct DeskLineCacheKey {
    text: String,
    max_w_q: u32,
    font_sz_q: u32,
    bold: bool,
    align_val: i32,
}

#[derive(Clone)]
struct CachedDeskLine {
    key: DeskLineCacheKey,
    layout: IDWriteTextLayout,
    outline_geom: Option<ID2D1Geometry>,
    outer_halo: Option<ID2D1Geometry>,
}

#[derive(Clone)]
struct SlotOutgoing {
    cached: CachedDeskLine,
    align: DWRITE_TEXT_ALIGNMENT,
    origin_x: f32,
    base_y: f32,
    max_w: f32,
    font_size: f32,
    scale: f32,
    active_mix: f32,
    words: Option<Vec<crate::types::WordSpan>>,
    frozen_ms: i64,
    started: Instant,
}

struct SlotAnim {
    has_cur: bool,
    cur_text: String,
    cur_doc_ver: u64,
    cur_is_active: bool,
    cur_role_tag: u8,
    last_draw_origin_x: f32,
    last_draw_y: f32,
    last_draw_max_w: f32,
    last_draw_font_size: f32,
    last_draw_align: DWRITE_TEXT_ALIGNMENT,
    last_words: Option<Vec<crate::types::WordSpan>>,
    last_frozen_ms: i64,
    enter_start: Instant,
    enter_delay_s: f32,
    promote_start: Instant,
    from_scale: f32,
    to_scale: f32,
    from_active_mix: f32,
    to_active_mix: f32,
    cur_scale: f32,
    cur_active_mix: f32,
    cur_alpha: f32,
    cur_dy: f32,
    outgoing: Option<SlotOutgoing>,
}

impl SlotAnim {
    fn new(now: Instant) -> Self {
        Self {
            has_cur: false,
            cur_text: String::new(),
            cur_doc_ver: 0,
            cur_is_active: false,
            cur_role_tag: 0,
            last_draw_origin_x: 0.0,
            last_draw_y: 0.0,
            last_draw_max_w: 0.0,
            last_draw_font_size: 28.0,
            last_draw_align: DWRITE_TEXT_ALIGNMENT_CENTER,
            last_words: None,
            last_frozen_ms: 0,
            enter_start: now,
            enter_delay_s: 0.0,
            promote_start: now,
            from_scale: 1.0,
            to_scale: 1.0,
            from_active_mix: 1.0,
            to_active_mix: 1.0,
            cur_scale: 1.0,
            cur_active_mix: 1.0,
            cur_alpha: 1.0,
            cur_dy: 0.0,
            outgoing: None,
        }
    }
}

#[derive(PartialEq, Eq)]
struct DeskFrameKey {
    px_w: i32,
    px_h: i32,
    dpi_q: u32,
    state: i32,
    is_locked: bool,
    hover_anim_q: u32,
    hover_btn_id: i32,
    accent_rgb: u32,
    backdrop_mode: u8,
    perf_mode: u8,
    layout_id: u8,
    font_sz_q: u32,
    sec_mode_id: u8,
    doc_ver: u64,
    active_idx: i32,
    in_interlude: bool,
    slot0_anim_q: u32,
    slot1_anim_q: u32,
    slot0_out_q: u32,
    slot1_out_q: u32,
    karaoke_tick: i64,
    offset_preview: Option<i64>,
    track_label: String,
}

struct DesktopGpuPipeline {
    _d3d_device: ID3D11Device,
    _d2d_device: ID2D1Device,
    d2d_dc: ID2D1DeviceContext,
    swap_chain: IDXGISwapChain1,
    dcomp_device: IDCompositionDevice,
    _dcomp_target: IDCompositionTarget,
    _dcomp_visual: IDCompositionVisual,
    target_bmp: Option<ID2D1Bitmap1>,
    sc_w: u32,
    sc_h: u32,
}

impl DesktopGpuPipeline {
    unsafe fn create(hwnd: HWND, w: u32, h: u32) -> Option<Self> {
        let d2d_factory = ui_d2d_factory()?;
        let width = w.max(1);
        let height = h.max(1);

        let mut d3d_opt: Option<ID3D11Device> = None;
        for drv in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
            let hr = D3D11CreateDevice(
                None,
                drv,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut d3d_opt),
                None,
                None,
            );
            if hr.is_ok() && d3d_opt.is_some() {
                break;
            }
            d3d_opt = None;
        }
        let d3d_device = d3d_opt?;
        let dxgi_device: IDXGIDevice = d3d_device.cast().ok()?;
        let d2d_device = d2d_factory.CreateDevice(&dxgi_device).ok()?;
        let d2d_dc = d2d_device
            .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)
            .ok()?;

        let dxgi_adapter = dxgi_device.GetAdapter().ok()?;
        let dxgi_factory: IDXGIFactory2 = dxgi_adapter.GetParent().ok()?;
        let sc_desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: width,
            Height: height,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: false.into(),
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            Flags: 0,
        };
        let swap_chain = dxgi_factory
            .CreateSwapChainForComposition(&d3d_device, &sc_desc, None::<&IDXGIOutput>)
            .ok()?;

        let dcomp_device: IDCompositionDevice = DCompositionCreateDevice(&dxgi_device).ok()?;
        let dcomp_target = dcomp_device.CreateTargetForHwnd(hwnd, true).ok()?;
        let dcomp_visual = dcomp_device.CreateVisual().ok()?;
        dcomp_visual.SetContent(&swap_chain).ok()?;
        dcomp_target.SetRoot(&dcomp_visual).ok()?;
        dcomp_device.Commit().ok()?;

        let mut pipe = Self {
            _d3d_device: d3d_device,
            _d2d_device: d2d_device,
            d2d_dc,
            swap_chain,
            dcomp_device,
            _dcomp_target: dcomp_target,
            _dcomp_visual: dcomp_visual,
            target_bmp: None,
            sc_w: width,
            sc_h: height,
        };
        if !pipe.bind_backbuffer() {
            return None;
        }
        Some(pipe)
    }

    unsafe fn bind_backbuffer(&mut self) -> bool {
        let Ok(surface) = self.swap_chain.GetBuffer::<IDXGISurface>(0) else {
            return false;
        };
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            colorContext: std::mem::ManuallyDrop::new(None),
        };
        let Ok(bmp) = self.d2d_dc.CreateBitmapFromDxgiSurface(&surface, Some(&props)) else {
            return false;
        };
        self.d2d_dc.SetTarget(&bmp);
        self.target_bmp = Some(bmp);
        true
    }

    unsafe fn resize(&mut self, w: u32, h: u32) -> bool {
        let width = w.max(1);
        let height = h.max(1);
        if self.sc_w == width && self.sc_h == height && self.target_bmp.is_some() {
            return true;
        }
        // Must release D2D target bitmap reference before DXGI ResizeBuffers
        self.d2d_dc.SetTarget(None);
        self.target_bmp = None;

        if self
            .swap_chain
            .ResizeBuffers(0, width, height, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))
            .is_err()
        {
            return false;
        }
        self.sc_w = width;
        self.sc_h = height;
        if !self.bind_backbuffer() {
            return false;
        }
        self.dcomp_device.Commit().is_ok()
    }
}

struct DesktopWndState {
    core: Arc<Mutex<SharedCore>>,
    hwnd: HWND,
    is_locked: bool,
    gpu: Option<DesktopGpuPipeline>,
    brushes: Option<DeskBrushCache>,
    outline_stroke: Option<ID2D1StrokeStyle>,
    btn_fmt: Option<IDWriteTextFormat>,
    line_slots: [Option<CachedDeskLine>; 2],
    slot_anims: [SlotAnim; 2],
    last_frame: Option<DeskFrameKey>,
    hovered: bool,
    tracking_mouse: bool,
    drag_mode: DragMode,
    drag_start_screen: POINT,
    drag_start_rect: RECT,
    drag_start_offset_ms: i64,
    adjusting_offset_preview: Option<i64>,
    hi_res_timer: HiResTimer,
    is_animating: bool,
    last_anim_time: Instant,
    hover_anim: f32,
    buttons: Vec<DeskBtn>,
    hover_btn: Option<DeskBtnKind>,
}

impl DesktopWndState {
    fn invalidate_gpu(&mut self) {
        if let Some(ref gpu) = self.gpu {
            unsafe {
                gpu.d2d_dc.SetTarget(None);
            }
        }
        self.brushes = None;
        self.gpu = None;
        self.last_frame = None;
    }

    fn ensure_surface(&mut self, w: i32, h: i32) -> bool {
        if w <= 0 || h <= 0 {
            return false;
        }
        let wu = w as u32;
        let hu = h as u32;
        unsafe {
            if self.gpu.is_none() {
                let Some(pipe) = DesktopGpuPipeline::create(self.hwnd, wu, hu) else {
                    return false;
                };
                let rt = cast_d2d_dc_to_rt(&pipe.d2d_dc);
                self.brushes = DeskBrushCache::new(&rt);
                self.gpu = Some(pipe);
                return self.brushes.is_some();
            }
            if let Some(ref mut pipe) = self.gpu {
                if !pipe.resize(wu, hu) {
                    self.invalidate_gpu();
                    return false;
                }
            }
        }
        self.gpu.is_some() && self.brushes.is_some()
    }

    unsafe fn get_or_build_line(
        &mut self,
        slot: usize,
        dw: &IDWriteFactory,
        d2d: Option<&ID2D1Factory1>,
        text: &str,
        font_size: f32,
        bold: bool,
        align: DWRITE_TEXT_ALIGNMENT,
        max_w: f32,
    ) -> Option<(IDWriteTextLayout, Option<ID2D1Geometry>, Option<ID2D1Geometry>)> {
        let key = DeskLineCacheKey {
            text: text.to_string(),
            max_w_q: (max_w * 4.0).round() as u32,
            font_sz_q: (font_size * 10.0).round() as u32,
            bold,
            align_val: align.0,
        };
        if let Some(ref existing) = self.line_slots[slot] {
            if existing.key == key {
                return Some((
                    existing.layout.clone(),
                    existing.outline_geom.clone(),
                    existing.outer_halo.clone(),
                ));
            }
        }
        let fmt = create_single_line_format(dw, font_size, bold, false)?;
        let _ = fmt.SetTextAlignment(align);
        let layout = create_text_layout(dw, text, &fmt, max_w, font_size * 1.45)?;
        let outline_geom = d2d.and_then(|f| build_text_outline_geometry(f, &layout));
        let stroke_w = (font_size * 0.13).clamp(2.8, 4.8);
        let outer_halo = match (d2d, outline_geom.as_ref()) {
            (Some(f), Some(g)) => build_pure_outer_stroke(f, g, stroke_w, self.outline_stroke.as_ref()),
            _ => None,
        };
        self.line_slots[slot] = Some(CachedDeskLine {
            key,
            layout: layout.clone(),
            outline_geom: outline_geom.clone(),
            outer_halo: outer_halo.clone(),
        });
        Some((layout, outline_geom, outer_halo))
    }
}

fn required_desktop_dip_height(cfg: &AppConfig) -> f32 {
    let font_sz = cfg.desktop_font_size.clamp(20.0, 48.0);
    let sub_sz = (font_sz * 0.62).max(13.0);
    let text_top = 42.0f32;
    match cfg.desktop_layout {
        DesktopLayoutMode::SingleLine => (text_top + font_sz * 1.50 + 12.0).ceil(),
        DesktopLayoutMode::Centered => (text_top + font_sz * 1.32 + sub_sz * 1.45 + 12.0).ceil(),
        DesktopLayoutMode::Staggered => {
            let row2 = (font_sz * 0.78 * 1.45).max(sub_sz * 1.45);
            (text_top + font_sz * 1.32 + row2 + 12.0).ceil()
        }
    }
}

fn system_dpi_scale() -> f32 {
    unsafe {
        let dc = GetDC(None);
        let dpi = if !dc.is_invalid() {
            let d = GetDeviceCaps(Some(dc), LOGPIXELSY);
            let _ = ReleaseDC(None, dc);
            d
        } else {
            96
        };
        (dpi.max(96) as f32) / 96.0
    }
}

fn validate_desktop_pos(saved_x: Option<i32>, saved_y: Option<i32>, w_px: i32, h_px: i32) -> (i32, i32) {
    if let (Some(x), Some(y)) = (saved_x, saved_y) {
        let rc = RECT {
            left: x,
            top: y,
            right: x + w_px,
            bottom: y + h_px,
        };
        unsafe {
            let hmon = MonitorFromRect(&rc, MONITOR_DEFAULTTONULL);
            if !hmon.is_invalid() {
                let mut mi = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                    let inter_w = rc.right.min(mi.rcWork.right) - rc.left.max(mi.rcWork.left);
                    let inter_h = rc.bottom.min(mi.rcWork.bottom) - rc.top.max(mi.rcWork.top);
                    if inter_w >= 80 && inter_h >= 40 {
                        return (x, y);
                    }
                }
            }
        }
    }
    default_desktop_pos(w_px, h_px)
}

unsafe fn sync_desktop_window_size(core: &Arc<Mutex<SharedCore>>, hwnd: HWND, force_dpi: Option<f32>) {
    if hwnd.is_invalid() || !IsWindow(Some(hwnd)).as_bool() {
        return;
    }
    let scale = force_dpi.unwrap_or_else(|| GetDpiForWindow(hwnd).max(96) as f32 / 96.0);
    let (dip_w, dip_h) = {
        let g = core.lock().unwrap();
        let dw = g.config.desktop_width.clamp(460, 1800) as f32;
        let dh = required_desktop_dip_height(&g.config);
        (dw, dh)
    };
    let mut rc = RECT::default();
    if GetWindowRect(hwnd, &mut rc).is_err() {
        return;
    }
    let target_w = (dip_w * scale).round() as i32;
    let target_h = (dip_h * scale).round() as i32;
    if (rc.right - rc.left - target_w).abs() > 1 || (rc.bottom - rc.top - target_h).abs() > 1 {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            rc.left,
            rc.top,
            target_w,
            target_h,
            SWP_NOACTIVATE,
        );
    }
}

pub fn ensure_desktop_window(core: &Arc<Mutex<SharedCore>>) -> HWND {
    let existing = { core.lock().unwrap().desktop_hwnd };
    if existing != 0 {
        let h = HWND(existing as *mut core::ffi::c_void);
        unsafe {
            if IsWindow(Some(h)).as_bool() {
                sync_desktop_window_size(core, h, None);
                return h;
            }
        }
    }

    let hinst = dll_hinstance();
    let cls_name = to_wide_null("JRiverLyricsDesktopWnd");
    REGISTER_DESKTOP_CLS.call_once(|| unsafe {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(desktop_wnd_proc),
            hInstance: hinst,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: PCWSTR(cls_name.as_ptr()),
            ..Default::default()
        };
        RegisterClassExW(&wc);
    });

    let init_scale = system_dpi_scale();
    let (x, y, w, h, locked) = {
        let g = core.lock().unwrap();
        let dip_w = g.config.desktop_width.clamp(460, 1800) as f32;
        let dip_h = required_desktop_dip_height(&g.config);
        let w_px = (dip_w * init_scale).round() as i32;
        let h_px = (dip_h * init_scale).round() as i32;
        let (vx, vy) = validate_desktop_pos(g.config.desktop_x, g.config.desktop_y, w_px, h_px);
        (vx, vy, w_px, h_px, g.config.desktop_locked)
    };

    let mut ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP;
    if locked {
        ex |= WS_EX_LAYERED | WS_EX_TRANSPARENT;
    }

    let boxed = Box::new(DesktopWndState {
        core: Arc::clone(core),
        hwnd: HWND::default(),
        is_locked: locked,
        gpu: None,
        brushes: None,
        outline_stroke: None,
        btn_fmt: None,
        line_slots: [None, None],
        slot_anims: [SlotAnim::new(Instant::now()), SlotAnim::new(Instant::now())],
        last_frame: None,
        hovered: false,
        tracking_mouse: false,
        drag_mode: DragMode::None,
        drag_start_screen: POINT::default(),
        drag_start_rect: RECT::default(),
        drag_start_offset_ms: 0,
        adjusting_offset_preview: None,
        hi_res_timer: HiResTimer::default(),
        is_animating: false,
        last_anim_time: Instant::now(),
        hover_anim: 0.0,
        buttons: Vec::new(),
        hover_btn: None,
    });
    let raw_ptr = Box::into_raw(boxed);
    let title = to_wide_null("JRiver 桌面歌词");

    let hwnd = unsafe {
        CreateWindowExW(
            ex,
            PCWSTR(cls_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_POPUP,
            x,
            y,
            w,
            h,
            None,
            None,
            Some(hinst),
            Some(raw_ptr as *const core::ffi::c_void),
        )
    }
    .unwrap_or_default();

    if !hwnd.is_invalid() {
        {
            let mut g = core.lock().unwrap();
            g.desktop_hwnd = hwnd.0 as isize;
        }
        unsafe {
            sync_desktop_window_size(core, hwnd, None);
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    } else {
        unsafe { drop(Box::from_raw(raw_ptr)); }
    }
    hwnd
}

pub fn apply_desktop_window_visibility(core: &Arc<Mutex<SharedCore>>, show: bool) {
    if show {
        let hwnd = ensure_desktop_window(core);
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = PostMessageW(Some(hwnd), WM_APP_REDRAW, WPARAM(1), LPARAM(0));
        }
    } else {
        let h_raw = { core.lock().unwrap().desktop_hwnd };
        if h_raw != 0 {
            let hwnd = HWND(h_raw as *mut core::ffi::c_void);
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_TICK_ID);
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
    }
}

pub fn set_desktop_visible(core: &Arc<Mutex<SharedCore>>, visible: bool) {
    let allow_show = {
        let mut g = core.lock().unwrap();
        g.config.desktop_enabled = visible;
        g.save_config();
        if visible && !g.config.plugin_enabled {
            g.status_hint = "插件已暂停，请先开启总开关".to_string();
            false
        } else if visible && g.config.smtc_only {
            g.status_hint = "当前为仅 SMTC 广播模式，已隐藏桌面歌词".to_string();
            false
        } else {
            true
        }
    };
    apply_desktop_window_visibility(core, visible && allow_show);
}

pub fn set_desktop_locked(core: &Arc<Mutex<SharedCore>>, locked: bool) {
    let h_raw = {
        let mut g = core.lock().unwrap();
        g.config.desktop_locked = locked;
        g.save_config();
        g.desktop_hwnd
    };
    if h_raw != 0 {
        let hwnd = HWND(h_raw as *mut core::ffi::c_void);
        unsafe {
            let mut ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            if locked {
                ex |= WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0;
            } else {
                ex &= !(WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0);
            }
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex as isize);
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
            let _ = PostMessageW(
                Some(hwnd),
                WM_APP_REDRAW,
                WPARAM(if locked { 2 } else { 3 }),
                LPARAM(0),
            );
        }
    }
}

fn default_desktop_pos(w: i32, h: i32) -> (i32, i32) {
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1040,
    };
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut rc as *mut _ as *mut core::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    let avail_w = (rc.right - rc.left).max(100);
    let x = rc.left + (avail_w - w) / 2;
    let y = rc.bottom - h - 22;
    (x.max(rc.left), y.max(rc.top))
}

#[inline]
fn ease_out_cubic(t: f32) -> f32 {
    let k = t.clamp(0.0, 1.0);
    1.0 - (1.0 - k).powi(3)
}

unsafe fn draw_line_geometry_pass(
    rt: &ID2D1RenderTarget,
    stroke_style: Option<&ID2D1StrokeStyle>,
    line: &CachedDeskLine,
    align: DWRITE_TEXT_ALIGNMENT,
    origin_x: f32,
    origin_y: f32,
    max_w: f32,
    font_size: f32,
    draw_scale: f32,
    line_alpha: f32,
    active_mix: f32,
    accent_rgb: u32,
    unsung_rgb: u32,
    base_brush: &ID2D1SolidColorBrush,
    accent_brush: &ID2D1SolidColorBrush,
    shadow_outer: &ID2D1SolidColorBrush,
    shadow_inner: &ID2D1SolidColorBrush,
    words: Option<&[crate::types::WordSpan]>,
    effective_ms: i64,
    outline_alpha: f32,
    shadow_alpha: f32,
) {
    if line_alpha <= 0.01 {
        return;
    }

    let mut saved_xf = windows_numerics::Matrix3x2::default();
    rt.GetTransform(&mut saved_xf);

    let s = draw_scale.clamp(0.65, 1.15);
    if (s - 1.0).abs() > 0.002 {
        let ax = match align.0 {
            x if x == DWRITE_TEXT_ALIGNMENT_CENTER.0 => origin_x + max_w * 0.5,
            x if x == DWRITE_TEXT_ALIGNMENT_TRAILING.0 => origin_x + max_w,
            _ => origin_x,
        };
        let ay = origin_y + font_size * 0.58;
        let scale_xf = windows_numerics::Matrix3x2 {
            M11: s,
            M12: 0.0,
            M21: 0.0,
            M22: s,
            M31: ax * (1.0 - s),
            M32: ay * (1.0 - s),
        };
        rt.SetTransform(&windows_numerics::Matrix3x2 {
            M11: scale_xf.M11 * saved_xf.M11 + scale_xf.M12 * saved_xf.M21,
            M12: scale_xf.M11 * saved_xf.M12 + scale_xf.M12 * saved_xf.M22,
            M21: scale_xf.M21 * saved_xf.M11 + scale_xf.M22 * saved_xf.M21,
            M22: scale_xf.M21 * saved_xf.M12 + scale_xf.M22 * saved_xf.M22,
            M31: scale_xf.M31 * saved_xf.M11 + scale_xf.M32 * saved_xf.M21 + saved_xf.M31,
            M32: scale_xf.M31 * saved_xf.M12 + scale_xf.M32 * saved_xf.M22 + saved_xf.M32,
        });
    }

    let origin = windows_numerics::Vector2 { X: origin_x, Y: origin_y };
    let eff_shadow = (shadow_alpha * line_alpha).clamp(0.0, 1.0);
    if let Some(ref halo) = line.outer_halo {
        draw_text_vector_halo(
            rt,
            line.outline_geom.as_ref(),
            halo,
            origin,
            shadow_outer,
            shadow_inner,
            outline_alpha,
            eff_shadow,
        );
    } else if let Some(ref geom) = line.outline_geom {
        let stroke_w = (font_size * 0.13).clamp(2.8, 4.8);
        draw_text_vector_outline(
            rt,
            geom,
            stroke_style,
            origin,
            stroke_w,
            shadow_outer,
            shadow_inner,
            outline_alpha,
            eff_shadow,
        );
    } else {
        draw_soft_shadow_layout(rt, &line.layout, origin, eff_shadow, shadow_outer, shadow_inner);
    }

    let mix = active_mix.clamp(0.0, 1.0);
    let preview_factor = 0.86 + 0.14 * mix;
    let fill_alpha = (line_alpha * preview_factor).clamp(0.0, 1.0);
    base_brush.SetColor(&rgb_to_d2d(unsung_rgb, fill_alpha));

    let sung_rgb = harmonize_desktop_accent(accent_rgb);
    let grad_accent = create_vertical_accent_brush(
        rt,
        sung_rgb,
        origin_y,
        origin_y + font_size * 1.25,
        fill_alpha,
    )
    .and_then(|g| g.cast::<ID2D1Brush>().ok());
    let solid_accent_base = {
        accent_brush.SetColor(&rgb_to_d2d(sung_rgb, fill_alpha));
        accent_brush.cast::<ID2D1Brush>().ok()
    };
    let accent_fill_ref = grad_accent.as_ref().or(solid_accent_base.as_ref());

    if let Some(wds) = words {
        if !wds.is_empty() {
            if let (Ok(base_b), Some(acc_b)) = (base_brush.cast::<ID2D1Brush>(), accent_fill_ref) {
                draw_karaoke_layout(
                    rt,
                    &line.layout,
                    origin,
                    &base_b,
                    acc_b,
                    sung_rgb,
                    unsung_rgb,
                    fill_alpha,
                    wds,
                    effective_ms,
                    None,
                );
                rt.SetTransform(&saved_xf);
                return;
            }
        }
    }

    if mix > 0.05 {
        if mix >= 0.99 {
            if let Some(acc_b) = accent_fill_ref {
                rt.DrawTextLayout(origin, &line.layout, acc_b, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
                rt.SetTransform(&saved_xf);
                return;
            }
        } else {
            let blended = lerp_rgb(unsung_rgb, sung_rgb, mix);
            accent_brush.SetColor(&rgb_to_d2d(blended, fill_alpha));
            rt.DrawTextLayout(origin, &line.layout, accent_brush, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
            rt.SetTransform(&saved_xf);
            return;
        }
    }
    rt.DrawTextLayout(origin, &line.layout, base_brush, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
    rt.SetTransform(&saved_xf);
}

struct SlotTarget<'a> {
    text: &'a str,
    font_size: f32,
    bold: bool,
    align: DWRITE_TEXT_ALIGNMENT,
    origin_x: f32,
    origin_y: f32,
    max_w: f32,
    words: Option<&'a [crate::types::WordSpan]>,
    is_active: bool,
    is_secondary: bool,
    target_scale: f32,
    role_tag: u8,
}

fn step_slot_animation(
    st: &mut DesktopWndState,
    slot: usize,
    target: Option<&SlotTarget<'_>>,
    doc_ver: u64,
    effective_ms: i64,
    now: Instant,
) -> bool {
    const ENTER_DUR: f32 = 0.28;
    const PROMOTE_DUR: f32 = 0.26;
    const EXIT_DUR: f32 = 0.22;

    let anim = &mut st.slot_anims[slot];
    if let Some(ref out) = anim.outgoing {
        if (now - out.started).as_secs_f32() >= EXIT_DUR {
            anim.outgoing = None;
        }
    }

    match target {
        None => {
            if anim.has_cur {
                if let Some(cached) = st.line_slots[slot].clone() {
                    anim.outgoing = Some(SlotOutgoing {
                        cached,
                        align: anim.last_draw_align,
                        origin_x: anim.last_draw_origin_x,
                        base_y: anim.last_draw_y,
                        max_w: anim.last_draw_max_w,
                        font_size: anim.last_draw_font_size,
                        scale: anim.cur_scale,
                        active_mix: anim.cur_active_mix,
                        words: anim.last_words.clone(),
                        frozen_ms: anim.last_frozen_ms,
                        started: now,
                    });
                }
                anim.has_cur = false;
                anim.cur_text.clear();
            }
            anim.outgoing.is_some()
        }
        Some(t) => {
            let text_changed = !anim.has_cur
                || anim.cur_text != t.text
                || anim.cur_doc_ver != doc_ver
                || anim.cur_role_tag != t.role_tag;

            if text_changed {
                if anim.has_cur {
                    if let Some(cached) = st.line_slots[slot].clone() {
                        anim.outgoing = Some(SlotOutgoing {
                            cached,
                            align: anim.last_draw_align,
                            origin_x: anim.last_draw_origin_x,
                            base_y: anim.last_draw_y,
                            max_w: anim.last_draw_max_w,
                            font_size: anim.last_draw_font_size,
                            scale: anim.cur_scale,
                            active_mix: anim.cur_active_mix,
                            words: anim.last_words.clone(),
                            frozen_ms: anim.last_frozen_ms,
                            started: now,
                        });
                    }
                }
                anim.has_cur = true;
                anim.cur_text = t.text.to_string();
                anim.cur_doc_ver = doc_ver;
                anim.cur_is_active = t.is_active;
                anim.cur_role_tag = t.role_tag;
                anim.enter_start = now;
                anim.enter_delay_s = if anim.outgoing.is_some() && !t.is_active { 0.04 } else { 0.0 };
                anim.promote_start = now;
                anim.from_scale = t.target_scale * 0.94;
                anim.to_scale = t.target_scale;
                let mix = if t.is_active { 1.0 } else { 0.0 };
                anim.from_active_mix = mix;
                anim.to_active_mix = mix;
            } else if anim.cur_is_active != t.is_active || (anim.to_scale - t.target_scale).abs() > 0.01 {
                anim.cur_is_active = t.is_active;
                anim.promote_start = now;
                anim.from_scale = anim.cur_scale;
                anim.to_scale = t.target_scale;
                anim.from_active_mix = anim.cur_active_mix;
                anim.to_active_mix = if t.is_active { 1.0 } else { 0.0 };
            }

            anim.last_draw_origin_x = t.origin_x;
            anim.last_draw_y = t.origin_y;
            anim.last_draw_max_w = t.max_w;
            anim.last_draw_font_size = t.font_size;
            anim.last_draw_align = t.align;
            anim.last_words = t.words.map(|w| w.to_vec());
            anim.last_frozen_ms = effective_ms;

            let enter_elapsed = ((now - anim.enter_start).as_secs_f32() - anim.enter_delay_s).max(0.0);
            let enter_t = (enter_elapsed / ENTER_DUR).clamp(0.0, 1.0);
            let enter_ease = ease_out_cubic(enter_t);
            anim.cur_alpha = enter_ease;
            anim.cur_dy = (1.0 - enter_ease) * if t.is_active { 11.0 } else { 8.0 };

            let promo_elapsed = (now - anim.promote_start).as_secs_f32();
            let promo_t = (promo_elapsed / PROMOTE_DUR).clamp(0.0, 1.0);
            let promo_ease = ease_out_cubic(promo_t);
            anim.cur_scale = anim.from_scale + (anim.to_scale - anim.from_scale) * promo_ease;
            anim.cur_active_mix =
                anim.from_active_mix + (anim.to_active_mix - anim.from_active_mix) * promo_ease;

            (enter_t < 1.0) || (promo_t < 1.0) || anim.outgoing.is_some()
        }
    }
}

unsafe fn render_slot_animated(
    st: &mut DesktopWndState,
    slot: usize,
    target: Option<&SlotTarget<'_>>,
    rt: &ID2D1RenderTarget,
    dw: &IDWriteFactory,
    d2d: Option<&ID2D1Factory1>,
    base_brush: &ID2D1SolidColorBrush,
    accent_brush: &ID2D1SolidColorBrush,
    accent_rgb: u32,
    pause_dim: f32,
    outline_alpha: f32,
    shadow_alpha: f32,
    effective_ms: i64,
    now: Instant,
) {
    let stroke_style = st.outline_stroke.clone();
    let shadow_outer = st.brushes.as_ref().unwrap().shadow_outer.clone();
    let shadow_inner = st.brushes.as_ref().unwrap().shadow_inner.clone();

    if let Some(ref out) = st.slot_anims[slot].outgoing.clone() {
        let t = ((now - out.started).as_secs_f32() / 0.22).clamp(0.0, 1.0);
        let ease = ease_out_cubic(t);
        let out_alpha = (1.0 - ease) * pause_dim;
        let out_y = out.base_y - 11.0 * ease;
        let out_scale = out.scale * (1.0 - 0.04 * ease);
        let out_unsung = lerp_rgb(0xDCE4F2, 0xF6F8FC, out.active_mix);
        draw_line_geometry_pass(
            rt,
            stroke_style.as_ref(),
            &out.cached,
            out.align,
            out.origin_x,
            out_y,
            out.max_w,
            out.font_size,
            out_scale,
            out_alpha,
            out.active_mix,
            accent_rgb,
            out_unsung,
            base_brush,
            accent_brush,
            &shadow_outer,
            &shadow_inner,
            out.words.as_deref(),
            out.frozen_ms,
            outline_alpha,
            shadow_alpha,
        );
    }

    if let Some(t) = target {
        let Some((layout, outline_geom, outer_halo)) =
            st.get_or_build_line(slot, dw, d2d, t.text, t.font_size, t.bold, t.align, t.max_w)
        else {
            return;
        };
        let cached = CachedDeskLine {
            key: DeskLineCacheKey {
                text: t.text.to_string(),
                max_w_q: (t.max_w * 4.0).round() as u32,
                font_sz_q: (t.font_size * 10.0).round() as u32,
                bold: t.bold,
                align_val: t.align.0,
            },
            layout,
            outline_geom,
            outer_halo,
        };
        let anim = &st.slot_anims[slot];
        let alpha = (anim.cur_alpha * pause_dim).clamp(0.0, 1.0);
        let y = t.origin_y + anim.cur_dy;
        let unsung = if t.is_secondary {
            0xE8EFFA
        } else {
            lerp_rgb(0xDCE4F2, 0xF6F8FC, anim.cur_active_mix)
        };
        draw_line_geometry_pass(
            rt,
            stroke_style.as_ref(),
            &cached,
            t.align,
            t.origin_x,
            y,
            t.max_w,
            t.font_size,
            anim.cur_scale,
            alpha,
            anim.cur_active_mix,
            accent_rgb,
            unsung,
            base_brush,
            accent_brush,
            &shadow_outer,
            &shadow_inner,
            t.words,
            effective_ms,
            outline_alpha,
            shadow_alpha,
        );
    }
}

unsafe fn render_desktop(st: &mut DesktopWndState) {
    if !IsWindowVisible(st.hwnd).as_bool() {
        let _ = KillTimer(Some(st.hwnd), TIMER_TICK_ID);
        st.is_animating = false;
        st.hi_res_timer.set_active(false);
        return;
    }

    let mut crc = RECT::default();
    if GetClientRect(st.hwnd, &mut crc).is_err() {
        st.is_animating = false;
        st.hi_res_timer.set_active(false);
        return;
    }
    let px_w = crc.right - crc.left;
    let px_h = crc.bottom - crc.top;
    if !st.ensure_surface(px_w, px_h) {
        st.is_animating = false;
        st.hi_res_timer.set_active(false);
        return;
    }

    let dpi = GetDpiForWindow(st.hwnd).max(96) as f32;
    let scale = dpi / 96.0;
    let dip_w = px_w as f32 / scale;
    let dip_h = px_h as f32 / scale;

    let (
        cfg,
        accent_rgb,
        state,
        effective_ms,
        track_label,
        is_instrumental,
        doc_ver,
        active_idx,
        cur_line,
        next_line,
        next_wake_ms,
    ) = {
        let g = st.core.lock().unwrap();
        let active_idx = g.active_line_index();
        let cur = active_idx.and_then(|i| g.doc.lines.get(i).cloned());
        let nxt = match active_idx {
            Some(i) => g.doc.lines.get(i + 1).cloned(),
            None => g.doc.lines.first().cloned(),
        };
        let eff = g.effective_ms();
        let next_ts = nxt.as_ref().map(|l| l.time_ms - eff).filter(|&d| d > 0);
        let label = if !g.track.title.is_empty() {
            if g.track.artist.is_empty() {
                g.track.title.clone()
            } else {
                format!("{} - {}", g.track.title, g.track.artist)
            }
        } else {
            "JRiver 中文歌词".to_string()
        };
        (
            g.config.clone(),
            g.resolved_accent_rgb(),
            g.clock.state,
            eff,
            label,
            g.doc.is_instrumental,
            g.doc_version,
            active_idx,
            cur,
            nxt,
            next_ts,
        )
    };

    if !cfg.desktop_enabled {
        st.is_animating = false;
        st.hi_res_timer.set_active(false);
        return;
    }
    st.is_locked = cfg.desktop_locked;
    if st.is_locked {
        st.hovered = false;
        st.hover_btn = None;
    }

    let Some(dw) = ui_dwrite_factory() else { return; };
    let d2d_factory = ui_d2d_factory();
    if st.outline_stroke.is_none() {
        if let Some(ref f) = d2d_factory {
            st.outline_stroke = create_round_stroke_style(f);
        }
    }
    if st.btn_fmt.is_none() {
        let fmt = create_single_line_format(&dw, 10.8, false, true);
        if let Some(ref f) = fmt {
            let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        }
        st.btn_fmt = fmt;
    }

    let in_interlude = !is_instrumental
        && cur_line.as_ref().map_or(false, |cl| {
            next_line
                .as_ref()
                .map_or(false, |nl| nl.time_ms - cl.end_ms > 4500 && effective_ms > cl.end_ms + 300)
        });

    let now = Instant::now();
    let raw_dt = (now - st.last_anim_time).as_secs_f32();
    st.last_anim_time = now;
    // Prevent jump on first animation frame after idle
    let dt = if st.is_animating { raw_dt.clamp(0.001, 0.033) } else { 0.016 };

    let want_bar = st.hovered && !cfg.desktop_locked;
    let target_hover = if want_bar { 1.0f32 } else { 0.0f32 };
    let mut animating_hover = false;
    let hdiff = target_hover - st.hover_anim;
    if hdiff.abs() > 0.01 {
        let alpha = 1.0 - (-16.0 * dt).exp();
        st.hover_anim = (st.hover_anim + hdiff * alpha).clamp(0.0, 1.0);
        animating_hover = true;
    } else {
        st.hover_anim = target_hover;
    }
    let bar_alpha = st.hover_anim;
    let show_bar = bar_alpha > 0.02;

    let effective_cur = if in_interlude { None } else { cur_line.clone() };
    let has_karaoke_now = cfg.enable_karaoke
        && effective_cur
            .as_ref()
            .map_or(false, |l| !l.words.is_empty() && effective_ms <= l.end_ms + 80);
    let tick_step_ms = if cfg.perf_mode == PerfMode::Eco { 16 } else { 8 };
    let karaoke_tick = if has_karaoke_now { effective_ms / tick_step_ms } else { -1 };

    let text_top = 42.0f32;
    let pad_x = 18.0f32;
    let avail_w = (dip_w - pad_x * 2.0).max(120.0);
    let font_size = cfg.desktop_font_size.clamp(20.0, 48.0);
    let sub_size = (font_size * 0.62).max(13.0);

    let inst_msg = if is_instrumental {
        format!("♪  {}  （纯音乐）", track_label)
    } else {
        String::new()
    };
    let interlude_msg = if in_interlude {
        format!("♪  {}", track_label)
    } else {
        String::new()
    };
    let sec_text = effective_cur
        .as_ref()
        .and_then(|l| format_secondary_line(l, &cfg))
        .map(|s| s.replace('\n', "  /  "));

    let mut slot0_target: Option<SlotTarget<'_>> = None;
    let mut slot1_target: Option<SlotTarget<'_>> = None;

    if is_instrumental {
        slot0_target = Some(SlotTarget {
            text: &inst_msg,
            font_size: font_size * 0.88,
            bold: true,
            align: DWRITE_TEXT_ALIGNMENT_CENTER,
            origin_x: pad_x,
            origin_y: text_top + 10.0,
            max_w: avail_w,
            words: None,
            is_active: true,
            is_secondary: false,
            target_scale: 1.0,
            role_tag: 1,
        });
    } else if in_interlude {
        slot0_target = Some(SlotTarget {
            text: &interlude_msg,
            font_size: font_size * 0.88,
            bold: true,
            align: DWRITE_TEXT_ALIGNMENT_CENTER,
            origin_x: pad_x,
            origin_y: text_top,
            max_w: avail_w,
            words: None,
            is_active: false,
            is_secondary: false,
            target_scale: 1.0,
            role_tag: 1,
        });
        if let Some(ref nl) = next_line {
            slot1_target = Some(SlotTarget {
                text: &nl.text,
                font_size: sub_size,
                bold: false,
                align: DWRITE_TEXT_ALIGNMENT_CENTER,
                origin_x: pad_x,
                origin_y: text_top + font_size * 1.32,
                max_w: avail_w,
                words: None,
                is_active: false,
                is_secondary: true,
                target_scale: 1.0,
                role_tag: 2,
            });
        }
    } else {
        match cfg.desktop_layout {
            DesktopLayoutMode::SingleLine => {
                let primary = effective_cur.as_ref().map(|l| l.text.as_str()).unwrap_or(&track_label);
                let wds = effective_cur.as_ref().filter(|_| cfg.enable_karaoke).map(|l| l.words.as_slice());
                slot0_target = Some(SlotTarget {
                    text: primary,
                    font_size,
                    bold: true,
                    align: DWRITE_TEXT_ALIGNMENT_CENTER,
                    origin_x: pad_x,
                    origin_y: text_top + 4.0,
                    max_w: avail_w,
                    words: wds,
                    is_active: effective_cur.is_some(),
                    is_secondary: false,
                    target_scale: 1.0,
                    role_tag: 1,
                });
            }
            DesktopLayoutMode::Centered => {
                let primary = effective_cur.as_ref().map(|l| l.text.as_str()).unwrap_or(&track_label);
                let wds = effective_cur.as_ref().filter(|_| cfg.enable_karaoke).map(|l| l.words.as_slice());
                slot0_target = Some(SlotTarget {
                    text: primary,
                    font_size,
                    bold: true,
                    align: DWRITE_TEXT_ALIGNMENT_CENTER,
                    origin_x: pad_x,
                    origin_y: text_top,
                    max_w: avail_w,
                    words: wds,
                    is_active: effective_cur.is_some(),
                    is_secondary: false,
                    target_scale: 1.0,
                    role_tag: 1,
                });
                if let Some(ref stxt) = sec_text {
                    slot1_target = Some(SlotTarget {
                        text: stxt,
                        font_size: sub_size,
                        bold: false,
                        align: DWRITE_TEXT_ALIGNMENT_CENTER,
                        origin_x: pad_x,
                        origin_y: text_top + font_size * 1.32,
                        max_w: avail_w,
                        words: None,
                        is_active: false,
                        is_secondary: true,
                        target_scale: 1.0,
                        role_tag: 2,
                    });
                } else if let Some(ref nl) = next_line {
                    slot1_target = Some(SlotTarget {
                        text: &nl.text,
                        font_size: sub_size,
                        bold: false,
                        align: DWRITE_TEXT_ALIGNMENT_CENTER,
                        origin_x: pad_x,
                        origin_y: text_top + font_size * 1.32,
                        max_w: avail_w,
                        words: None,
                        is_active: false,
                        is_secondary: true,
                        target_scale: 1.0,
                        role_tag: 2,
                    });
                }
            }
            DesktopLayoutMode::Staggered => {
                if let Some(ref stxt) = sec_text {
                    let primary = effective_cur.as_ref().map(|l| l.text.as_str()).unwrap_or(&track_label);
                    let wds = effective_cur.as_ref().filter(|_| cfg.enable_karaoke).map(|l| l.words.as_slice());
                    slot0_target = Some(SlotTarget {
                        text: primary,
                        font_size,
                        bold: true,
                        align: DWRITE_TEXT_ALIGNMENT_CENTER,
                        origin_x: pad_x,
                        origin_y: text_top,
                        max_w: avail_w,
                        words: wds,
                        is_active: effective_cur.is_some(),
                        is_secondary: false,
                        target_scale: 1.0,
                        role_tag: 1,
                    });
                    slot1_target = Some(SlotTarget {
                        text: stxt,
                        font_size: sub_size,
                        bold: false,
                        align: DWRITE_TEXT_ALIGNMENT_CENTER,
                        origin_x: pad_x,
                        origin_y: text_top + font_size * 1.32,
                        max_w: avail_w,
                        words: None,
                        is_active: false,
                        is_secondary: true,
                        target_scale: 1.0,
                        role_tag: 2,
                    });
                } else if let (Some(idx), Some(ref cl)) = (active_idx, &effective_cur) {
                    let top_active = idx % 2 == 0;
                    let row1_y = text_top;
                    let row2_y = text_top + font_size * 1.28;
                    let cur_wds = if cfg.enable_karaoke { Some(cl.words.as_slice()) } else { None };
                    if top_active {
                        slot0_target = Some(SlotTarget {
                            text: &cl.text,
                            font_size,
                            bold: true,
                            align: DWRITE_TEXT_ALIGNMENT_LEADING,
                            origin_x: pad_x,
                            origin_y: row1_y,
                            max_w: avail_w * 0.92,
                            words: cur_wds,
                            is_active: true,
                            is_secondary: false,
                            target_scale: 1.0,
                            role_tag: 1,
                        });
                        if let Some(ref nl) = next_line {
                            slot1_target = Some(SlotTarget {
                                text: &nl.text,
                                font_size,
                                bold: true,
                                align: DWRITE_TEXT_ALIGNMENT_TRAILING,
                                origin_x: pad_x + avail_w * 0.08,
                                origin_y: row2_y,
                                max_w: avail_w * 0.92,
                                words: None,
                                is_active: false,
                                is_secondary: false,
                                target_scale: 0.80,
                                role_tag: 1,
                            });
                        }
                    } else {
                        if let Some(ref nl) = next_line {
                            slot0_target = Some(SlotTarget {
                                text: &nl.text,
                                font_size,
                                bold: true,
                                align: DWRITE_TEXT_ALIGNMENT_LEADING,
                                origin_x: pad_x,
                                origin_y: row1_y,
                                max_w: avail_w * 0.92,
                                words: None,
                                is_active: false,
                                is_secondary: false,
                                target_scale: 0.80,
                                role_tag: 1,
                            });
                        }
                        slot1_target = Some(SlotTarget {
                            text: &cl.text,
                            font_size,
                            bold: true,
                            align: DWRITE_TEXT_ALIGNMENT_TRAILING,
                            origin_x: pad_x + avail_w * 0.08,
                            origin_y: row2_y,
                            max_w: avail_w * 0.92,
                            words: cur_wds,
                            is_active: true,
                            is_secondary: false,
                            target_scale: 1.0,
                            role_tag: 1,
                        });
                    }
                } else {
                    slot0_target = Some(SlotTarget {
                        text: &track_label,
                        font_size,
                        bold: true,
                        align: DWRITE_TEXT_ALIGNMENT_CENTER,
                        origin_x: pad_x,
                        origin_y: text_top,
                        max_w: avail_w,
                        words: None,
                        is_active: false,
                        is_secondary: false,
                        target_scale: 1.0,
                        role_tag: 1,
                    });
                    if let Some(ref nl) = next_line {
                        slot1_target = Some(SlotTarget {
                            text: &nl.text,
                            font_size: sub_size,
                            bold: false,
                            align: DWRITE_TEXT_ALIGNMENT_CENTER,
                            origin_x: pad_x,
                            origin_y: text_top + font_size * 1.32,
                            max_w: avail_w,
                            words: None,
                            is_active: false,
                            is_secondary: true,
                            target_scale: 1.0,
                            role_tag: 2,
                        });
                    }
                }
            }
        }
    }

    let anim0 = step_slot_animation(st, 0, slot0_target.as_ref(), doc_ver, effective_ms, now);
    let anim1 = step_slot_animation(st, 1, slot1_target.as_ref(), doc_ver, effective_ms, now);
    let animating_now = animating_hover || anim0 || anim1;

    let slot_key = |idx: usize| -> u32 {
        let a = &st.slot_anims[idx];
        ((a.cur_alpha * 100.0).round() as u32)
            ^ (((a.cur_scale * 200.0).round() as u32) << 8)
            ^ (((a.cur_active_mix * 100.0).round() as u32) << 18)
    };
    let out_key = |idx: usize| -> u32 {
        match st.slot_anims[idx].outgoing {
            Some(ref o) => ((now - o.started).as_secs_f32() * 120.0).round() as u32 + 1,
            None => 0,
        }
    };

    let layout_id = match cfg.desktop_layout {
        DesktopLayoutMode::Staggered => 0,
        DesktopLayoutMode::Centered => 1,
        DesktopLayoutMode::SingleLine => 2,
    };
    let sec_mode_id = match cfg.secondary_mode {
        SecondaryTextMode::TransFirst => 0,
        SecondaryTextMode::TransOnly => 1,
        SecondaryTextMode::RomaOnly => 2,
        SecondaryTextMode::Both => 3,
        SecondaryTextMode::Hidden => 4,
    };
    let backdrop_mode_id = match cfg.desktop_backdrop_mode {
        DesktopBackdropMode::Off => 0,
        DesktopBackdropMode::HoverOnly => 1,
        DesktopBackdropMode::Always => 2,
    };
    let perf_mode_id = match cfg.perf_mode {
        PerfMode::Eco => 0,
        PerfMode::Balanced => 1,
        PerfMode::Ultra => 2,
    };
    let frame_key = DeskFrameKey {
        px_w,
        px_h,
        dpi_q: dpi as u32,
        state: state as i32,
        is_locked: cfg.desktop_locked,
        hover_anim_q: (bar_alpha * 100.0).round() as u32,
        hover_btn_id: st.hover_btn.map_or(-1, |b| b as i32),
        accent_rgb,
        backdrop_mode: backdrop_mode_id,
        perf_mode: perf_mode_id,
        layout_id,
        font_sz_q: (cfg.desktop_font_size * 10.0).round() as u32,
        sec_mode_id,
        doc_ver,
        active_idx: active_idx.map_or(-1, |i| i as i32),
        in_interlude,
        slot0_anim_q: slot_key(0),
        slot1_anim_q: slot_key(1),
        slot0_out_q: out_key(0),
        slot1_out_q: out_key(1),
        karaoke_tick,
        offset_preview: st.adjusting_offset_preview,
        track_label: track_label.clone(),
    };

    if st.last_frame.as_ref() == Some(&frame_key) {
        schedule_desktop_timer(st, state, cfg.perf_mode, has_karaoke_now, animating_now, next_wake_ms);
        return;
    }
    st.last_frame = Some(frame_key);

    let (d2d_dc, swap_chain, brushes) = match (&st.gpu, &st.brushes) {
        (Some(g), Some(b)) => (g.d2d_dc.clone(), g.swap_chain.clone(), b),
        _ => return,
    };
    let rt = cast_d2d_dc_to_rt(&d2d_dc);

    let pause_dim = if state == PlaybackState::Paused { 0.72 } else { 1.0 };
    let backdrop_alpha = match cfg.desktop_backdrop_mode {
        DesktopBackdropMode::Off => 0.0,
        DesktopBackdropMode::HoverOnly => bar_alpha,
        DesktopBackdropMode::Always => 1.0,
    };
    brushes.pill_bg.SetOpacity(0.88 * bar_alpha);
    brushes.pill_border.SetOpacity(0.16 * bar_alpha);
    brushes.btn_bg.SetOpacity(0.08 * bar_alpha);
    brushes.btn_hover.SetOpacity(0.24 * bar_alpha);
    brushes.btn_fg.SetOpacity(0.96 * bar_alpha);

    rt.SetDpi(dpi, dpi);
    rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
    rt.BeginDraw();
    rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));

    st.buttons.clear();
    if backdrop_alpha > 0.02 {
        let cap = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: 1.5,
                top: 1.5,
                right: dip_w - 1.5,
                bottom: dip_h - 1.5,
            },
            radiusX: 18.0,
            radiusY: 18.0,
        };
        if let Some((cap_fill, cap_border)) =
            create_capsule_glass_brushes(&rt, 1.5, dip_h - 1.5, backdrop_alpha)
        {
            rt.FillRoundedRectangle(&cap, &cap_fill);
            rt.DrawRoundedRectangle(&cap, &cap_border, 1.0, None);
        } else {
            brushes.pill_bg.SetOpacity(0.75 * backdrop_alpha);
            rt.FillRoundedRectangle(&cap, &brushes.pill_bg);
            brushes.pill_bg.SetOpacity(0.88 * bar_alpha);
        }
    }

    if let Some(off_ms) = st.adjusting_offset_preview {
        let hud_text = if off_ms > 0 {
            format!("歌词提前 {:+.2}s", off_ms as f64 / 1000.0)
        } else if off_ms < 0 {
            format!("歌词延后 {:+.2}s", off_ms as f64 / 1000.0)
        } else {
            "歌词偏移 0.00s".to_string()
        };
        let hud_w = 180.0f32.min(dip_w - 20.0);
        let hud_h = 28.0f32;
        let hx = (dip_w - hud_w) * 0.5;
        let hy = 6.0f32;
        let hrect = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F { left: hx, top: hy, right: hx + hud_w, bottom: hy + hud_h },
            radiusX: 14.0,
            radiusY: 14.0,
        };
        brushes.pill_bg.SetOpacity(0.90);
        brushes.btn_fg.SetOpacity(0.98);
        rt.FillRoundedRectangle(&hrect, &brushes.pill_bg);
        rt.DrawRoundedRectangle(&hrect, &brushes.accent, 1.2, None);
        if let Some(ref fmt) = st.btn_fmt {
            if let Some(hl) = create_text_layout(&dw, &hud_text, fmt, hud_w, hud_h) {
                rt.DrawTextLayout(
                    windows_numerics::Vector2 { X: hx, Y: hy },
                    &hl,
                    &brushes.btn_fg,
                    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                );
            }
        }
    } else if show_bar {
        // Top-centered 30px rounded capsule floating toolbar cleanly above reserved text_top = 42.0
        let specs: &[(DeskBtnKind, &str, f32)] = &[
            (DeskBtnKind::Prev, "", 26.0),
            (DeskBtnKind::PlayPause, "", 28.0),
            (DeskBtnKind::Next, "", 26.0),
            (DeskBtnKind::FontDown, "A-", 28.0),
            (DeskBtnKind::FontUp, "A+", 28.0),
            (DeskBtnKind::Search, "换歌词", 58.0),
            (DeskBtnKind::Lock, "锁定", 46.0),
            (DeskBtnKind::Hide, "", 26.0),
        ];
        let div_indices = [3usize, 5usize];
        let content_w: f32 = specs.iter().map(|s| s.2).sum::<f32>()
            + ((specs.len() - 1) as f32) * 3.0
            + (div_indices.len() as f32) * 8.0;
        let bar_pad_x = 8.0f32;
        let pill_w = (content_w + bar_pad_x * 2.0).min(dip_w - 16.0);
        let pill_h = 30.0f32;
        let pill_x = (dip_w - pill_w) * 0.5;
        let pill_y = 6.0f32;

        let pill_rect = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: pill_x,
                top: pill_y,
                right: pill_x + pill_w,
                bottom: pill_y + pill_h,
            },
            radiusX: 15.0,
            radiusY: 15.0,
        };
        rt.FillRoundedRectangle(&pill_rect, &brushes.pill_bg);
        rt.DrawRoundedRectangle(&pill_rect, &brushes.pill_border, 1.0, None);

        let bh = 22.0f32;
        let by = pill_y + (pill_h - bh) * 0.5;
        let mut bx = pill_x + bar_pad_x;

        let draw_btn = |buttons: &mut Vec<DeskBtn>, kind: DeskBtnKind, label: &str, r: D2D_RECT_F| {
            buttons.push(DeskBtn { kind, rect: r });
            let rr = D2D1_ROUNDED_RECT { rect: r, radiusX: 11.0, radiusY: 11.0 };
            if st.hover_btn == Some(kind) {
                rt.FillRoundedRectangle(&rr, &brushes.btn_hover);
            } else {
                rt.FillRoundedRectangle(&rr, &brushes.btn_bg);
            }

            let icon_opt = match kind {
                DeskBtnKind::Prev => Some(VectorIcon::Prev),
                DeskBtnKind::PlayPause => Some(if state == PlaybackState::Playing {
                    VectorIcon::Pause
                } else {
                    VectorIcon::Play
                }),
                DeskBtnKind::Next => Some(VectorIcon::Next),
                DeskBtnKind::Hide => Some(VectorIcon::Close),
                _ => None,
            };

            if let Some(icon) = icon_opt {
                if let Some(ref f) = d2d_factory {
                    let mid_x = (r.left + r.right) * 0.5;
                    let mid_y = (r.top + r.bottom) * 0.5;
                    let ir = D2D_RECT_F {
                        left: mid_x - 6.0,
                        top: mid_y - 5.5,
                        right: mid_x + 6.0,
                        bottom: mid_y + 5.5,
                    };
                    draw_vector_icon(&rt, f, icon, ir, &brushes.btn_fg);
                }
                return;
            }

            let text_dx = if kind == DeskBtnKind::Lock || kind == DeskBtnKind::Search {
                if let Some(ref f) = d2d_factory {
                    let ico = if kind == DeskBtnKind::Lock {
                        VectorIcon::Lock
                    } else {
                        VectorIcon::Search
                    };
                    let ir = D2D_RECT_F {
                        left: r.left + 4.5,
                        top: r.top + 5.0,
                        right: r.left + 15.5,
                        bottom: r.bottom - 5.0,
                    };
                    draw_vector_icon(&rt, f, ico, ir, &brushes.btn_fg);
                }
                11.0
            } else {
                0.0
            };

            if let Some(ref fmt) = st.btn_fmt {
                if let Some(layout) = create_text_layout(&dw, label, fmt, r.right - r.left - text_dx, r.bottom - r.top) {
                    rt.DrawTextLayout(
                        windows_numerics::Vector2 { X: r.left + text_dx, Y: r.top },
                        &layout,
                        &brushes.btn_fg,
                        D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                    );
                }
            }
        };

        for (i, &(kind, label, bw)) in specs.iter().enumerate() {
            if div_indices.contains(&i) {
                let dx = bx + 2.5;
                rt.DrawLine(
                    windows_numerics::Vector2 { X: dx, Y: by + 4.0 },
                    windows_numerics::Vector2 { X: dx, Y: by + bh - 4.0 },
                    &brushes.pill_border,
                    1.0,
                    None,
                );
                bx += 8.0;
            }
            if bx + bw > pill_x + pill_w - 4.0 {
                break;
            }
            draw_btn(
                &mut st.buttons,
                kind,
                label,
                D2D_RECT_F { left: bx, top: by, right: bx + bw, bottom: by + bh },
            );
            bx += bw + 3.0;
        }
    }

    let outline_alpha = if backdrop_alpha > 0.35 { 0.64 } else { 0.88 };
    let shadow_alpha = if backdrop_alpha > 0.35 { 0.68 } else { 1.0 };
    let wb = brushes.white.clone();
    let ab = brushes.accent.clone();
    let d2d_ref = d2d_factory.as_ref();

    render_slot_animated(
        st, 0, slot0_target.as_ref(), &rt, &dw, d2d_ref, &wb, &ab, accent_rgb,
        pause_dim, outline_alpha, shadow_alpha, effective_ms, now,
    );
    render_slot_animated(
        st, 1, slot1_target.as_ref(), &rt, &dw, d2d_ref, &wb, &ab, accent_rgb,
        pause_dim, outline_alpha, shadow_alpha * 0.90, effective_ms, now,
    );

    let hr_end = rt.EndDraw(None, None);
    let hr_present = swap_chain.Present(0, DXGI_PRESENT(0));
    if hr_end.is_err()
        || hr_present == DXGI_ERROR_DEVICE_REMOVED
        || hr_present == DXGI_ERROR_DEVICE_RESET
        || hr_present == D2DERR_RECREATE_TARGET
        || hr_present.is_err()
    {
        st.invalidate_gpu();
        let _ = InvalidateRect(Some(st.hwnd), None, false);
        return;
    }

    schedule_desktop_timer(st, state, cfg.perf_mode, has_karaoke_now, animating_now, next_wake_ms);
}

unsafe fn schedule_desktop_timer(
    st: &mut DesktopWndState,
    state: PlaybackState,
    perf_mode: PerfMode,
    karaoke_active: bool,
    animating_now: bool,
    next_wake_ms: Option<i64>,
) {
    let _ = KillTimer(Some(st.hwnd), TIMER_TICK_ID);
    let need_high_freq = animating_now || (state == PlaybackState::Playing && karaoke_active);
    st.is_animating = animating_now;
    st.hi_res_timer.set_active(need_high_freq);
    if need_high_freq {
        let interval_ms = if animating_now {
            16
        } else {
            match perf_mode {
                PerfMode::Eco => 20,
                PerfMode::Balanced | PerfMode::Ultra => 16,
            }
        };
        let _ = SetTimer(Some(st.hwnd), TIMER_TICK_ID, interval_ms, None);
    } else if state == PlaybackState::Playing {
        if let Some(wait_ms) = next_wake_ms {
            let capped = (wait_ms as u32).clamp(20, 4000);
            let _ = SetTimer(Some(st.hwnd), TIMER_TICK_ID, capped, None);
        }
    }
}

unsafe fn show_desktop_context_menu(st: &DesktopWndState, screen_x: i32, screen_y: i32) {
    let menu = CreatePopupMenu().unwrap_or_default();
    if menu.is_invalid() {
        return;
    }
    let cfg = { st.core.lock().unwrap().config.clone() };
    let add = |id: u32, text: &str, checked: bool| {
        let w = to_wide_null(text);
        let flags = MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED };
        let _ = AppendMenuW(menu, flags, id as usize, PCWSTR(w.as_ptr()));
    };
    add(CMD_OPEN_PANEL, "打开完整歌词面板", false);
    add(CMD_SEARCH, "搜索 / 切换歌词...", false);
    add(CMD_LOCK, "锁定桌面歌词（鼠标穿透，热键 Ctrl+Alt+L）", cfg.desktop_locked);
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    add(CMD_LAYOUT_NEXT, &format!("桌面布局：{}（点击切换）", cfg.desktop_layout.label()), false);
    add(CMD_SEC_NEXT, &format!("译文/音译：{}（点击切换）", cfg.secondary_mode.label()), cfg.show_translation);
    add(CMD_ACCENT_NEXT, &format!("高亮配色：{}（点击切换）", cfg.accent_preset.label()), false);
    add(CMD_TOGGLE_BACKDROP, &format!("背景底托：{}（点击切换）", cfg.desktop_backdrop_mode.label()), cfg.desktop_backdrop_mode != DesktopBackdropMode::Off);
    add(CMD_TOGGLE_KARAOKE, "逐字卡拉OK高亮", cfg.enable_karaoke);
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    add(CMD_OFFSET_EARLIER_100, "提前 0.1 秒", false);
    add(CMD_OFFSET_LATER_100, "延后 0.1 秒", false);
    add(CMD_OFFSET_EARLIER_500, "提前 0.5 秒", false);
    add(CMD_OFFSET_LATER_500, "延后 0.5 秒", false);
    add(CMD_OFFSET_RESET, "重置时间偏移", false);
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    add(CMD_FONT_UP, "增大字号", false);
    add(CMD_FONT_DOWN, "减小字号", false);
    add(CMD_RESET_POS, "恢复默认底部居中位置", false);
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    add(CMD_HIDE, "隐藏桌面歌词（热键 Ctrl+Alt+D）", false);

    let _ = SetForegroundWindow(st.hwnd);
    let cmd = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_RIGHTBUTTON,
        screen_x,
        screen_y,
        None,
        st.hwnd,
        None,
    );
    let _ = DestroyMenu(menu);
    if cmd.0 != 0 {
        handle_desktop_cmd(st, cmd.0 as u32);
    }
}

unsafe fn handle_desktop_cmd(st: &DesktopWndState, cmd: u32) {
    match cmd {
        CMD_OPEN_PANEL => st.core.lock().unwrap().post_host_action(HOST_ACTION_OPEN_PANEL, 0),
        CMD_SEARCH => st.core.lock().unwrap().post_host_action(HOST_ACTION_OPEN_SEARCH, 0),
        CMD_LOCK => set_desktop_locked(&st.core, true),
        CMD_LAYOUT_NEXT => {
            {
                let mut g = st.core.lock().unwrap();
                let next = g.config.desktop_layout.next();
                g.config.desktop_layout = next;
                g.save_config();
            }
            sync_desktop_window_size(&st.core, st.hwnd, None);
            st.core.lock().unwrap().notify_windows_redraw();
        }
        CMD_SEC_NEXT => {
            let mut g = st.core.lock().unwrap();
            let next = g.config.secondary_mode.next();
            g.config.secondary_mode = next;
            g.config.show_translation = next != SecondaryTextMode::Hidden;
            g.save_config();
            g.notify_windows_redraw();
        }
        CMD_ACCENT_NEXT => {
            let mut g = st.core.lock().unwrap();
            let next = g.config.accent_preset.next();
            g.config.accent_preset = next;
            g.save_config();
            g.notify_windows_redraw();
        }
        CMD_TOGGLE_BACKDROP => {
            let mut g = st.core.lock().unwrap();
            let next = g.config.desktop_backdrop_mode.next();
            g.config.desktop_backdrop_mode = next;
            g.config.desktop_backdrop = next != DesktopBackdropMode::Off;
            g.save_config();
            g.notify_windows_redraw();
        }
        CMD_TOGGLE_KARAOKE => {
            let mut g = st.core.lock().unwrap();
            g.config.enable_karaoke = !g.config.enable_karaoke;
            g.save_config();
            g.notify_windows_redraw();
        }
        CMD_OFFSET_EARLIER_100 => st.core.lock().unwrap().adjust_offset(100),
        CMD_OFFSET_LATER_100 => st.core.lock().unwrap().adjust_offset(-100),
        CMD_OFFSET_EARLIER_500 => st.core.lock().unwrap().adjust_offset(500),
        CMD_OFFSET_LATER_500 => st.core.lock().unwrap().adjust_offset(-500),
        CMD_OFFSET_RESET => st.core.lock().unwrap().reset_offset(),
        CMD_FONT_UP => {
            {
                let mut g = st.core.lock().unwrap();
                g.config.desktop_font_size = (g.config.desktop_font_size + 2.0).min(48.0);
                g.save_config();
            }
            sync_desktop_window_size(&st.core, st.hwnd, None);
            st.core.lock().unwrap().notify_windows_redraw();
        }
        CMD_FONT_DOWN => {
            {
                let mut g = st.core.lock().unwrap();
                g.config.desktop_font_size = (g.config.desktop_font_size - 2.0).max(20.0);
                g.save_config();
            }
            sync_desktop_window_size(&st.core, st.hwnd, None);
            st.core.lock().unwrap().notify_windows_redraw();
        }
        CMD_RESET_POS => {
            let scale = GetDpiForWindow(st.hwnd).max(96) as f32 / 96.0;
            let (w_px, h_px) = {
                let mut g = st.core.lock().unwrap();
                g.config.desktop_width = 880;
                let h_dip = required_desktop_dip_height(&g.config);
                ((880.0 * scale).round() as i32, (h_dip * scale).round() as i32)
            };
            let (dx, dy) = default_desktop_pos(w_px, h_px);
            let _ = SetWindowPos(st.hwnd, Some(HWND_TOPMOST), dx, dy, w_px, h_px, SWP_NOACTIVATE);
            let mut g = st.core.lock().unwrap();
            g.config.desktop_x = Some(dx);
            g.config.desktop_y = Some(dy);
            g.save_config();
            g.notify_windows_redraw();
        }
        CMD_HIDE => set_desktop_visible(&st.core, false),
        _ => {}
    }
}

unsafe fn hit_button(st: &DesktopWndState, x_px: i32, y_px: i32) -> Option<DeskBtnKind> {
    let dpi = GetDpiForWindow(st.hwnd).max(96) as f32;
    let s = dpi / 96.0;
    let x = x_px as f32 / s;
    let y = y_px as f32 / s;
    for b in &st.buttons {
        if x >= b.rect.left && x <= b.rect.right && y >= b.rect.top && y <= b.rect.bottom {
            return Some(b.kind);
        }
    }
    None
}

unsafe fn edge_resize_mode(hwnd: HWND, x_px: i32) -> DragMode {
    let mut rc = RECT::default();
    if GetWindowRect(hwnd, &mut rc).is_err() {
        return DragMode::None;
    }
    let dpi = GetDpiForWindow(hwnd).max(96) as f32;
    let edge_px = ((10.0 * dpi / 96.0).round() as i32).max(8);
    let w = rc.right - rc.left;
    if x_px <= edge_px {
        DragMode::ResizeLeft
    } else if x_px >= w - edge_px {
        DragMode::ResizeRight
    } else {
        DragMode::None
    }
}

unsafe fn commit_window_rect_to_config(st: &DesktopWndState) {
    let mut rc = RECT::default();
    if GetWindowRect(st.hwnd, &mut rc).is_ok() {
        let scale = GetDpiForWindow(st.hwnd).max(96) as f32 / 96.0;
        let width_dip = (((rc.right - rc.left) as f32) / scale).round() as i32;
        let mut g = st.core.lock().unwrap();
        g.config.desktop_x = Some(rc.left);
        g.config.desktop_y = Some(rc.top);
        g.config.desktop_width = width_dip.clamp(460, 1800);
        g.save_config();
    }
}

unsafe extern "system" fn desktop_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CREATE => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DesktopWndState;
            if !ptr.is_null() {
                (*ptr).hwnd = hwnd;
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_NCHITTEST => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DesktopWndState;
            if !ptr.is_null() && (*ptr).is_locked {
                return LRESULT(HTTRANSPARENT as isize);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_SHOWWINDOW => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DesktopWndState;
            if !ptr.is_null() {
                let st = &mut *ptr;
                if wparam.0 == 0 {
                    let _ = KillTimer(Some(hwnd), TIMER_TICK_ID);
                    st.is_animating = false;
                    st.hi_res_timer.set_active(false);
                } else {
                    st.last_frame = None;
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_DPICHANGED => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DesktopWndState;
            if !ptr.is_null() {
                let st = &mut *ptr;
                let new_dpi = ((wparam.0 & 0xFFFF) as u32).max(96) as f32;
                let suggested = &*(lparam.0 as *const RECT);
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    suggested.left,
                    suggested.top,
                    suggested.right - suggested.left,
                    suggested.bottom - suggested.top,
                    SWP_NOACTIVATE,
                );
                sync_desktop_window_size(&st.core, hwnd, Some(new_dpi / 96.0));
                st.last_frame = None;
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DesktopWndState;
            if !ptr.is_null() {
                render_desktop(&mut *ptr);
            }
            let _ = ValidateRect(Some(hwnd), None);
            LRESULT(0)
        }
        WM_SIZE => {
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_TICK_ID {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_APP_REDRAW => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DesktopWndState;
            if !ptr.is_null() {
                let st = &mut *ptr;
                if wparam.0 == 2 {
                    st.is_locked = true;
                    st.hovered = false;
                    st.hover_btn = None;
                    st.tracking_mouse = false;
                    if st.drag_mode != DragMode::None {
                        let was_offset = st.drag_mode == DragMode::AdjustOffset;
                        st.drag_mode = DragMode::None;
                        st.adjusting_offset_preview = None;
                        let _ = ReleaseCapture();
                        if was_offset {
                            st.core.lock().unwrap().commit_offset_save();
                        }
                    }
                } else if wparam.0 == 3 {
                    st.is_locked = false;
                } else if wparam.0 == 4 {
                    sync_desktop_window_size(&st.core, hwnd, None);
                }
                if wparam.0 != 0 {
                    st.last_frame = None;
                }
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_SETCURSOR => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DesktopWndState;
            if !ptr.is_null() {
                let st = &*ptr;
                if st.is_locked {
                    return DefWindowProcW(hwnd, msg, wparam, lparam);
                }
                if st.drag_mode == DragMode::AdjustOffset {
                    SetCursor(LoadCursorW(None, IDC_SIZENS).ok());
                    return LRESULT(1);
                }
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let mut rc = RECT::default();
                let _ = GetWindowRect(hwnd, &mut rc);
                let local_x = pt.x - rc.left;
                let local_y = pt.y - rc.top;
                let ctrl_down = (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
                let on_btn = st.hover_anim > 0.1 && hit_button(st, local_x, local_y).is_some();
                let edge = edge_resize_mode(hwnd, local_x);
                if ctrl_down && !on_btn && edge == DragMode::None {
                    SetCursor(LoadCursorW(None, IDC_SIZENS).ok());
                    return LRESULT(1);
                }
                if edge != DragMode::None {
                    SetCursor(LoadCursorW(None, IDC_SIZEWE).ok());
                    return LRESULT(1);
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_MOUSEMOVE => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DesktopWndState;
            if !ptr.is_null() {
                let st = &mut *ptr;
                if st.drag_mode != DragMode::None {
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    let dx = pt.x - st.drag_start_screen.x;
                    let dy = pt.y - st.drag_start_screen.y;
                    let sr = st.drag_start_rect;
                    let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
                    let min_w = (460.0 * scale).round() as i32;
                    let max_w = (1800.0 * scale).round() as i32;
                    match st.drag_mode {
                        DragMode::Move => {
                            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), sr.left + dx, sr.top + dy, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
                        }
                        DragMode::ResizeLeft => {
                            let max_left = sr.right - min_w;
                            let nl = (sr.left + dx).min(max_left);
                            let nw = (sr.right - nl).clamp(min_w, max_w);
                            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), nl, sr.top, nw, sr.bottom - sr.top, SWP_NOACTIVATE);
                            render_desktop(st);
                        }
                        DragMode::ResizeRight => {
                            let nw = (sr.right - sr.left + dx).clamp(min_w, max_w);
                            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), sr.left, sr.top, nw, sr.bottom - sr.top, SWP_NOMOVE | SWP_NOACTIVATE);
                            render_desktop(st);
                        }
                        DragMode::AdjustOffset => {
                            let dy_dip = dy as f32 / scale;
                            let delta_ms = ((-dy_dip * 15.0) / 50.0).round() as i64 * 50;
                            let new_ms = (st.drag_start_offset_ms + delta_ms).clamp(-30_000, 30_000);
                            if st.adjusting_offset_preview != Some(new_ms) {
                                st.adjusting_offset_preview = Some(new_ms);
                                st.core.lock().unwrap().set_user_offset_live(new_ms);
                            }
                        }
                        DragMode::None => {}
                    }
                    return LRESULT(0);
                }
                if st.is_locked {
                    return LRESULT(0);
                }
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let prev_hover = st.hovered;
                let prev_btn = st.hover_btn;
                st.hovered = true;
                st.hover_btn = hit_button(st, x, y);
                if !st.tracking_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    st.tracking_mouse = true;
                }
                if !prev_hover || prev_btn != st.hover_btn {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DesktopWndState;
            if !ptr.is_null() {
                let st = &mut *ptr;
                st.hovered = false;
                st.hover_btn = None;
                st.tracking_mouse = false;
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DesktopWndState;
            if !ptr.is_null() {
                let st = &mut *ptr;
                if st.drag_mode != DragMode::None {
                    let prev_mode = st.drag_mode;
                    st.drag_mode = DragMode::None;
                    st.adjusting_offset_preview = None;
                    if prev_mode == DragMode::AdjustOffset {
                        st.core.lock().unwrap().commit_offset_save();
                    } else {
                        commit_window_rect_to_config(st);
                    }
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DesktopWndState;
            if !ptr.is_null() {
                let st = &mut *ptr;
                if st.is_locked {
                    return LRESULT(0);
                }
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let edge = edge_resize_mode(hwnd, x);
                if edge != DragMode::None {
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    let mut rc = RECT::default();
                    let _ = GetWindowRect(hwnd, &mut rc);
                    st.drag_mode = edge;
                    st.drag_start_screen = pt;
                    st.drag_start_rect = rc;
                    SetCapture(hwnd);
                    return LRESULT(0);
                }
                if st.hover_anim > 0.1 {
                    if let Some(btn) = hit_button(st, x, y) {
                        match btn {
                            DeskBtnKind::Prev => st.core.lock().unwrap().post_host_action(HOST_ACTION_PREV, 0),
                            DeskBtnKind::PlayPause => st.core.lock().unwrap().post_host_action(HOST_ACTION_PLAY_PAUSE, 0),
                            DeskBtnKind::Next => st.core.lock().unwrap().post_host_action(HOST_ACTION_NEXT, 0),
                            DeskBtnKind::Panel => st.core.lock().unwrap().post_host_action(HOST_ACTION_OPEN_PANEL, 0),
                            DeskBtnKind::Search => st.core.lock().unwrap().post_host_action(HOST_ACTION_OPEN_SEARCH, 0),
                            DeskBtnKind::Layout => handle_desktop_cmd(st, CMD_LAYOUT_NEXT),
                            DeskBtnKind::SecMode => handle_desktop_cmd(st, CMD_SEC_NEXT),
                            DeskBtnKind::OffsetMinus => st.core.lock().unwrap().adjust_offset(-100),
                            DeskBtnKind::OffsetPlus => st.core.lock().unwrap().adjust_offset(100),
                            DeskBtnKind::FontDown => handle_desktop_cmd(st, CMD_FONT_DOWN),
                            DeskBtnKind::FontUp => handle_desktop_cmd(st, CMD_FONT_UP),
                            DeskBtnKind::Color => handle_desktop_cmd(st, CMD_ACCENT_NEXT),
                            DeskBtnKind::MoreMenu => {
                                let mut pt = POINT::default();
                                let _ = GetCursorPos(&mut pt);
                                show_desktop_context_menu(st, pt.x, pt.y);
                            }
                            DeskBtnKind::Lock => set_desktop_locked(&st.core, true),
                            DeskBtnKind::Hide => set_desktop_visible(&st.core, false),
                        }
                        return LRESULT(0);
                    }
                }

                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let ctrl_down = (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
                if ctrl_down {
                    let start_ms = st.core.lock().unwrap().user_offset_ms;
                    st.drag_mode = DragMode::AdjustOffset;
                    st.drag_start_screen = pt;
                    st.drag_start_offset_ms = start_ms;
                    st.adjusting_offset_preview = Some(start_ms);
                    SetCapture(hwnd);
                    let _ = SetCursor(LoadCursorW(None, IDC_SIZENS).ok());
                    let _ = InvalidateRect(Some(hwnd), None, false);
                } else {
                    let mut rc = RECT::default();
                    let _ = GetWindowRect(hwnd, &mut rc);
                    st.drag_mode = DragMode::Move;
                    st.drag_start_screen = pt;
                    st.drag_start_rect = rc;
                    SetCapture(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DesktopWndState;
            if !ptr.is_null() {
                let st = &mut *ptr;
                if st.drag_mode != DragMode::None {
                    let prev_mode = st.drag_mode;
                    st.drag_mode = DragMode::None;
                    st.adjusting_offset_preview = None;
                    let _ = ReleaseCapture();
                    if prev_mode == DragMode::AdjustOffset {
                        st.core.lock().unwrap().commit_offset_save();
                    } else {
                        commit_window_rect_to_config(st);
                    }
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DesktopWndState;
            if !ptr.is_null() {
                let st = &*ptr;
                if st.is_locked {
                    return LRESULT(0);
                }
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                show_desktop_context_menu(st, pt.x, pt.y);
            }
            LRESULT(0)
        }
        WM_NCDESTROY => {
            let ptr = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut DesktopWndState;
            if !ptr.is_null() {
                let mut st = Box::from_raw(ptr);
                st.hi_res_timer.set_active(false);
                {
                    let mut g = st.core.lock().unwrap();
                    if g.desktop_hwnd == hwnd.0 as isize {
                        g.desktop_hwnd = 0;
                    }
                }
                drop(st);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
