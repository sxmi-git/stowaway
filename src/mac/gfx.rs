//! Drawing with Core Graphics, to a window or to a picture that nobody sees.

use super::colour::Colour;
use super::matrix::{Matrix3x2, Vector2};
use super::shape::{Point, Rect};
use super::soft::{blurred, soft_corner};
use super::text::Shaped;
use objc2::rc::Retained;
use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFString, CGAffineTransform, CGPoint, CGRect, CGSize};
use objc2_core_graphics::*;
use objc2_io_surface::{IOSurfaceLockOptions, IOSurfaceRef, kIOSurfaceBytesPerElement, kIOSurfaceColorSpace, kIOSurfaceHeight, kIOSurfacePixelFormat, kIOSurfaceWidth};
use objc2_quartz_core::{CALayer, CATransaction};
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::{NonNull, null_mut};

/// There was no memory for a picture.
#[derive(Debug)]
pub struct Lost;

impl std::fmt::Display for Lost {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("There is too little memory.")
    }
}

pub type Result<T> = std::result::Result<T, Lost>;

/// Something drawn once, to be put in place many times.
pub struct Picture {
    image: CFRetained<CGImage>,
    scale: f32,
    pub w: f32,
    pub h: f32,
}

impl Picture {
    /// It is no longer sharp at another scale.
    pub fn lives(&self, g: &Gfx) -> bool {
        self.scale == g.scale
    }
}

/// Memory that the graphics card can show without copying it.
struct Sheet {
    surface: CFRetained<IOSurfaceRef>,
    on: CFRetained<CGContext>,
}

/// What a window shows. One sheet is seen while another is drawn on.
struct Shown {
    layer: Retained<CALayer>,
    sheets: Vec<Sheet>,
    now: usize,
    /// In pixels, and whether what is behind the window can be seen.
    size: (u32, u32),
    clear: bool,
}

/// What is under frosted glass is blurred in squares of so many points, which
/// flow into each other so many times.
const SPREAD: (f32, usize) = (6.0, 12);

pub struct Gfx {
    on: CFRetained<CGContext>,
    /// Nothing for a picture that isn't for the screen.
    shown: Option<Shown>,
    pub scale: f32,
    colours: CFRetained<CGColorSpace>,
    /// Light along the top of a tile and dark along its bottom.
    slope: CFRetained<CGGradient>,
    /// What lies in the shadow of a stack.
    dusk: CFRetained<CGGradient>,
    icons: HashMap<&'static str, CFRetained<CGMutablePath>>,
    shadows: HashMap<[u32; 6], Shadow>,
    alpha: f32,
    place: Matrix3x2,
    /// Whether anything is out of its place, so that it can't be put on whole
    /// pixels.
    afloat: bool,
    /// For each layer whether it is drawn aside first.
    layers: Vec<bool>,
}

/// The nine pieces of a soft shadow, and how large its corners are.
struct Shadow {
    pieces: Vec<CFRetained<CGImage>>,
    corner: f32,
}

/// How something is moved, to give back afterwards.
pub struct Placed(Matrix3x2, bool, f32);

impl Gfx {
    /// For a window of so many pixels.
    pub fn for_window(layer: Retained<CALayer>, size: (u32, u32), scale: f32) -> Result<Gfx> {
        let colours = colours()?;
        let shown = Shown { layer, sheets: sheets(size, scale, &colours, false)?, now: 0, size, clear: false };
        Gfx::on(shown.sheets[0].on.clone(), Some(shown), scale, colours)
    }

    /// For a picture of so many pixels.
    #[cfg(test)]
    pub fn for_picture(size: (u32, u32), scale: f32) -> Result<Gfx> {
        let colours = colours()?;
        Gfx::on(paper(size, scale, &colours, None)?, None, scale, colours)
    }

    fn on(on: CFRetained<CGContext>, shown: Option<Shown>, scale: f32, colours: CFRetained<CGColorSpace>) -> Result<Gfx> {
        let stops = |list: &[(f32, Colour)]| {
            let parts: Vec<f64> = list.iter().flat_map(|(_, c)| [c.r, c.g, c.b, c.a]).map(f64::from).collect();
            let places: Vec<f64> = list.iter().map(|(at, _)| *at as f64).collect();
            unsafe { CGGradient::with_color_components(Some(&colours), parts.as_ptr(), places.as_ptr(), list.len()) }.ok_or(Lost)
        };
        let dark = Colour::hex(0x0a121a);
        let slope = stops(&[(0.0, Colour::WHITE.a(0.16)), (0.5, Colour::WHITE.a(0.0)), (0.5, dark.a(0.0)), (1.0, dark.a(0.16))])?;
        let night = Colour::hex(0x060a0e);
        let dusk = stops(&[(0.0, night.a(0.5)), (0.23, night.a(0.5)), (1.0, night.a(0.0))])?;
        Ok(Gfx {
            on, shown, scale, colours, slope, dusk,
            icons: HashMap::new(), shadows: HashMap::new(), alpha: 1.0, place: Matrix3x2::identity(), afloat: false, layers: vec![],
        })
    }

    pub fn resize(&mut self, size: (u32, u32), scale: f32) -> Result<()> {
        if self.scale != scale {
            self.scale = scale;
            self.shadows.clear();
        }
        if let Some(shown) = &mut self.shown {
            (shown.sheets, shown.now, shown.size) = (sheets(size, scale, &self.colours, shown.clear)?, 0, size);
            self.on = shown.sheets[0].on.clone();
        }
        Ok(())
    }

    /// Whether what is behind the window can be seen wherever little is drawn.
    pub fn see_through(&mut self, on: bool) -> Result<()> {
        match &mut self.shown {
            Some(shown) if shown.clear != on => {
                shown.clear = on;
                let (size, scale) = (shown.size, self.scale);
                self.resize(size, scale)
            }
            _ => Ok(()),
        }
    }

    /// Blurs everything drawn so far that is in a box. It takes the place of what
    /// was there, as what is behind the window would be seen through both.
    /// `much` is how far on its way that is. Says whether it could.
    pub fn frost(&mut self, r: &Rect, radius: f32, much: f32) -> bool {
        !self.afloat && self.blur(r, radius, much).is_some()
    }

    fn blur(&mut self, r: &Rect, radius: f32, much: f32) -> Option<()> {
        let on = Some(&*self.on);
        CGContext::flush(on);
        let (w, h, wide) = (CGBitmapContextGetWidth(on), CGBitmapContextGetHeight(on), CGBitmapContextGetBytesPerRow(on));
        let data = CGBitmapContextGetData(on) as *const u8;
        if data.is_null() || w == 0 || h == 0 {
            return None;
        }
        let step = (SPREAD.0 * self.scale).round().max(1.0) as usize;
        // No more than what is close enough to be seen in it, always in the same
        // squares, so that nothing trembles while the box moves.
        let near = r.inset(-SPREAD.0 * 9.0);
        let edge = |v: f32, most: usize| ((v * self.scale).max(0.0) as usize).min(most);
        let (left, top) = (edge(near.x, w) / step * step, edge(near.y, h) / step * step);
        let (right, bottom) = (edge(near.right(), w), edge(near.bottom(), h));
        if right <= left || bottom <= top {
            return Some(());
        }
        let all = unsafe { std::slice::from_raw_parts(data, wide * h) };
        let (across, down, mut small) = blurred(&all[top * wide + left * 4..], wide, (right - left, bottom - top), step, SPREAD.1);
        if CGBitmapContextGetAlphaInfo(on) == CGImageAlphaInfo::NoneSkipFirst {
            // That byte means nothing there.
            small.chunks_exact_mut(4).for_each(|pixel| pixel[3] = 255);
        }
        let made = paper((across as u32, down as u32), 1.0, &self.colours, None).ok()?;
        let (to, row) = (CGBitmapContextGetData(Some(&made)) as *mut u8, CGBitmapContextGetBytesPerRow(Some(&made)));
        if to.is_null() {
            return None;
        }
        for (y, line) in small.chunks_exact(across * 4).enumerate() {
            unsafe { std::ptr::copy_nonoverlapping(line.as_ptr(), to.add(y * row), line.len()) };
        }
        let image = CGBitmapContextCreateImage(Some(&made))?;
        let long = |many: usize| (many * step) as f32 / self.scale;
        CGContext::save_g_state(on);
        self.round(&self.snapped(r), radius);
        CGContext::clip(on);
        CGContext::set_blend_mode(on, CGBlendMode::DestinationOut);
        CGContext::set_rgb_fill_color(on, 0.0, 0.0, 0.0, much as f64);
        CGContext::fill_rect(on, frame(&r.inset(-2.0)));
        CGContext::set_blend_mode(on, CGBlendMode::PlusLighter);
        CGContext::set_interpolation_quality(on, CGInterpolationQuality::High);
        self.lay(&image, &Rect::new(left as f32 / self.scale, top as f32 / self.scale, long(across), long(down)), much);
        CGContext::restore_g_state(on);
        Some(())
    }

    pub fn begin(&mut self, ground: Colour) {
        (self.alpha, self.place, self.afloat) = (1.0, Matrix3x2::identity(), false);
        if let Some(shown) = &mut self.shown {
            // The one after the last, unless the screen still shows that.
            let many = shown.sheets.len();
            let next = (1..=many).map(|n| (shown.now + n) % many);
            shown.now = next.clone().find(|n| !shown.sheets[*n].surface.is_in_use()).unwrap_or((shown.now + 1) % many);
            let sheet = &shown.sheets[shown.now];
            unsafe { sheet.surface.lock(IOSurfaceLockOptions::empty(), null_mut()) };
            self.on = sheet.on.clone();
        }
        CGContext::save_g_state(Some(&self.on));
        let all = CGRect::new(CGPoint::new(-1e5, -1e5), CGSize::new(2e5, 2e5));
        if ground.a < 1.0 {
            CGContext::clear_rect(Some(&self.on), all);
        }
        self.ink(ground);
        CGContext::fill_rect(Some(&self.on), all);
    }

    /// Says whether anybody could see it, which the window knows better.
    pub fn end(&mut self) -> Result<bool> {
        CGContext::restore_g_state(Some(&self.on));
        if let Some(shown) = &self.shown {
            let surface = &shown.sheets[shown.now].surface;
            CGContext::flush(Some(&self.on));
            unsafe {
                surface.unlock(IOSurfaceLockOptions::empty(), null_mut());
                // Without the fade that layers do by themselves.
                CATransaction::begin();
                CATransaction::setDisableActions(true);
                shown.layer.setContents(Some((**surface).as_ref()));
                CATransaction::commit();
            }
        }
        Ok(true)
    }

    // ---- Where things go ----------------------------------------------------

    /// Everything after this is see-through and moved, until `back`.
    pub fn put(&mut self, alpha: f32, by: Matrix3x2) -> Placed {
        let was = Placed(self.place, self.afloat, self.alpha);
        self.alpha *= alpha;
        CGContext::save_g_state(Some(&self.on));
        if by != Matrix3x2::identity() {
            self.place = by * self.place;
            self.afloat = true;
            let [a, b, c, d, tx, ty] = [by.M11, by.M12, by.M21, by.M22, by.M31, by.M32].map(f64::from);
            CGContext::concat_ctm(Some(&self.on), CGAffineTransform { a, b, c, d, tx, ty });
        }
        was
    }

    pub fn back(&mut self, was: Placed) {
        CGContext::restore_g_state(Some(&self.on));
        (self.place, self.afloat, self.alpha) = (was.0, was.1, was.2);
    }

    /// On a whole pixel of the screen, unless it is moving.
    pub fn snap(&self, v: f32) -> f32 {
        if self.afloat { v } else { (v * self.scale).round() / self.scale }
    }

    /// The thinnest line there is.
    pub fn thin(&self) -> f32 {
        1.0 / self.scale
    }

    fn snapped(&self, r: &Rect) -> Rect {
        let (x, y) = (self.snap(r.x), self.snap(r.y));
        Rect::new(x, y, (self.snap(r.right()) - x).max(0.0), (self.snap(r.bottom()) - y).max(0.0))
    }

    pub fn clip(&mut self, r: &Rect) {
        CGContext::save_g_state(Some(&self.on));
        CGContext::clip_to_rect(Some(&self.on), frame(&self.snapped(r)));
    }

    pub fn unclip(&mut self) {
        CGContext::restore_g_state(Some(&self.on));
    }

    /// Everything after this is one thing, as see-through as `alpha` says and
    /// cut to a shape if there is one, until `unlayer`.
    pub fn layer(&mut self, alpha: f32, shape: Option<(&Rect, f32)>) {
        CGContext::save_g_state(Some(&self.on));
        if let Some((r, radius)) = shape {
            self.round(&self.snapped(r), radius);
            CGContext::clip(Some(&self.on));
        }
        self.push_layer(alpha);
    }

    /// The same, cut to a shape with straight sides.
    pub fn layer_in(&mut self, shape: &[Point]) {
        CGContext::save_g_state(Some(&self.on));
        self.walk(shape, true);
        CGContext::clip(Some(&self.on));
        self.push_layer(1.0);
    }

    /// Drawing aside takes long, and is only needed for what is see-through.
    fn push_layer(&mut self, alpha: f32) {
        let aside = alpha < 1.0;
        if aside {
            CGContext::set_alpha(Some(&self.on), alpha as f64);
            unsafe { CGContext::begin_transparency_layer(Some(&self.on), None) };
        }
        self.layers.push(aside);
    }

    pub fn unlayer(&mut self) {
        if self.layers.pop() == Some(true) {
            CGContext::end_transparency_layer(Some(&self.on));
        }
        CGContext::restore_g_state(Some(&self.on));
    }

    // ---- What there is to draw ----------------------------------------------

    fn ink(&self, c: Colour) {
        CGContext::set_rgb_fill_color(Some(&self.on), c.r as f64, c.g as f64, c.b as f64, (c.a * self.alpha) as f64);
    }

    fn pen(&self, c: Colour, width: f32) {
        CGContext::set_rgb_stroke_color(Some(&self.on), c.r as f64, c.g as f64, c.b as f64, (c.a * self.alpha) as f64);
        CGContext::set_line_width(Some(&self.on), width as f64);
    }

    /// Walks around a box with round corners.
    fn round(&self, r: &Rect, radius: f32) {
        // How far the middle of a quarter of a circle pulls its ends.
        const PULL: f64 = 0.552_284_75;
        let on = Some(&*self.on);
        CGContext::begin_path(on);
        let radius = radius.min(r.w / 2.0).min(r.h / 2.0).max(0.0) as f64;
        if radius <= 0.0 {
            return CGContext::add_rect(on, frame(r));
        }
        let [left, top, right, bottom] = [r.x, r.y, r.right(), r.bottom()].map(f64::from);
        let near = radius * (1.0 - PULL);
        CGContext::move_to_point(on, left + radius, top);
        CGContext::add_line_to_point(on, right - radius, top);
        CGContext::add_curve_to_point(on, right - near, top, right, top + near, right, top + radius);
        CGContext::add_line_to_point(on, right, bottom - radius);
        CGContext::add_curve_to_point(on, right, bottom - near, right - near, bottom, right - radius, bottom);
        CGContext::add_line_to_point(on, left + radius, bottom);
        CGContext::add_curve_to_point(on, left + near, bottom, left, bottom - near, left, bottom - radius);
        CGContext::add_line_to_point(on, left, top + radius);
        CGContext::add_curve_to_point(on, left, top + near, left + near, top, left + radius, top);
        CGContext::close_path(on);
    }

    fn walk(&self, points: &[Point], closed: bool) {
        let points: Vec<CGPoint> = points.iter().map(|p| spot(*p)).collect();
        CGContext::begin_path(Some(&self.on));
        if points.len() > 1 {
            unsafe { CGContext::add_lines(Some(&self.on), points.as_ptr(), points.len()) };
            if closed {
                CGContext::close_path(Some(&self.on));
            }
        }
    }

    pub fn fill(&mut self, r: &Rect, radius: f32, c: Colour) {
        let r = self.snapped(r);
        self.ink(c);
        if radius <= 0.0 {
            CGContext::fill_rect(Some(&self.on), frame(&r));
        } else {
            self.round(&r, radius);
            CGContext::fill_path(Some(&self.on));
        }
    }

    /// A line along the inside of a box.
    pub fn outline(&mut self, r: &Rect, radius: f32, width: f32, c: Colour) {
        let width = (width * self.scale).round().max(1.0) / self.scale;
        let r = self.snapped(r).inset(width / 2.0);
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        self.pen(c, width);
        self.round(&r, (radius - width / 2.0).max(0.0));
        CGContext::stroke_path(Some(&self.on));
    }

    /// A strip along the left of a box. It gets thinner around the corners.
    pub fn strip(&mut self, r: &Rect, radius: f32, wide: f32, c: Colour) {
        const STEPS: usize = 8;
        let r = self.snapped(r);
        let (left, top, bottom) = (r.x, r.y, r.bottom());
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
        self.lines(&[from, to], width, c);
    }

    pub fn shape(&mut self, points: &[Point], c: Colour) {
        self.ink(c);
        self.walk(points, true);
        CGContext::fill_path(Some(&self.on));
    }

    pub fn lines(&mut self, points: &[Point], width: f32, c: Colour) {
        self.pen(c, width);
        self.walk(points, false);
        CGContext::stroke_path(Some(&self.on));
    }

    pub fn oval(&mut self, middle: Point, (a, b): (f32, f32), tilt: f32, c: Colour) {
        let around = Vector2 { X: middle.0, Y: middle.1 };
        let was = self.put(1.0, if tilt == 0.0 { Matrix3x2::identity() } else { Matrix3x2::rotation_around(tilt.to_degrees(), around) });
        self.ink(c);
        CGContext::fill_ellipse_in_rect(Some(&self.on), around_middle(middle, a, b));
        self.back(was);
    }

    pub fn ring(&mut self, middle: Point, radius: f32, width: f32, c: Colour) {
        self.pen(c, width);
        CGContext::stroke_ellipse_in_rect(Some(&self.on), around_middle(middle, radius, radius));
    }

    /// Light at the top of a tile and dark at the bottom.
    pub fn sheen(&mut self, r: &Rect, radius: f32) {
        let on = Some(&*self.on);
        CGContext::save_g_state(on);
        self.round(&self.snapped(r), radius);
        CGContext::clip(on);
        CGContext::set_alpha(on, self.alpha as f64);
        CGContext::draw_linear_gradient(on, Some(&self.slope), spot((0.0, r.y)), spot((0.0, r.bottom())), CGGradientDrawingOptions::DrawsBeforeStartLocation | CGGradientDrawingOptions::DrawsAfterEndLocation);
        CGContext::restore_g_state(on);
    }

    /// The shadow on the floor under a stack, `a` wide and `b` deep from its
    /// middle.
    pub fn dusk(&mut self, middle: Point, (a, b): (f32, f32)) {
        if a <= 0.0 || b <= 0.0 {
            return;
        }
        let on = Some(&*self.on);
        CGContext::save_g_state(on);
        CGContext::translate_ctm(on, middle.0 as f64, middle.1 as f64);
        CGContext::scale_ctm(on, a as f64, b as f64);
        CGContext::set_alpha(on, self.alpha as f64);
        CGContext::draw_radial_gradient(on, Some(&self.dusk), CGPoint::ZERO, 0.0, CGPoint::ZERO, 1.0, CGGradientDrawingOptions::empty());
        CGContext::restore_g_state(on);
    }

    pub fn letters(&mut self, text: &Shaped, (x, y): Point, c: Colour) {
        let on = Some(&*self.on);
        self.ink(c);
        // Letters stand the other way up than everything else here.
        CGContext::set_text_matrix(on, CGAffineTransform { a: 1.0, b: 0.0, c: 0.0, d: -1.0, tx: 0.0, ty: 0.0 });
        let y = self.snap(y);
        for line in &text.lines {
            CGContext::set_text_position(on, (x + line.x) as f64, self.snap(y + line.y) as f64);
            unsafe { line.letters.draw(&self.on) };
        }
    }

    /// One of the line icons, which are drawn on a grid of 20 by 20.
    pub fn icon(&mut self, path: &'static str, r: &Rect, c: Colour, inside: Option<Colour>) {
        let shape = self.icons.entry(path).or_insert_with(|| {
            let mut pen = Trace { path: CGMutablePath::new(), at: (0.0, 0.0) };
            super::path::draw(path, &mut pen);
            pen.path
        });
        let shape = shape.clone();
        let size = r.w / 20.0;
        let was = self.put(1.0, Matrix3x2 { M11: size, M12: 0.0, M21: 0.0, M22: size, M31: r.x, M32: r.y });
        let on = Some(&*self.on);
        if let Some(inside) = inside {
            self.ink(inside);
            CGContext::begin_path(on);
            CGContext::add_path(on, Some(&shape));
            CGContext::fill_path(on);
        }
        self.pen(c, 1.4);
        CGContext::set_line_cap(on, CGLineCap::Round);
        CGContext::set_line_join(on, CGLineJoin::Round);
        CGContext::begin_path(on);
        CGContext::add_path(on, Some(&shape));
        CGContext::stroke_path(on);
        self.back(was);
    }

    /// The soft shadow of a box that lies `down` lower than the box itself.
    pub fn shadow(&mut self, r: &Rect, radius: f32, down: f32, blur: f32, c: Colour) {
        let key = [radius.to_bits(), blur.to_bits(), c.r.to_bits(), c.g.to_bits(), c.b.to_bits(), c.a.to_bits()];
        if !self.shadows.contains_key(&key) {
            let Some(made) = self.soften(radius, blur, c) else { return };
            self.shadows.insert(key, made);
        }
        // The corners stay as they are, what is between them is stretched.
        let shadow = &self.shadows[&key];
        let out = self.snapped(&r.inset(-blur * 1.5).moved((0.0, down)));
        let corner_x = shadow.corner.min(out.w / 2.0);
        let corner_y = shadow.corner.min(out.h / 2.0);
        let xs = [out.x, out.x + corner_x, out.right() - corner_x, out.right()];
        let ys = [out.y, out.y + corner_y, out.bottom() - corner_y, out.bottom()];
        let on = Some(&*self.on);
        CGContext::save_g_state(on);
        // Or a thin line could be seen where two pieces meet.
        CGContext::set_should_antialias(on, false);
        CGContext::set_interpolation_quality(on, if self.afloat { CGInterpolationQuality::Low } else { CGInterpolationQuality::None });
        for (row, y) in ys.windows(2).enumerate() {
            for (col, x) in xs.windows(2).enumerate() {
                let to = Rect::new(x[0], y[0], x[1] - x[0], y[1] - y[0]);
                self.lay(&shadow.pieces[row * 3 + col], &to, self.alpha);
            }
        }
        CGContext::restore_g_state(on);
    }

    /// Works out a box with soft edges, and how large its corners are.
    fn soften(&self, radius: f32, blur: f32, c: Colour) -> Option<Shadow> {
        let s = self.scale;
        let out = blur * 1.5;
        let corner = ((radius + out * 2.0) * s).ceil();
        let middle = s.round().max(1.0);
        let n = corner as usize * 2 + middle as usize;
        let (m, soft) = soft_corner(n, out * s, radius * s, (blur / 2.0 * s).max(0.01));
        let part = |v: f32| (v * c.a * 255.0 + 0.5) as u8;
        let on = paper((n as u32, n as u32), 1.0, &self.colours, None).ok()?;
        let (data, wide) = (CGBitmapContextGetData(Some(&on)) as *mut u8, CGBitmapContextGetBytesPerRow(Some(&on)));
        if data.is_null() {
            return None;
        }
        for y in 0..n {
            // The other corners are the same, turned over.
            let row = &soft[y.min(n - 1 - y) * m..][..m];
            let to = unsafe { std::slice::from_raw_parts_mut(data.add(y * wide), n * 4) };
            for (x, pixel) in to.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let a = row[x.min(n - 1 - x)];
                *pixel = [part(c.b * a), part(c.g * a), part(c.r * a), part(a)];
            }
        }
        let whole = CGBitmapContextCreateImage(Some(&on))?;
        let steps = [(0.0, corner), (corner, middle), (corner + middle, corner)];
        let pieces: Option<Vec<_>> = steps
            .iter()
            .flat_map(|down| steps.iter().map(move |over| (*over, *down)))
            .map(|((x, w), (y, h))| CGImage::with_image_in_rect(Some(&whole), frame(&Rect::new(x, y, w, h))))
            .collect();
        Some(Shadow { pieces: pieces?, corner: corner / s })
    }

    // ---- Pictures -----------------------------------------------------------

    /// Draws something aside, to be put in place later.
    pub fn picture(&mut self, w: f32, h: f32, draw: impl FnOnce(&mut Gfx)) -> Option<Picture> {
        let s = self.scale;
        let size = [w, h].map(|long| ((long * s).ceil() as u32).clamp(1, 16384));
        let on = paper((size[0], size[1]), s, &self.colours, None).ok()?;
        let on = std::mem::replace(&mut self.on, on);
        let was = (self.alpha, self.place, self.afloat);
        (self.alpha, self.place, self.afloat) = (1.0, Matrix3x2::identity(), false);
        draw(self);
        (self.alpha, self.place, self.afloat) = was;
        let made = std::mem::replace(&mut self.on, on);
        let image = CGBitmapContextCreateImage(Some(&made))?;
        Some(Picture { image, scale: s, w: size[0] as f32 / s, h: size[1] as f32 / s })
    }

    /// Makes a picture out of the colour at each point.
    pub fn dots(&mut self, w: f32, h: f32, colour: impl Fn(f32, f32) -> Colour) -> Option<Picture> {
        let s = self.scale;
        let size = [w, h].map(|long| ((long * s).ceil() as u32).clamp(1, 16384));
        let on = paper((size[0], size[1]), 1.0, &self.colours, None).ok()?;
        let (data, wide) = (CGBitmapContextGetData(Some(&on)) as *mut u8, CGBitmapContextGetBytesPerRow(Some(&on)));
        if data.is_null() {
            return None;
        }
        let at = |n: usize| (n as f32 + 0.5) / s;
        for y in 0..size[1] as usize {
            let to = unsafe { std::slice::from_raw_parts_mut(data.add(y * wide), size[0] as usize * 4) };
            for (x, pixel) in to.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                *pixel = colour(at(x), at(y)).bytes();
            }
        }
        let image = CGBitmapContextCreateImage(Some(&on))?;
        Some(Picture { image, scale: s, w: size[0] as f32 / s, h: size[1] as f32 / s })
    }

    /// `alpha` is on top of how see-through everything is already.
    pub fn show(&mut self, p: &Picture, r: &Rect, alpha: f32) {
        let on = Some(&*self.on);
        let whole = |v: f32| ((v * self.scale).round() - v * self.scale).abs() < 0.02;
        let exact = !self.afloat && whole(r.x) && whole(r.y) && (r.w - p.w).abs() < 0.02 && (r.h - p.h).abs() < 0.02;
        CGContext::save_g_state(on);
        CGContext::set_interpolation_quality(on, if exact { CGInterpolationQuality::None } else { CGInterpolationQuality::Low });
        self.lay(&p.image, r, self.alpha * alpha);
        CGContext::restore_g_state(on);
    }

    /// Puts an image in a box, the right way up.
    fn lay(&self, image: &CGImage, r: &Rect, alpha: f32) {
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let on = Some(&*self.on);
        CGContext::save_g_state(on);
        CGContext::translate_ctm(on, r.x as f64, r.bottom() as f64);
        CGContext::scale_ctm(on, 1.0, -1.0);
        CGContext::set_alpha(on, alpha as f64);
        CGContext::draw_image(on, frame(&Rect::new(0.0, 0.0, r.w, r.h)), Some(image));
        CGContext::restore_g_state(on);
    }

    /// The pixels of a picture target, from the top left, as blue, green, red
    /// and how solid.
    #[cfg(test)]
    pub fn pixels(&self) -> Result<(u32, u32, Vec<u8>)> {
        let on = Some(&*self.on);
        let (w, h, wide) = (CGBitmapContextGetWidth(on), CGBitmapContextGetHeight(on), CGBitmapContextGetBytesPerRow(on));
        let data = CGBitmapContextGetData(on) as *const u8;
        if data.is_null() {
            return Err(Lost);
        }
        let rows = (0..h).flat_map(|y| unsafe { std::slice::from_raw_parts(data.add(y * wide), w * 4) });
        Ok((w as u32, h as u32, rows.copied().collect()))
    }
}

/// The colours that everything is written down in.
fn colours() -> Result<CFRetained<CGColorSpace>> {
    CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB })).ok_or(Lost)
}

/// Something to draw on, with the top left corner at 0, 0. `onto` is memory
/// that is there already, how long a row of it is, and whether it can be
/// see-through.
fn paper(size: (u32, u32), scale: f32, colours: &CGColorSpace, onto: Option<(NonNull<c_void>, usize, bool)>) -> Result<CFRetained<CGContext>> {
    unsafe extern "C-unwind" {
        fn CGBitmapContextCreate(data: *mut c_void, w: usize, h: usize, bits: usize, row: usize, space: Option<&CGColorSpace>, info: u32) -> Option<NonNull<CGContext>>;
    }
    let (data, row, clear) = onto.map_or((null_mut(), 0, true), |(data, row, clear)| (data.as_ptr(), row, clear));
    let solid = if clear { CGImageAlphaInfo::PremultipliedFirst } else { CGImageAlphaInfo::NoneSkipFirst };
    let info = solid.0 | CGImageByteOrderInfo::Order32Little.0;
    let on = unsafe { CGBitmapContextCreate(data, size.0 as usize, size.1 as usize, 8, row, Some(colours), info).map(|on| CFRetained::from_raw(on)) }.ok_or(Lost)?;
    CGContext::translate_ctm(Some(&on), 0.0, size.1 as f64);
    CGContext::scale_ctm(Some(&on), scale as f64, -scale as f64);
    CGContext::set_allows_font_smoothing(Some(&on), true);
    CGContext::set_should_smooth_fonts(Some(&on), true);
    Ok(on)
}

/// What a window shows, in turns.
fn sheets(size: (u32, u32), scale: f32, colours: &CGColorSpace, clear: bool) -> Result<Vec<Sheet>> {
    let size = (size.0.max(1), size.1.max(1));
    let sheet = |_| {
        let numbers = [size.0 as i64, size.1 as i64, 4, 0x4247_5241].map(CFNumber::new_i64);
        let keys: [&CFString; 4] = unsafe { [kIOSurfaceWidth, kIOSurfaceHeight, kIOSurfaceBytesPerElement, kIOSurfacePixelFormat] };
        let numbers: Vec<&CFNumber> = numbers.iter().map(|n| &**n).collect();
        let how = CFDictionary::from_slices(&keys, &numbers);
        let surface = unsafe { IOSurfaceRef::new(how.as_ref()) }.ok_or(Lost)?;
        // Or the colours would be brighter on a screen that can show more.
        if let Some(space) = colours.property_list() {
            unsafe { surface.set_value(kIOSurfaceColorSpace, (*space).as_ref()) };
        }
        let on = paper(size, scale, colours, Some((surface.base_address(), surface.bytes_per_row(), clear)))?;
        Ok(Sheet { surface, on })
    };
    (0..3).map(sheet).collect()
}

fn frame(r: &Rect) -> CGRect {
    CGRect::new(spot((r.x, r.y)), CGSize::new(r.w as f64, r.h as f64))
}

fn around_middle((x, y): Point, a: f32, b: f32) -> CGRect {
    frame(&Rect::new(x - a, y - b, a * 2.0, b * 2.0))
}

fn spot((x, y): Point) -> CGPoint {
    CGPoint::new(x as f64, y as f64)
}

/// Draws an icon into a shape.
struct Trace {
    path: CFRetained<CGMutablePath>,
    at: Point,
}

impl super::path::Pen for Trace {
    fn begin(&mut self, at: Point) {
        unsafe { CGMutablePath::move_to_point(Some(&self.path), std::ptr::null(), at.0 as f64, at.1 as f64) };
        self.at = at;
    }

    fn line(&mut self, to: Point) {
        unsafe { CGMutablePath::add_line_to_point(Some(&self.path), std::ptr::null(), to.0 as f64, to.1 as f64) };
        self.at = to;
    }

    fn curve(&mut self, a: Point, b: Point, to: Point) {
        let [ax, ay, bx, by, x, y] = [a.0, a.1, b.0, b.1, to.0, to.1].map(f64::from);
        unsafe { CGMutablePath::add_curve_to_point(Some(&self.path), std::ptr::null(), ax, ay, bx, by, x, y) };
        self.at = to;
    }

    fn arc(&mut self, size: (f32, f32), turn: f32, large: bool, clockwise: bool, to: Point) {
        for [a, b, to] in curves(self.at, size, turn, large, clockwise, to) {
            self.curve(a, b, to);
        }
    }

    fn end(&mut self, closed: bool) {
        if closed {
            CGMutablePath::close_subpath(Some(&self.path));
        }
    }
}

/// Part of an oval as curves, each with what pulls it and where it ends. The
/// way there is in the notes of SVG.
fn curves(from: Point, (rx, ry): (f32, f32), turn: f32, large: bool, clockwise: bool, to: Point) -> Vec<[Point; 3]> {
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx == 0.0 || ry == 0.0 || from == to {
        return vec![[from, to, to]];
    }
    let (sin, cos) = turn.to_radians().sin_cos();
    let (dx, dy) = ((from.0 - to.0) / 2.0, (from.1 - to.1) / 2.0);
    let (x, y) = (cos * dx + sin * dy, cos * dy - sin * dx);
    let far = (x / rx).powi(2) + (y / ry).powi(2);
    if far > 1.0 {
        (rx, ry) = (rx * far.sqrt(), ry * far.sqrt());
    }
    let (a, b) = ((rx * y).powi(2), (ry * x).powi(2));
    let k = (((rx * ry).powi(2) - a - b) / (a + b)).max(0.0).sqrt() * if large == clockwise { -1.0 } else { 1.0 };
    let (cx, cy) = (k * rx * y / ry, -k * ry * x / rx);
    let middle = (cos * cx - sin * cy + (from.0 + to.0) / 2.0, sin * cx + cos * cy + (from.1 + to.1) / 2.0);
    let begin = ((y - cy) / ry).atan2((x - cx) / rx);
    let mut sweep = ((-y - cy) / ry).atan2((-x - cx) / rx) - begin;
    if clockwise && sweep < 0.0 {
        sweep += std::f32::consts::TAU;
    } else if !clockwise && sweep > 0.0 {
        sweep -= std::f32::consts::TAU;
    }
    let steps = (sweep.abs() / std::f32::consts::FRAC_PI_2 - 1e-3).ceil().max(1.0);
    let step = sweep / steps;
    let pull = 4.0 / 3.0 * (step / 4.0).tan();
    let place = |(x, y): Point| (middle.0 + cos * rx * x - sin * ry * y, middle.1 + sin * rx * x + cos * ry * y);
    (0..steps as usize)
        .map(|n| {
            let (s1, c1) = (begin + step * n as f32).sin_cos();
            let (s2, c2) = (begin + step * (n + 1) as f32).sin_cos();
            [place((c1 - pull * s1, s1 + pull * c1)), place((c2 + pull * s2, s2 - pull * c2)), place((c2, s2))]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arcs_go_the_right_way() {
        let near = |a: Point, b: Point| (a.0 - b.0).hypot(a.1 - b.1) < 1e-3;
        // Half a circle, over the top and along the bottom.
        let over = curves((0.0, 0.0), (5.0, 5.0), 0.0, false, true, (10.0, 0.0));
        assert!(over.len() == 2 && near(over[0][2], (5.0, -5.0)) && near(over[1][2], (10.0, 0.0)), "{over:?}");
        let under = curves((0.0, 0.0), (5.0, 5.0), 0.0, false, false, (10.0, 0.0));
        assert!(near(under[0][2], (5.0, 5.0)), "{under:?}");
        // A quarter, and the other three.
        assert_eq!(curves((5.0, 0.0), (5.0, 5.0), 0.0, false, true, (0.0, 5.0)).len(), 1);
        assert_eq!(curves((5.0, 0.0), (5.0, 5.0), 0.0, true, false, (0.0, 5.0)).len(), 3);
    }

    #[test]
    fn colours_end_up_where_they_should() {
        let mut g = Gfx::for_picture((40, 20), 2.0).unwrap();
        g.begin(Colour::hex(0x102030));
        g.fill(&Rect::new(0.0, 0.0, 5.0, 5.0), 0.0, Colour::hex(0xff0000));
        let was = g.put(1.0, Matrix3x2::translation(10.0, 5.0));
        g.fill(&Rect::new(0.0, 0.0, 5.0, 5.0), 0.0, Colour::hex(0x00ff00));
        g.back(was);
        let picture = g.picture(4.0, 4.0, |g| g.fill(&Rect::new(0.0, 0.0, 4.0, 1.0), 0.0, Colour::hex(0x0000ff))).unwrap();
        g.show(&picture, &Rect::new(15.0, 0.0, 4.0, 4.0), 1.0);
        g.end().unwrap();
        let (w, h, pixels) = g.pixels().unwrap();
        assert_eq!((w, h), (40, 20));
        let at = |x: usize, y: usize| pixels[(y * 40 + x) * 4..][..3].to_vec();
        assert_eq!(at(1, 1), [0, 0, 255], "red at the top left");
        assert_eq!(at(1, 18), [0x30, 0x20, 0x10], "the ground below it");
        assert_eq!(at(25, 15), [0, 255, 0], "green where it was moved to");
        assert_eq!((at(32, 1), at(32, 5)), (vec![255, 0, 0], vec![0x30, 0x20, 0x10]), "pictures are the right way up");
    }
}
