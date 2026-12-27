//! The letters of a text the way the graphics card wants them. Windows can draw
//! a text that it has laid out, but goes through all of it again each time.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{BOOL, ComObject, HRESULT, IUnknown, IUnknownImpl, Interface, Ref, Result, implement};

/// What Windows answers when no letter has a colour of its own.
const NO_COLOUR: HRESULT = HRESULT(0x8898500Cu32 as i32);

/// Letters of one typeface in a row, and where they stand.
pub struct Run {
    face: IDWriteFontFace,
    size: f32,
    which: Vec<u16>,
    steps: Vec<f32>,
    offsets: Vec<DWRITE_GLYPH_OFFSET>,
    sideways: BOOL,
    level: u32,
    pub at: (f32, f32),
    pub measured: DWRITE_MEASURING_MODE,
}

impl Run {
    /// The way Windows takes it. Only as long as the run is there.
    pub fn with<T>(&self, draw: impl FnOnce(&DWRITE_GLYPH_RUN) -> T) -> T {
        let mut run = DWRITE_GLYPH_RUN {
            fontFace: ManuallyDrop::new(Some(self.face.clone())),
            fontEmSize: self.size,
            glyphCount: self.which.len() as u32,
            glyphIndices: self.which.as_ptr(),
            glyphAdvances: self.steps.as_ptr(),
            glyphOffsets: self.offsets.as_ptr(),
            isSideways: self.sideways,
            bidiLevel: self.level,
        };
        let done = draw(&run);
        unsafe { ManuallyDrop::drop(&mut run.fontFace) };
        done
    }
}

/// All letters of a text. Nothing if some have colours of their own, such as
/// emoji, which Windows has to draw itself.
pub fn runs(factory: &IDWriteFactory, layout: &IDWriteTextLayout) -> Option<Vec<Run>> {
    let taker = ComObject::new(Taker { factory: factory.cast().ok()?, runs: RefCell::default(), missed: Cell::new(false) });
    let to: IDWriteTextRenderer = taker.to_interface();
    unsafe { layout.Draw(None, &to, 0.0, 0.0) }.ok()?;
    (!taker.missed.get()).then(|| taker.runs.take())
}

/// Is handed the letters instead of drawing them.
#[implement(IDWriteTextRenderer)]
struct Taker {
    factory: IDWriteFactory2,
    runs: RefCell<Vec<Run>>,
    /// Whether there was something else than plain letters.
    missed: Cell<bool>,
}

impl Taker {
    fn miss(&self) -> Result<()> {
        self.missed.set(true);
        Ok(())
    }
}

impl IDWritePixelSnapping_Impl for Taker_Impl {
    fn IsPixelSnappingDisabled(&self, _: *const c_void) -> Result<BOOL> {
        Ok(true.into())
    }

    fn GetCurrentTransform(&self, _: *const c_void, to: *mut DWRITE_MATRIX) -> Result<()> {
        unsafe { *to = DWRITE_MATRIX { m11: 1.0, m22: 1.0, ..Default::default() } };
        Ok(())
    }

    fn GetPixelsPerDip(&self, _: *const c_void) -> Result<f32> {
        Ok(1.0)
    }
}

impl IDWriteTextRenderer_Impl for Taker_Impl {
    fn DrawGlyphRun(&self, _: *const c_void, x: f32, y: f32, measured: DWRITE_MEASURING_MODE, run: *const DWRITE_GLYPH_RUN, about: *const DWRITE_GLYPH_RUN_DESCRIPTION, _: Ref<IUnknown>) -> Result<()> {
        unsafe {
            // It says so when there is no colour in it.
            match self.factory.TranslateColorGlyphRun(x, y, run, Some(about), measured, None, 0) {
                Err(e) if e.code() == NO_COLOUR => {}
                _ => return self.miss(),
            }
            let run = &*run;
            let n = run.glyphCount as usize;
            let Some(face) = run.fontFace.as_ref().filter(|_| n > 0) else { return Ok(()) };
            let list = |from: *const DWRITE_GLYPH_OFFSET| if from.is_null() { vec![Default::default(); n] } else { std::slice::from_raw_parts(from, n).to_vec() };
            self.runs.borrow_mut().push(Run {
                face: face.clone(),
                size: run.fontEmSize,
                which: std::slice::from_raw_parts(run.glyphIndices, n).to_vec(),
                steps: std::slice::from_raw_parts(run.glyphAdvances, n).to_vec(),
                offsets: list(run.glyphOffsets),
                sideways: run.isSideways,
                level: run.bidiLevel,
                at: (x, y),
                measured,
            });
        }
        Ok(())
    }

    fn DrawUnderline(&self, _: *const c_void, _: f32, _: f32, _: *const DWRITE_UNDERLINE, _: Ref<IUnknown>) -> Result<()> {
        self.miss()
    }

    fn DrawStrikethrough(&self, _: *const c_void, _: f32, _: f32, _: *const DWRITE_STRIKETHROUGH, _: Ref<IUnknown>) -> Result<()> {
        self.miss()
    }

    /// The … where a text is cut off.
    fn DrawInlineObject(&self, _: *const c_void, x: f32, y: f32, what: Ref<IDWriteInlineObject>, sideways: BOOL, leftwards: BOOL, _: Ref<IUnknown>) -> Result<()> {
        let to: IDWriteTextRenderer = self.to_interface();
        unsafe { what.ok()?.Draw(None, &to, x, y, sideways.as_bool(), leftwards.as_bool(), None) }
    }
}
