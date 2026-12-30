//! Measures and lays out text with the fonts of the application, which are part of this
//! program because the computer may not have them.

use super::messages::Language;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{HSTRING, Interface, PCWSTR, Result, w};

const FILES: [&[u8]; 8] = [
    include_bytes!("../../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../../assets/fonts/Inter-Medium.ttf"),
    include_bytes!("../../assets/fonts/Inter-SemiBold.ttf"),
    include_bytes!("../../assets/fonts/Inter-Bold.ttf"),
    include_bytes!("../../assets/fonts/NotoSansSC-Regular.ttf"),
    include_bytes!("../../assets/fonts/NotoSansSC-Medium.ttf"),
    include_bytes!("../../assets/fonts/NotoSansSC-SemiBold.ttf"),
    include_bytes!("../../assets/fonts/NotoSansSC-Bold.ttf"),
];

const LATIN: PCWSTR = w!("Inter");
const CHINESE: PCWSTR = w!("Noto Sans SC");

/// Height above and below the baseline of Inter, as parts of the font size.
const ASCENT: f32 = 0.96875;
const DESCENT: f32 = 0.241_477_27;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    pub size: f32,
    pub line: f32,
    pub weight: i32,
    /// Digits of one width, for numbers that change.
    pub tabular: bool,
    /// The person's own text, such as a path. The fonts of this program have only the
    /// characters of its messages; mixed with another font they would look patched.
    pub foreign: bool,
}

impl Style {
    pub const fn new(size: f32, line: f32, weight: i32) -> Self {
        Self {
            size,
            line,
            weight,
            tabular: false,
            foreign: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
}

pub struct Fonts {
    factory: IDWriteFactory2,
    /// `None` on a Windows without the needed parts, where its own fonts take over.
    own: Option<IDWriteFontCollection>,
    language: Language,
    // Keeps the files in use.
    _loader: Option<IDWriteInMemoryFontFileLoader>,
}

/// A text ready to draw, with the size it takes.
#[derive(Clone)]
pub struct Text {
    pub layout: IDWriteTextLayout,
    pub width: f32,
    pub height: f32,
    pub lines: u32,
}

impl Fonts {
    pub fn new(language: Language) -> Result<Self> {
        // SAFETY: plain calls; the font files are part of the program and live as long as it.
        unsafe {
            let factory: IDWriteFactory2 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED)?;
            let (own, loader) = match load(&factory) {
                Ok((own, loader)) => (Some(own), Some(loader)),
                Err(_) => (None, None),
            };
            Ok(Self {
                factory,
                own,
                language,
                _loader: loader,
            })
        }
    }

    /// Lays out one line, or as many as `width` needs.
    pub fn text(&self, text: &str, style: Style, width: Option<f32>, align: Align) -> Result<Text> {
        let own = self.own.as_ref();
        let latin = if own.is_some() { LATIN } else { w!("Segoe UI") };
        // SAFETY: plain calls; every argument lives until its call returns.
        unsafe {
            let format = self.factory.CreateTextFormat(
                latin,
                own,
                DWRITE_FONT_WEIGHT(style.weight),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                style.size,
                &HSTRING::from(self.language.tag()),
            )?;
            format.SetWordWrapping(if width.is_some() {
                DWRITE_WORD_WRAPPING_WRAP
            } else {
                DWRITE_WORD_WRAPPING_NO_WRAP
            })?;
            format.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
            })?;
            // As browsers place a line: the letters in the middle of its height.
            let space = style.line - (ASCENT + DESCENT) * style.size;
            format.SetLineSpacing(
                DWRITE_LINE_SPACING_METHOD_UNIFORM,
                style.line,
                space / 2.0 + ASCENT * style.size,
            )?;
            let letters: Vec<u16> = text.encode_utf16().collect();
            let limit = width.unwrap_or(0.0);
            let layout = self
                .factory
                .CreateTextLayout(&letters, &format, limit, 0.0)?;
            if let (Some(own), false) = (own, style.foreign) {
                // Everything else that Inter lacks, Windows finds in its own fonts.
                for (start, length) in chinese(&letters) {
                    layout.SetFontCollection(own, range(start, length))?;
                    layout.SetFontFamilyName(CHINESE, range(start, length))?;
                }
            }
            if style.tabular {
                let digits = self.factory.CreateTypography()?;
                digits.AddFontFeature(DWRITE_FONT_FEATURE {
                    nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                    parameter: 1,
                })?;
                layout.SetTypography(&digits, range(0, letters.len()))?;
            }
            Text::measured(layout)
        }
    }

    /// A sentence or two of explanation in the middle of the window. When one line is too
    /// short, every sentence gets its own; otherwise the lines are about equally long.
    pub fn paragraph(&self, text: &str, style: Style, width: f32) -> Result<Text> {
        let plain = self.text(text, style, Some(width), Align::Center)?;
        if plain.lines < 2 {
            return Ok(plain);
        }
        let end = ["。", ". "]
            .iter()
            .filter_map(|end| text.find(end).map(|at| at + end.len()))
            .min();
        if let Some(end) = end.filter(|&end| end < text.len()) {
            let (first, second) = text.split_at(end);
            let split = format!("{}\n{second}", first.trim_end());
            let split = self.text(&split, style, Some(width), Align::Center)?;
            if split.lines == 2 {
                return Ok(split);
            }
        }
        let (mut low, mut high) = (width / 2.0, width);
        while high - low > 2.0 {
            let middle = (low + high) / 2.0;
            if self.text(text, style, Some(middle), Align::Center)?.lines > plain.lines {
                low = middle;
            } else {
                high = middle;
            }
        }
        self.text(text, style, Some(high), Align::Center)
    }
}

impl Text {
    fn measured(layout: IDWriteTextLayout) -> Result<Self> {
        let mut metrics = DWRITE_TEXT_METRICS::default();
        // SAFETY: `metrics` lives until the call returns.
        unsafe { layout.GetMetrics(&mut metrics)? };
        Ok(Self {
            layout,
            width: metrics.width,
            height: metrics.height,
            lines: metrics.lineCount,
        })
    }

    /// Underlines one letter, at `at` UTF-16 units.
    pub fn underline(&self, at: usize) -> Result<()> {
        // SAFETY: a plain call.
        unsafe { self.layout.SetUnderline(true, range(at, 1)) }
    }

    pub fn underline_all(&self) -> Result<()> {
        // SAFETY: a plain call.
        unsafe { self.layout.SetUnderline(true, range(0, u32::MAX as usize)) }
    }
}

/// The stretches of Chinese characters and punctuation: start and length.
fn chinese(letters: &[u16]) -> Vec<(usize, usize)> {
    const FIRST: u16 = 0x2e80;
    let mut start = 0;
    let mut found = Vec::new();
    for part in letters.chunk_by(|a, b| (*a >= FIRST) == (*b >= FIRST)) {
        if part[0] >= FIRST {
            found.push((start, part.len()));
        }
        start += part.len();
    }
    found
}

fn range(start: usize, length: usize) -> DWRITE_TEXT_RANGE {
    DWRITE_TEXT_RANGE {
        startPosition: start as u32,
        length: length as u32,
    }
}

/// # Safety
/// Only plain calls; none outside of what this module holds.
unsafe fn load(
    factory: &IDWriteFactory2,
) -> Result<(IDWriteFontCollection, IDWriteInMemoryFontFileLoader)> {
    // SAFETY: the data of the files is part of the program and never freed.
    unsafe {
        let factory: IDWriteFactory5 = factory.cast()?;
        let loader = factory.CreateInMemoryFontFileLoader()?;
        factory.RegisterFontFileLoader(&loader)?;
        let fonts = factory.CreateFontSetBuilder()?;
        for file in FILES {
            let file = loader.CreateInMemoryFontFileReference(
                &factory,
                file.as_ptr().cast(),
                file.len() as u32,
                None,
            )?;
            fonts.AddFontFile(&file)?;
        }
        let fonts = fonts.CreateFontSet()?;
        let fonts = factory.CreateFontCollectionFromFontSet(&fonts)?;
        Ok((fonts.cast()?, loader))
    }
}
