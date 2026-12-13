//! Direct2D renderer for the display list, presented through a DirectComposition
//! swapchain (per-pixel alpha, no redirection bitmap). Frames are drawn into an
//! offscreen "scene" bitmap first so backdrop blur can read what is behind it, and so
//! record mode can read frames back.

use super::color::Color;
use super::dl::*;
use super::svg::{self, Seg};
use std::cell::RefCell;
use std::collections::HashMap;
use std::mem::ManuallyDrop;
use windows::core::{Interface, Result};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows_numerics::{Matrix3x2, Vector2};

fn m(a: &Affine) -> Matrix3x2 {
    Matrix3x2 { M11: a.a, M12: a.b, M21: a.c, M22: a.d, M31: a.e, M32: a.f }
}
fn cf(c: Color) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: c.r, g: c.g, b: c.b, a: c.a }
}
fn rf(r: &Rect) -> D2D_RECT_F {
    D2D_RECT_F { left: r.x, top: r.y, right: r.r(), bottom: r.b() }
}
fn v2(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

pub struct Gfx {
    pub factory: ID2D1Factory1,
    d3d: ID3D11Device,
    pub dc: ID2D1DeviceContext,
    pub dcomp: IDCompositionDevice,
    brush: ID2D1SolidColorBrush,
    round: ID2D1StrokeStyle,
    butt: ID2D1StrokeStyle,
    icons: RefCell<HashMap<&'static str, ID2D1PathGeometry1>>,
    dashes: RefCell<HashMap<(u32, u32), ID2D1StrokeStyle>>,
    /// One copy of the scene per backdrop in a frame: D2D may run a backdrop's blur only
    /// when its layer pops, after a later backdrop has taken its copy.
    scratch: RefCell<Vec<(ID2D1Bitmap1, u32, u32)>>,
    /// render targets for composited layers, reused frame to frame (sizes rounded up to 64 px)
    layers: RefCell<Vec<(ID2D1Bitmap1, u32, u32)>>,
    /// window-sized surfaces for backdrop roots (see `isolated`)
    isos: RefCell<Vec<(ID2D1Bitmap1, u32, u32)>>,
}

impl Drop for Gfx {
    /// D3D11 frees released resources lazily; flush so closing the window gives the memory back.
    fn drop(&mut self) {
        self.trim();
        self.icons.borrow_mut().clear();
        self.dashes.borrow_mut().clear();
        clear_icon_hit();
    }
}

/// Most bitmaps each pool keeps between frames. A frame that needs more draws into a
/// transient bitmap instead, so a pathological scene cannot pin memory.
const MAX_SCRATCH: usize = 4;
const MAX_LAYERS: usize = 8;
const MAX_ISOS: usize = 3;

pub struct Surface {
    pub swap: IDXGISwapChain1,
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual,
    back: Option<ID2D1Bitmap1>,
    /// window-sized copy of the frame, only kept while a frame has backdrops to read from
    scene: Option<ID2D1Bitmap1>,
    pub w: u32,
    pub h: u32,
    pub dpi: f32,
}

fn bitmap(dc: &ID2D1DeviceContext, w: u32, h: u32, dpi: f32, opts: D2D1_BITMAP_OPTIONS) -> Result<ID2D1Bitmap1> {
    let props = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
        dpiX: dpi,
        dpiY: dpi,
        bitmapOptions: opts,
        colorContext: ManuallyDrop::new(None),
    };
    unsafe { dc.CreateBitmap(D2D_SIZE_U { width: w.max(1), height: h.max(1) }, None, 0, &props) }
}

impl Gfx {
    pub fn new() -> Result<Gfx> {
        unsafe {
            let mut d3d = None;
            let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
            let levels =
                [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0];
            if D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                Default::default(),
                flags,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut d3d),
                None,
                None,
            )
            .is_err()
            {
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_WARP,
                    Default::default(),
                    flags,
                    Some(&levels),
                    D3D11_SDK_VERSION,
                    Some(&mut d3d),
                    None,
                    None,
                )?;
            }
            let d3d = d3d.unwrap();
            let dxgi: IDXGIDevice = d3d.cast()?;
            // one queued frame: input-to-photon stays a single refresh
            if let Ok(d1) = d3d.cast::<IDXGIDevice1>() {
                let _ = d1.SetMaximumFrameLatency(1);
            }
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dev = factory.CreateDevice(&dxgi)?;
            let dc = dev.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            dc.SetUnitMode(D2D1_UNIT_MODE_DIPS);
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            // Chromium's grayscale text is closest to gamma 2.2 (measured against the reference
            // pages: DirectWrite's default 1.8 draws stems visibly lighter)
            {
                use windows::Win32::Graphics::DirectWrite::*;
                let dw: IDWriteFactory3 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
                if let Ok(rp) = dw.CreateCustomRenderingParams(
                    2.2,
                    0.5,
                    0.25,
                    0.0,
                    DWRITE_PIXEL_GEOMETRY_FLAT,
                    DWRITE_RENDERING_MODE1_NATURAL_SYMMETRIC,
                    DWRITE_GRID_FIT_MODE_DEFAULT,
                ) {
                    dc.SetTextRenderingParams(&rp);
                }
            }
            let dcomp: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
            let brush = dc.CreateSolidColorBrush(&cf(super::color::BLACK), None)?;
            let stroke = |cap: D2D1_CAP_STYLE, join: D2D1_LINE_JOIN| {
                let p = D2D1_STROKE_STYLE_PROPERTIES1 {
                    startCap: cap,
                    endCap: cap,
                    dashCap: cap,
                    lineJoin: join,
                    miterLimit: 4.0,
                    dashStyle: D2D1_DASH_STYLE_SOLID,
                    dashOffset: 0.0,
                    transformType: D2D1_STROKE_TRANSFORM_TYPE_NORMAL,
                };
                factory.CreateStrokeStyle(&p, None).map(|s| s.cast::<ID2D1StrokeStyle>().unwrap())
            };
            let round = stroke(D2D1_CAP_STYLE_ROUND, D2D1_LINE_JOIN_ROUND)?;
            let butt = stroke(D2D1_CAP_STYLE_FLAT, D2D1_LINE_JOIN_MITER)?;
            Ok(Gfx {
                factory,
                d3d,
                dc,
                dcomp,
                brush,
                round,
                butt,
                icons: RefCell::new(HashMap::new()),
                dashes: RefCell::new(HashMap::new()),
                scratch: RefCell::new(Vec::new()),
                layers: RefCell::new(Vec::new()),
                isos: RefCell::new(Vec::new()),
            })
        }
    }

    /// Hand back everything that only serves drawing: the bitmap pools, the surface's scene copy,
    /// D2D's resource cache and D3D's deferred frees. All of it is rebuilt on the next frame.
    pub fn trim(&self) {
        self.scratch.borrow_mut().clear();
        self.layers.borrow_mut().clear();
        self.isos.borrow_mut().clear();
        unsafe {
            self.dc.SetTarget(None);
            if let Ok(dev) = self.dc.GetDevice() {
                dev.ClearResources(0);
            }
            if let Ok(ctx) = self.d3d.GetImmediateContext() {
                ctx.ClearState();
                ctx.Flush();
            }
            if let Ok(d3) = self.d3d.cast::<IDXGIDevice3>() {
                d3.Trim();
            }
        }
    }

    /// `trim`, plus the surface's own scratch bitmap (the idle window keeps only its swapchain).
    pub fn trim_surface(&self, s: &mut Surface) {
        s.scene = None;
        self.trim();
    }

    pub fn surface(&self, hwnd: HWND, w: u32, h: u32, dpi: f32) -> Result<Surface> {
        unsafe {
            let fac: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w.max(1),
                Height: h.max(1),
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                Flags: 0,
            };
            let swap = fac.CreateSwapChainForComposition(&self.d3d, &desc, None)?;
            let target = self.dcomp.CreateTargetForHwnd(hwnd, true)?;
            let visual = self.dcomp.CreateVisual()?;
            visual.SetContent(&swap)?;
            target.SetRoot(&visual)?;
            self.dcomp.Commit()?;
            Ok(Surface { swap, _target: target, _visual: visual, back: None, scene: None, w, h, dpi })
        }
    }

    pub fn resize(&self, s: &mut Surface, w: u32, h: u32, dpi: f32) -> Result<()> {
        if s.w == w && s.h == h && s.dpi == dpi && s.back.is_some() {
            return Ok(());
        }
        unsafe {
            self.dc.SetTarget(None);
            s.back = None;
            s.scene = None;
            s.swap.ResizeBuffers(2, w.max(1), h.max(1), DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SWAP_CHAIN_FLAG(0))?;
        }
        s.w = w;
        s.h = h;
        s.dpi = dpi;
        Ok(())
    }

    /// Draw a frame and present it.
    pub fn present(&self, s: &mut Surface, root: &Group, clear: Color) -> Result<()> {
        unsafe {
            if s.back.is_none() {
                let surf: IDXGISurface = s.swap.GetBuffer(0)?;
                let props = D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: s.dpi,
                    dpiY: s.dpi,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                    colorContext: ManuallyDrop::new(None),
                };
                s.back = Some(self.dc.CreateBitmapFromDxgiSurface(&surf, Some(&props))?);
            }
            let back = s.back.clone().unwrap();
            if !has_backdrop(root) {
                // nothing reads the frame back: draw straight into the swapchain buffer
                self.draw_scene(&back, s.dpi, root, clear)?;
            } else {
                // backdrops blur what is behind them, which needs a bitmap D2D can read
                if s.scene.is_none() {
                    s.scene = Some(bitmap(&self.dc, s.w, s.h, s.dpi, D2D1_BITMAP_OPTIONS_TARGET)?);
                }
                let scene = s.scene.clone().unwrap();
                self.draw_scene(&scene, s.dpi, root, clear)?;
                self.dc.SetTarget(&back);
                self.dc.SetDpi(s.dpi, s.dpi);
                self.dc.BeginDraw();
                self.dc.SetTransform(&m(&Affine::ID));
                self.dc.DrawImage(
                    &scene,
                    None,
                    None,
                    D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                    D2D1_COMPOSITE_MODE_SOURCE_COPY,
                );
                self.dc.EndDraw(None, None)?;
            }
            self.dc.SetTarget(None);
            // the host paces frames with DwmFlush, so several windows can animate at once
            s.swap.Present(0, DXGI_PRESENT(0)).ok()?;
        }
        Ok(())
    }

    /// Render offscreen and return straight-alpha RGBA pixels (record mode).
    pub fn render_rgba(&self, w: u32, h: u32, dpi: f32, root: &Group, clear: Color) -> Result<Vec<u8>> {
        unsafe {
            let scene = bitmap(&self.dc, w, h, dpi, D2D1_BITMAP_OPTIONS_TARGET)?;
            self.draw_scene(&scene, dpi, root, clear)?;
            let read = bitmap(&self.dc, w, h, dpi, D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW)?;
            read.CopyFromBitmap(None, &scene, None)?;
            let map = read.Map(D2D1_MAP_OPTIONS_READ)?;
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for y in 0..h {
                let row = std::slice::from_raw_parts(map.bits.add((y * map.pitch) as usize), (w * 4) as usize);
                for px in row.chunks(4) {
                    let a = px[3] as f32 / 255.0;
                    let un = |v: u8| if a > 0.0 { ((v as f32 / a).round()).min(255.0) as u8 } else { 0 };
                    out.extend_from_slice(&[un(px[2]), un(px[1]), un(px[0]), px[3]]);
                }
            }
            read.Unmap()?;
            Ok(out)
        }
    }

    /// Draw one frame offscreen and wait until the device has finished it (`SB_BENCH`, record mode).
    pub fn bench_draw(&self, w: u32, h: u32, dpi: f32, root: &Group, clear: Color) -> Result<()> {
        unsafe {
            let scene = bitmap(&self.dc, w, h, dpi, D2D1_BITMAP_OPTIONS_TARGET)?;
            self.draw_scene(&scene, dpi, root, clear)?;
            let read = bitmap(&self.dc, 1, 1, dpi, D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW)?;
            read.CopyFromBitmap(None, &scene, Some(&D2D_RECT_U { left: 0, top: 0, right: 1, bottom: 1 }))?;
            read.Map(D2D1_MAP_OPTIONS_READ)?;
            read.Unmap()
        }
    }

    fn draw_scene(&self, scene: &ID2D1Bitmap1, dpi: f32, root: &Group, clear: Color) -> Result<()> {
        unsafe {
            self.dc.SetTarget(scene);
            self.dc.SetDpi(dpi, dpi);
            self.dc.BeginDraw();
            self.dc.Clear(Some(&cf(clear)));
            self.dc.SetTransform(&m(&Affine::ID));
            let mut cx = DrawCx { scene, dpi, nback: 0, nlayer: 0, niso: 0 };
            self.group(&mut cx, root, &Affine::ID);
            self.dc.EndDraw(None, None)?;
            self.dc.SetTarget(None);
        }
        Ok(())
    }

    // ------------------------------------------------------------------ geometry helpers

    fn rr_geom(&self, rr: &RRect) -> Option<ID2D1Geometry> {
        unsafe {
            if let Some(r) = rr.uniform() {
                let d = D2D1_ROUNDED_RECT { rect: rf(&rr.rect), radiusX: r, radiusY: r };
                return self.factory.CreateRoundedRectangleGeometry(&d).ok().map(|g| g.cast().unwrap());
            }
            let path = self.factory.CreatePathGeometry().ok()?;
            let sink = path.Open().ok()?;
            let r = &rr.rect;
            let [tl, tr, br, bl] = rr.r;
            let arc = |x: f32, y: f32, rad: f32| D2D1_ARC_SEGMENT {
                point: v2(x, y),
                size: D2D_SIZE_F { width: rad, height: rad },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: D2D1_ARC_SIZE_SMALL,
            };
            sink.BeginFigure(v2(r.x + tl, r.y), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLine(v2(r.r() - tr, r.y));
            if tr > 0.0 {
                sink.AddArc(&arc(r.r(), r.y + tr, tr));
            }
            sink.AddLine(v2(r.r(), r.b() - br));
            if br > 0.0 {
                sink.AddArc(&arc(r.r() - br, r.b(), br));
            }
            sink.AddLine(v2(r.x + bl, r.b()));
            if bl > 0.0 {
                sink.AddArc(&arc(r.x, r.b() - bl, bl));
            }
            sink.AddLine(v2(r.x, r.y + tl));
            if tl > 0.0 {
                sink.AddArc(&arc(r.x + tl, r.y, tl));
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close().ok()?;
            Some(path.cast().unwrap())
        }
    }

    /// `outer` minus `hole` (even-odd).
    fn ring_geom(&self, outer: &RRect, hole: &RRect) -> Option<ID2D1Geometry> {
        let a = self.rr_geom(outer)?;
        let b = self.rr_geom(hole)?;
        unsafe {
            self.factory
                .CreateGeometryGroup(D2D1_FILL_MODE_ALTERNATE, &[Some(a), Some(b)])
                .ok()
                .map(|g| g.cast().unwrap())
        }
    }

    fn icon(&self, name: &'static str) -> Option<ID2D1PathGeometry1> {
        if let Some(g) = self.icons.borrow().get(name) {
            return Some(g.clone());
        }
        let g = icon_geometry(&self.factory, name, false)?;
        self.icons.borrow_mut().insert(name, g.clone());
        Some(g)
    }

    fn dash(&self, len: f32, off: f32) -> ID2D1StrokeStyle {
        let k = ((len * 100.0) as u32, (off * 100.0) as u32);
        if let Some(s) = self.dashes.borrow().get(&k) {
            return s.clone();
        }
        let p = D2D1_STROKE_STYLE_PROPERTIES1 {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            dashCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            miterLimit: 4.0,
            dashStyle: D2D1_DASH_STYLE_CUSTOM,
            dashOffset: off,
            transformType: D2D1_STROKE_TRANSFORM_TYPE_NORMAL,
        };
        let s: ID2D1StrokeStyle =
            unsafe { self.factory.CreateStrokeStyle(&p, Some(&[len, len])).unwrap().cast().unwrap() };
        self.dashes.borrow_mut().insert(k, s.clone());
        s
    }

    fn brush(&self, p: &Paint) -> Option<ID2D1Brush> {
        unsafe {
            match p {
                Paint::Solid(c) => {
                    self.brush.SetColor(&cf(*c));
                    Some(self.brush.cast().unwrap())
                }
                Paint::Linear { x0, y0, x1, y1, stops } => {
                    let st = self.stops(stops)?;
                    let props =
                        D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: v2(*x0, *y0), endPoint: v2(*x1, *y1) };
                    self.dc.CreateLinearGradientBrush(&props, None, &st).ok().map(|b| b.cast().unwrap())
                }
                Paint::Radial { cx, cy, rx, ry, stops } => {
                    let st = self.stops(stops)?;
                    let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                        center: v2(*cx, *cy),
                        gradientOriginOffset: v2(0.0, 0.0),
                        radiusX: *rx,
                        radiusY: *ry,
                    };
                    self.dc.CreateRadialGradientBrush(&props, None, &st).ok().map(|b| b.cast().unwrap())
                }
            }
        }
    }

    fn stops(&self, stops: &[(f32, Color)]) -> Option<ID2D1GradientStopCollection> {
        let s: Vec<D2D1_GRADIENT_STOP> =
            stops.iter().map(|(p, c)| D2D1_GRADIENT_STOP { position: *p, color: cf(*c) }).collect();
        unsafe {
            self.dc
                .CreateGradientStopCollection(
                    &s,
                    D2D1_COLOR_SPACE_SRGB,
                    D2D1_COLOR_SPACE_SRGB,
                    D2D1_BUFFER_PRECISION_8BPC_UNORM,
                    D2D1_EXTEND_MODE_CLAMP,
                    D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED,
                )
                .ok()
                .map(|c| c.cast().unwrap())
        }
    }

    fn layer(&self, mask: Option<ID2D1Geometry>, opacity: f32) {
        let p = D2D1_LAYER_PARAMETERS1 {
            contentBounds: D2D_RECT_F { left: -1e7, top: -1e7, right: 1e7, bottom: 1e7 },
            geometricMask: ManuallyDrop::new(mask),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: m(&Affine::ID),
            opacity,
            opacityBrush: ManuallyDrop::new(None),
            layerOptions: D2D1_LAYER_OPTIONS1_NONE,
        };
        unsafe {
            self.dc.PushLayer(&p, None);
        }
        let mut p = p;
        unsafe {
            ManuallyDrop::drop(&mut p.geometricMask);
        }
    }

    // ------------------------------------------------------------------ drawing

    fn group(&self, cx: &mut DrawCx, g: &Group, parent: &Affine) {
        if g.opacity <= 0.001 || g.items.is_empty() {
            return;
        }
        let rounded;
        let parent = if g.layer && !g.moving && g.tf.then(parent).is_translate() {
            let t = g.tf.then(parent);
            let k = cx.dpi / 96.0;
            let (dx, dy) = ((t.e * k).round() / k - t.e, (t.f * k).round() / k - t.f);
            rounded = parent.then(&Affine::translate(dx, dy));
            &rounded
        } else {
            parent
        };
        let tf = g.tf.then(parent);
        unsafe { self.dc.SetTransform(&m(&tf)) };
        if (g.moving || (g.layer && !tf.is_translate())) && g.blur <= 0.05 && !has_under(g) {
            self.rastered(cx, g, parent);
            return;
        }
        if g.blur > 0.05 {
            self.blurred(cx, g, &tf);
            return;
        }
        // an element with opacity < 1 is a backdrop root: see `isolated`
        if g.opacity < 0.999 && has_backdrop(g) {
            self.isolated(cx, g, parent);
            return;
        }
        let mut pushed = 0;
        let mut aa_clip = false;
        let snapped_clip = g.clip.map(|c| snap(&c, &tf, cx.dpi / 96.0));
        if let Some(clip) = &snapped_clip {
            if clip.uniform() == Some(0.0) && tf.is_translate() && g.opacity >= 0.999 {
                unsafe { self.dc.PushAxisAlignedClip(&rf(&clip.rect), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
                aa_clip = true;
            } else {
                self.layer(self.rr_geom(clip), g.opacity);
                pushed += 1;
            }
        }
        if !g.clip.is_some_and(|_| !aa_clip) && g.opacity < 0.999 {
            self.layer(None, g.opacity);
            pushed += 1;
        }
        for it in &g.items {
            self.cmd(cx, it, &tf);
        }
        unsafe {
            self.dc.SetTransform(&m(&tf));
            for _ in 0..pushed {
                self.dc.PopLayer();
            }
            if aa_clip {
                self.dc.PopAxisAlignedClip();
            }
        }
    }

    /// A group with opacity < 1 that holds backdrop-filters. It is a Backdrop Root (Filter
    /// Effects 2): it paints into a transparent surface of its own, its own `backdrop-filter`
    /// reads what lies behind it, its descendants' read only what it has painted so far, and the
    /// surface is composited with the opacity at the end. A dialog inside a fading scrim thus
    /// fades with it and frosts the scrim, not the page.
    fn isolated(&self, cx: &mut DrawCx, g: &Group, parent: &Affine) {
        unsafe {
            let s = cx.scene.GetPixelSize();
            let surface = {
                let mut pool = self.isos.borrow_mut();
                let i = cx.niso;
                cx.niso += 1;
                if pool.get(i).is_some_and(|(_, w, h)| *w != s.width || *h != s.height) {
                    pool.truncate(i);
                }
                if pool.len() <= i {
                    let Ok(b) = bitmap(&self.dc, s.width, s.height, cx.dpi, D2D1_BITMAP_OPTIONS_TARGET) else { return };
                    if i >= MAX_ISOS {
                        // over the cap: used for this frame only
                        b
                    } else {
                        pool.push((b.clone(), s.width, s.height));
                        b
                    }
                } else {
                    pool[i].0.clone()
                }
            };
            let prev = self.dc.GetTarget().ok();
            self.dc.SetTarget(&surface);
            self.dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
            let (own, rest): (Vec<Cmd>, Vec<Cmd>) =
                g.items.iter().cloned().partition(|c| matches!(c, Cmd::Backdrop { .. }));
            // its own backdrop: what is behind it
            if !own.is_empty() {
                self.group(cx, &Group { opacity: 1.0, items: own, ..g.clone_shallow() }, parent);
            }
            // everything inside: backdrops read this surface
            let mut inner = DrawCx { scene: &surface, dpi: cx.dpi, nback: cx.nback, nlayer: cx.nlayer, niso: cx.niso };
            self.group(&mut inner, &Group { opacity: 1.0, items: rest, ..g.clone_shallow() }, parent);
            (cx.nback, cx.nlayer, cx.niso) = (inner.nback, inner.nlayer, inner.niso);
            self.dc.SetTarget(prev.as_ref());
            self.dc.SetTransform(&m(&Affine::ID));
            let k = cx.dpi / 96.0;
            let dst = D2D_RECT_F { left: 0.0, top: 0.0, right: s.width as f32 / k, bottom: s.height as f32 / k };
            self.dc.DrawBitmap(&surface, Some(&dst), g.opacity, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None, None);
            self.dc.SetTransform(&m(parent));
        }
    }

    /// A composited layer under a scale: Chromium rasterises the layer's contents at scale 1 in
    /// layer space and the compositor draws that bitmap through the transform, filtered
    /// bilinearly, so text and edges come out resampled rather than re-drawn at the new size.
    /// Its backdrop-filter is applied at composite time, so backdrops are drawn live first.
    /// Rasterize a recorded picture into a pooled layer bitmap (whole device pixels from
    /// `origin`) and draw it through `tf` with bilinear filtering, as a compositor would.
    fn draw_layer(
        &self,
        cx: &mut DrawCx,
        list: &ID2D1CommandList,
        origin: (f32, f32),
        px: (u32, u32),
        tf: &Affine,
        opacity: f32,
    ) {
        let (ox, oy) = origin;
        let (pw, ph) = px;
        let k = cx.dpi / 96.0;
        unsafe {
            let prev = self.dc.GetTarget().ok();
            let bmp = {
                let mut pool = self.layers.borrow_mut();
                let i = cx.nlayer;
                cx.nlayer += 1;
                let fits = pool.get(i).is_some_and(|(_, w, h)| *w >= pw && *h >= ph);
                if !fits {
                    let (bw, bh) = (pw.div_ceil(64) * 64, ph.div_ceil(64) * 64);
                    let Ok(b) = bitmap(&self.dc, bw, bh, cx.dpi, D2D1_BITMAP_OPTIONS_TARGET) else { return };
                    if i < pool.len() {
                        pool[i] = (b.clone(), bw, bh);
                    } else if i < MAX_LAYERS && i == pool.len() {
                        pool.push((b.clone(), bw, bh));
                    }
                    b
                } else {
                    pool[i].0.clone()
                }
            };
            self.dc.SetTarget(&bmp);
            self.dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
            self.dc.SetTransform(&m(&Affine::translate(-ox, -oy)));
            self.dc.DrawImage(list, None, None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
            self.dc.SetTarget(prev.as_ref());
            self.dc.SetTransform(&m(&Affine::translate(ox, oy).then(tf)));
            let dst = D2D_RECT_F { left: 0.0, top: 0.0, right: pw as f32 / k, bottom: ph as f32 / k };
            self.dc.DrawBitmap(&bmp, Some(&dst), opacity, D2D1_INTERPOLATION_MODE_LINEAR, Some(&dst), None);
        }
    }

    fn rastered(&self, cx: &mut DrawCx, g: &Group, parent: &Affine) {
        // Chromium paints the layer's contents snapped at the box's static position and applies
        // only the animated transform fractionally: snap the layout part, then transform
        let tf = {
            let at = Affine::translate(g.origin.0, g.origin.1).then(parent);
            let k = cx.dpi / 96.0;
            let own = g.tf.then(&Affine::translate(-g.origin.0, -g.origin.1));
            if g.moving && at.is_translate() {
                let snapped = Affine::translate((at.e * k).round() / k - at.e, (at.f * k).round() / k - at.f);
                own.then(&at).then(&snapped)
            } else if g.moving {
                // under a transformed (animating) parent the offset snaps in that parent's space
                let (ox, oy) = ((g.origin.0 * k).round() / k, (g.origin.1 * k).round() / k);
                own.then(&Affine::translate(ox, oy)).then(parent)
            } else {
                g.tf.then(parent)
            }
        };
        let backs = only_backdrops(g);
        if !backs.items.is_empty() {
            self.group(cx, &Group { layer: false, moving: false, ..backs }, parent);
        }
        unsafe {
            // animating descendants are layers of their own: composited once, with their full
            // transform, above this layer's picture (not resampled twice inside it)
            let mut lifted = Vec::new();
            let stripped = lift_moving(&strip_backdrops(g), Affine::ID, 1.0, &[], &mut lifted);
            let content = Group { tf: Affine::ID, opacity: 1.0, layer: false, moving: false, ..stripped };
            let Ok(list) = self.dc.CreateCommandList() else { return };
            let prev = self.dc.GetTarget().ok();
            self.dc.SetTarget(&list);
            self.dc.SetTransform(&m(&Affine::ID));
            self.group(cx, &content, &Affine::ID);
            let _ = list.Close();
            self.dc.SetTarget(prev.as_ref());
            // everything may have been lifted out, leaving an empty (infinite-bounds) picture:
            // then only the lifted children draw
            if let Ok(b) = self.dc.GetImageLocalBounds(&list) {
                let k = cx.dpi / 96.0;
                let (ox, oy) = ((b.left * k).floor() / k, (b.top * k).floor() / k);
                let (pw, ph) = (((b.right - ox) * k).ceil(), ((b.bottom - oy) * k).ceil());
                if b.left.is_finite() && b.bottom.is_finite() && pw >= 1.0 && ph >= 1.0 && pw <= 8192.0 && ph <= 8192.0
                {
                    self.draw_layer(cx, &list, (ox, oy), (pw as u32, ph as u32), &tf, g.opacity);
                }
            }
            // the layer's own clip bounds what was lifted out of it, as it bounds the rest
            let own = g.clip.map(|c| (c, Affine::ID));
            for l in lifted {
                let c = Group { opacity: l.child.opacity * l.op * g.opacity, ..l.child };
                let mut pushed = 0;
                for (clip, at) in own.iter().chain(&l.clips) {
                    let geo = self
                        .rr_geom(clip)
                        .and_then(|x| self.factory.CreateTransformedGeometry(&x, &m(&at.then(&tf))).ok());
                    self.dc.SetTransform(&m(&Affine::ID));
                    self.layer(geo.map(|x| x.cast().unwrap()), 1.0);
                    pushed += 1;
                }
                self.group(cx, &c, &l.acc.then(&tf));
                self.dc.SetTransform(&m(&Affine::ID));
                for _ in 0..pushed {
                    self.dc.PopLayer();
                }
            }
            self.dc.SetTransform(&m(parent));
        }
    }

    /// CSS `filter: blur()` on a whole group (page-out transition).
    fn blurred(&self, cx: &mut DrawCx, g: &Group, tf: &Affine) {
        unsafe {
            let Ok(list) = self.dc.CreateCommandList() else { return };
            let prev = self.dc.GetTarget().ok();
            self.dc.SetTarget(&list);
            let inner = Group { blur: 0.0, opacity: 1.0, tf: Affine::ID, ..g.clone() };
            self.group(cx, &inner, &Affine::ID);
            let _ = list.Close();
            self.dc.SetTarget(prev.as_ref());
            self.dc.SetTransform(&m(tf));
            let Ok(fx) = self.dc.CreateEffect(&CLSID_D2D1GaussianBlur) else { return };
            fx.SetInput(0, &list, true);
            let _ = fx.SetValue(
                D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32,
                D2D1_PROPERTY_TYPE_FLOAT,
                &g.blur.to_le_bytes(),
            );
            if g.opacity < 0.999 {
                self.layer(None, g.opacity);
            }
            if let Ok(out) = fx.GetOutput() {
                self.dc.DrawImage(&out, None, None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
            }
            if g.opacity < 0.999 {
                self.dc.PopLayer();
            }
        }
    }

    fn cmd(&self, cx: &mut DrawCx, c: &Cmd, tf: &Affine) {
        unsafe {
            match c {
                Cmd::Group(g) => {
                    self.group(cx, g, tf);
                    self.dc.SetTransform(&m(tf));
                }
                Cmd::Under(a, b) => {
                    // ::view-transition-old, then -new over it. The UA blends the pair with
                    // `mix-blend-mode: plus-lighter`, but through an animation of its own, which
                    // the app's `animation:` overrides replace: they blend normally.
                    // Both sit at whole pixels (see the view transition in pages.rs), so neither
                    // is resampled.
                    self.group(cx, &Group { moving: false, ..(**b).clone() }, tf);
                    self.group(cx, &Group { moving: false, ..(**a).clone() }, tf);
                    self.dc.SetTransform(&m(tf));
                }
                Cmd::Fill(rr, p) => {
                    if p.invisible() || rr.rect.w <= 0.0 || rr.rect.h <= 0.0 {
                        return;
                    }
                    let rr = &snap(rr, tf, cx.dpi / 96.0);
                    let Some(b) = self.brush(p) else { return };
                    match rr.uniform() {
                        Some(0.0) => self.dc.FillRectangle(&rf(&rr.rect), &b),
                        Some(r) => self.dc.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT { rect: rf(&rr.rect), radiusX: r, radiusY: r },
                            &b,
                        ),
                        None => {
                            if let Some(g) = self.rr_geom(rr) {
                                self.dc.FillGeometry(&g, &b, None);
                            }
                        }
                    }
                }
                Cmd::Ellipse { cx: x, cy: y, rx, ry, paint } => {
                    if paint.invisible() {
                        return;
                    }
                    if let Some(b) = self.brush(paint) {
                        self.dc.FillEllipse(&D2D1_ELLIPSE { point: v2(*x, *y), radiusX: *rx, radiusY: *ry }, &b);
                    }
                }
                Cmd::Ring { rr, width, color } => {
                    if color.is_clear() || *width <= 0.0 {
                        return;
                    }
                    self.brush.SetColor(&cf(*color));
                    let rr = &snap(rr, tf, cx.dpi / 96.0);
                    match rr.uniform() {
                        Some(r) => self.dc.DrawRoundedRectangle(
                            &D2D1_ROUNDED_RECT { rect: rf(&rr.rect), radiusX: r.max(0.0), radiusY: r.max(0.0) },
                            &self.brush,
                            *width,
                            &self.butt,
                        ),
                        None => {
                            if let Some(g) = self.rr_geom(rr) {
                                self.dc.DrawGeometry(&g, &self.brush, *width, &self.butt);
                            }
                        }
                    }
                }
                Cmd::Inset { rr, hole, color } => {
                    if color.is_clear() {
                        return;
                    }
                    self.brush.SetColor(&cf(*color));
                    let k = cx.dpi / 96.0;
                    // the hole keeps its exact inset from the snapped box (Chromium insets the
                    // snapped border box by the spread), so a 1.5px ring is 1.5px on every side
                    let s = snap(rr, tf, k);
                    let (dx, dy) = (s.rect.x - rr.rect.x, s.rect.y - rr.rect.y);
                    let (dw, dh) = (s.rect.w - rr.rect.w, s.rect.h - rr.rect.h);
                    let hole = &RRect {
                        rect: Rect::new(hole.rect.x + dx, hole.rect.y + dy, hole.rect.w + dw, hole.rect.h + dh),
                        r: hole.r,
                    };
                    let rr = &s;
                    let big = RRect::new(rr.rect.inset(-4.0), 0.0);
                    self.layer(self.rr_geom(rr), 1.0);
                    if let Some(g) = self.ring_geom(&big, hole) {
                        self.dc.FillGeometry(&g, &self.brush, None);
                    }
                    self.dc.PopLayer();
                }
                Cmd::Shadow { shape, blur, color, clip_out } => {
                    let k = cx.dpi / 96.0;
                    // Chromium snaps the border box, then spreads and offsets it exactly: a
                    // 1.5px ring keeps its anti-aliased half pixel instead of snapping to 1 or 2
                    let b = snap(clip_out, tf, k);
                    let (dx, dy) = (b.rect.x - clip_out.rect.x, b.rect.y - clip_out.rect.y);
                    let (dw, dh) = (b.rect.w - clip_out.rect.w, b.rect.h - clip_out.rect.h);
                    let shape = RRect {
                        rect: Rect::new(shape.rect.x + dx, shape.rect.y + dy, shape.rect.w + dw, shape.rect.h + dh),
                        r: shape.r,
                    };
                    self.shadow(&shape, *blur, *color, &b)
                }
                Cmd::Text { text, x, y, color } => {
                    if color.is_clear() {
                        return;
                    }
                    self.brush.SetColor(&cf(*color));
                    self.dc.DrawTextLayout(v2(*x, *y), &text.layout, &self.brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
                }
                Cmd::Icon { name, x, y, size, color, stroke, fill, dash } => {
                    let Some(g) = self.icon(name) else { return };
                    let k = size / 24.0;
                    // replaced content (inline <svg>) sits on a pixel-snapped box
                    let o = snap_rect(&Rect::new(*x, *y, 0.0, 0.0), tf, cx.dpi / 96.0);
                    let local = Affine::scale(k, k).then(&Affine::translate(o.x, o.y)).then(tf);
                    self.dc.SetTransform(&m(&local));
                    if let Some(f) = fill {
                        if !f.is_clear() {
                            self.brush.SetColor(&cf(*f));
                            self.dc.FillGeometry(&g, &self.brush, None);
                        }
                    }
                    if *stroke > 0.0 && !color.is_clear() {
                        self.brush.SetColor(&cf(*color));
                        let st = match dash {
                            Some((len, off)) => self.dash(len / stroke, off / stroke),
                            None => self.round.clone(),
                        };
                        self.dc.DrawGeometry(&g, &self.brush, *stroke, &st);
                    }
                    self.dc.SetTransform(&m(tf));
                }
                Cmd::Backdrop { rr, blur, saturate } => {
                    let rr = snap(rr, tf, cx.dpi / 96.0);
                    self.backdrop(cx, &rr, *blur, *saturate, tf)
                }
                Cmd::TopBorder { rr, width, color } => {
                    if color.is_clear() {
                        return;
                    }
                    // Top edge plus the upper half of each top corner, centred in the border.
                    let r = rr.r[0];
                    let h = width / 2.0;
                    let rect = rr.rect.inset(h);
                    let ri = (r - h).max(0.0);
                    let Ok(path) = self.factory.CreatePathGeometry() else { return };
                    let Ok(sink) = path.Open() else { return };
                    let s45 = std::f32::consts::FRAC_1_SQRT_2;
                    let (lx, ly) = (rect.x + ri - ri * s45, rect.y + ri - ri * s45);
                    sink.BeginFigure(v2(lx, ly), D2D1_FIGURE_BEGIN_HOLLOW);
                    let arc = |x: f32, y: f32| D2D1_ARC_SEGMENT {
                        point: v2(x, y),
                        size: D2D_SIZE_F { width: ri, height: ri },
                        rotationAngle: 0.0,
                        sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                        arcSize: D2D1_ARC_SIZE_SMALL,
                    };
                    sink.AddArc(&arc(rect.x + ri, rect.y));
                    sink.AddLine(v2(rect.r() - ri, rect.y));
                    sink.AddArc(&arc(rect.r() - ri + ri * s45, rect.y + ri - ri * s45));
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    let _ = sink.Close();
                    self.brush.SetColor(&cf(*color));
                    self.dc.DrawGeometry(&path, &self.brush, *width, &self.butt);
                }
            }
        }
    }

    fn shadow(&self, shape: &RRect, blur: f32, color: Color, clip_out: &RRect) {
        if color.is_clear() {
            return;
        }
        unsafe {
            // Outer shadows never show under the box itself (CSS clips them to outside the border box).
            let pad = blur * 1.5 + 2.0;
            let around = RRect::new(
                Rect::new(
                    shape.rect.x.min(clip_out.rect.x) - pad,
                    shape.rect.y.min(clip_out.rect.y) - pad,
                    shape.rect.w.max(clip_out.rect.w) + 2.0 * pad + (shape.rect.x - clip_out.rect.x).abs(),
                    shape.rect.h.max(clip_out.rect.h) + 2.0 * pad + (shape.rect.y - clip_out.rect.y).abs(),
                ),
                0.0,
            );
            self.layer(self.ring_geom(&around, clip_out), 1.0);
            if blur <= 0.05 {
                if let Some(b) = self.brush(&Paint::Solid(color)) {
                    if let Some(g) = self.rr_geom(shape) {
                        self.dc.FillGeometry(&g, &b, None);
                    }
                }
            } else if let (Ok(list), Ok(fx)) = (self.dc.CreateCommandList(), self.dc.CreateEffect(&CLSID_D2D1Shadow)) {
                let prev = self.dc.GetTarget().ok();
                let tf = {
                    let mut t = Matrix3x2::default();
                    self.dc.GetTransform(&mut t);
                    t
                };
                self.dc.SetTarget(&list);
                self.brush.SetColor(&cf(Color { a: 1.0, ..color }));
                if let Some(g) = self.rr_geom(shape) {
                    self.dc.FillGeometry(&g, &self.brush, None);
                }
                let _ = list.Close();
                self.dc.SetTarget(prev.as_ref());
                self.dc.SetTransform(&tf);
                fx.SetInput(0, &list, true);
                let sd = blur / 2.0;
                let _ = fx.SetValue(
                    D2D1_SHADOW_PROP_BLUR_STANDARD_DEVIATION.0 as u32,
                    D2D1_PROPERTY_TYPE_FLOAT,
                    &sd.to_le_bytes(),
                );
                let col = [color.r, color.g, color.b, color.a];
                let bytes: Vec<u8> = col.iter().flat_map(|v| v.to_le_bytes()).collect();
                let _ = fx.SetValue(D2D1_SHADOW_PROP_COLOR.0 as u32, D2D1_PROPERTY_TYPE_VECTOR4, &bytes);
                if let Ok(out) = fx.GetOutput() {
                    // the list was recorded in world space already
                    self.dc.SetTransform(&m(&Affine::ID));
                    self.dc.DrawImage(
                        &out,
                        None,
                        None,
                        D2D1_INTERPOLATION_MODE_LINEAR,
                        D2D1_COMPOSITE_MODE_SOURCE_OVER,
                    );
                    self.dc.SetTransform(&tf);
                }
            }
            self.dc.PopLayer();
        }
    }

    fn backdrop(&self, cx: &mut DrawCx, rr: &RRect, blur: f32, saturate: f32, tf: &Affine) {
        unsafe {
            let k = cx.dpi / 96.0;
            let dev = tf.bounds(&rr.rect);
            let margin = blur * 3.0;
            let (sw, sh) = {
                let s = cx.scene.GetPixelSize();
                (s.width, s.height)
            };
            let x0 = (((dev.x - margin) * k).floor().max(0.0)) as u32;
            let y0 = (((dev.y - margin) * k).floor().max(0.0)) as u32;
            let x1 = (((dev.r() + margin) * k).ceil() as u32).min(sw);
            let y1 = (((dev.b() + margin) * k).ceil() as u32).min(sh);
            if x1 <= x0 || y1 <= y0 {
                return;
            }
            let tmp = {
                let mut s = self.scratch.borrow_mut();
                let i = cx.nback;
                cx.nback += 1;
                if s.get(i).is_some_and(|(_, w, h)| *w != sw || *h != sh) {
                    s.truncate(i);
                }
                if s.len() <= i {
                    let Ok(b) = bitmap(&self.dc, sw, sh, cx.dpi, D2D1_BITMAP_OPTIONS_NONE) else { return };
                    if i < MAX_SCRATCH {
                        s.push((b.clone(), sw, sh));
                    }
                    b
                } else {
                    s[i].0.clone()
                }
            };
            let _ = self.dc.Flush(None, None);
            let src = D2D_RECT_U { left: x0, top: y0, right: x1, bottom: y1 };
            if tmp.CopyFromBitmap(Some(&D2D_POINT_2U { x: x0, y: y0 }), cx.scene, Some(&src)).is_err() {
                return;
            }
            let Ok(fx) = self.dc.CreateEffect(&CLSID_D2D1GaussianBlur) else { return };
            fx.SetInput(0, &tmp, true);
            let _ = fx.SetValue(
                D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32,
                D2D1_PROPERTY_TYPE_FLOAT,
                &blur.to_le_bytes(),
            );
            let _ =
                fx.SetValue(D2D1_GAUSSIANBLUR_PROP_BORDER_MODE.0 as u32, D2D1_PROPERTY_TYPE_ENUM, &1u32.to_le_bytes());
            let mut out = fx.GetOutput().ok();
            if (saturate - 1.0).abs() > 0.01 {
                if let Ok(cm) = self.dc.CreateEffect(&CLSID_D2D1ColorMatrix) {
                    cm.SetInput(0, out.as_ref(), true);
                    let s = saturate;
                    // CSS saturate() matrix (filter-effects-1), as a 5x4 row-major for D2D (columns = outputs).
                    let (lr, lg, lb) = (0.2126, 0.7152, 0.0722);
                    let mat: [f32; 20] = [
                        lr + (1.0 - lr) * s,
                        lr - lr * s,
                        lr - lr * s,
                        0.0,
                        lg - lg * s,
                        lg + (1.0 - lg) * s,
                        lg - lg * s,
                        0.0,
                        lb - lb * s,
                        lb - lb * s,
                        lb + (1.0 - lb) * s,
                        0.0,
                        0.0,
                        0.0,
                        0.0,
                        1.0,
                        0.0,
                        0.0,
                        0.0,
                        0.0,
                    ];
                    let bytes: Vec<u8> = mat.iter().flat_map(|v| v.to_le_bytes()).collect();
                    let _ =
                        cm.SetValue(D2D1_COLORMATRIX_PROP_COLOR_MATRIX.0 as u32, D2D1_PROPERTY_TYPE_MATRIX_5X4, &bytes);
                    out = cm.GetOutput().ok();
                }
            }
            let Some(out) = out else { return };
            // Mask in the box's own (transformed) shape, draw the blurred pixels untransformed.
            let mask = self.rr_geom(rr).and_then(|g| self.factory.CreateTransformedGeometry(&g, &m(tf)).ok());
            self.dc.SetTransform(&m(&Affine::ID));
            self.layer(mask.map(|g| g.cast().unwrap()), 1.0);
            let src_dip = Rect::new(x0 as f32 / k, y0 as f32 / k, (x1 - x0) as f32 / k, (y1 - y0) as f32 / k);
            self.dc.DrawImage(
                &out,
                Some(&v2(src_dip.x, src_dip.y)),
                Some(&rf(&src_dip)),
                D2D1_INTERPOLATION_MODE_LINEAR,
                D2D1_COMPOSITE_MODE_SOURCE_OVER,
            );
            self.dc.PopLayer();
            self.dc.SetTransform(&m(tf));
        }
    }
}

/// Chromium paints box backgrounds, borders and shadows on whole device pixels
/// (pixel-snapped rects); do the same whenever the box is only translated.
fn snap_rect(r: &Rect, tf: &Affine, k: f32) -> Rect {
    if !tf.is_translate() {
        return *r;
    }
    let sx = |v: f32| ((v + tf.e) * k).round() / k - tf.e;
    let sy = |v: f32| ((v + tf.f) * k).round() / k - tf.f;
    let (x0, y0) = (sx(r.x), sy(r.y));
    Rect::new(x0, y0, sx(r.x + r.w) - x0, sy(r.y + r.h) - y0)
}

fn snap(rr: &RRect, tf: &Affine, k: f32) -> RRect {
    RRect { rect: snap_rect(&rr.rect, tf, k), r: rr.r }
}

/// The group's contents with its unclipped animating descendants taken out, each returned
/// with the transform and opacity of the groups between it and `g`.
struct Lifted {
    acc: Affine,
    op: f32,
    /// clips of the groups it was lifted out of, each in the space `Affine` maps from
    clips: Vec<(RRect, Affine)>,
    child: Group,
}

fn lift_moving(g: &Group, acc: Affine, op: f32, clips: &[(RRect, Affine)], out: &mut Vec<Lifted>) -> Group {
    let items = g
        .items
        .iter()
        .filter_map(|c| match c {
            Cmd::Group(x) if x.moving && x.blur <= 0.05 => {
                out.push(Lifted { acc, op, clips: clips.to_vec(), child: (**x).clone() });
                None
            }
            Cmd::Group(x) if x.blur <= 0.05 && !x.layer && !x.moving => {
                let a = x.tf.then(&acc);
                let mut cl = clips.to_vec();
                if let Some(c) = x.clip {
                    cl.push((c, a));
                }
                Some(Cmd::Group(Box::new(lift_moving(x, a, op * x.opacity, &cl, out))))
            }
            other => Some(other.clone()),
        })
        .collect();
    Group { items, ..g.clone_shallow() }
}

/// The group with every backdrop removed (the rest of a composited layer's contents).
fn strip_backdrops(g: &Group) -> Group {
    let items = g
        .items
        .iter()
        .filter(|c| !matches!(c, Cmd::Backdrop { .. }))
        .map(|c| match c {
            Cmd::Group(x) => Cmd::Group(Box::new(strip_backdrops(x))),
            other => other.clone(),
        })
        .collect();
    Group { items, ..g.clone_shallow() }
}

/// Only the group's backdrops, inside the groups (transforms, clips) that hold them.
fn only_backdrops(g: &Group) -> Group {
    let items = g
        .items
        .iter()
        .filter_map(|c| match c {
            Cmd::Backdrop { .. } => Some(c.clone()),
            Cmd::Group(x) => {
                let x = only_backdrops(x);
                (!x.items.is_empty()).then(|| Cmd::Group(Box::new(x)))
            }
            _ => None,
        })
        .collect();
    Group { items, ..g.clone_shallow() }
}

/// A view-transition pair inside: it composites against what is behind it, so never rasterise it.
fn has_under(g: &Group) -> bool {
    g.items.iter().any(|c| match c {
        Cmd::Under(..) => true,
        Cmd::Group(x) => has_under(x),
        _ => false,
    })
}

fn has_backdrop(g: &Group) -> bool {
    g.items.iter().any(|c| match c {
        Cmd::Backdrop { .. } => true,
        Cmd::Group(g) => has_backdrop(g),
        Cmd::Under(a, b) => has_backdrop(a) || has_backdrop(b),
        _ => false,
    })
}

struct DrawCx<'a> {
    scene: &'a ID2D1Bitmap1,
    dpi: f32,
    nback: usize,
    nlayer: usize,
    niso: usize,
}

/// An icon's path in its 24-unit viewBox. `winding` selects SVG's default `fill-rule: nonzero`
/// (for hit-testing); drawing keeps the alternate rule its figures were tuned with.
fn icon_geometry(factory: &ID2D1Factory1, name: &str, winding: bool) -> Option<ID2D1PathGeometry1> {
    let figs = svg::parse_icon(super::iconset::svg(name)?);
    unsafe {
        let path = factory.CreatePathGeometry().ok()?;
        let sink = path.Open().ok()?;
        if winding {
            sink.SetFillMode(D2D1_FILL_MODE_WINDING);
        }
        for f in &figs {
            sink.BeginFigure(v2(f.start.0, f.start.1), D2D1_FIGURE_BEGIN_FILLED);
            for s in &f.segs {
                match *s {
                    Seg::Line(x, y) => sink.AddLine(v2(x, y)),
                    Seg::Cubic(a, b, c, d, x, y) => {
                        sink.AddBezier(&D2D1_BEZIER_SEGMENT { point1: v2(a, b), point2: v2(c, d), point3: v2(x, y) })
                    }
                    Seg::Quad(a, b, x, y) => {
                        sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT { point1: v2(a, b), point2: v2(x, y) })
                    }
                    Seg::Arc { x, y, rx, ry, rot, large, sweep } => sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: v2(x, y),
                        size: D2D_SIZE_F { width: rx, height: ry },
                        rotationAngle: rot,
                        sweepDirection: if sweep {
                            D2D1_SWEEP_DIRECTION_CLOCKWISE
                        } else {
                            D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE
                        },
                        arcSize: if large { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
                    }),
                }
            }
            sink.EndFigure(if f.closed { D2D1_FIGURE_END_CLOSED } else { D2D1_FIGURE_END_OPEN });
        }
        sink.Close().ok()?;
        Some(path)
    }
}

/// factory, round-cap stroke style, and the geometries built so far
type HitCache = (ID2D1Factory1, ID2D1StrokeStyle, HashMap<&'static str, ID2D1PathGeometry1>);
thread_local! {
    static HIT: std::cell::RefCell<Option<HitCache>> = const { std::cell::RefCell::new(None) };
}

/// Drop the hit-test geometries and their factory (the window closed).
pub fn clear_icon_hit() {
    HIT.with(|h| *h.borrow_mut() = None);
}

/// Whether a point in an icon's 24-unit viewBox is on what the browser hit-tests for an SVG
/// shape (`pointer-events: visiblePainted`): its fill when filled, and its stroke, with the
/// set's round caps and joins.
pub fn icon_contains(name: &'static str, u: f32, v: f32, stroke: f32, filled: bool) -> bool {
    HIT.with(|h| {
        let mut h = h.borrow_mut();
        if h.is_none() {
            let made = unsafe {
                let f: ID2D1Factory1 = match D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) {
                    Ok(f) => f,
                    Err(_) => return false,
                };
                let props = D2D1_STROKE_STYLE_PROPERTIES1 {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    ..Default::default()
                };
                let Ok(st) = f.CreateStrokeStyle(&props, None) else { return false };
                (f, st.cast::<ID2D1StrokeStyle>().ok())
            };
            let Some(st) = made.1 else { return false };
            *h = Some((made.0, st, HashMap::new()));
        }
        let (f, st, cache) = h.as_mut().unwrap();
        if !cache.contains_key(name) {
            match icon_geometry(f, name, true) {
                Some(g) => {
                    cache.insert(name, g);
                }
                None => return false,
            }
        }
        let g = &cache[name];
        unsafe {
            let p = v2(u, v);
            let on_stroke = g.StrokeContainsPoint(p, stroke, &*st, None, 0.25).is_ok_and(|b| b.as_bool());
            on_stroke || (filled && g.FillContainsPoint(p, None, 0.25).is_ok_and(|b| b.as_bool()))
        }
    })
}
