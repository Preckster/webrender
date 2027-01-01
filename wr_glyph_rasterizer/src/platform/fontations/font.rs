use std::{convert::TryFrom, io, path::{Path, PathBuf}, sync::{Arc, Mutex, PoisonError}};
use api::{
    ColorU, FontInstanceFlags, FontInstanceKey, FontKey, FontLCDFilter, FontRenderMode,
    FontTemplate, GlyphDimensions, NativeFontHandle,
};
use api::FontInstancePlatformOptions;
use memmap2::Mmap;
use skrifa::bitmap::{BitmapData, BitmapFormat, BitmapStrikes, Origin};
use skrifa::charmap::Charmap;
use skrifa::instance::Location;
use skrifa::metrics::GlyphMetrics;
use skrifa::outline::{
    DrawSettings, Engine, HintingInstance, HintingOptions, OutlineGlyphCollection,
    OutlineGlyphFormat, OutlinePen, SmoothMode, Target,
};
use skrifa::prelude::{LocationRef, Size};
use skrifa::raw::{FileRef, TableProvider as _};
use skrifa::{GlyphId, MetadataProvider as _, Tag};
use vello_cpu::kurbo::{expand_path, Affine, BezPath, Diagonal2, Join, Shape as _};
use vello_cpu::peniko;
use vello_cpu::{PaintType, PixmapMut, RenderContext, RenderSettings, Resources};
use yoke::{Yoke, Yokeable};

use crate::gamma_lut::{ColorLut, GammaLut};
use crate::glyph_box;
use crate::{
    FastHashMap, FontInstance, GlyphFormat, GlyphKey, GlyphRasterError, GlyphRasterResult,
    RasterizedGlyph,
};

/// The taps of the five-tap filter that FreeType puts over the subpixels of an
/// LCD glyph (`FT_LCD_FILTER_DEFAULT` and `FT_LCD_FILTER_LIGHT`), in 1/256.
/// `None` means no filter. FreeType's legacy filter is not a five-tap one;
/// like the FreeType backend, which falls back to the default filter when the
/// library cannot give the legacy one, this uses the default for it.
fn lcd_filter_taps(filter: FontLCDFilter) -> Option<[u32; 5]> {
    match filter {
        FontLCDFilter::None => None,
        FontLCDFilter::Default | FontLCDFilter::Legacy => Some([0x08, 0x4D, 0x56, 0x4D, 0x08]),
        FontLCDFilter::Light => Some([0x00, 0x55, 0x56, 0x55, 0x00]),
    }
}

/// Turns the coverage of a glyph drawn at three times the resolution (across
/// the stripes, `raster` is RGBA8 of white) into the pixels of an LCD glyph:
/// BGRA8 with a coverage per channel and the largest of them as alpha, as
/// WebRender takes them from FreeType.
fn lcd_pixels(
    raster: &[u8],
    out: &mut [u8],
    width: usize,
    height: usize,
    vertical: bool,
    bgr: bool,
    filter: FontLCDFilter,
) {
    let taps = lcd_filter_taps(filter);
    // The coverage of the subpixel `i` of the line `line`, filtered along the
    // line. A line is a row of the glyph, or a column of it when vertical.
    let (lines, subpixels) = if vertical { (width, height * 3) } else { (height, width * 3) };
    let coverage = |line: usize, i: usize| -> u32 {
        let at = |i: usize| -> u32 {
            let index = if vertical {
                (i * width + line) * 4
            } else {
                (line * subpixels + i) * 4
            };
            raster[index + 3] as u32
        };
        match taps {
            None => at(i),
            Some(taps) => {
                let mut sum = 0;
                for (k, tap) in taps.iter().enumerate() {
                    // Tap `k` is at the distance `k - 2`; beyond the glyph it
                    // finds nothing.
                    let j = i as isize + k as isize - 2;
                    if j >= 0 && (j as usize) < subpixels {
                        sum += tap * at(j as usize);
                    }
                }
                (sum >> 8).min(255)
            }
        }
    };
    for line in 0..lines {
        for p in 0..subpixels / 3 {
            let (mut r, g, mut b) = (
                coverage(line, 3 * p) as u8,
                coverage(line, 3 * p + 1) as u8,
                coverage(line, 3 * p + 2) as u8,
            );
            if bgr {
                std::mem::swap(&mut r, &mut b);
            }
            let (x, y) = if vertical { (line, p) } else { (p, line) };
            let dst = (y * width + x) * 4;
            out[dst] = b;
            out[dst + 1] = g;
            out[dst + 2] = r;
            out[dst + 3] = r.max(g).max(b);
        }
    }
}


/// Resolve the hinting settings for a font instance, following the same
/// rules as the FreeType backend: platform options select the hinting
/// target, FORCE_AUTOHINT/NO_AUTOHINT select the engine, and hinting is
/// disabled entirely under non-axis-aligned transforms or synthetic
/// italics. Returns `None` when hinting is disabled, otherwise the
/// options along with a small tag for use in the hinting-instance cache
/// key.
fn hinting_options(
    font: &FontInstance,
    outline_format: Option<OutlineGlyphFormat>,
) -> Option<(HintingOptions, u32)> {
    // Disable hinting if there is a non-axis-aligned transform.
    if font.synthetic_italics.is_enabled() ||
        ((font.transform.scale_x != 0.0 || font.transform.scale_y != 0.0) &&
         (font.transform.skew_x != 0.0 || font.transform.skew_y != 0.0))
    {
        return None;
    }

    // Hinting platform options only exist on FreeType platforms; elsewhere
    // use the standard smooth target.
    #[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "windows")))]
    let target = {
        use api::FontHinting;
        let hinting = font.platform_options.unwrap_or_default().hinting;
        match (hinting, font.render_mode) {
            (FontHinting::None, _) => return None,
            (FontHinting::Mono, _) => Target::Mono,
            (FontHinting::Light, _) => Target::from(SmoothMode::Light),
            (FontHinting::LCD, FontRenderMode::Subpixel) => {
                if font.flags.contains(FontInstanceFlags::LCD_VERTICAL) {
                    Target::from(SmoothMode::VerticalLcd)
                } else {
                    Target::from(SmoothMode::Lcd)
                }
            }
            _ => Target::from(SmoothMode::Normal),
        }
    };
    #[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows"))]
    let target = Target::from(SmoothMode::Normal);
    let engine = if font.flags.contains(FontInstanceFlags::FORCE_AUTOHINT) {
        Engine::Auto(None)
    } else if font.flags.contains(FontInstanceFlags::NO_AUTOHINT) {
        Engine::Interpreter
    } else if matches!(target, Target::Smooth { mode: SmoothMode::Light, .. }) &&
        outline_format == Some(OutlineGlyphFormat::Glyf)
    {
        // FreeType hints with its automatic hinter whatever the font's own
        // instructions are when the target is light, unless the driver
        // hints lightly itself, as the one for PostScript outlines does
        // (FT_Load_Glyph: `FT_DRIVER_HINTS_LIGHTLY`). Skrifa's fallback
        // rule would run the TrueType instructions of a font that has any.
        Engine::Auto(None)
    } else {
        Engine::AutoFallback
    };

    let target_tag = match target {
        Target::Mono => 0,
        Target::Smooth { mode: SmoothMode::Normal, .. } => 1,
        Target::Smooth { mode: SmoothMode::Light, .. } => 2,
        Target::Smooth { mode: SmoothMode::Lcd, .. } => 3,
        Target::Smooth { mode: SmoothMode::VerticalLcd, .. } => 4,
    };
    let engine_tag = match engine {
        Engine::Interpreter => 0,
        Engine::Auto(_) => 1,
        Engine::AutoFallback => 2,
    };

    Some((HintingOptions { engine, target }, target_tag | (engine_tag << 3)))
}

#[derive(Clone, Default)]
pub(crate) struct OutlinePath {
    pub(crate) path: BezPath,
}

impl OutlinePath {
    pub(crate) fn reuse(&mut self) {
        self.path.truncate(0);
    }
}

// Note that we flip the y-axis to match our coordinate system (y-down, origin
// at the baseline).
impl OutlinePen for OutlinePath {
    #[inline]
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.move_to((x, -y));
    }

    #[inline]
    fn line_to(&mut self, x: f32, y: f32) {
        self.path.line_to((x, -y));
    }

    #[inline]
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.path.curve_to((cx0, -cy0), (cx1, -cy1), (x, -y));
    }

    #[inline]
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.path.quad_to((cx, -cy), (x, -y));
    }

    #[inline]
    fn close(&mut self) {
        self.path.close_path();
    }
}

/// Parsed views over a font's data, constructed once when the font is
/// registered and reused for every glyph. All of these are zerocopy views
/// borrowing from the font bytes owned by the enclosing [`CachedFont`].
struct ParsedFont<'a> {
    font_ref: skrifa::FontRef<'a>,
    outlines: OutlineGlyphCollection<'a>,
    charmap: Charmap<'a>,
    strikes: BitmapStrikes<'a>,
    units_per_em: f32,
}

impl<'a> ParsedFont<'a> {
    fn new(data: &'a [u8], index: u32) -> Option<ParsedFont<'a>> {
        let font_ref = skrifa::FontRef::from_index(data, index).ok()?;
        let outlines = font_ref.outline_glyphs();
        let charmap = font_ref.charmap();
        let strikes = BitmapStrikes::new(&font_ref);
        let units_per_em = font_ref.head().ok()?.units_per_em() as f32;
        Some(ParsedFont {
            font_ref,
            outlines,
            charmap,
            strikes,
            units_per_em,
        })
    }
}

// SAFETY: ParsedFont's fields are all zerocopy views over `&'a [u8]` and are
// covariant in 'a; the transmutes only change the lifetime parameter.
unsafe impl<'a> Yokeable<'a> for ParsedFont<'static> {
    type Output = ParsedFont<'a>;

    #[inline]
    fn transform(&'a self) -> &'a ParsedFont<'a> {
        unsafe { std::mem::transmute(self) }
    }

    #[inline]
    fn transform_owned(self) -> ParsedFont<'a> {
        unsafe { std::mem::transmute(self) }
    }

    #[inline]
    unsafe fn make(from: ParsedFont<'a>) -> Self {
        std::mem::transmute(from)
    }

    #[inline]
    fn transform_mut<F>(&'a mut self, f: F)
    where
        F: 'static + for<'b> FnOnce(&'b mut Self::Output),
    {
        unsafe { f(std::mem::transmute::<&mut Self, &mut Self::Output>(self)) }
    }
}

/// A registered font: the (possibly memory-mapped) font bytes together with
/// the parsed skrifa views into them.
struct CachedFont {
    parsed: Yoke<ParsedFont<'static>, Arc<dyn AsRef<[u8]> + Send + Sync>>,
}

impl CachedFont {
    fn new(data: Arc<dyn AsRef<[u8]> + Send + Sync>, index: u32) -> Option<CachedFont> {
        let parsed = Yoke::try_attach_to_cart(data, |data| {
            ParsedFont::new(data.as_ref(), index).ok_or(())
        })
        .ok()?;
        Some(CachedFont { parsed })
    }

    #[inline]
    fn parsed(&self) -> &ParsedFont<'_> {
        self.parsed.get()
    }
}

struct SimpleFontHandle {
    pub path: PathBuf,
    pub index: u32,
    pub data: Mmap,
}

impl SimpleFontHandle {
    pub(crate) fn new(path: PathBuf, index: u32) -> Self {
        let file = std::fs::File::open(&path).unwrap();
        let mapped = unsafe { Mmap::map(&file) }.unwrap();
        Self {
            path,
            index,
            data: mapped,
        }
    }
}

impl TryFrom<NativeFontHandle> for SimpleFontHandle {
    type Error = io::Error;

    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    fn try_from(native: NativeFontHandle) -> io::Result<Self> {
        let file = std::fs::File::open(&native.path)?;
        let mapped = unsafe { Mmap::map(&file) }?;

        Ok(SimpleFontHandle {
            path: native.path,
            index: native.index,
            data: mapped,
        })
    }

    #[cfg(any(target_os = "macos", target_os = "ios"))]
    fn try_from(native: NativeFontHandle) -> io::Result<Self> {
        let file = std::fs::File::open(&native.path)?;
        let mapped = unsafe { Mmap::map(&file) }?;
        let font_file = FileRef::new(&mapped).unwrap();
        let index = ttc_index_from_postscript_name(font_file, &native.name);

        Ok(SimpleFontHandle {
            path: PathBuf::from(native.path),
            index,
            data: mapped,
        })
    }
}

/// Logs that a font's file cannot be opened. Every worker has a `FontContext` of its own and is
/// given every font, so the line is logged by the first only.
fn warn_once_of_unopenable_font(font_key: FontKey, path: &Path, error: &io::Error) {
    static WARNED: Mutex<Vec<(FontKey, PathBuf)>> = Mutex::new(Vec::new());
    let mut warned = WARNED.lock().unwrap_or_else(PoisonError::into_inner);
    if !warned.iter().any(|(key, seen)| *key == font_key && seen == path) {
        warned.push((font_key, path.to_owned()));
        warn!("The font file {:?} cannot be opened, its text is not drawn: {}", path, error);
    }
}

trait RasterContext {
    // Static fns
    fn distribute_across_threads() -> bool;
    fn new() -> Self;
    fn begin_rasterize(font: &FontInstance);
    fn end_rasterize(font: &FontInstance);
    fn prepare_font(font: &mut FontInstance);

    // Font registration
    fn add_raw_font(&mut self, font_key: &FontKey, bytes: Arc<Vec<u8>>, index: u32);
    fn add_native_font(&mut self, font_key: &FontKey, native_font_handle: NativeFontHandle);
    fn delete_font(&mut self, font_key: &FontKey);
    fn delete_font_instance(&mut self, instance: &FontInstance);

    // Methods
    fn get_glyph_index(&mut self, font_key: FontKey, ch: char) -> Option<u32>;
    fn get_glyph_dimensions(
        &mut self,
        font: &FontInstance,
        key: &GlyphKey,
    ) -> Option<GlyphDimensions>;
    fn rasterize_glyph(&mut self, font: &FontInstance, key: &GlyphKey) -> GlyphRasterResult;
}

pub struct FontContext {
    font_cache: FastHashMap<FontKey, CachedFont>,
    hinting_instance_cache: FastHashMap<(FontKey, FontInstanceKey, u32, u32), Option<HintingInstance>>,
    location_cache: FastHashMap<(FontKey, FontInstanceKey), Location>,
    gamma_luts: FastHashMap<(i16, i16), GammaLut>,
    // Scratch state reused between glyphs to avoid per-glyph allocations.
    render_context: RenderContext,
    resources: Resources,
    scratch_path: BezPath,
}

/// A glyph outline loaded for a particular font instance, in y-down
/// coordinates relative to the baseline origin, with the subpixel offset
/// already applied.
struct LoadedGlyph {
    path: BezPath,
    dimensions: GlyphDimensions,
}

/// An embedded bitmap glyph decoded to premultiplied BGRA8 at the strike's
/// native resolution, with placement in strike pixels.
struct LoadedBitmap {
    buffer: Vec<u8>,
    width: i32,
    height: i32,
    /// Left bearing in strike pixels.
    left: i32,
    /// Distance from the baseline up to the top edge, in strike pixels.
    top: i32,
    /// Scale from strike pixels to requested device pixels.
    scale: f32,
    /// Advance in requested device pixels.
    advance: f32,
    format: GlyphFormat,
}

impl FontContext {
    // Static fns
    pub fn distribute_across_threads() -> bool {
        true
    }
    pub fn new() -> FontContext {
        // Single-threaded rendering: WebRender already distributes glyph
        // rasterization across its own worker threads.
        let render_settings = RenderSettings {
            num_threads: 0,
            ..RenderSettings::default()
        };
        FontContext {
            font_cache: Default::default(),
            hinting_instance_cache: Default::default(),
            location_cache: Default::default(),
            gamma_luts: Default::default(),
            render_context: RenderContext::new_with(0, 0, render_settings),
            resources: Resources::new(),
            scratch_path: BezPath::new(),
        }
    }
    pub fn begin_rasterize(font: &FontInstance) {
        // TODO: apply instance properties
    }
    pub fn end_rasterize(font: &FontInstance) {
        // TODO: clear instance properties
    }

    pub fn prepare_font(font: &mut FontInstance) {
        let preblend_enabled = font
            .platform_options
            .map_or(false, |o| o.gamma >= 0 || o.enhanced_contrast > 0);
        match font.render_mode {
            FontRenderMode::Mono => {
                // In mono mode the color of the font is irrelevant.
                font.color = ColorU::new(0xFF, 0xFF, 0xFF, 0xFF);
                // Subpixel positioning is disabled in mono mode.
                font.disable_subpixel_position();
            }
            FontRenderMode::Alpha => {
                if preblend_enabled {
                    font.color = font.color.luminance_color().quantize();
                } else {
                    // Color is unused if there is no preblend.
                    font.color = ColorU::new(0xFF, 0xFF, 0xFF, 0xFF);
                }
            }
            FontRenderMode::Subpixel => {
                if preblend_enabled {
                    font.color = font.color.quantize();
                } else {
                    // Color is unused if there is no preblend.
                    font.color = ColorU::new(0xFF, 0xFF, 0xFF, 0xFF);
                }
            }
        }
    }
    pub fn delete_font_instance(&mut self, instance: &FontInstance) {
        self.hinting_instance_cache
            .retain(|(_, key, ..), _| *key != instance.base.instance_key);
        self.location_cache.retain(|(_, key), _| *key != instance.base.instance_key);
    }

    pub fn add_raw_font(&mut self, font_key: &FontKey, bytes: Arc<Vec<u8>>, index: u32) {
        if let Some(font) = CachedFont::new(bytes, index) {
            self.font_cache.insert(*font_key, font);
        }
    }
    pub fn add_native_font(&mut self, font_key: &FontKey, native_font_handle: NativeFontHandle) {
        // The file can go (a font that is uninstalled) after the browser has seen that it is
        // there. The font then has no glyphs.
        let path = PathBuf::from(&native_font_handle.path);
        let handle = match SimpleFontHandle::try_from(native_font_handle) {
            Ok(handle) => handle,
            Err(error) => return warn_once_of_unopenable_font(*font_key, &path, &error),
        };
        if let Some(font) = CachedFont::new(Arc::new(handle.data), handle.index) {
            self.font_cache.insert(*font_key, font);
        }
    }
    pub fn delete_font(&mut self, font_key: &FontKey) {
        self.font_cache.remove(font_key);
        // Also what the instances of the font left here: a hinting instance of the automatic
        // hinter holds a table for every glyph of the font, and the glyph cache, which tells
        // the rasteriser of an instance that is gone, forgets the font's instances silently.
        self.hinting_instance_cache.retain(|(key, ..), _| key != font_key);
        self.location_cache.retain(|(key, _), _| key != font_key);
    }

    /// The instances that a hinting instance is kept for.
    pub fn hinting_instance_count(&self) -> usize {
        self.hinting_instance_cache.len()
    }

    /// Whether the font described by `template` has embedded bitmap strikes
    /// (`sbix`, `CBDT` or `EBDT`). The `EMBEDDED_BITMAPS` instance flag cannot
    /// tell this: on Linux it only reflects a Fontconfig preference and is set
    /// for ordinary outline fonts too.
    pub fn has_bitmap_strikes(template: &FontTemplate) -> bool {
        fn has_strikes(data: &[u8], index: u32) -> bool {
            skrifa::FontRef::from_index(data, index)
                .map(|font| BitmapStrikes::new(&font).format().is_some())
                .unwrap_or(false)
        }
        match template {
            FontTemplate::Raw(bytes, index) => has_strikes(bytes, *index),
            FontTemplate::Native(handle) => {
                let Ok(file) = std::fs::File::open(&handle.path) else {
                    return false;
                };
                match unsafe { Mmap::map(&file) } {
                    Ok(mapped) => has_strikes(&mapped, handle.index),
                    Err(_) => false,
                }
            }
        }
    }

    // Methods
    pub fn get_glyph_index(&mut self, font_key: FontKey, ch: char) -> Option<u32> {
        let parsed = self.font_cache.get(&font_key)?.parsed();
        let glyph_id = parsed.charmap.map(ch)?;
        Some(glyph_id.to_u32())
    }

    /// Resolve (and cache) the variation location for a font instance.
    /// Variations are fixed per instance key, so the location only needs to
    /// be computed once.
    fn instance_location<'a>(
        location_cache: &'a mut FastHashMap<(FontKey, FontInstanceKey), Location>,
        parsed: &ParsedFont,
        font_instance: &FontInstance,
    ) -> &'a Location {
        location_cache
            .entry((font_instance.font_key, font_instance.base.instance_key))
            .or_insert_with(|| {
                parsed.font_ref.axes().location(
                    font_instance
                        .base
                        .variations
                        .iter()
                        .map(|v| (Tag::from_be_bytes(v.tag.to_be_bytes()), v.value)),
                )
            })
    }

    /// Load the outline for a glyph, hinted if possible, with the subpixel
    /// offset applied. Returns the path (y-down, baseline origin) together
    /// with metrics and the tight device-pixel dimensions of the path.
    fn load_glyph(
        &mut self,
        font_instance: &FontInstance,
        key: &GlyphKey,
    ) -> Option<LoadedGlyph> {
        let parsed = self.font_cache.get(&font_instance.font_key)?.parsed();
        let location =
            Self::instance_location(&mut self.location_cache, parsed, font_instance);
        let location_ref = LocationRef::from(location);

        let req_size = font_instance.size.to_f64_px();
        let (x_scale, y_scale) = font_instance
            .transform
            .compute_scale()
            .unwrap_or((1.0, 1.0));
        // Rasterize at a uniform size scaled by the transform's y-scale; the
        // x/y aspect ratio and the residual (unit-determinant) part of the
        // transform are applied to the outline path below.
        let font_size = (req_size * y_scale) as f32;

        // The residual shape of the transform once the scale is factored out,
        // expressed directly in our y-down path coordinate space.
        let mut shape = font_instance.transform.invert_scale(x_scale, y_scale);
        if font_instance.flags.contains(FontInstanceFlags::FLIP_X) {
            shape = shape.flip_x();
        }
        if font_instance.flags.contains(FontInstanceFlags::FLIP_Y) {
            shape = shape.flip_y();
        }
        if font_instance.flags.contains(FontInstanceFlags::TRANSPOSE) {
            shape = shape.swap_xy();
        }
        let (mut tx, mut ty) = (0.0, 0.0);
        if font_instance.synthetic_italics.is_enabled() {
            let (shape_, (tx_, ty_)) =
                font_instance.synthesize_italics(shape, req_size * y_scale);
            shape = shape_;
            tx = tx_;
            ty = ty_;
        }
        let aspect = x_scale / y_scale;
        // Column-major [a, b, c, d, e, f]: x' = a*x + c*y + e, y' = b*x + d*y + f.
        let affine = Affine::new([
            shape.scale_x as f64 * aspect,
            shape.skew_y as f64 * aspect,
            shape.skew_x as f64,
            shape.scale_y as f64,
            tx,
            ty,
        ]);
        let identity_shape = affine == Affine::IDENTITY;

        let glyph_metrics =
            GlyphMetrics::new(&parsed.font_ref, Size::new(font_size), location_ref);
        let mut advance = glyph_metrics.advance_width(GlyphId::new(key.index()))?;
        // The advance is a horizontal vector; transform it like the outline.
        advance *= (shape.scale_x as f64 * aspect) as f32;

        let glyph_outline = parsed.outlines.get(GlyphId::new(key.index()))?;

        // Hinting instances are cached per (instance, size, options), since
        // the effective size depends on the transform scale and the options
        // on the render mode.
        let hinting_instance = match hinting_options(font_instance, parsed.outlines.format()) {
            Some((options, options_tag)) => self
                .hinting_instance_cache
                .entry((
                    font_instance.font_key,
                    font_instance.base.instance_key,
                    font_size.to_bits(),
                    options_tag,
                ))
                .or_insert_with(|| {
                    HintingInstance::new(
                        &parsed.outlines,
                        Size::new(font_size),
                        location_ref,
                        options,
                    )
                    .ok()
                })
                .as_ref(),
            None => None,
        };

        let draw_settings = match hinting_instance {
            Some(hinting_instance) => DrawSettings::hinted(hinting_instance, false),
            None => DrawSettings::unhinted(Size::new(font_size), location_ref),
        };

        let mut outline_path = OutlinePath {
            path: std::mem::take(&mut self.scratch_path),
        };
        outline_path.reuse();
        if glyph_outline.draw(draw_settings, &mut outline_path).is_err() {
            self.scratch_path = outline_path.path;
            return None;
        }
        let mut path = outline_path.path;

        if !identity_shape {
            path.apply_affine(affine);
        }

        // Synthetic bold: fatten the outline like FreeType's
        // mozilla_glyphslot_embolden_less (half of FT_GlyphSlot_Embolden's
        // strength). FT_Outline_Embolden moves every point outwards by half
        // the strength and then moves the whole outline by that half, so the
        // glyph keeps its left and bottom edges and grows by the strength to
        // the right and the top. The advance grows by the strength as well.
        if font_instance.flags.contains(FontInstanceFlags::SYNTHETIC_BOLD) {
            let strength = req_size * y_scale / 48.0;
            let radius = strength * 0.5;
            path = expand_path(&path, Diagonal2::new(radius, radius), Join::Miter, 4.0, 0.1);
            // The path is y-down: "the top" is smaller y.
            path.apply_affine(Affine::translate((radius, -radius)));
            advance += strength as f32;
        }

        // Apply the subpixel offset to the path so that both the bounding box
        // and the rasterisation account for it exactly.
        let (dx, dy) = font_instance.get_subpx_offset(key);
        if dx != 0.0 || dy != 0.0 {
            path.apply_affine(Affine::translate((dx, dy)));
        }

        // The path is in y-down coordinates with the origin at the baseline.
        // Round outward to device pixel boundaries.
        let bounds = path.bounding_box();
        // A float beyond the integers becomes their first or last: `checked_size` below
        // refuses such a box.
        let (mut min_x, mut max_x, mut min_y, mut max_y) = if bounds.is_zero_area() {
            (0, 0, 0, 0)
        } else {
            (
                bounds.x0.floor() as i32,
                bounds.x1.ceil() as i32,
                bounds.y0.floor() as i32,
                bounds.y1.ceil() as i32,
            )
        };

        // Subpixel rendering filters across neighbouring subpixels, which
        // spreads the glyph by up to a pixel on each side along the direction
        // of the stripes. FreeType's backend adds the pixel whether or not
        // the filter is on, and so does this one.
        if font_instance.render_mode == FontRenderMode::Subpixel && max_x > min_x && max_y > min_y {
            if font_instance.flags.contains(FontInstanceFlags::LCD_VERTICAL) {
                min_y = min_y.saturating_sub(1);
                max_y = max_y.saturating_add(1);
            } else {
                min_x = min_x.saturating_sub(1);
                max_x = max_x.saturating_add(1);
            }
        }

        // The font says how large the box is: above the limit the glyph is left out.
        let (width, height) = match glyph_box::checked_size(min_x, min_y, max_x, max_y) {
            Some(size) => size,
            None => {
                self.scratch_path = path;
                return None;
            }
        };
        let dimensions = GlyphDimensions {
            advance,
            left: min_x,
            // Distance from the baseline up to the top of the glyph.
            top: min_y.saturating_neg(),
            width,
            height,
        };

        Some(LoadedGlyph {
            path,
            dimensions,
        })
    }

    /// Load an embedded bitmap (sbix/CBDT/EBDT) for a glyph, if the font
    /// provides one and the instance permits its use. Mirrors the FreeType
    /// backend: monochrome (EBDT) strikes require the EMBEDDED_BITMAPS
    /// flag, while color strikes are always used.
    fn load_bitmap(
        &mut self,
        font_instance: &FontInstance,
        key: &GlyphKey,
    ) -> Option<LoadedBitmap> {
        let parsed = self.font_cache.get(&font_instance.font_key)?.parsed();
        match parsed.strikes.format()? {
            BitmapFormat::Sbix | BitmapFormat::Cbdt => {}
            BitmapFormat::Ebdt => {
                if !font_instance.flags.contains(FontInstanceFlags::EMBEDDED_BITMAPS) {
                    return None;
                }
            }
        }

        let req_size = font_instance.size.to_f64_px();
        let (_, y_scale) = font_instance
            .transform
            .compute_scale()
            .unwrap_or((1.0, 1.0));
        let glyph_id = GlyphId::new(key.index());
        let bitmap = parsed
            .strikes
            .glyph_for_size(Size::new((req_size * y_scale) as f32), glyph_id)?;

        // The font says how large the bitmap is: above the limit there is no memory for it.
        if !glyph_box::within_limits(i64::from(bitmap.width), i64::from(bitmap.height)) {
            return None;
        }

        // Zero-sized bitmaps (e.g. spaces) are kept so their metrics
        // (notably the advance) are still reported, matching FreeType;
        // rasterization rejects them below.
        let width = bitmap.width as i32;
        let height = bitmap.height as i32;

        let ppem = bitmap.ppem_y;
        let scale = req_size as f32 / ppem;
        let units_to_px = ppem / parsed.units_per_em;

        let left = (bitmap.bearing_x * units_to_px + bitmap.inner_bearing_x).round() as i32;
        let top = match bitmap.placement_origin {
            Origin::TopLeft => bitmap.inner_bearing_y.round() as i32,
            Origin::BottomLeft => {
                (bitmap.bearing_y * units_to_px + bitmap.inner_bearing_y).round() as i32 + height
            }
        };

        let advance = match bitmap.advance {
            Some(advance) => advance * scale,
            None => {
                let location =
                    Self::instance_location(&mut self.location_cache, parsed, font_instance);
                GlyphMetrics::new(
                    &parsed.font_ref,
                    Size::new((req_size * y_scale) as f32),
                    LocationRef::from(location),
                )
                .advance_width(glyph_id)
                .unwrap_or(0.0)
            }
        };

        let num_pixels = width as usize * height as usize;
        let (buffer, format) = match &bitmap.data {
            BitmapData::Bgra(bytes) => {
                // Already premultiplied BGRA8.
                if bytes.len() < num_pixels * 4 {
                    return None;
                }
                (bytes[.. num_pixels * 4].to_vec(), GlyphFormat::ColorBitmap)
            }
            BitmapData::Png(bytes) => {
                let mut decoder = png::Decoder::new(std::io::Cursor::new(*bytes));
                decoder.set_transformations(
                    png::Transformations::ALPHA |
                        png::Transformations::EXPAND |
                        png::Transformations::STRIP_16,
                );
                let mut reader = decoder.read_info().ok()?;
                // The PNG names a size of its own, which its buffer follows.
                if reader.info().size() != (bitmap.width, bitmap.height) {
                    return None;
                }
                let mut rgba = vec![0u8; reader.output_buffer_size()?];
                let info = reader.next_frame(&mut rgba).ok()?;
                if info.width as i32 != width ||
                    info.height as i32 != height ||
                    info.color_type != png::ColorType::Rgba
                {
                    return None;
                }
                // Convert RGBA to premultiplied BGRA.
                let mut buffer = vec![0u8; num_pixels * 4];
                for (src, dst) in rgba.chunks_exact(4).zip(buffer.chunks_exact_mut(4)) {
                    let a = src[3] as u32;
                    dst[0] = ((src[2] as u32 * a + 128) / 255) as u8;
                    dst[1] = ((src[1] as u32 * a + 128) / 255) as u8;
                    dst[2] = ((src[0] as u32 * a + 128) / 255) as u8;
                    dst[3] = a as u8;
                }
                (buffer, GlyphFormat::ColorBitmap)
            }
            BitmapData::Mask(mask) => {
                let alpha = mask.decode(bitmap.width, bitmap.height).ok()?;
                let mut buffer = vec![0u8; num_pixels * 4];
                for (a, dst) in alpha.iter().zip(buffer.chunks_exact_mut(4)) {
                    dst.fill(*a);
                }
                (buffer, GlyphFormat::Bitmap)
            }
        };

        Some(LoadedBitmap {
            buffer,
            width,
            height,
            left,
            top,
            scale,
            advance,
            format,
        })
    }

    pub fn get_glyph_dimensions(
        &mut self,
        font_instance: &FontInstance,
        key: &GlyphKey,
    ) -> Option<GlyphDimensions> {
        if let Some(bitmap) = self.load_bitmap(font_instance, key) {
            // Report dimensions scaled to the requested size, rounded
            // outward, matching the FreeType backend.
            let scale = bitmap.scale;
            let x0 = bitmap.left as f32 * scale;
            let x1 = bitmap.width as f32 * scale + x0;
            let y1 = bitmap.top as f32 * scale;
            let y0 = y1 - bitmap.height as f32 * scale;
            return Some(GlyphDimensions {
                left: x0.round() as i32,
                top: y1.round() as i32,
                width: (x1.ceil() - x0.floor()) as i32,
                height: (y1.ceil() - y0.floor()) as i32,
                advance: bitmap.advance,
            });
        }
        let glyph = self.load_glyph(font_instance, key)?;
        let dimensions = glyph.dimensions;
        self.scratch_path = glyph.path;
        Some(dimensions)
    }
    pub fn rasterize_glyph(
        &mut self,
        font_instance: &FontInstance,
        key: &GlyphKey,
    ) -> GlyphRasterResult {
        if let Some(bitmap) = self.load_bitmap(font_instance, key) {
            // Handle zero-sized bitmap glyphs (e.g. space chars)
            if bitmap.width == 0 || bitmap.height == 0 {
                return Err(GlyphRasterError::LoadFailed);
            }
            return self.rasterize_bitmap(font_instance, bitmap);
        }
        let glyph = self
            .load_glyph(font_instance, key)
            .ok_or(GlyphRasterError::LoadFailed)?;
        let dimensions = glyph.dimensions;

        // Handle zero-sized glyphs (e.g. space chars)
        if dimensions.width == 0 || dimensions.height == 0 {
            self.scratch_path = glyph.path;
            return Err(GlyphRasterError::LoadFailed);
        }

        // When the glyph will be sampled with scaling (local raster space),
        // surround it with a transparent 1px border to avoid bleeding
        // neighbouring atlas texels.
        let padding = if font_instance.use_texture_padding() { 1 } else { 0 };
        let width = dimensions.width as u16 + 2 * padding;
        let height = dimensions.height as u16 + 2 * padding;

        // Subpixel rendering draws the glyph at three times the resolution
        // along the stripes, filters it, and gives each channel one third.
        let lcd = font_instance.render_mode == FontRenderMode::Subpixel;
        let lcd_vertical = lcd && font_instance.flags.contains(FontInstanceFlags::LCD_VERTICAL);
        let (sx, sy, raster_width, raster_height) = match (lcd, lcd_vertical) {
            (false, _) => (1, 1, width, height),
            (true, false) => (3, 1, width * 3, height),
            (true, true) => (1, 3, width, height * 3),
        };

        let render_context = &mut self.render_context;
        render_context.reset_and_resize(raster_width, raster_height);

        // Render white coverage; the actual text color is applied by
        // WebRender's shaders when compositing the glyph from the atlas.
        render_context.set_paint(PaintType::Solid(peniko::Color::WHITE));

        // Position the path so that its bounding box lands exactly on the
        // pixmap: translate by (-left, top), i.e. by (-min_x, -min_y),
        // plus the padding border, then scale up for subpixel rendering.
        let tx = (padding as i32 - dimensions.left) as f64;
        let ty = (padding as i32 + dimensions.top) as f64;
        render_context.set_transform(Affine::new([
            sx as f64, 0.0, 0.0, sy as f64, tx * sx as f64, ty * sy as f64,
        ]));
        render_context.fill_path(&glyph.path);
        render_context.flush();

        let mut raster = vec![0; raster_width as usize * raster_height as usize * 4];
        render_context.render(
            PixmapMut::new(raster_width, raster_height, &mut raster).unwrap(),
            &mut self.resources,
        );

        self.scratch_path = glyph.path;

        // The pixels of WebRender's glyph formats: BGRA8, premultiplied.
        let mut buffer = vec![0u8; width as usize * height as usize * 4];
        let glyph_format;
        if lcd {
            let lcd_filter = font_instance
                .platform_options
                .unwrap_or_default()
                .lcd_filter;
            let subpixel_bgr = font_instance.flags.contains(FontInstanceFlags::SUBPIXEL_BGR);
            lcd_pixels(
                &raster,
                &mut buffer,
                width as usize,
                height as usize,
                lcd_vertical,
                subpixel_bgr,
                lcd_filter,
            );
            glyph_format = font_instance.get_subpixel_glyph_format();
        } else if font_instance.render_mode == FontRenderMode::Mono {
            // Without anti-aliasing: a pixel is in the glyph if more than
            // half of it is covered.
            for (src, dst) in raster.chunks_exact(4).zip(buffer.chunks_exact_mut(4)) {
                dst.fill(if src[3] >= 128 { 0xFF } else { 0 });
            }
            glyph_format = font_instance.get_alpha_glyph_format();
        } else {
            buffer = raster;
            glyph_format = font_instance.get_alpha_glyph_format();
        }

        Self::gamma_correct_pixels(font_instance, &mut self.gamma_luts, &mut buffer, glyph_format);

        Ok(RasterizedGlyph {
            top: (dimensions.top + padding as i32) as f32,
            left: (dimensions.left - padding as i32) as f32,
            width: width as i32,
            height: height as i32,
            // The transform (including scale) is fully baked into the
            // rasterized outline.
            scale: 1.0,
            format: glyph_format,
            bytes: buffer,
            is_packed_glyph: false,
        })
    }

    /// Applies the gamma and contrast that the font instance asks for, as the
    /// FreeType backend does.
    fn gamma_correct_pixels(
        font: &FontInstance,
        gamma_luts: &mut FastHashMap<(i16, i16), GammaLut>,
        pixels: &mut Vec<u8>,
        glyph_format: GlyphFormat,
    ) {
        let FontInstancePlatformOptions { gamma, enhanced_contrast, .. } =
            font.platform_options.unwrap_or_default();

        if gamma < 0 && enhanced_contrast <= 0 {
            return;
        }

        match glyph_format {
            GlyphFormat::ColorBitmap | GlyphFormat::Bitmap => return,
            _ => {}
        }

        let gamma = gamma.min(400);
        let enhanced_contrast = enhanced_contrast.clamp(0, 100);
        let g = if gamma < 0 { 1.0 } else { gamma as f32 / 100.0 };
        let c = enhanced_contrast as f32 / 100.0;

        if gamma_luts.len() > 4 {
            gamma_luts.clear();
        }
        let gamma_lut = gamma_luts
            .entry((gamma, enhanced_contrast))
            .or_insert_with(|| GammaLut::new(c, g, g));

        match font.render_mode {
            FontRenderMode::Alpha => {
                gamma_lut.preblend_grayscale(pixels, font.color);
            }
            FontRenderMode::Subpixel => {
                gamma_lut.preblend(pixels, font.color);
            }
            _ => {}
        }
    }

    /// Package a decoded embedded bitmap as a rasterized glyph at the
    /// strike's native resolution; WebRender scales it at composite time
    /// via the reported `scale`.
    fn rasterize_bitmap(
        &mut self,
        font_instance: &FontInstance,
        bitmap: LoadedBitmap,
    ) -> GlyphRasterResult {
        let LoadedBitmap {
            buffer,
            width,
            height,
            mut left,
            mut top,
            scale,
            advance: _,
            format,
        } = bitmap;

        let (buffer, width, height) = if font_instance.use_texture_padding() {
            let padded_width = width + 2;
            let padded_height = height + 2;
            let mut padded = vec![0u8; padded_width as usize * padded_height as usize * 4];
            let src_stride = width as usize * 4;
            let dst_stride = padded_width as usize * 4;
            for (row, src) in buffer.chunks_exact(src_stride).enumerate() {
                let dst = (row + 1) * dst_stride + 4;
                padded[dst .. dst + src_stride].copy_from_slice(src);
            }
            left -= 1;
            top += 1;
            (padded, padded_width, padded_height)
        } else {
            (buffer, width, height)
        };

        Ok(RasterizedGlyph {
            top: top as f32,
            left: left as f32,
            width,
            height,
            scale,
            format,
            bytes: buffer,
            is_packed_glyph: false,
        })
    }
}

/// CoreText font enumaration gives us a postscript name rather than an index.
/// This functions maps from postscript name to index
#[cfg(any(target_os = "macos", target_os = "ios"))]
fn ttc_index_from_postscript_name(font_file: FileRef<'_>, postscript_name: &str) -> u32 {
    use skrifa::raw::{FileRef, TableProvider as _};
    use skrifa::raw::types::NameId;

    let index = match font_file {
        FileRef::Font(_) => 0,
        FileRef::Collection(collection) => 'idx: {
            for i in 0..collection.len() {
                let font = collection.get(i).unwrap();
                let name_table = font.name().unwrap();
                if name_table
                    .name_record()
                    .iter()
                    .filter(|record| record.name_id() == NameId::POSTSCRIPT_NAME)
                    .any(|record| {
                        record
                            .string(name_table.string_data())
                            .unwrap()
                            .chars()
                            .eq(postscript_name.chars())
                    })
                {
                    break 'idx i;
                }
            }

            panic!(
                "Font with postscript_name {} not found in collection",
                postscript_name
            );
        }
    };

    index
}
