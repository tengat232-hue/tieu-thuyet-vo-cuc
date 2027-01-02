//! Reference for the MD-01 pack: what a cover becomes. Never merged.
#![allow(clippy::pedantic)]

use std::io::Cursor;

use image::imageops::{self, FilterType};
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Rgb, RgbImage};

const MAX_PIXELS: u64 = 24_000_000;

/// The sizes: their names in the API and in the store.
pub const NAMES: [(&str, &str); 4] = [
    ("s", "cover-160.webp"),
    ("m", "cover-320.webp"),
    ("l", "cover-640.webp"),
    ("og", "og-1200.webp"),
];

pub struct Made {
    pub width: u32,
    pub height: u32,
    pub colour: [u8; 3],
    /// In the order of [`NAMES`].
    pub files: Vec<Vec<u8>>,
}

pub fn kind(file: &[u8]) -> Option<ImageFormat> {
    if file.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(ImageFormat::Jpeg)
    } else if file.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(ImageFormat::Png)
    } else if file.starts_with(b"RIFF") && file.get(8..12) == Some(b"WEBP") {
        Some(ImageFormat::WebP)
    } else {
        None
    }
}

/// A decoder may fill what is missing with grey, so the end mark must be there.
fn is_whole_jpeg(file: &[u8]) -> bool {
    let scan = file.windows(2).rposition(|m| m == [0xFF, 0xDA]);
    scan.is_some_and(|at| file[at..].windows(2).any(|m| m == [0xFF, 0xD9]))
}

pub fn crop(width: u32, height: u32) -> (u32, u32, u32, u32) {
    if 3 * width > 2 * height {
        let w = 2 * height / 3;
        ((width - w) / 2, 0, w, height)
    } else {
        let h = 3 * width / 2;
        (0, 3 * (height - h) / 10, width, h)
    }
}

fn on_white(picture: &DynamicImage) -> RgbImage {
    let picture = picture.to_rgba8();
    RgbImage::from_fn(picture.width(), picture.height(), |x, y| {
        let [r, g, b, a] = picture.get_pixel(x, y).0;
        let a = u32::from(a);
        Rgb([r, g, b].map(|c| ((u32::from(c) * a + 255 * (255 - a) + 127) / 255) as u8))
    })
}

fn dominant(picture: &RgbImage) -> [u8; 3] {
    let mut cells = vec![[0_u64; 4]; 4_096];
    for Rgb([r, g, b]) in picture.pixels() {
        let [r_cell, g_cell, b_cell] = [r, g, b].map(|c| usize::from(c >> 4));
        let at = r_cell * 256 + g_cell * 16 + b_cell;
        for (sum, add) in cells[at].iter_mut().zip([1, *r, *g, *b]) {
            *sum += u64::from(add);
        }
    }
    let fullest = |cells: &[[u64; 4]]| cells.iter().copied().max_by_key(|c| c[0]);
    let colours = fullest(&cells[1..4_095]).filter(|c| c[0] > 0);
    let [n, sums @ ..] = colours
        .or_else(|| fullest(&[cells[0], cells[4_095]]))
        .unwrap_or([1, 0, 0, 0]);
    sums.map(|sum| ((sum + n / 2) / n) as u8)
}

fn webp(picture: &RgbImage) -> Vec<u8> {
    webp::Encoder::from_rgb(picture, picture.width(), picture.height())
        .encode(75.0)
        .to_vec()
}

pub fn make(file: &[u8]) -> Result<Made, &'static str> {
    let format = kind(file).ok_or("unreadable")?;
    if format == ImageFormat::Jpeg && !is_whole_jpeg(file) {
        return Err("unreadable");
    }
    let mut decoder = ImageReader::with_format(Cursor::new(file), format)
        .into_decoder()
        .map_err(|_| "unreadable")?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err("too_large");
    }
    let turn = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let lies = matches!(
        turn,
        Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH
    );
    let (width, height) = if lies {
        (height, width)
    } else {
        (width, height)
    };
    if width < 600 || height < 900 {
        return Err("too_small");
    }
    let mut picture = DynamicImage::from_decoder(decoder).map_err(|_| "unreadable")?;
    picture.apply_orientation(turn);
    let picture = if picture.color().has_alpha() {
        on_white(&picture)
    } else {
        picture.into_rgb8()
    };
    let (x, y, w, h) = crop(width, height);
    let cut = imageops::crop_imm(&picture, x, y, w, h).to_image();
    drop(picture);
    let colour = dominant(&cut);
    let cut = DynamicImage::ImageRgb8(cut);
    let resized = |w, h| cut.resize_exact(w, h, FilterType::Lanczos3).into_rgb8();
    let large = if w < 640 {
        cut.to_rgb8()
    } else {
        resized(640, 960)
    };
    let mut og = RgbImage::from_pixel(1_200, 630, Rgb(colour));
    imageops::replace(&mut og, &resized(420, 630), 390, 0);
    let files = [&resized(160, 240), &resized(320, 480), &large, &og];
    Ok(Made {
        width,
        height,
        colour,
        files: files.map(webp).to_vec(),
    })
}
