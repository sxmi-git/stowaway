//! Drawing with Direct2D, to a window or to a picture that nobody sees.

use super::colour::Colour;
use super::matrix::{Matrix3x2, Vector2};
use super::shape::{Point, Rect};
use super::soft::soft_corner;
use super::text::Shaped;
use std::collections::HashMap;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HANDLE, HMODULE, HWND, POINT};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::Interface;
pub use windows::core::Result;
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmFlush, DwmGetWindowAttribute};
use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent};

const FORMAT: D2D1_PIXEL_FORMAT = D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED };

/// Something drawn once, to be put in place many times.
pub struct Picture {
    bitmap: ID2D1Bitmap1,
    born: (u32, f32),
    pub w: f32,
    pub h: f32,
}

impl Picture {
    /// Pictures are lost together with the graphics card they are on, and no
    /// longer sharp at another scale.
    pub fn lives(&self, g: &Gfx) -> bool {
        self.born == (g.born, g.scale)
    }
}

/// What a window shows. Windows gets it as a surface, as from its own apps, and
/// not as a chain of pictures, as from games. Programs that show how fast a game
/// runs would take this for one, and write their figures over it.
struct Shown {
    window: HWND,
    /// In pixels, and whether what is behind the window can be seen.
    size: (u32, u32),
    clear: bool,
    card: ID3D11Device,
    now: ID3D11DeviceContext,
    device: IDCompositionDevice,
    target: IDCompositionTarget,
    visual: IDCompositionVisual,
    /// The picture that is drawn, and what it is put on when it is done.
    picture: Option<(ID3D11Texture2D, IDCompositionSurface)>,
    pace: Pace,
}

impl Shown {
    unsafe fn new(card: ID3D11Device, dxgi: &IDXGIDevice1, window: HWND) -> Result<Shown> {
        unsafe {
            let device: IDCompositionDevice = DCompositionCreateDevice(dxgi)?;
            let target = device.CreateTargetForHwnd(window, true)?;
            let visual = device.CreateVisual()?;
            target.SetRoot(&visual)?;
            Ok(Shown { window, size: (0, 0), clear: false, now: card.GetImmediateContext()?, card, device, target, visual, picture: None, pace: Pace::new()? })
        }
    }

    /// Makes both for a window of so many pixels, and gives the first to draw on.
    unsafe fn resize(&mut self, (w, h): (u32, u32)) -> Result<IDXGISurface> {
        self.size = (w, h);
        let (w, h) = (w.max(1), h.max(1));
        let how = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        let mut drawn = None;
        unsafe {
            self.card.CreateTexture2D(&how, None, Some(&mut drawn))?;
            let drawn = drawn.ok_or_else(windows::core::Error::empty)?;
            let alpha = if self.clear { DXGI_ALPHA_MODE_PREMULTIPLIED } else { DXGI_ALPHA_MODE_IGNORE };
            let surface = self.device.CreateSurface(w, h, DXGI_FORMAT_B8G8R8A8_UNORM, alpha)?;
            self.visual.SetContent(&surface)?;
            let onto = drawn.cast()?;
            self.picture = Some((drawn, surface));
            Ok(onto)
        }
    }

    /// Puts what was drawn on the screen. Says whether anybody could see it.
    unsafe fn show(&self) -> Result<bool> {
        let Some((drawn, surface)) = &self.picture else { return Ok(false) };
        let (mut at, mut hidden) = (POINT::default(), 0u32);
        unsafe {
            let onto: IDXGISurface = surface.BeginDraw(None, &mut at)?;
            self.now.CopySubresourceRegion(&onto.cast::<ID3D11Resource>()?, 0, at.x as u32, at.y as u32, 0, drawn, 0, None);
            surface.EndDraw()?;
            self.device.Commit()?;
            self.pace.next();
            // On another desktop, for one.
            DwmGetWindowAttribute(self.window.0, DWMWA_CLOAKED as u32, &raw mut hidden as _, 4);
        }
        Ok(hidden == 0)
    }
}

impl Drop for Shown {
    fn drop(&mut self) {
        // The window has to be free for the next one.
        unsafe {
            let _ = self.target.SetRoot(None);
            let _ = self.device.Commit();
        }
    }
}

/// Keeps to the screen: waits for it on a thread of its own, so that the window
/// can hear what happens in the meantime.
struct Pace {
    shown: Sender<()>,
    /// Set when the screen is ready for the next picture.
    ready: Arc<OwnedHandle>,
}

impl Pace {
    fn new() -> Result<Pace> {
        let event = unsafe { CreateEventW(std::ptr::null(), 0, 1, std::ptr::null()) };
        if event.is_null() {
            return Err(windows::core::Error::from_thread());
        }
        let ready = Arc::new(unsafe { OwnedHandle::from_raw_handle(event) });
        let (shown, each) = channel();
        let set = ready.clone();
        std::thread::spawn(move || {
            let mut last = Instant::now();
            while each.recv().is_ok() {
                // While its size changes, a window is drawn without waiting.
                while each.try_recv().is_ok() {}
                let flushed = unsafe { DwmFlush() } >= 0;
                // No screen is that fast: there is none to wait for.
                let least = Duration::from_millis(if flushed { 1 } else { 8 });
                std::thread::sleep(least.saturating_sub(last.elapsed()));
                last = Instant::now();
                unsafe { SetEvent(set.as_raw_handle()) };
            }
        });
        Ok(Pace { shown, ready })
    }

    fn next(&self) {
        let _ = self.shown.send(());
    }
}

/// What is drawn so far, and what blurs it.
struct Frost {
    seen: ID2D1Bitmap1,
    blur: ID2D1Effect,
    /// How large that is, and how see-through its pixels are written down.
    like: (D2D_SIZE_U, D2D1_PIXEL_FORMAT),
}

/// How far frosted glass spreads what is under it.
const SPREAD: f32 = 16.0;

pub struct Gfx {
    dc: ID2D1DeviceContext,
    /// Draws pictures while `dc` is busy with the page.
    aside: ID2D1DeviceContext,
    factory: ID2D1Factory1,
    /// Nothing for a picture that isn't for the screen.
    shown: Option<Shown>,
    onto: Option<ID2D1Bitmap1>,
    frost: Option<Frost>,
    pub scale: f32,
    /// Which graphics card this is, counted from the first.
    born: u32,
    brush: ID2D1SolidColorBrush,
    round: ID2D1StrokeStyle1,
    /// How light letters are drawn.
    light: Option<IDWriteRenderingParams>,
    /// Whether that is what `dc` and `aside` do now. Changing it takes long.
    lit: (bool, bool),
    /// Light along the top of a tile and dark along its bottom.
    slope: ID2D1LinearGradientBrush,
    /// What lies in the shadow of a stack.
    dusk: ID2D1RadialGradientBrush,
    icons: HashMap<&'static str, ID2D1PathGeometry>,
    shadows: HashMap<[u32; 6], (ID2D1Bitmap1, f32)>,
    alpha: f32,
    place: Matrix3x2,
    /// Whether anything is out of its place, so that it can't be put on whole
    /// pixels.
    afloat: bool,
}

/// How something is moved, to give back afterwards.
pub struct Placed(Matrix3x2, bool, f32);

impl Gfx {
    /// For a window of so many pixels.
    pub fn for_window(window: HWND, size: (u32, u32), scale: f32) -> Result<Gfx> {
        unsafe {
            let card = card(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| card(D3D_DRIVER_TYPE_WARP))?;
            let dxgi: IDXGIDevice1 = card.cast()?;
            let shown = Shown::new(card, &dxgi, window)?;
            let mut g = Gfx::on(&dxgi, Some(shown), scale)?;
            g.aim(size)?;
            Ok(g)
        }
    }

    /// For a picture of so many pixels, drawn by the processor.
    #[cfg(test)]
    pub fn for_picture(size: (u32, u32), scale: f32) -> Result<Gfx> {
        Gfx::aside(&card(D3D_DRIVER_TYPE_WARP)?, size, scale)
    }

    /// The same, drawn by the graphics card. What comes with it waits until the
    /// card is done.
    #[cfg(test)]
    pub fn for_time(size: (u32, u32), scale: f32) -> Result<(Gfx, impl Fn())> {
        let card = card(D3D_DRIVER_TYPE_HARDWARE)?;
        let g = Gfx::aside(&card, size, scale)?;
        let mut mark = None;
        let context = unsafe {
            card.CreateQuery(&D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 }, Some(&mut mark))?;
            card.GetImmediateContext()?
        };
        let mark = mark.ok_or_else(windows::core::Error::empty)?;
        let settle = move || unsafe {
            context.End(&mark);
            context.Flush();
            let mut done = 0u32;
            while context.GetData(&mark, Some(&raw mut done as _), 4, 0).is_ok() && done == 0 {
                std::hint::spin_loop();
            }
        };
        Ok((g, settle))
    }

    #[cfg(test)]
    fn aside(card: &ID3D11Device, size: (u32, u32), scale: f32) -> Result<Gfx> {
        unsafe {
            let mut g = Gfx::on(&card.cast()?, None, scale)?;
            let how = D2D1_BITMAP_PROPERTIES1 { pixelFormat: FORMAT, bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET, dpiX: 96.0 * scale, dpiY: 96.0 * scale, ..Default::default() };
            let onto = g.dc.CreateBitmap(D2D_SIZE_U { width: size.0, height: size.1 }, None, 0, &how)?;
            g.dc.SetTarget(&onto);
            g.onto = Some(onto);
            Ok(g)
        }
    }

    unsafe fn on(dxgi: &IDXGIDevice1, shown: Option<Shown>, scale: f32) -> Result<Gfx> {
        static BORN: AtomicU32 = AtomicU32::new(1);
        unsafe {
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let device = factory.CreateDevice(dxgi)?;
            let new = || -> Result<ID2D1DeviceContext> {
                let dc = device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
                dc.SetDpi(96.0 * scale, 96.0 * scale);
                // The same whether something moves, fades or stands still.
                dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                Ok(dc)
            };
            let (dc, aside) = (new()?, new()?);
            let brush = dc.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
            let ends = D2D1_STROKE_STYLE_PROPERTIES1 { startCap: D2D1_CAP_STYLE_ROUND, endCap: D2D1_CAP_STYLE_ROUND, dashCap: D2D1_CAP_STYLE_ROUND, lineJoin: D2D1_LINE_JOIN_ROUND, miterLimit: 4.0, ..Default::default() };
            let round = factory.CreateStrokeStyle(&ends, None)?;
            let letters: Result<IDWriteFactory> = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED);
            let light = letters.and_then(|f| f.CreateCustomRenderingParams(2.2, 1.0, 0.0, DWRITE_PIXEL_GEOMETRY_FLAT, DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC)).ok();
            let stops = |list: &[(f32, Colour)]| {
                let list: Vec<_> = list.iter().map(|(at, c)| D2D1_GRADIENT_STOP { position: *at, color: paint(*c, 1.0) }).collect();
                dc.CreateGradientStopCollection(&list, D2D1_COLOR_SPACE_SRGB, D2D1_COLOR_SPACE_SRGB, D2D1_BUFFER_PRECISION_8BPC_UNORM, D2D1_EXTEND_MODE_CLAMP, D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED)
            };
            let dark = Colour::hex(0x0a121a);
            let slope = stops(&[(0.0, Colour::WHITE.a(0.16)), (0.5, Colour::WHITE.a(0.0)), (0.5, dark.a(0.0)), (1.0, dark.a(0.16))])?;
            let slope = dc.CreateLinearGradientBrush(&Default::default(), None, &slope)?;
            let night = Colour::hex(0x060a0e);
            let dusk = stops(&[(0.0, night.a(0.5)), (0.23, night.a(0.5)), (1.0, night.a(0.0))])?;
            let dusk = dc.CreateRadialGradientBrush(&D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES { radiusX: 1.0, radiusY: 1.0, ..Default::default() }, None, &dusk)?;
            Ok(Gfx {
                dc, aside, factory, shown, onto: None, frost: None, scale, born: BORN.fetch_add(1, Relaxed), brush, round, light, lit: (false, false), slope, dusk,
                icons: HashMap::new(), shadows: HashMap::new(), alpha: 1.0, place: Matrix3x2::identity(), afloat: false,
            })
        }
    }

    /// Draws to what the window shows next.
    fn aim(&mut self, size: (u32, u32)) -> Result<()> {
        let Some(shown) = &mut self.shown else { return Ok(()) };
        let dpi = 96.0 * self.scale;
        self.frost = None;
        let solid = D2D1_PIXEL_FORMAT { alphaMode: D2D1_ALPHA_MODE_IGNORE, ..FORMAT };
        let how = D2D1_BITMAP_PROPERTIES1 { pixelFormat: if shown.clear { FORMAT } else { solid }, bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW, dpiX: dpi, dpiY: dpi, ..Default::default() };
        unsafe {
            let surface = shown.resize(size)?;
            let onto = self.dc.CreateBitmapFromDxgiSurface(&surface, Some(&how))?;
            self.dc.SetTarget(&onto);
            self.onto = Some(onto);
        }
        Ok(())
    }

    pub fn resize(&mut self, size: (u32, u32), scale: f32) -> Result<()> {
        unsafe {
            for dc in [&self.dc, &self.aside] {
                dc.SetDpi(96.0 * scale, 96.0 * scale);
            }
            if self.scale != scale {
                self.scale = scale;
                self.shadows.clear();
            }
        }
        self.aim(size)
    }

    /// Whether what is behind the window can be seen wherever little is drawn.
    pub fn see_through(&mut self, on: bool) -> Result<()> {
        match &mut self.shown {
            Some(shown) if shown.clear != on => {
                shown.clear = on;
                let size = shown.size;
                self.aim(size)
            }
            _ => Ok(()),
        }
    }

    /// Blurs everything drawn so far that is in a box. It takes the place of what
    /// was there, as what is behind the window would be seen through both.
    /// `much` is how far on its way that is. Says whether it could, which it
    /// can't in a layer or a clip.
    pub fn frost(&mut self, r: &Rect, radius: f32, much: f32) -> bool {
        !self.afloat && unsafe { self.blur(r, radius, much) }.is_ok()
    }

    unsafe fn blur(&mut self, r: &Rect, radius: f32, much: f32) -> Result<()> {
        unsafe {
            // That of the window, or of a picture.
            let onto: ID2D1Bitmap1 = self.dc.GetTarget()?.cast()?;
            let like = (onto.GetPixelSize(), onto.GetPixelFormat());
            if self.frost.as_ref().is_none_or(|frost| frost.like != like) {
                let dpi = 96.0 * self.scale;
                let how = D2D1_BITMAP_PROPERTIES1 { pixelFormat: like.1, dpiX: dpi, dpiY: dpi, ..Default::default() };
                let seen = self.dc.CreateBitmap(like.0, None, 0, &how)?;
                let blur = self.dc.CreateEffect(&CLSID_D2D1GaussianBlur)?;
                blur.SetInput(0, &seen, true);
                let set = |what: D2D1_GAUSSIANBLUR_PROP, to: i32| blur.SetValue(what.0 as u32, D2D1_PROPERTY_TYPE_ENUM, &to.to_ne_bytes());
                set(D2D1_GAUSSIANBLUR_PROP_BORDER_MODE, D2D1_BORDER_MODE_HARD.0)?;
                set(D2D1_GAUSSIANBLUR_PROP_OPTIMIZATION, D2D1_GAUSSIANBLUR_OPTIMIZATION_SPEED.0)?;
                self.frost = Some(Frost { seen, blur, like });
            }
            let Some(Frost { seen, blur, .. }) = &self.frost else { return Ok(()) };
            seen.CopyFromRenderTarget(None, &self.dc, None)?;
            blur.SetValue(D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32, D2D1_PROPERTY_TYPE_FLOAT, &(SPREAD * much).to_ne_bytes())?;
            let D2D_SIZE_F { width, height } = onto.GetSize();
            let how = D2D1_IMAGE_BRUSH_PROPERTIES {
                sourceRectangle: D2D_RECT_F { left: 0.0, top: 0.0, right: width, bottom: height },
                extendModeX: D2D1_EXTEND_MODE_CLAMP,
                extendModeY: D2D1_EXTEND_MODE_CLAMP,
                interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR,
            };
            let brush = self.dc.CreateImageBrush(&blur.GetOutput()?, &how, None)?;
            let round = D2D1_ROUNDED_RECT { rect: self.snapped(r), radiusX: radius, radiusY: radius };
            self.dc.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_COPY);
            self.dc.FillRoundedRectangle(&round, &brush);
            self.dc.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_SOURCE_OVER);
            Ok(())
        }
    }

    /// Set when the screen is ready for the next picture.
    pub fn ready(&self) -> Option<HANDLE> {
        self.shown.as_ref().map(|shown| HANDLE(shown.pace.ready.as_raw_handle()))
    }

    pub fn begin(&mut self, ground: Colour) {
        (self.alpha, self.place, self.afloat) = (1.0, Matrix3x2::identity(), false);
        unsafe {
            self.dc.BeginDraw();
            self.dc.SetTransform(&self.place);
            self.dc.Clear(Some(&paint(ground, 1.0)));
        }
    }

    /// Says whether anybody could see it. An error means that the graphics card
    /// is gone, and everything has to be made again.
    pub fn end(&mut self) -> Result<bool> {
        unsafe {
            self.dc.EndDraw(None, None)?;
            self.shown.as_ref().map_or(Ok(true), |shown| shown.show())
        }
    }

    // ---- Where things go ----------------------------------------------------

    /// Everything after this is see-through and moved, until `back`.
    pub fn put(&mut self, alpha: f32, by: Matrix3x2) -> Placed {
        let was = Placed(self.place, self.afloat, self.alpha);
        self.alpha *= alpha;
        if by != Matrix3x2::identity() {
            self.place = by * self.place;
            self.afloat = true;
            unsafe { self.dc.SetTransform(&self.place) };
        }
        was
    }

    pub fn back(&mut self, was: Placed) {
        let Placed(place, afloat, alpha) = was;
        if place != self.place {
            unsafe { self.dc.SetTransform(&place) };
        }
        (self.place, self.afloat, self.alpha) = (place, afloat, alpha);
    }

    /// On a whole pixel of the screen, unless it is moving.
    pub fn snap(&self, v: f32) -> f32 {
        if self.afloat { v } else { (v * self.scale).round() / self.scale }
    }

    /// The thinnest line there is.
    pub fn thin(&self) -> f32 {
        1.0 / self.scale
    }

    fn snapped(&self, r: &Rect) -> D2D_RECT_F {
        D2D_RECT_F { left: self.snap(r.x), top: self.snap(r.y), right: self.snap(r.right()), bottom: self.snap(r.bottom()) }
    }

    pub fn clip(&mut self, r: &Rect) {
        let edge = if self.afloat { D2D1_ANTIALIAS_MODE_PER_PRIMITIVE } else { D2D1_ANTIALIAS_MODE_ALIASED };
        unsafe { self.dc.PushAxisAlignedClip(&self.snapped(r), edge) };
    }

    pub fn unclip(&mut self) {
        unsafe { self.dc.PopAxisAlignedClip() };
    }

    /// Everything after this is one thing, as see-through as `alpha` says and
    /// cut to a shape if there is one, until `unlayer`.
    pub fn layer(&mut self, alpha: f32, shape: Option<(&Rect, f32)>) {
        let shape = shape.map(|(r, radius)| {
            let round = D2D1_ROUNDED_RECT { rect: self.snapped(r), radiusX: radius, radiusY: radius };
            unsafe { self.factory.CreateRoundedRectangleGeometry(&round).and_then(|g| g.cast::<ID2D1Geometry>()) }
        });
        self.push_layer(alpha, shape.and_then(|g| g.ok()));
    }

    /// The same, cut to a shape with straight sides.
    pub fn layer_in(&mut self, shape: &[Point]) {
        let shape = self.polygon(shape).and_then(|g| g.cast::<ID2D1Geometry>().ok());
        self.push_layer(1.0, shape);
    }

    fn push_layer(&mut self, alpha: f32, shape: Option<ID2D1Geometry>) {
        const ALL: D2D_RECT_F = D2D_RECT_F { left: -1e6, top: -1e6, right: 1e6, bottom: 1e6 };
        let mut how = D2D1_LAYER_PARAMETERS1 {
            contentBounds: ALL,
            geometricMask: std::mem::ManuallyDrop::new(shape),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Matrix3x2::identity(),
            opacity: alpha,
            opacityBrush: std::mem::ManuallyDrop::new(None),
            layerOptions: D2D1_LAYER_OPTIONS1_NONE,
        };
        unsafe {
            self.dc.PushLayer(&how, None);
            std::mem::ManuallyDrop::drop(&mut how.geometricMask);
        }
    }

    pub fn unlayer(&mut self) {
        unsafe { self.dc.PopLayer() };
    }

    // ---- What there is to draw ----------------------------------------------

    fn ink(&self, c: Colour) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&paint(c, self.alpha)) };
        &self.brush
    }

    pub fn fill(&mut self, r: &Rect, radius: f32, c: Colour) {
        let rect = self.snapped(r);
        unsafe {
            if radius <= 0.0 {
                self.dc.FillRectangle(&rect, self.ink(c));
            } else {
                self.dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect, radiusX: radius, radiusY: radius }, self.ink(c));
            }
        }
    }

    /// A line along the inside of a box.
    pub fn outline(&mut self, r: &Rect, radius: f32, width: f32, c: Colour) {
        let width = (width * self.scale).round().max(1.0) / self.scale;
        let D2D_RECT_F { left, top, right, bottom } = self.snapped(r);
        let half = width / 2.0;
        let rect = D2D_RECT_F { left: left + half, top: top + half, right: right - half, bottom: bottom - half };
        let radius = (radius - half).max(0.0);
        unsafe { self.dc.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect, radiusX: radius, radiusY: radius }, self.ink(c), width, None) };
    }

    /// A strip along the left of a box. It gets thinner around the corners.
    pub fn strip(&mut self, r: &Rect, radius: f32, wide: f32, c: Colour) {
        const STEPS: usize = 8;
        let D2D_RECT_F { left, top, bottom, .. } = self.snapped(r);
        // A quarter of a circle, from the left side to the top.
        let turn = |wide: f32| (0..=STEPS).map(move |i| (std::f32::consts::FRAC_PI_2 * i as f32 / STEPS as f32).sin_cos()).map(move |(up, over)| (radius - over * (radius - wide), radius * (1.0 - up)));
        let up = |wide| turn(wide).map(|(x, y)| (left + x, top + y));
        let down = |wide| turn(wide).map(|(x, y)| (left + x, bottom - y));
        let outer: Vec<Point> = down(0.0).collect::<Vec<_>>().into_iter().rev().chain(up(0.0)).collect();
        let inner = up(wide).collect::<Vec<_>>().into_iter().rev().chain(down(wide));
        let all: Vec<Point> = outer.into_iter().chain(inner).collect();
        self.shape(&all, c);
    }

    pub fn line(&mut self, from: Point, to: Point, width: f32, c: Colour) {
        unsafe { self.dc.DrawLine(spot(from), spot(to), self.ink(c), width, None) };
    }

    fn path(&self, points: &[Point], closed: bool) -> Option<ID2D1PathGeometry1> {
        let (first, rest) = points.split_first()?;
        unsafe {
            let path = self.factory.CreatePathGeometry().ok()?;
            let pen = path.Open().ok()?;
            pen.BeginFigure(spot(*first), if closed { D2D1_FIGURE_BEGIN_FILLED } else { D2D1_FIGURE_BEGIN_HOLLOW });
            let rest: Vec<Vector2> = rest.iter().map(|p| spot(*p)).collect();
            pen.AddLines(&rest);
            pen.EndFigure(if closed { D2D1_FIGURE_END_CLOSED } else { D2D1_FIGURE_END_OPEN });
            pen.Close().ok()?;
            Some(path)
        }
    }

    fn polygon(&self, points: &[Point]) -> Option<ID2D1PathGeometry1> {
        self.path(points, true)
    }

    pub fn shape(&mut self, points: &[Point], c: Colour) {
        if let Some(path) = self.polygon(points) {
            unsafe { self.dc.FillGeometry(&path, self.ink(c), None) };
        }
    }

    pub fn lines(&mut self, points: &[Point], width: f32, c: Colour) {
        if let Some(path) = self.path(points, false) {
            unsafe { self.dc.DrawGeometry(&path, self.ink(c), width, None) };
        }
    }

    pub fn oval(&mut self, middle: Point, (a, b): (f32, f32), tilt: f32, c: Colour) {
        let was = self.put(1.0, if tilt == 0.0 { Matrix3x2::identity() } else { Matrix3x2::rotation_around(tilt.to_degrees(), spot(middle)) });
        unsafe { self.dc.FillEllipse(&D2D1_ELLIPSE { point: spot(middle), radiusX: a, radiusY: b }, self.ink(c)) };
        self.back(was);
    }

    pub fn ring(&mut self, middle: Point, radius: f32, width: f32, c: Colour) {
        unsafe { self.dc.DrawEllipse(&D2D1_ELLIPSE { point: spot(middle), radiusX: radius, radiusY: radius }, self.ink(c), width, None) };
    }

    /// Light at the top of a tile and dark at the bottom.
    pub fn sheen(&mut self, r: &Rect, radius: f32) {
        let rect = self.snapped(r);
        unsafe {
            self.slope.SetStartPoint(Vector2 { X: 0.0, Y: r.y });
            self.slope.SetEndPoint(Vector2 { X: 0.0, Y: r.bottom() });
            self.slope.SetOpacity(self.alpha);
            self.dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect, radiusX: radius, radiusY: radius }, &self.slope);
        }
    }

    /// The shadow on the floor under a stack, `a` wide and `b` deep from its
    /// middle.
    pub fn dusk(&mut self, middle: Point, (a, b): (f32, f32)) {
        unsafe {
            self.dusk.SetCenter(spot(middle));
            self.dusk.SetRadiusX(a);
            self.dusk.SetRadiusY(b);
            self.dusk.SetOpacity(self.alpha);
            self.dc.FillEllipse(&D2D1_ELLIPSE { point: spot(middle), radiusX: a, radiusY: b }, &self.dusk);
        }
    }

    pub fn letters(&mut self, text: &Shaped, (x, y): Point, c: Colour) {
        let y = self.snap(y);
        let how = if self.afloat { D2D1_DRAW_TEXT_OPTIONS_NO_SNAP } else { D2D1_DRAW_TEXT_OPTIONS_NONE };
        let how = how | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT;
        // Light letters look thinner than dark ones that cover as much, so they
        // get a little more. This makes them as heavy as a browser does.
        let more = ((c.r * 0.3 + c.g * 0.59 + c.b * 0.11 - 0.5) * 1.5).clamp(0.0, 0.65);
        if self.lit.0 != (more > 0.0) {
            self.lit.0 = more > 0.0;
            unsafe { self.dc.SetTextRenderingParams(self.light.as_ref().filter(|_| more > 0.0)) };
        }
        for c in [c, c.a(more)].iter().take(if more > 0.0 { 2 } else { 1 }) {
            let ink = self.ink(*c);
            let Some(runs) = &text.runs else {
                unsafe { self.dc.DrawTextLayout(spot((x, y)), &text.layout, ink, how) };
                continue;
            };
            for run in runs {
                let at = spot((x + run.at.0, self.snap(y + run.at.1)));
                run.with(|letters| unsafe { self.dc.DrawGlyphRun(at, letters, None, ink, run.measured) });
            }
        }
    }

    /// One of the line icons, which are drawn on a grid of 20 by 20.
    pub fn icon(&mut self, path: &'static str, r: &Rect, c: Colour, inside: Option<Colour>) {
        let Some(shape) = self.icon_shape(path) else { return };
        let size = r.w / 20.0;
        let was = self.put(1.0, Matrix3x2 { M11: size, M12: 0.0, M21: 0.0, M22: size, M31: r.x, M32: r.y });
        unsafe {
            if let Some(inside) = inside {
                self.dc.FillGeometry(&shape, self.ink(inside), None);
            }
            self.dc.DrawGeometry(&shape, self.ink(c), 1.4, &self.round);
        }
        self.back(was);
    }

    fn icon_shape(&mut self, path: &'static str) -> Option<ID2D1PathGeometry> {
        if let Some(shape) = self.icons.get(path) {
            return Some(shape.clone());
        }
        let shape = unsafe {
            let shape = self.factory.CreatePathGeometry().ok()?;
            let pen = shape.Open().ok()?;
            super::path::draw(path, &mut Sink(&pen));
            pen.Close().ok()?;
            shape.cast::<ID2D1PathGeometry>().ok()?
        };
        self.icons.insert(path, shape.clone());
        Some(shape)
    }

    /// The soft shadow of a box that lies `down` lower than the box itself.
    pub fn shadow(&mut self, r: &Rect, radius: f32, down: f32, blur: f32, c: Colour) {
        let key = [radius.to_bits(), blur.to_bits(), c.r.to_bits(), c.g.to_bits(), c.b.to_bits(), c.a.to_bits()];
        if !self.shadows.contains_key(&key) {
            let Some(made) = self.soften(radius, blur, c) else { return };
            self.shadows.insert(key, made);
        }
        // Nine pieces: the corners stay as they are, what is between them is
        // stretched.
        let (bitmap, corner) = &self.shadows[&key];
        let out = r.inset(-blur * 1.5).moved((0.0, down));
        let corner_x = corner.min(out.w / 2.0);
        let corner_y = corner.min(out.h / 2.0);
        let whole = corner * 2.0 + 1.0;
        let xs = [(out.x, 0.0), (out.x + corner_x, *corner), (out.right() - corner_x, corner + 1.0), (out.right(), whole)];
        let ys = [(out.y, 0.0), (out.y + corner_y, *corner), (out.bottom() - corner_y, corner + 1.0), (out.bottom(), whole)];
        for row in ys.windows(2) {
            for col in xs.windows(2) {
                let to = D2D_RECT_F { left: col[0].0, top: row[0].0, right: col[1].0, bottom: row[1].0 };
                let from = D2D_RECT_F { left: col[0].1, top: row[0].1, right: col[1].1, bottom: row[1].1 };
                unsafe { self.dc.DrawBitmap(bitmap, Some(&to), self.alpha, D2D1_INTERPOLATION_MODE_LINEAR, Some(&from), None) };
            }
        }
    }

    /// Works out a box with soft edges, and how large its corners are.
    fn soften(&self, radius: f32, blur: f32, c: Colour) -> Option<(ID2D1Bitmap1, f32)> {
        let s = self.scale;
        let out = blur * 1.5;
        let corner = ((radius + out * 2.0) * s).ceil();
        let n = corner as usize * 2 + s.round().max(1.0) as usize;
        let (m, soft) = soft_corner(n, out * s, radius * s, (blur / 2.0 * s).max(0.01));
        let part = |v: f32| (v * c.a * 255.0 + 0.5) as u8;
        let quarter: Vec<[u8; 4]> = soft.iter().map(|a| [part(c.b * a), part(c.g * a), part(c.r * a), part(*a)]).collect();
        // The other corners are the same, turned over.
        let mut pixels: Vec<[u8; 4]> = Vec::with_capacity(n * n);
        for y in 0..n {
            let row = &quarter[y.min(n - 1 - y) * m..][..m];
            pixels.extend_from_slice(row);
            pixels.extend(row[..n - m].iter().rev());
        }
        let how = D2D1_BITMAP_PROPERTIES1 { pixelFormat: FORMAT, dpiX: 96.0 * s, dpiY: 96.0 * s, ..Default::default() };
        let size = D2D_SIZE_U { width: n as u32, height: n as u32 };
        let bitmap = unsafe { self.dc.CreateBitmap(size, Some(pixels.as_ptr() as _), n as u32 * 4, &how) }.ok()?;
        Some((bitmap, corner / s))
    }

    // ---- Pictures -----------------------------------------------------------

    /// Draws something aside, to be put in place later.
    pub fn picture(&mut self, w: f32, h: f32, draw: impl FnOnce(&mut Gfx)) -> Option<Picture> {
        let s = self.scale;
        let size = D2D_SIZE_U { width: ((w * s).ceil() as u32).clamp(1, 16384), height: ((h * s).ceil() as u32).clamp(1, 16384) };
        let how = D2D1_BITMAP_PROPERTIES1 { pixelFormat: FORMAT, bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET, dpiX: 96.0 * s, dpiY: 96.0 * s, ..Default::default() };
        let bitmap = unsafe { self.dc.CreateBitmap(size, None, 0, &how) }.ok()?;
        self.swap();
        let was = (self.alpha, self.place, self.afloat);
        (self.alpha, self.place, self.afloat) = (1.0, Matrix3x2::identity(), false);
        unsafe {
            self.dc.SetTarget(&bitmap);
            self.dc.BeginDraw();
            self.dc.SetTransform(&self.place);
            self.dc.Clear(None);
            draw(self);
            let done = self.dc.EndDraw(None, None);
            self.dc.SetTarget(None);
            (self.alpha, self.place, self.afloat) = was;
            self.swap();
            done.ok()?;
        }
        Some(Picture { bitmap, born: (self.born, s), w: size.width as f32 / s, h: size.height as f32 / s })
    }

    /// Makes a picture out of the colour at each point.
    pub fn dots(&mut self, w: f32, h: f32, colour: impl Fn(f32, f32) -> Colour) -> Option<Picture> {
        let s = self.scale;
        let size = [w, h].map(|long| ((long * s).ceil() as u32).clamp(1, 16384));
        let at = |n: u32| (n as f32 + 0.5) / s;
        let pixels: Vec<[u8; 4]> = (0..size[1]).flat_map(|y| (0..size[0]).map(move |x| (x, y))).map(|(x, y)| colour(at(x), at(y)).bytes()).collect();
        let how = D2D1_BITMAP_PROPERTIES1 { pixelFormat: FORMAT, dpiX: 96.0 * s, dpiY: 96.0 * s, ..Default::default() };
        let size = D2D_SIZE_U { width: size[0], height: size[1] };
        let bitmap = unsafe { self.dc.CreateBitmap(size, Some(pixels.as_ptr() as _), size.width * 4, &how) }.ok()?;
        Some(Picture { bitmap, born: (self.born, s), w: size.width as f32 / s, h: size.height as f32 / s })
    }

    fn swap(&mut self) {
        std::mem::swap(&mut self.dc, &mut self.aside);
        self.lit = (self.lit.1, self.lit.0);
    }

    /// `alpha` is on top of how see-through everything is already.
    pub fn show(&mut self, p: &Picture, r: &Rect, alpha: f32) {
        if p.born.0 != self.born {
            return;
        }
        let to = D2D_RECT_F { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() };
        unsafe { self.dc.DrawBitmap(&p.bitmap, Some(&to), self.alpha * alpha, D2D1_INTERPOLATION_MODE_LINEAR, None, None) };
    }

    /// The pixels of a picture target, from the top left, as blue, green, red
    /// and how solid.
    #[cfg(test)]
    pub fn pixels(&self) -> Result<(u32, u32, Vec<u8>)> {
        unsafe {
            let onto = self.onto.as_ref().ok_or_else(windows::core::Error::empty)?;
            let size = onto.GetPixelSize();
            let how = D2D1_BITMAP_PROPERTIES1 { pixelFormat: FORMAT, bitmapOptions: D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW, dpiX: 96.0, dpiY: 96.0, ..Default::default() };
            let copy = self.dc.CreateBitmap(size, None, 0, &how)?;
            copy.CopyFromBitmap(None, onto, None)?;
            let map = copy.Map(D2D1_MAP_OPTIONS_READ)?;
            let mut out = Vec::with_capacity((size.width * size.height * 4) as usize);
            for y in 0..size.height {
                let row = std::slice::from_raw_parts(map.bits.add((y * map.pitch) as usize), size.width as usize * 4);
                out.extend_from_slice(row);
            }
            copy.Unmap()?;
            Ok((size.width, size.height, out))
        }
    }
}

fn card(kind: D3D_DRIVER_TYPE) -> Result<ID3D11Device> {
    let mut device = None;
    // Only this thread draws, and the driver needs no threads of its own then.
    let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_SINGLETHREADED | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS;
    unsafe { D3D11CreateDevice(None, kind, HMODULE::default(), flags, None, D3D11_SDK_VERSION, Some(&mut device), None, None)? };
    device.ok_or_else(windows::core::Error::empty)
}

fn paint(c: Colour, alpha: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: c.r, g: c.g, b: c.b, a: c.a * alpha }
}

fn spot((x, y): Point) -> Vector2 {
    Vector2 { X: x, Y: y }
}

/// Draws an icon into a shape.
struct Sink<'a>(&'a ID2D1GeometrySink);

impl super::path::Pen for Sink<'_> {
    fn begin(&mut self, at: Point) {
        unsafe { self.0.BeginFigure(spot(at), D2D1_FIGURE_BEGIN_FILLED) };
    }

    fn line(&mut self, to: Point) {
        unsafe { self.0.AddLine(spot(to)) };
    }

    fn curve(&mut self, a: Point, b: Point, to: Point) {
        unsafe { self.0.AddBezier(&D2D1_BEZIER_SEGMENT { point1: spot(a), point2: spot(b), point3: spot(to) }) };
    }

    fn arc(&mut self, (rx, ry): (f32, f32), turn: f32, large: bool, clockwise: bool, to: Point) {
        let arc = D2D1_ARC_SEGMENT {
            point: spot(to),
            size: D2D_SIZE_F { width: rx, height: ry },
            rotationAngle: turn,
            sweepDirection: if clockwise { D2D1_SWEEP_DIRECTION_CLOCKWISE } else { D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE },
            arcSize: if large { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
        };
        unsafe { self.0.AddArc(&arc) };
    }

    fn end(&mut self, closed: bool) {
        unsafe { self.0.EndFigure(if closed { D2D1_FIGURE_END_CLOSED } else { D2D1_FIGURE_END_OPEN }) };
    }
}
