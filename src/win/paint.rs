//! Draws the window with Direct2D in software mode. A window this small needs no GPU,
//! and skipping the driver saves most of the memory a GPU interface would use.

use super::wide;
use crate::config::{Color, Config};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::mem::size_of;
use std::ops::Range;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{ULW_ALPHA, UpdateLayeredWindow};
use windows::core::{PCWSTR, Result, w};
use windows_numerics::Vector2;

const PADDING: f32 = 14.0;
const GAP: f32 = 10.0;
const ROW_GAP: f32 = 4.0;
const BORDER: f32 = 2.0;
/// Used in order when the configured font is not installed.
const FALLBACK_FONTS: [&str; 2] = ["Cascadia Mono", "Consolas"];

#[derive(Clone, Debug, PartialEq)]
pub enum Picture {
    /// The key of an icon loaded with `add_icon`.
    Icon(String),
    Glyph(&'static str),
}

pub struct RowView<'a> {
    pub picture: &'a Picture,
    pub title: &'a str,
    /// Characters of the title that matched the search.
    pub positions: &'a [usize],
    pub detail: &'a str,
}

pub struct View<'a> {
    pub text: &'a str,
    pub caret: usize,
    pub selection: Range<usize>,
    pub placeholder: &'a str,
    /// Shown at the end of the empty box.
    pub hint: &'a str,
    pub rows: Vec<RowView<'a>>,
    /// Index of the highlighted row within `rows`.
    pub selected: usize,
}

pub struct Painter {
    write: IDWriteFactory,
    target: ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
    dc: HDC,
    canvas: HBITMAP,
    canvas_size: (i32, i32),
    text: IDWriteTextFormat,
    detail: IDWriteTextFormat,
    icons: HashMap<String, ID2D1Bitmap>,
    config: Config,
    scale: f32,
    /// How far the search text is scrolled, for text wider than the box.
    scroll: f32,
}

impl Painter {
    pub fn new(config: &Config) -> Result<Self> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let target = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: pixel_format(),
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            })?;
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = target.CreateSolidColorBrush(&color(Color(0)), None)?;
            let (text, detail) = formats(&write, config)?;
            Ok(Self {
                write,
                target,
                brush,
                dc: CreateCompatibleDC(None),
                canvas: HBITMAP::default(),
                canvas_size: (0, 0),
                text,
                detail,
                icons: HashMap::new(),
                config: config.clone(),
                scale: 1.0,
                scroll: 0.0,
            })
        }
    }

    pub fn set_scale(&mut self, scale: f32) {
        if self.scale != scale {
            self.scale = scale;
            self.icons.clear();
        }
    }

    fn bar_height(&self) -> f32 {
        (self.config.font_size * 1.3 + 20.0).round()
    }

    fn row_height(&self) -> f32 {
        (self.config.font_size * 1.3 + 16.0).round()
    }

    /// Size to load icons at, in pixels: twice what is drawn, which scales down cleanly.
    pub fn icon_size(&self) -> i32 {
        (self.config.font_size * 1.4 * self.scale).round() as i32 * 2
    }

    /// Window size in pixels for a number of rows.
    pub fn size(&self, rows: usize) -> (i32, i32) {
        let mut height = PADDING * 2.0 + self.bar_height();
        if rows > 0 {
            height += GAP + rows as f32 * (self.row_height() + ROW_GAP) - ROW_GAP;
        }
        (
            (self.config.width * self.scale).round() as i32,
            (height * self.scale).round() as i32,
        )
    }

    /// The row at a point given in pixels from the window corner.
    pub fn row_at(&self, y: i32, rows: usize) -> Option<usize> {
        let y = y as f32 / self.scale - PADDING - self.bar_height() - GAP;
        let row = (y / (self.row_height() + ROW_GAP)).floor();
        (row >= 0.0 && (row as usize) < rows).then_some(row as usize)
    }

    pub fn has_icon(&self, key: &str) -> bool {
        self.icons.contains_key(key)
    }

    /// Adds an icon from premultiplied BGRA pixels.
    pub fn add_icon(&mut self, key: String, width: u32, height: u32, pixels: &[u8]) {
        if self.icons.len() >= 256 {
            self.icons.clear();
        }
        let properties = D2D1_BITMAP_PROPERTIES {
            pixelFormat: pixel_format(),
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let size = D2D_SIZE_U { width, height };
        let bitmap = unsafe {
            self.target
                .CreateBitmap(size, Some(pixels.as_ptr().cast()), width * 4, &properties)
        };
        if let Ok(bitmap) = bitmap {
            self.icons.insert(key, bitmap);
        }
    }

    pub fn draw(&mut self, hwnd: HWND, position: POINT, view: &View) -> Result<()> {
        let (width, height) = self.size(view.rows.len());
        unsafe {
            self.resize_canvas(width, height)?;
            self.target.BindDC(
                self.dc,
                &RECT {
                    left: 0,
                    top: 0,
                    right: width,
                    bottom: height,
                },
            )?;
            self.target.SetDpi(96.0 * self.scale, 96.0 * self.scale);
            self.target.BeginDraw();
            self.target.Clear(Some(&D2D1_COLOR_F::default()));
            let drawn = self.paint(view);
            self.target.EndDraw(None, None)?;
            drawn?;
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
                ..Default::default()
            };
            UpdateLayeredWindow(
                hwnd,
                None,
                Some(&position),
                Some(&SIZE { cx: width, cy: height }),
                Some(self.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        }
    }

    unsafe fn resize_canvas(&mut self, width: i32, height: i32) -> Result<()> {
        if self.canvas_size == (width, height) {
            return Ok(());
        }
        let info = bitmap_info(width, height);
        unsafe {
            let mut bits: *mut c_void = std::ptr::null_mut();
            let canvas = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            SelectObject(self.dc, canvas.into());
            if !self.canvas.is_invalid() {
                let _ = DeleteObject(self.canvas.into());
            }
            self.canvas = canvas;
        }
        self.canvas_size = (width, height);
        Ok(())
    }

    unsafe fn paint(&mut self, view: &View) -> Result<()> {
        let colors = self.config.colors.clone();
        let (width, height) = self.size(view.rows.len());
        let (width, height) = (width as f32 / self.scale, height as f32 / self.scale);
        let inset = BORDER / 2.0;
        let frame = rounded(inset, inset, width - inset, height - inset, 10.0);
        self.fill(&frame, colors.background);
        self.ink(colors.raised);
        unsafe { self.target.DrawRoundedRectangle(&frame, &self.brush, BORDER, None) };

        let bar = D2D_RECT_F {
            left: PADDING,
            top: PADDING,
            right: width - PADDING,
            bottom: PADDING + self.bar_height(),
        };
        self.fill(
            &D2D1_ROUNDED_RECT {
                rect: bar,
                radiusX: 8.0,
                radiusY: 8.0,
            },
            colors.raised,
        );
        unsafe { self.paint_input(view, bar)? };

        let mut top = bar.bottom + GAP;
        for (i, row) in view.rows.iter().enumerate() {
            let area = D2D_RECT_F {
                left: PADDING,
                top,
                right: width - PADDING,
                bottom: top + self.row_height(),
            };
            let selected = i == view.selected;
            if selected {
                self.fill(
                    &D2D1_ROUNDED_RECT {
                        rect: area,
                        radiusX: 8.0,
                        radiusY: 8.0,
                    },
                    colors.selection,
                );
            }
            unsafe { self.paint_row(row, area, selected)? };
            top = area.bottom + ROW_GAP;
        }
        Ok(())
    }

    unsafe fn paint_input(&mut self, view: &View, bar: D2D_RECT_F) -> Result<()> {
        let colors = self.config.colors.clone();
        let (left, right) = (bar.left + 14.0, bar.right - 14.0);
        let height = bar.bottom - bar.top;
        unsafe {
            let layout = self.layout(view.text, &self.text, f32::MAX, height)?;
            let caret = caret_x(&layout, utf16(view.text, view.caret))?;
            let room = right - left - 2.0;
            self.scroll = self.scroll.min(caret).max(caret - room).max(0.0);
            let origin = Vector2 {
                x: left - self.scroll,
                y: bar.top,
            };
            let clip = D2D_RECT_F { left, right, ..bar };
            self.target.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED);

            let line = self.config.font_size * 1.3;
            let (top, bottom) = (bar.top + (height - line) / 2.0, bar.top + (height + line) / 2.0);
            if view.text.is_empty() {
                let hint = self.layout(view.placeholder, &self.text, room, height)?;
                self.trim(&hint, &self.text)?;
                self.ink(colors.muted);
                self.target
                    .DrawTextLayout(origin, &hint, &self.brush, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
                let hint = self.layout(view.hint, &self.detail, room, height)?;
                hint.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
                self.target
                    .DrawTextLayout(origin, &hint, &self.brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
            } else {
                if !view.selection.is_empty() {
                    let from = caret_x(&layout, utf16(view.text, view.selection.start))?;
                    let to = caret_x(&layout, utf16(view.text, view.selection.end))?;
                    self.ink(colors.selection);
                    let area = D2D_RECT_F {
                        left: origin.x + from,
                        top,
                        right: origin.x + to,
                        bottom,
                    };
                    self.target.FillRectangle(&area, &self.brush);
                }
                self.ink(colors.text);
                self.target
                    .DrawTextLayout(origin, &layout, &self.brush, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
            }
            self.ink(colors.accent);
            let x = origin.x + caret;
            self.target.FillRectangle(
                &D2D_RECT_F {
                    left: x,
                    top,
                    right: x + 2.0,
                    bottom,
                },
                &self.brush,
            );
            self.target.PopAxisAlignedClip();
        }
        Ok(())
    }

    unsafe fn paint_row(&self, row: &RowView, area: D2D_RECT_F, selected: bool) -> Result<()> {
        let colors = &self.config.colors;
        let icon = self.config.font_size * 1.4;
        let height = area.bottom - area.top;
        let left = area.left + 12.0;
        let top = area.top + (height - icon) / 2.0;
        unsafe {
            match row.picture {
                Picture::Icon(key) => {
                    if let Some(bitmap) = self.icons.get(key) {
                        let place = D2D_RECT_F {
                            left,
                            top,
                            right: left + icon,
                            bottom: top + icon,
                        };
                        self.target
                            .DrawBitmap(bitmap, Some(&place), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
                    }
                }
                Picture::Glyph(glyph) => {
                    let layout = self.layout(glyph, &self.text, icon, height)?;
                    layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                    self.ink(colors.accent);
                    self.target.DrawTextLayout(
                        Vector2 { x: left, y: area.top },
                        &layout,
                        &self.brush,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                }
            }

            let left = left + icon + 12.0;
            let right = area.right - 12.0;
            let title = self.layout(row.title, &self.text, right - left, height)?;
            let share = if row.detail.is_empty() { 1.0 } else { 0.65 };
            let mut metrics = DWRITE_TEXT_METRICS::default();
            title.GetMetrics(&mut metrics)?;
            let title_width = (metrics.widthIncludingTrailingWhitespace + 1.0).min((right - left) * share);
            title.SetMaxWidth(title_width)?;
            self.trim(&title, &self.text)?;
            let highlight = self.target.CreateSolidColorBrush(&color(colors.accent), None)?;
            for range in runs(row.title, row.positions) {
                title.SetDrawingEffect(&highlight, range)?;
                title.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, range)?;
            }
            self.ink(if selected { colors.bright } else { colors.text });
            let origin = Vector2 { x: left, y: area.top };
            self.target
                .DrawTextLayout(origin, &title, &self.brush, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);

            let room = right - left - title_width - 16.0;
            if !row.detail.is_empty() && room > 40.0 {
                let detail = self.layout(row.detail, &self.detail, room, height)?;
                detail.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
                self.trim(&detail, &self.detail)?;
                self.ink(colors.muted);
                let origin = Vector2 {
                    x: right - room,
                    y: area.top,
                };
                self.target
                    .DrawTextLayout(origin, &detail, &self.brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
            }
        }
        Ok(())
    }

    unsafe fn layout(
        &self,
        text: &str,
        format: &IDWriteTextFormat,
        width: f32,
        height: f32,
    ) -> Result<IDWriteTextLayout> {
        let units: Vec<u16> = text.encode_utf16().collect();
        unsafe { self.write.CreateTextLayout(&units, format, width.max(1.0), height) }
    }

    /// Ends text that does not fit with an ellipsis. Paths keep their last folder.
    unsafe fn trim(&self, layout: &IDWriteTextLayout, format: &IDWriteTextFormat) -> Result<()> {
        unsafe {
            let sign = self.write.CreateEllipsisTrimmingSign(format)?;
            let rule = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: u32::from(b'\\'),
                delimiterCount: 1,
            };
            layout.SetTrimming(&rule, &sign)
        }
    }

    fn ink(&self, value: Color) {
        unsafe { self.brush.SetColor(&color(value)) };
    }

    fn fill(&self, area: &D2D1_ROUNDED_RECT, value: Color) {
        self.ink(value);
        unsafe { self.target.FillRoundedRectangle(area, &self.brush) };
    }
}

impl Drop for Painter {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.dc);
            if !self.canvas.is_invalid() {
                let _ = DeleteObject(self.canvas.into());
            }
        }
    }
}

unsafe fn caret_x(layout: &IDWriteTextLayout, position: u32) -> Result<f32> {
    let (mut x, mut y) = (0.0, 0.0);
    unsafe { layout.HitTestTextPosition(position, false, &mut x, &mut y, &mut DWRITE_HIT_TEST_METRICS::default())? };
    Ok(x)
}

fn formats(write: &IDWriteFactory, config: &Config) -> Result<(IDWriteTextFormat, IDWriteTextFormat)> {
    let mut fonts = None;
    unsafe { write.GetSystemFontCollection(&mut fonts, false)? };
    let installed = |name: &&str| {
        let (mut index, mut exists) = (0, false.into());
        let name = wide(name);
        fonts.as_ref().is_some_and(|f| unsafe {
            f.FindFamilyName(PCWSTR(name.as_ptr()), &mut index, &mut exists).is_ok() && exists.as_bool()
        })
    };
    let font = [config.font.as_str()]
        .into_iter()
        .chain(FALLBACK_FONTS)
        .find(installed)
        .unwrap_or("Segoe UI");
    let name = wide(font);
    let format = |size| unsafe {
        let format = write.CreateTextFormat(
            PCWSTR(name.as_ptr()),
            None::<&IDWriteFontCollection>,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!("en-us"),
        )?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        Ok::<_, windows::core::Error>(format)
    };
    Ok((format(config.font_size)?, format((config.font_size * 0.78).round())?))
}

/// Turns matched characters into ranges of UTF-16 units.
fn runs(text: &str, positions: &[usize]) -> Vec<DWRITE_TEXT_RANGE> {
    let wanted: HashSet<usize> = positions.iter().copied().collect();
    let mut runs: Vec<DWRITE_TEXT_RANGE> = Vec::new();
    let mut at = 0;
    for (i, c) in text.chars().enumerate() {
        let length = c.len_utf16() as u32;
        if wanted.contains(&i) {
            match runs.last_mut() {
                Some(run) if run.startPosition + run.length == at => run.length += length,
                _ => runs.push(DWRITE_TEXT_RANGE {
                    startPosition: at,
                    length,
                }),
            }
        }
        at += length;
    }
    runs
}

/// The UTF-16 position of a character.
fn utf16(text: &str, chars: usize) -> u32 {
    text.chars().take(chars).map(|c| c.len_utf16() as u32).sum()
}

fn rounded(left: f32, top: f32, right: f32, bottom: f32, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left,
            top,
            right,
            bottom,
        },
        radiusX: radius,
        radiusY: radius,
    }
}

fn color(Color(rgb): Color) -> D2D1_COLOR_F {
    let part = |shift: u32| (rgb >> shift & 0xff) as f32 / 255.0;
    D2D1_COLOR_F {
        r: part(16),
        g: part(8),
        b: part(0),
        a: 1.0,
    }
}

fn pixel_format() -> D2D1_PIXEL_FORMAT {
    D2D1_PIXEL_FORMAT {
        format: DXGI_FORMAT_B8G8R8A8_UNORM,
        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
    }
}

/// Describes a 32-bit image whose first row is the top one.
pub fn bitmap_info(width: i32, height: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    }
}
