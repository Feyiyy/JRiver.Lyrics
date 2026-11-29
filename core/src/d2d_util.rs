use std::cell::RefCell;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::OnceLock;
use windows::core::{Interface, PCWSTR};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;

static PREFERRED_CJK_FONT: OnceLock<String> = OnceLock::new();

thread_local! {
    static UI_D2D_FACTORY: RefCell<Option<ID2D1Factory1>> = const { RefCell::new(None) };
    static UI_DWRITE_FACTORY: RefCell<Option<IDWriteFactory>> = const { RefCell::new(None) };
}

/// Obtain thread-local single-threaded `ID2D1Factory1` (strictly created and dropped on UI thread).
pub fn ui_d2d_factory() -> Option<ID2D1Factory1> {
    UI_D2D_FACTORY.with(|cell| {
        let mut opt = cell.borrow_mut();
        if opt.is_none() {
            *opt = unsafe { D2D1CreateFactory::<ID2D1Factory1>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok() };
        }
        opt.clone()
    })
}

/// Obtain thread-local `IDWriteFactory`.
pub fn ui_dwrite_factory() -> Option<IDWriteFactory> {
    UI_DWRITE_FACTORY.with(|cell| {
        let mut opt = cell.borrow_mut();
        if opt.is_none() {
            *opt = unsafe { DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED).ok() };
        }
        opt.clone()
    })
}

pub fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

pub fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().collect()
}

pub fn rgb_to_d2d(rgb: u32, alpha: f32) -> D2D1_COLOR_F {
    let r = ((rgb >> 16) & 0xFF) as f32 / 255.0;
    let g = ((rgb >> 8) & 0xFF) as f32 / 255.0;
    let b = (rgb & 0xFF) as f32 / 255.0;
    D2D1_COLOR_F { r, g, b, a: alpha }
}

pub fn lerp_rgb(a: u32, b: u32, t: f32) -> u32 {
    let k = t.clamp(0.0, 1.0);
    let ar = ((a >> 16) & 0xFF) as f32;
    let ag = ((a >> 8) & 0xFF) as f32;
    let ab = (a & 0xFF) as f32;
    let br = ((b >> 16) & 0xFF) as f32;
    let bg = ((b >> 8) & 0xFF) as f32;
    let bb = (b & 0xFF) as f32;
    let r = (ar + (br - ar) * k).round().clamp(0.0, 255.0) as u32;
    let g = (ag + (bg - ag) * k).round().clamp(0.0, 255.0) as u32;
    let bl = (ab + (bb - ab) * k).round().clamp(0.0, 255.0) as u32;
    (r << 16) | (g << 8) | bl
}

/// Harmonize raw cover/preset RGB so desktop lyrics stay vivid, bright, and never harsh neon.
pub fn harmonize_desktop_accent(rgb: u32) -> u32 {
    let r = ((rgb >> 16) & 0xFF) as f32 / 255.0;
    let g = ((rgb >> 8) & 0xFF) as f32 / 255.0;
    let b = (rgb & 0xFF) as f32 / 255.0;
    let max_c = r.max(g).max(b);
    let min_c = r.min(g).min(b);
    let delta = max_c - min_c;
    if delta < 0.03 {
        return if max_c > 0.72 { 0xF3F7FF } else { 0x8BE9FD };
    }
    let mut hue = if (max_c - r).abs() < 1e-5 {
        ((g - b) / delta) % 6.0
    } else if (max_c - g).abs() < 1e-5 {
        ((b - r) / delta) + 2.0
    } else {
        ((r - g) / delta) + 4.0
    };
    if hue < 0.0 {
        hue += 6.0;
    }
    let sat = (if max_c > 0.001 { delta / max_c } else { 0.0 }).clamp(0.30, 0.68);
    let val = max_c.clamp(0.78, 0.94);

    let c = val * sat;
    let x = c * (1.0 - ((hue % 2.0) - 1.0).abs());
    let m = val - c;
    let (rr, gg, bb) = if hue < 1.0 {
        (c, x, 0.0)
    } else if hue < 2.0 {
        (x, c, 0.0)
    } else if hue < 3.0 {
        (0.0, c, x)
    } else if hue < 4.0 {
        (0.0, x, c)
    } else if hue < 5.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    let out_r = ((rr + m).clamp(0.0, 1.0) * 255.0).round() as u32;
    let out_g = ((gg + m).clamp(0.0, 1.0) * 255.0).round() as u32;
    let out_b = ((bb + m).clamp(0.0, 1.0) * 255.0).round() as u32;
    (out_r << 16) | (out_g << 8) | out_b
}

/// Build a lush 3-stop vertical pearl gradient brush for sung desktop lyrics.
pub unsafe fn create_vertical_accent_brush(
    rt: &ID2D1RenderTarget,
    accent_rgb: u32,
    top_y: f32,
    bot_y: f32,
    alpha: f32,
) -> Option<ID2D1LinearGradientBrush> {
    let mid_rgb = harmonize_desktop_accent(accent_rgb);
    let top_rgb = lerp_rgb(mid_rgb, 0xFFFFFF, 0.36);
    let bot_rgb = lerp_rgb(mid_rgb, 0x101828, 0.14);
    let stops = [
        D2D1_GRADIENT_STOP { position: 0.0, color: rgb_to_d2d(top_rgb, alpha) },
        D2D1_GRADIENT_STOP { position: 0.54, color: rgb_to_d2d(mid_rgb, alpha) },
        D2D1_GRADIENT_STOP { position: 1.0, color: rgb_to_d2d(bot_rgb, alpha) },
    ];
    let stop_col = rt
        .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
        .ok()?;
    rt.CreateLinearGradientBrush(
        &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: windows_numerics::Vector2 { X: 0.0, Y: top_y },
            endPoint: windows_numerics::Vector2 { X: 0.0, Y: bot_y.max(top_y + 1.0) },
        },
        None,
        &stop_col,
    )
    .ok()
}

/// Build frosted capsule vertical backdrop gradient + 1px top-lit glass border highlight brushes.
pub unsafe fn create_capsule_glass_brushes(
    rt: &ID2D1RenderTarget,
    top_y: f32,
    bot_y: f32,
    alpha_mul: f32,
) -> Option<(ID2D1LinearGradientBrush, ID2D1LinearGradientBrush)> {
    let am = alpha_mul.clamp(0.0, 1.0);
    let fill_stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: D2D1_COLOR_F {
                r: 18.0 / 255.0,
                g: 22.0 / 255.0,
                b: 32.0 / 255.0,
                a: 0.72 * am,
            },
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: D2D1_COLOR_F {
                r: 10.0 / 255.0,
                g: 13.0 / 255.0,
                b: 20.0 / 255.0,
                a: 0.80 * am,
            },
        },
    ];
    let fill_col = rt
        .CreateGradientStopCollection(&fill_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
        .ok()?;
    let end_y = bot_y.max(top_y + 1.0);
    let fill_brush = rt
        .CreateLinearGradientBrush(
            &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: windows_numerics::Vector2 { X: 0.0, Y: top_y },
                endPoint: windows_numerics::Vector2 { X: 0.0, Y: end_y },
            },
            None,
            &fill_col,
        )
        .ok()?;

    let border_stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.16 * am },
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.05 * am },
        },
    ];
    let border_col = rt
        .CreateGradientStopCollection(&border_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
        .ok()?;
    let border_brush = rt
        .CreateLinearGradientBrush(
            &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: windows_numerics::Vector2 { X: 0.0, Y: top_y },
                endPoint: windows_numerics::Vector2 { X: 0.0, Y: end_y },
            },
            None,
            &border_col,
        )
        .ok()?;

    Some((fill_brush, border_brush))
}

pub fn preferred_cjk_font_family(dwrite: &IDWriteFactory) -> &str {
    PREFERRED_CJK_FONT.get_or_init(|| unsafe {
        const CANDIDATES: &[&str] = &[
            "HarmonyOS Sans SC",
            "MiSans",
            "PingFang SC",
            "Microsoft YaHei UI",
            "Segoe UI",
        ];
        let mut collection: Option<IDWriteFontCollection> = None;
        if dwrite.GetSystemFontCollection(&mut collection, false).is_ok() {
            if let Some(col) = collection {
                for &name in CANDIDATES {
                    let wide = to_wide_null(name);
                    let mut idx: u32 = 0;
                    let mut exists = windows_core::BOOL(0);
                    if col
                        .FindFamilyName(PCWSTR(wide.as_ptr()), &mut idx, &mut exists)
                        .is_ok()
                        && exists.as_bool()
                    {
                        return name.to_string();
                    }
                }
            }
        }
        "Microsoft YaHei UI".to_string()
    })
}

pub fn create_text_format(
    dwrite: &IDWriteFactory,
    font_size: f32,
    bold: bool,
    center: bool,
) -> Option<IDWriteTextFormat> {
    let family = to_wide_null(preferred_cjk_font_family(dwrite));
    let locale = to_wide_null("zh-CN");
    let weight = if bold {
        DWRITE_FONT_WEIGHT_BOLD
    } else {
        DWRITE_FONT_WEIGHT_NORMAL
    };
    unsafe {
        let fmt = dwrite
            .CreateTextFormat(
                PCWSTR(family.as_ptr()),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                font_size.max(10.0),
                PCWSTR(locale.as_ptr()),
            )
            .ok()?;
        let _ = fmt.SetTextAlignment(if center {
            DWRITE_TEXT_ALIGNMENT_CENTER
        } else {
            DWRITE_TEXT_ALIGNMENT_LEADING
        });
        let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
        let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
        Some(fmt)
    }
}

pub fn create_single_line_format(
    dwrite: &IDWriteFactory,
    font_size: f32,
    bold: bool,
    center: bool,
) -> Option<IDWriteTextFormat> {
    let fmt = create_text_format(dwrite, font_size, bold, center)?;
    unsafe {
        let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        let trimming = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            delimiter: 0,
            delimiterCount: 0,
        };
        if let Ok(ellipsis) = dwrite.CreateEllipsisTrimmingSign(&fmt) {
            let _ = fmt.SetTrimming(&trimming, &ellipsis);
        }
    }
    Some(fmt)
}

pub fn create_text_layout(
    dwrite: &IDWriteFactory,
    text: &str,
    fmt: &IDWriteTextFormat,
    max_width: f32,
    max_height: f32,
) -> Option<IDWriteTextLayout> {
    let wide = to_wide(text);
    unsafe {
        dwrite
            .CreateTextLayout(&wide, fmt, max_width.max(20.0), max_height.max(10.0))
            .ok()
    }
}

pub fn measure_layout_height(layout: &IDWriteTextLayout) -> f32 {
    let mut metrics = DWRITE_TEXT_METRICS::default();
    unsafe {
        if layout.GetMetrics(&mut metrics).is_ok() {
            return metrics.height.max(16.0);
        }
    }
    24.0
}

/// Create a round-cap, round-join stroke style for crisp glyph outlines without spiky miters.
pub unsafe fn create_round_stroke_style(factory: &ID2D1Factory1) -> Option<ID2D1StrokeStyle> {
    let props = D2D1_STROKE_STYLE_PROPERTIES1 {
        startCap: D2D1_CAP_STYLE_ROUND,
        endCap: D2D1_CAP_STYLE_ROUND,
        dashCap: D2D1_CAP_STYLE_ROUND,
        lineJoin: D2D1_LINE_JOIN_ROUND,
        miterLimit: 2.0,
        dashStyle: D2D1_DASH_STYLE_SOLID,
        dashOffset: 0.0,
        transformType: D2D1_STROKE_TRANSFORM_TYPE_NORMAL,
    };
    factory
        .CreateStrokeStyle(&props, None)
        .ok()
        .and_then(|s| s.cast::<ID2D1StrokeStyle>().ok())
}

#[windows_core::implement(IDWriteTextRenderer)]
struct GlyphOutlineCollector {
    factory: ID2D1Factory1,
    geometries: std::rc::Rc<RefCell<Vec<Option<ID2D1Geometry>>>>,
}

impl IDWritePixelSnapping_Impl for GlyphOutlineCollector_Impl {
    fn IsPixelSnappingDisabled(
        &self,
        _clientdrawingcontext: *const core::ffi::c_void,
    ) -> windows_core::Result<windows_core::BOOL> {
        Ok(false.into())
    }

    fn GetCurrentTransform(
        &self,
        _clientdrawingcontext: *const core::ffi::c_void,
        transform: *mut DWRITE_MATRIX,
    ) -> windows_core::Result<()> {
        if !transform.is_null() {
            unsafe {
                *transform = DWRITE_MATRIX {
                    m11: 1.0,
                    m12: 0.0,
                    m21: 0.0,
                    m22: 1.0,
                    dx: 0.0,
                    dy: 0.0,
                };
            }
        }
        Ok(())
    }

    fn GetPixelsPerDip(
        &self,
        _clientdrawingcontext: *const core::ffi::c_void,
    ) -> windows_core::Result<f32> {
        Ok(1.0)
    }
}

impl IDWriteTextRenderer_Impl for GlyphOutlineCollector_Impl {
    fn DrawGlyphRun(
        &self,
        _clientdrawingcontext: *const core::ffi::c_void,
        baselineoriginx: f32,
        baselineoriginy: f32,
        _measuringmode: DWRITE_MEASURING_MODE,
        glyphrun: *const DWRITE_GLYPH_RUN,
        _glyphrundescription: *const DWRITE_GLYPH_RUN_DESCRIPTION,
        _clientdrawingeffect: windows_core::Ref<windows_core::IUnknown>,
    ) -> windows_core::Result<()> {
        if glyphrun.is_null() {
            return Ok(());
        }
        unsafe {
            let run = &*glyphrun;
            let Some(ref font_face) = *run.fontFace else {
                return Ok(());
            };
            if run.glyphCount == 0 || run.glyphIndices.is_null() {
                return Ok(());
            }
            let Ok(path) = self.factory.CreatePathGeometry() else {
                return Ok(());
            };
            let Ok(sink) = path.Open() else {
                return Ok(());
            };
            let Ok(simp) = sink.cast::<ID2D1SimplifiedGeometrySink>() else {
                let _ = sink.Close();
                return Ok(());
            };
            let advances = if run.glyphAdvances.is_null() {
                None
            } else {
                Some(run.glyphAdvances)
            };
            let offsets = if run.glyphOffsets.is_null() {
                None
            } else {
                Some(run.glyphOffsets)
            };
            let res = font_face.GetGlyphRunOutline(
                run.fontEmSize,
                run.glyphIndices,
                advances,
                offsets,
                run.glyphCount,
                run.isSideways.as_bool(),
                (run.bidiLevel & 1) != 0,
                &simp,
            );
            let _ = sink.Close();
            if res.is_ok() {
                if let Ok(base_geo) = path.cast::<ID2D1Geometry>() {
                    let mat = windows_numerics::Matrix3x2 {
                        M11: 1.0,
                        M12: 0.0,
                        M21: 0.0,
                        M22: 1.0,
                        M31: baselineoriginx,
                        M32: baselineoriginy,
                    };
                    if let Ok(tgeo) = self.factory.CreateTransformedGeometry(&base_geo, &mat) {
                        if let Ok(geo) = tgeo.cast::<ID2D1Geometry>() {
                            self.geometries.borrow_mut().push(Some(geo));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn DrawUnderline(
        &self,
        _clientdrawingcontext: *const core::ffi::c_void,
        _baselineoriginx: f32,
        _baselineoriginy: f32,
        _underline: *const DWRITE_UNDERLINE,
        _clientdrawingeffect: windows_core::Ref<windows_core::IUnknown>,
    ) -> windows_core::Result<()> {
        Ok(())
    }

    fn DrawStrikethrough(
        &self,
        _clientdrawingcontext: *const core::ffi::c_void,
        _baselineoriginx: f32,
        _baselineoriginy: f32,
        _strikethrough: *const DWRITE_STRIKETHROUGH,
        _clientdrawingeffect: windows_core::Ref<windows_core::IUnknown>,
    ) -> windows_core::Result<()> {
        Ok(())
    }

    fn DrawInlineObject(
        &self,
        _clientdrawingcontext: *const core::ffi::c_void,
        _originx: f32,
        _originy: f32,
        _inlineobject: windows_core::Ref<IDWriteInlineObject>,
        _issideways: windows_core::BOOL,
        _isrighttoleft: windows_core::BOOL,
        _clientdrawingeffect: windows_core::Ref<windows_core::IUnknown>,
    ) -> windows_core::Result<()> {
        Ok(())
    }
}

/// Extract vector glyph contours for `layout` once so desktop outlines stay crisp at all DPIs.
pub unsafe fn build_text_outline_geometry(
    factory: &ID2D1Factory1,
    layout: &IDWriteTextLayout,
) -> Option<ID2D1Geometry> {
    let geos = std::rc::Rc::new(RefCell::new(Vec::new()));
    let collector: IDWriteTextRenderer = GlyphOutlineCollector {
        factory: factory.clone(),
        geometries: std::rc::Rc::clone(&geos),
    }
    .into();
    let _ = layout.Draw(None, &collector, 0.0, 0.0);
    drop(collector);
    let list = geos.borrow();
    if list.is_empty() {
        return None;
    }
    if list.len() == 1 {
        return list[0].clone();
    }
    factory
        .CreateGeometryGroup(D2D1_FILL_MODE_WINDING, &list)
        .ok()
        .and_then(|g| g.cast::<ID2D1Geometry>().ok())
}

/// Bake a pure outer-only stroke geometry (interior excluded) so translucent foreground text
/// (paused / fade-in / preview lines) never shows dark inner-stroke bleed.
pub unsafe fn build_pure_outer_stroke(
    factory: &ID2D1Factory1,
    glyph_geo: &ID2D1Geometry,
    stroke_w: f32,
    stroke_style: Option<&ID2D1StrokeStyle>,
) -> Option<ID2D1Geometry> {
    let widened = factory.CreatePathGeometry().ok()?;
    let wsink = widened.Open().ok()?;
    let wsimp: ID2D1SimplifiedGeometrySink = wsink.cast().ok()?;
    let wres = glyph_geo.Widen(stroke_w, stroke_style, None, 0.25, &wsimp);
    let _ = wsink.Close();
    wres.ok()?;

    let outer = factory.CreatePathGeometry().ok()?;
    let osink = outer.Open().ok()?;
    let osimp: ID2D1SimplifiedGeometrySink = osink.cast().ok()?;
    let cres = widened.CombineWithGeometry(
        glyph_geo,
        D2D1_COMBINE_MODE_EXCLUDE,
        None,
        0.25,
        &osimp,
    );
    let _ = osink.Close();
    cres.ok()?;
    outer.cast::<ID2D1Geometry>().ok()
}

/// Draw a solid-glyph soft drop shadow + strictly centered pure-outer vector border.
/// Never shifts the hollow `outer_halo` downward (which previously created double-wireframe artifacts).
pub unsafe fn draw_text_vector_halo(
    rt: &ID2D1RenderTarget,
    solid_geo: Option<&ID2D1Geometry>,
    outer_halo: &ID2D1Geometry,
    origin: windows_numerics::Vector2,
    outline_brush: &ID2D1SolidColorBrush,
    shadow_brush: &ID2D1SolidColorBrush,
    outline_alpha: f32,
    shadow_alpha: f32,
) {
    let mut saved = windows_numerics::Matrix3x2::default();
    rt.GetTransform(&mut saved);
    let fade_sq = (shadow_alpha * shadow_alpha).clamp(0.0, 1.0);

    // 1) Solid downward soft drop shadow (square fade prevents inner ghosting during crossfades)
    if let Some(geo) = solid_geo {
        if fade_sq > 0.01 {
            shadow_brush.SetOpacity((0.34 * fade_sq).clamp(0.0, 1.0));
            rt.SetTransform(&windows_numerics::Matrix3x2 {
                M11: saved.M11,
                M12: saved.M12,
                M21: saved.M21,
                M22: saved.M22,
                M31: saved.M31 + origin.X * saved.M11 + (origin.Y + 1.8) * saved.M21,
                M32: saved.M32 + origin.X * saved.M12 + (origin.Y + 1.8) * saved.M22,
            });
            rt.FillGeometry(geo, shadow_brush, None);
        }
    }

    // 2) Crisp pure-outer vector border strictly aligned to glyph origin (no inner bleed)
    let rim_op = (outline_alpha * (0.25 + 0.75 * shadow_alpha)).clamp(0.0, 1.0);
    if rim_op > 0.01 {
        outline_brush.SetOpacity(rim_op);
        rt.SetTransform(&windows_numerics::Matrix3x2 {
            M11: saved.M11,
            M12: saved.M12,
            M21: saved.M21,
            M22: saved.M22,
            M31: saved.M31 + origin.X * saved.M11 + origin.Y * saved.M21,
            M32: saved.M32 + origin.X * saved.M12 + origin.Y * saved.M22,
        });
        rt.FillGeometry(outer_halo, outline_brush, None);
    }

    rt.SetTransform(&saved);
}

/// Draw soft drop shadow + crisp rounded vector contour behind desktop text geometry.
pub unsafe fn draw_text_vector_outline(
    rt: &ID2D1RenderTarget,
    geom: &ID2D1Geometry,
    stroke_style: Option<&ID2D1StrokeStyle>,
    origin: windows_numerics::Vector2,
    stroke_w: f32,
    outline_brush: &ID2D1SolidColorBrush,
    shadow_brush: &ID2D1SolidColorBrush,
    outline_alpha: f32,
    shadow_alpha: f32,
) {
    let mut saved = windows_numerics::Matrix3x2::default();
    rt.GetTransform(&mut saved);

    // 1) Soft downward drop shadow
    shadow_brush.SetOpacity((0.46 * shadow_alpha).clamp(0.0, 1.0));
    rt.SetTransform(&windows_numerics::Matrix3x2 {
        M11: 1.0,
        M12: 0.0,
        M21: 0.0,
        M22: 1.0,
        M31: origin.X,
        M32: origin.Y + 1.6,
    });
    rt.DrawGeometry(geom, shadow_brush, stroke_w * 1.08, stroke_style);
    rt.FillGeometry(geom, shadow_brush, None);

    // 2) Crisp round vector border tightly framing every stroke (outer half stays visible behind fill)
    outline_brush.SetOpacity((outline_alpha * shadow_alpha).clamp(0.0, 1.0));
    rt.SetTransform(&windows_numerics::Matrix3x2 {
        M11: 1.0,
        M12: 0.0,
        M21: 0.0,
        M22: 1.0,
        M31: origin.X,
        M32: origin.Y,
    });
    rt.DrawGeometry(geom, outline_brush, stroke_w, stroke_style);

    rt.SetTransform(&saved);
}

/// Fallback tight 8-way outline/shadow when glyph outline extraction yields no contours.
/// Expects `shadow_outer` and `shadow_inner` brushes to carry alpha `1.0`.
pub unsafe fn draw_soft_shadow_layout(
    rt: &ID2D1RenderTarget,
    layout: &IDWriteTextLayout,
    origin: windows_numerics::Vector2,
    alpha: f32,
    shadow_outer: &ID2D1SolidColorBrush,
    shadow_inner: &ID2D1SolidColorBrush,
) {
    shadow_outer.SetOpacity((0.72 * alpha).clamp(0.0, 1.0));
    shadow_inner.SetOpacity((0.52 * alpha).clamp(0.0, 1.0));

    let r = 1.15f32;
    let d = 0.82f32;
    for (ox, oy) in [
        (-r, 0.0),
        (r, 0.0),
        (0.0, -r),
        (0.0, r),
        (-d, -d),
        (d, -d),
        (-d, d),
        (d, d),
    ] {
        rt.DrawTextLayout(
            windows_numerics::Vector2 { X: origin.X + ox, Y: origin.Y + oy },
            layout,
            shadow_outer,
            D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
        );
    }
    rt.DrawTextLayout(
        windows_numerics::Vector2 { X: origin.X, Y: origin.Y + 1.7 },
        layout,
        shadow_inner,
        D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
    );
}

unsafe fn draw_gradient_sweep_strip(
    rt: &ID2D1RenderTarget,
    layout: &IDWriteTextLayout,
    origin: windows_numerics::Vector2,
    f0: f32,
    f1: f32,
    y_top: f32,
    y_bot: f32,
    sung_rgb: u32,
    unsung_rgb: u32,
    alpha: f32,
) -> bool {
    let sung_harm = harmonize_desktop_accent(sung_rgb);
    let crest_rgb = lerp_rgb(sung_harm, 0xFFFFFF, 0.34);
    let stops = [
        D2D1_GRADIENT_STOP { position: 0.0, color: rgb_to_d2d(sung_harm, alpha) },
        D2D1_GRADIENT_STOP { position: 0.36, color: rgb_to_d2d(crest_rgb, alpha) },
        D2D1_GRADIENT_STOP { position: 1.0, color: rgb_to_d2d(unsung_rgb, alpha) },
    ];
    let Ok(stop_col) =
        rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
    else {
        return false;
    };
    let Ok(grad) = rt.CreateLinearGradientBrush(
        &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: windows_numerics::Vector2 { X: f0, Y: y_top },
            endPoint: windows_numerics::Vector2 { X: f1, Y: y_top },
        },
        None,
        &stop_col,
    ) else {
        return false;
    };
    let Ok(grad_brush) = grad.cast::<ID2D1Brush>() else {
        return false;
    };
    let clip = D2D_RECT_F { left: f0, top: y_top, right: f1, bottom: y_bot };
    rt.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED);
    rt.DrawTextLayout(origin, layout, &grad_brush, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
    rt.PopAxisAlignedClip();
    true
}

/// Draw `layout` with a smooth 22px luminous horizontal gradient karaoke sweep (zero layer seam).
pub unsafe fn draw_karaoke_layout(
    rt: &ID2D1RenderTarget,
    layout: &IDWriteTextLayout,
    origin: windows_numerics::Vector2,
    base_brush: &ID2D1Brush,
    accent_brush: &ID2D1Brush,
    sung_rgb: u32,
    unsung_rgb: u32,
    line_alpha: f32,
    words: &[crate::types::WordSpan],
    effective_ms: i64,
    soft_shadow: Option<(f32, &ID2D1SolidColorBrush, &ID2D1SolidColorBrush)>,
) {
    if let Some((sa, outer, inner)) = soft_shadow {
        draw_soft_shadow_layout(rt, layout, origin, sa, outer, inner);
    }

    if words.is_empty() {
        rt.DrawTextLayout(
            origin,
            layout,
            base_brush,
            D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
        );
        return;
    }

    let mut full_utf16_len: u32 = 0;
    let mut total_utf16_len: u32 = 0;
    let mut active_word: Option<(u32, u32, f32)> = None;

    for w in words {
        let w_u16_len = w.text.encode_utf16().count() as u32;
        total_utf16_len += w_u16_len;
        if active_word.is_none() {
            if effective_ms >= w.end_ms {
                full_utf16_len += w_u16_len;
            } else if effective_ms > w.start_ms && w.end_ms > w.start_ms {
                let frac = ((effective_ms - w.start_ms) as f32 / (w.end_ms - w.start_ms) as f32)
                    .clamp(0.0, 1.0);
                active_word = Some((full_utf16_len, w_u16_len, frac));
            }
        }
    }

    if full_utf16_len == 0 && active_word.is_none() {
        rt.DrawTextLayout(
            origin,
            layout,
            base_brush,
            D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
        );
        return;
    }
    if full_utf16_len >= total_utf16_len && active_word.is_none() {
        rt.DrawTextLayout(
            origin,
            layout,
            accent_brush,
            D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
        );
        return;
    }

    let max_w = layout.GetMaxWidth();
    let mut line_count: u32 = 0;
    let _ = layout.GetLineMetrics(None, &mut line_count);
    if line_count == 0 {
        rt.DrawTextLayout(
            origin,
            layout,
            base_brush,
            D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
        );
        return;
    }

    let mut line_metrics = vec![DWRITE_LINE_METRICS::default(); line_count as usize];
    if layout
        .GetLineMetrics(Some(&mut line_metrics), &mut line_count)
        .is_err()
    {
        rt.DrawTextLayout(
            origin,
            layout,
            base_brush,
            D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
        );
        return;
    }

    let active_end_u16 = match active_word {
        Some((s, l, _)) => s + l,
        None => full_utf16_len,
    };

    let x_left = origin.X - 10.0;
    let x_right = origin.X + max_w + 10.0;
    let mut cur_y = origin.Y;
    let mut char_cursor: u32 = 0;
    let n_lines = line_count as usize;

    for (idx, lm) in line_metrics.iter().take(n_lines).enumerate() {
        let line_start = char_cursor;
        let line_end = char_cursor + lm.length;
        let y_top = if idx == 0 { cur_y - 8.0 } else { cur_y };
        let y_bot = if idx + 1 == n_lines {
            cur_y + lm.height + 8.0
        } else {
            cur_y + lm.height
        };

        if line_end <= full_utf16_len {
            let clip = D2D_RECT_F {
                left: x_left,
                top: y_top,
                right: x_right,
                bottom: y_bot,
            };
            rt.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED);
            rt.DrawTextLayout(origin, layout, accent_brush, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
            rt.PopAxisAlignedClip();
        } else if line_start >= active_end_u16 {
            let clip = D2D_RECT_F {
                left: x_left,
                top: y_top,
                right: x_right,
                bottom: y_bot,
            };
            rt.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED);
            rt.DrawTextLayout(origin, layout, base_brush, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
            rt.PopAxisAlignedClip();
        } else {
            let split_x = compute_split_x(
                layout,
                origin,
                cur_y,
                lm.height,
                full_utf16_len,
                active_word,
            );
            let feather_half = 11.0f32;
            let f0 = (split_x - feather_half).max(x_left);
            let f1 = (split_x + feather_half).min(x_right);

            if (f1 - f0) >= 2.0 {
                if f0 > x_left {
                    let left_clip = D2D_RECT_F {
                        left: x_left,
                        top: y_top,
                        right: f0,
                        bottom: y_bot,
                    };
                    rt.PushAxisAlignedClip(&left_clip, D2D1_ANTIALIAS_MODE_ALIASED);
                    rt.DrawTextLayout(origin, layout, accent_brush, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
                    rt.PopAxisAlignedClip();
                }
                if f1 < x_right {
                    let right_clip = D2D_RECT_F {
                        left: f1,
                        top: y_top,
                        right: x_right,
                        bottom: y_bot,
                    };
                    rt.PushAxisAlignedClip(&right_clip, D2D1_ANTIALIAS_MODE_ALIASED);
                    rt.DrawTextLayout(origin, layout, base_brush, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
                    rt.PopAxisAlignedClip();
                }
                if !draw_gradient_sweep_strip(
                    rt,
                    layout,
                    origin,
                    f0,
                    f1,
                    y_top,
                    y_bot,
                    sung_rgb,
                    unsung_rgb,
                    line_alpha,
                ) {
                    if split_x > f0 {
                        let c = D2D_RECT_F { left: f0, top: y_top, right: split_x, bottom: y_bot };
                        rt.PushAxisAlignedClip(&c, D2D1_ANTIALIAS_MODE_ALIASED);
                        rt.DrawTextLayout(origin, layout, accent_brush, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
                        rt.PopAxisAlignedClip();
                    }
                    if f1 > split_x {
                        let c = D2D_RECT_F { left: split_x, top: y_top, right: f1, bottom: y_bot };
                        rt.PushAxisAlignedClip(&c, D2D1_ANTIALIAS_MODE_ALIASED);
                        rt.DrawTextLayout(origin, layout, base_brush, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
                        rt.PopAxisAlignedClip();
                    }
                }
            } else {
                if split_x > x_left {
                    let left_clip = D2D_RECT_F {
                        left: x_left,
                        top: y_top,
                        right: split_x,
                        bottom: y_bot,
                    };
                    rt.PushAxisAlignedClip(&left_clip, D2D1_ANTIALIAS_MODE_ALIASED);
                    rt.DrawTextLayout(origin, layout, accent_brush, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
                    rt.PopAxisAlignedClip();
                }
                if split_x < x_right {
                    let right_clip = D2D_RECT_F {
                        left: split_x,
                        top: y_top,
                        right: x_right,
                        bottom: y_bot,
                    };
                    rt.PushAxisAlignedClip(&right_clip, D2D1_ANTIALIAS_MODE_ALIASED);
                    rt.DrawTextLayout(origin, layout, base_brush, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
                    rt.PopAxisAlignedClip();
                }
            }
        }

        cur_y += lm.height;
        char_cursor = line_end;
    }
}

unsafe fn compute_split_x(
    layout: &IDWriteTextLayout,
    origin: windows_numerics::Vector2,
    line_y: f32,
    line_h: f32,
    full_utf16_len: u32,
    active_word: Option<(u32, u32, f32)>,
) -> f32 {
    if let Some((w_start, w_len, frac)) = active_word {
        let mut count: u32 = 0;
        let _ = layout.HitTestTextRange(w_start, w_len, 0.0, 0.0, None, &mut count);
        if count > 0 {
            let mut metrics = vec![DWRITE_HIT_TEST_METRICS::default(); count as usize];
            if layout
                .HitTestTextRange(w_start, w_len, 0.0, 0.0, Some(&mut metrics), &mut count)
                .is_ok()
            {
                let rel_y_top = line_y - origin.Y - 2.0;
                let rel_y_bot = line_y - origin.Y + line_h + 2.0;
                for m in metrics.iter().take(count as usize) {
                    let mid = m.top + m.height * 0.5;
                    if mid >= rel_y_top && mid <= rel_y_bot {
                        return origin.X + m.left + m.width * frac;
                    }
                }
                if let Some(m) = metrics.first() {
                    return origin.X + m.left + m.width * frac;
                }
            }
        }
    }

    let mut px: f32 = 0.0;
    let mut py: f32 = 0.0;
    let mut htm = DWRITE_HIT_TEST_METRICS::default();
    if layout
        .HitTestTextPosition(full_utf16_len, false, &mut px, &mut py, &mut htm)
        .is_ok()
    {
        return origin.X + px;
    }
    origin.X
}

pub struct CoverAssets {
    pub blur_64: Vec<u8>,
    pub thumb_128: Vec<u8>,
    pub accent_rgb: u32,
}

/// Decode an image file on a background thread, producing a 64x64 blurred bg,
/// a crisp 128x128 thumbnail, and an extracted vivid accent color.
pub fn load_cover_assets(path: &str) -> Option<CoverAssets> {
    if path.trim().is_empty() || !std::path::Path::new(path).exists() {
        return None;
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let res = load_cover_assets_inner(path);
        CoUninitialize();
        res
    }
}

unsafe fn wic_scale_pbgra(
    factory: &IWICImagingFactory,
    frame: &IWICBitmapFrameDecode,
    size: u32,
) -> Option<Vec<u8>> {
    let scaler = factory.CreateBitmapScaler().ok()?;
    scaler
        .Initialize(frame, size, size, WICBitmapInterpolationModeFant)
        .ok()?;
    let converter = factory.CreateFormatConverter().ok()?;
    converter
        .Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeMedianCut,
        )
        .ok()?;
    let mut buf = vec![0u8; (size * size * 4) as usize];
    converter.CopyPixels(std::ptr::null(), size * 4, &mut buf).ok()?;
    Some(buf)
}

unsafe fn load_cover_assets_inner(path: &str) -> Option<CoverAssets> {
    let factory: IWICImagingFactory =
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
    let wide_path = to_wide_null(path);
    let decoder = factory
        .CreateDecoderFromFilename(
            PCWSTR(wide_path.as_ptr()),
            None,
            windows::Win32::Foundation::GENERIC_READ,
            WICDecodeMetadataCacheOnDemand,
        )
        .ok()?;
    let frame = decoder.GetFrame(0).ok()?;

    let thumb_128 = wic_scale_pbgra(&factory, &frame, 128)?;
    let mut blur_64 = wic_scale_pbgra(&factory, &frame, 64)?;
    let accent_rgb = extract_vivid_accent(&blur_64);

    box_blur_rgba(&mut blur_64, 64, 64, 5);
    box_blur_rgba(&mut blur_64, 64, 64, 4);
    box_blur_rgba(&mut blur_64, 64, 64, 3);

    Some(CoverAssets {
        blur_64,
        thumb_128,
        accent_rgb,
    })
}

fn extract_vivid_accent(pbgra: &[u8]) -> u32 {
    let mut bucket_w = [0.0f32; 12];
    let mut bucket_r = [0.0f32; 12];
    let mut bucket_g = [0.0f32; 12];
    let mut bucket_b = [0.0f32; 12];

    for px in pbgra.chunks_exact(4) {
        let b = px[0] as f32 / 255.0;
        let g = px[1] as f32 / 255.0;
        let r = px[2] as f32 / 255.0;
        let max_c = r.max(g).max(b);
        let min_c = r.min(g).min(b);
        let delta = max_c - min_c;
        let sat = if max_c > 0.001 { delta / max_c } else { 0.0 };
        let val = max_c;
        if val < 0.20 || sat < 0.16 || delta < 1e-4 {
            continue;
        }
        let mut hue = if (max_c - r).abs() < 1e-5 {
            ((g - b) / delta) % 6.0
        } else if (max_c - g).abs() < 1e-5 {
            ((b - r) / delta) + 2.0
        } else {
            ((r - g) / delta) + 4.0
        };
        if hue < 0.0 {
            hue += 6.0;
        }
        let idx = ((hue * 2.0).floor() as usize).min(11);
        let weight = sat * (1.0 - (val - 0.62).abs() * 0.55).max(0.2);
        bucket_w[idx] += weight;
        bucket_r[idx] += r * weight;
        bucket_g[idx] += g * weight;
        bucket_b[idx] += b * weight;
    }

    let mut best_idx = None;
    let mut best_w = 0.0f32;
    for i in 0..12 {
        if bucket_w[i] > best_w {
            best_w = bucket_w[i];
            best_idx = Some(i);
        }
    }
    if let Some(i) = best_idx {
        let rr = ((bucket_r[i] / bucket_w[i]).clamp(0.0, 1.0) * 255.0).round() as u32;
        let gg = ((bucket_g[i] / bucket_w[i]).clamp(0.0, 1.0) * 255.0).round() as u32;
        let bb = ((bucket_b[i] / bucket_w[i]).clamp(0.0, 1.0) * 255.0).round() as u32;
        harmonize_desktop_accent((rr << 16) | (gg << 8) | bb)
    } else {
        0x5CE1E6u32
    }
}

fn box_blur_rgba(buf: &mut [u8], w: usize, h: usize, radius: usize) {
    let mut tmp = buf.to_vec();
    let rad = radius as isize;
    let div = (rad * 2 + 1) as u32;

    // Horizontal pass
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0u32; 4];
            for dx in -rad..=rad {
                let sx = (x as isize + dx).clamp(0, w as isize - 1) as usize;
                let idx = (y * w + sx) * 4;
                for c in 0..4 {
                    sum[c] += buf[idx + c] as u32;
                }
            }
            let dst = (y * w + x) * 4;
            for c in 0..4 {
                tmp[dst + c] = (sum[c] / div) as u8;
            }
        }
    }

    // Vertical pass
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0u32; 4];
            for dy in -rad..=rad {
                let sy = (y as isize + dy).clamp(0, h as isize - 1) as usize;
                let idx = (sy * w + x) * 4;
                for c in 0..4 {
                    sum[c] += tmp[idx + c] as u32;
                }
            }
            let dst = (y * w + x) * 4;
            for c in 0..4 {
                buf[dst + c] = (sum[c] / div) as u8;
            }
        }
    }
}

pub fn create_d2d_bitmap_sized(
    rt: &ID2D1RenderTarget,
    dim: u32,
    pixels: &[u8],
) -> Option<ID2D1Bitmap> {
    let expected = (dim * dim * 4) as usize;
    if pixels.len() < expected {
        return None;
    }
    let props = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
    };
    let size = D2D_SIZE_U { width: dim, height: dim };
    unsafe {
        rt.CreateBitmap(
            size,
            Some(pixels.as_ptr() as *const core::ffi::c_void),
            dim * 4,
            &props,
        )
        .ok()
    }
}

pub unsafe fn create_cover_bitmap_brush(
    rt: &ID2D1RenderTarget,
    bmp: &ID2D1Bitmap,
) -> Option<ID2D1BitmapBrush> {
    let props = D2D1_BITMAP_BRUSH_PROPERTIES {
        extendModeX: D2D1_EXTEND_MODE_CLAMP,
        extendModeY: D2D1_EXTEND_MODE_CLAMP,
        interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    };
    rt.CreateBitmapBrush(bmp, Some(&props), None).ok()
}

pub unsafe fn draw_rounded_cover_with_brush(
    rt: &ID2D1RenderTarget,
    bmp: &ID2D1Bitmap,
    brush: &ID2D1BitmapBrush,
    rect: D2D_RECT_F,
    radius: f32,
) {
    let bmp_sz = bmp.GetSize();
    if bmp_sz.width <= 0.0 || bmp_sz.height <= 0.0 {
        return;
    }
    let sx = (rect.right - rect.left) / bmp_sz.width;
    let sy = (rect.bottom - rect.top) / bmp_sz.height;
    let mat = windows_numerics::Matrix3x2 {
        M11: sx,
        M12: 0.0,
        M21: 0.0,
        M22: sy,
        M31: rect.left,
        M32: rect.top,
    };
    brush.SetTransform(&mat);
    let rr = D2D1_ROUNDED_RECT {
        rect,
        radiusX: radius,
        radiusY: radius,
    };
    rt.FillRoundedRectangle(&rr, brush);
}

/// Draw 3 pulsing breathing dots during intros or long instrumental interludes using a single brush.
pub unsafe fn draw_interlude_dots(
    rt: &ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    progress: f32,
    accent_rgb: u32,
    brush: &ID2D1SolidColorBrush,
) {
    let p = progress.clamp(0.0, 1.0);
    let spacing = 14.0f32;
    let c = rgb_to_d2d(accent_rgb, 1.0);
    brush.SetColor(&c);
    for i in 0..3 {
        let dot_start = i as f32 / 3.0;
        let dot_end = (i + 1) as f32 / 3.0;
        let local = ((p - dot_start) / (dot_end - dot_start)).clamp(0.0, 1.0);
        let pulse = (local * std::f32::consts::PI).sin().max(0.0);
        let active = p >= dot_start;
        let alpha = if active { 0.35 + 0.65 * (0.4 + 0.6 * pulse) } else { 0.25 };
        let radius = if active { 3.6 + 1.4 * pulse } else { 3.4 };
        brush.SetOpacity(alpha);
        let x = cx + (i as f32 - 1.0) * spacing;
        let ell = D2D1_ELLIPSE {
            point: windows_numerics::Vector2 { X: x, Y: cy },
            radiusX: radius,
            radiusY: radius,
        };
        rt.FillEllipse(&ell, brush);
    }
    brush.SetOpacity(1.0);
}

pub fn cast_d2d_dc_to_rt(dc: &ID2D1DeviceContext) -> ID2D1RenderTarget {
    dc.cast().unwrap()
}

#[link(name = "winmm")]
extern "system" {
    fn timeBeginPeriod(uPeriod: u32) -> u32;
    fn timeEndPeriod(uPeriod: u32) -> u32;
}

/// Scoped 1ms system timer period activator (active ONLY during 60fps animations).
#[derive(Default)]
pub struct HiResTimer {
    active: bool,
}

impl HiResTimer {
    pub fn set_active(&mut self, want_active: bool) {
        if self.active == want_active {
            return;
        }
        unsafe {
            if want_active {
                timeBeginPeriod(1);
            } else {
                timeEndPeriod(1);
            }
        }
        self.active = want_active;
    }
}

impl Drop for HiResTimer {
    fn drop(&mut self) {
        self.set_active(false);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum VectorIcon {
    Prev,
    Play,
    Pause,
    Next,
    Close,
    MusicNote,
    Lock,
    Unlock,
    Search,
}

unsafe fn draw_triangle(
    rt: &ID2D1RenderTarget,
    factory: &ID2D1Factory1,
    p0: (f32, f32),
    p1: (f32, f32),
    p2: (f32, f32),
    brush: &ID2D1SolidColorBrush,
) {
    let Ok(geo) = factory.CreatePathGeometry() else {
        return;
    };
    let Ok(sink) = geo.Open() else {
        return;
    };
    sink.BeginFigure(
        windows_numerics::Vector2 { X: p0.0, Y: p0.1 },
        D2D1_FIGURE_BEGIN_FILLED,
    );
    sink.AddLine(windows_numerics::Vector2 { X: p1.0, Y: p1.1 });
    sink.AddLine(windows_numerics::Vector2 { X: p2.0, Y: p2.1 });
    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
    let _ = sink.Close();
    rt.FillGeometry(&geo, brush, None);
}

/// Draw crisp anti-aliased vector UI icons without relying on uneven font emoji glyphs.
pub unsafe fn draw_vector_icon(
    rt: &ID2D1RenderTarget,
    factory: &ID2D1Factory1,
    icon: VectorIcon,
    rect: D2D_RECT_F,
    brush: &ID2D1SolidColorBrush,
) {
    let cx = (rect.left + rect.right) * 0.5;
    let cy = (rect.top + rect.bottom) * 0.5;
    let s = (rect.right - rect.left).min(rect.bottom - rect.top);

    match icon {
        VectorIcon::Play => {
            let r = s * 0.25;
            draw_triangle(
                rt,
                factory,
                (cx - r * 0.72 + 0.8, cy - r),
                (cx + r * 1.05 + 0.8, cy),
                (cx - r * 0.72 + 0.8, cy + r),
                brush,
            );
        }
        VectorIcon::Pause => {
            let bw = (s * 0.11).max(2.0);
            let bh = s * 0.44;
            let gap = (s * 0.09).max(1.8);
            for sign in [-1.0f32, 1.0f32] {
                let x = cx + sign * (gap * 0.5 + bw * 0.5);
                let rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: x - bw * 0.5,
                        top: cy - bh * 0.5,
                        right: x + bw * 0.5,
                        bottom: cy + bh * 0.5,
                    },
                    radiusX: bw * 0.4,
                    radiusY: bw * 0.4,
                };
                rt.FillRoundedRectangle(&rr, brush);
            }
        }
        VectorIcon::Prev => {
            let r = s * 0.21;
            let bar_w = (s * 0.09).max(1.8);
            let bar_x = cx - r * 1.15;
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: bar_x,
                        top: cy - r,
                        right: bar_x + bar_w,
                        bottom: cy + r,
                    },
                    radiusX: 0.9,
                    radiusY: 0.9,
                },
                brush,
            );
            draw_triangle(
                rt,
                factory,
                (cx + r * 1.1, cy - r),
                (cx - r * 0.65, cy),
                (cx + r * 1.1, cy + r),
                brush,
            );
        }
        VectorIcon::Next => {
            let r = s * 0.21;
            let bar_w = (s * 0.09).max(1.8);
            let bar_x = cx + r * 1.15 - bar_w;
            draw_triangle(
                rt,
                factory,
                (cx - r * 1.1, cy - r),
                (cx + r * 0.65, cy),
                (cx - r * 1.1, cy + r),
                brush,
            );
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: bar_x,
                        top: cy - r,
                        right: bar_x + bar_w,
                        bottom: cy + r,
                    },
                    radiusX: 0.9,
                    radiusY: 0.9,
                },
                brush,
            );
        }
        VectorIcon::Close => {
            let r = s * 0.20;
            let stroke = (s * 0.08).max(1.4);
            rt.DrawLine(
                windows_numerics::Vector2 { X: cx - r, Y: cy - r },
                windows_numerics::Vector2 { X: cx + r, Y: cy + r },
                brush,
                stroke,
                None,
            );
            rt.DrawLine(
                windows_numerics::Vector2 { X: cx + r, Y: cy - r },
                windows_numerics::Vector2 { X: cx - r, Y: cy + r },
                brush,
                stroke,
                None,
            );
        }
        VectorIcon::MusicNote => {
            let stem_w = (s * 0.065).max(1.6);
            let head_rx = s * 0.11;
            let head_ry = s * 0.085;
            let x1 = cx - s * 0.14;
            let y1 = cy + s * 0.16;
            let x2 = cx + s * 0.12;
            let y2 = cy + s * 0.11;
            let top_y1 = cy - s * 0.16;
            let top_y2 = cy - s * 0.21;
            rt.FillEllipse(&D2D1_ELLIPSE { point: windows_numerics::Vector2 { X: x1, Y: y1 }, radiusX: head_rx, radiusY: head_ry }, brush);
            rt.FillEllipse(&D2D1_ELLIPSE { point: windows_numerics::Vector2 { X: x2, Y: y2 }, radiusX: head_rx, radiusY: head_ry }, brush);
            rt.FillRectangle(&D2D_RECT_F { left: x1 + head_rx - stem_w, top: top_y1, right: x1 + head_rx, bottom: y1 }, brush);
            rt.FillRectangle(&D2D_RECT_F { left: x2 + head_rx - stem_w, top: top_y2, right: x2 + head_rx, bottom: y2 }, brush);
            draw_triangle(
                rt,
                factory,
                (x1 + head_rx - stem_w, top_y1),
                (x2 + head_rx, top_y2),
                (x2 + head_rx, top_y2 + s * 0.09),
                brush,
            );
            draw_triangle(
                rt,
                factory,
                (x1 + head_rx - stem_w, top_y1),
                (x2 + head_rx, top_y2 + s * 0.09),
                (x1 + head_rx - stem_w, top_y1 + s * 0.09),
                brush,
            );
        }
        VectorIcon::Lock | VectorIcon::Unlock => {
            let bw = s * 0.42;
            let bh = s * 0.30;
            let body_top = cy - bh * 0.15;
            let rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cx - bw * 0.5,
                    top: body_top,
                    right: cx + bw * 0.5,
                    bottom: body_top + bh,
                },
                radiusX: 2.0,
                radiusY: 2.0,
            };
            rt.FillRoundedRectangle(&rr, brush);
            let arch_r = bw * 0.32;
            let stroke = (s * 0.08).max(1.4);
            let shift_x = if icon == VectorIcon::Unlock { bw * 0.28 } else { 0.0 };
            let arch_rect = D2D_RECT_F {
                left: cx - arch_r + shift_x,
                top: body_top - arch_r * 1.15,
                right: cx + arch_r + shift_x,
                bottom: body_top + arch_r * 0.85,
            };
            rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT { rect: arch_rect, radiusX: arch_r, radiusY: arch_r },
                brush,
                stroke,
                None,
            );
        }
        VectorIcon::Search => {
            let r = s * 0.22;
            let gx = cx - s * 0.06;
            let gy = cy - s * 0.06;
            let stroke = (s * 0.09).max(1.4);
            rt.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: windows_numerics::Vector2 { X: gx, Y: gy },
                    radiusX: r,
                    radiusY: r,
                },
                brush,
                stroke,
                None,
            );
            let h0 = r * 0.72;
            let h1 = s * 0.28;
            rt.DrawLine(
                windows_numerics::Vector2 { X: gx + h0, Y: gy + h0 },
                windows_numerics::Vector2 { X: cx + h1, Y: cy + h1 },
                brush,
                stroke,
                None,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_vector_outline_render_contrast_on_white_bg() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            {
                let d2d = ui_d2d_factory().expect("d2d factory");
                let dw = ui_dwrite_factory().expect("dwrite factory");
                let wic: IWICImagingFactory =
                    CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).expect("wic factory");
                let bmp = wic
                    .CreateBitmap(240, 64, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)
                    .expect("wic bitmap");
                let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    ..Default::default()
                };
                let rt = d2d.CreateWicBitmapRenderTarget(&bmp, &rt_props).expect("wic rt");
                let fmt = create_single_line_format(&dw, 28.0, true, false).expect("fmt");
                let layout = create_text_layout(&dw, "你和我测试", &fmt, 220.0, 56.0).expect("layout");
                let geom = build_text_outline_geometry(&d2d, &layout).expect("outline geometry");
                let stroke = create_round_stroke_style(&d2d);

                let white = rt
                    .CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.99, g: 0.995, b: 1.0, a: 1.0 }, None)
                    .expect("white");
                let outline = rt
                    .CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.03, g: 0.04, b: 0.07, a: 1.0 }, None)
                    .expect("outline");
                let shadow = rt
                    .CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 1.0 }, None)
                    .expect("shadow");

                let origin = windows_numerics::Vector2 { X: 10.0, Y: 10.0 };
                rt.BeginDraw();
                rt.Clear(Some(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }));
                draw_text_vector_outline(
                    &rt,
                    &geom,
                    stroke.as_ref(),
                    origin,
                    3.2,
                    &outline,
                    &shadow,
                    0.92,
                    1.0,
                );
                rt.DrawTextLayout(origin, &layout, &white, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
                rt.EndDraw(None, None).expect("EndDraw");

                let mut px = vec![0u8; 240 * 64 * 4];
                bmp.CopyPixels(std::ptr::null(), 240 * 4, &mut px).expect("CopyPixels");
                let dark_border_px = px
                    .chunks_exact(4)
                    .filter(|c| c[0] < 75 && c[1] < 75 && c[2] < 75)
                    .count();
                assert!(
                    dark_border_px >= 120,
                    "expected strong dark border pixels on white background, got {}",
                    dark_border_px
                );
            }
            CoUninitialize();
        }
    }

    #[test]
    fn test_harmonize_desktop_accent_softens_neon_and_dark() {
        let neon_green = harmonize_desktop_accent(0x00FF66);
        let r = (neon_green >> 16) & 0xFF;
        let g = (neon_green >> 8) & 0xFF;
        let b = neon_green & 0xFF;
        assert!(g > r && g > b);
        assert!(r >= 60, "harmonized color should not be clipping 0% min channel: {:#08X}", neon_green);

        let dark_teal = harmonize_desktop_accent(0x052828);
        assert!(((dark_teal >> 8) & 0xFF) >= 180, "dark accent should be lifted: {:#08X}", dark_teal);
    }
}
