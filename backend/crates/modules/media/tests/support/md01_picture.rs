//! Shared by the acceptance tests of MD-01: pictures made in the test itself, good ones and
//! broken ones, and a look inside a WebP file.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/MD-01/`.
#![allow(dead_code)]

use std::io::Cursor;

use image::codecs::jpeg::JpegEncoder;
use image::{ImageFormat, Rgb, RgbImage};

pub const RED: [u8; 3] = [200, 30, 40];
pub const GREEN: [u8; 3] = [20, 150, 60];
pub const BLUE: [u8; 3] = [20, 40, 200];
pub const YELLOW: [u8; 3] = [230, 200, 20];
pub const WHITE: [u8; 3] = [255, 255, 255];
pub const BLACK: [u8; 3] = [0, 0, 0];

/// What no variant may hold. Each of them stands in the files of [`tiff`] or [`secrets`].
pub const DESCRIPTION: &str = "MD01-DESCRIPTION-CHI";
pub const PLACE: &str = "MD01-PLACE-HA-NOI";
pub const COMMENT: &str = "MD01-COMMENT-0194";
pub const PROFILE: &str = "MD01-PROFILE-TEXT";

pub fn painted(width: u32, height: u32, paint: impl Fn(u32, u32) -> [u8; 3]) -> RgbImage {
    RgbImage::from_fn(width, height, |x, y| Rgb(paint(x, y)))
}

pub fn flat(width: u32, height: u32, colour: [u8; 3]) -> RgbImage {
    RgbImage::from_pixel(width, height, Rgb(colour))
}

fn encoded(picture: &RgbImage, format: ImageFormat) -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    picture.write_to(&mut bytes, format).expect("encode");
    bytes.into_inner()
}

pub fn png(picture: &RgbImage) -> Vec<u8> {
    encoded(picture, ImageFormat::Png)
}

/// WebP without loss.
pub fn webp(picture: &RgbImage) -> Vec<u8> {
    encoded(picture, ImageFormat::WebP)
}

pub fn jpeg(picture: &RgbImage) -> Vec<u8> {
    let mut bytes = Vec::new();
    JpegEncoder::new_with_quality(&mut bytes, 95)
        .encode_image(picture)
        .expect("encode");
    bytes
}

/// A small file that differs for each `seed`, and is a good cover.
pub fn cover(seed: u8) -> Vec<u8> {
    png(&painted(600, 900, |x, y| {
        if y < 300 {
            [seed, 90, 200]
        } else {
            [180, seed, u8::try_from(x / 10).unwrap()]
        }
    }))
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 * (crc & 1));
        }
    }
    !crc
}

pub fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut named = kind.to_vec();
    named.extend_from_slice(data);
    let mut chunk = u32::try_from(data.len()).unwrap().to_be_bytes().to_vec();
    chunk.extend_from_slice(&named);
    chunk.extend_from_slice(&crc32(&named).to_be_bytes());
    chunk
}

/// A PNG that claims to be this large and holds next to nothing.
pub fn png_claims(width: u32, height: u32) -> Vec<u8> {
    let mut header = [width.to_be_bytes(), height.to_be_bytes()].concat();
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
    file.extend(png_chunk(b"IHDR", &header));
    file.extend(png_chunk(b"IDAT", &[0x78, 0x9c, 0x63, 0, 0]));
    file.extend(png_chunk(b"IEND", &[]));
    file
}

/// Puts a text and EXIF data into a PNG, behind its header.
pub fn png_with_secrets(png: &[u8]) -> Vec<u8> {
    let (start, rest) = png.split_at(33);
    let mut file = start.to_vec();
    file.extend(png_chunk(b"tEXt", format!("Comment\0{COMMENT}").as_bytes()));
    file.extend(png_chunk(b"eXIf", &tiff(1)));
    file.extend_from_slice(rest);
    file
}

/// EXIF data: a description, the orientation, and a GPS part with a place.
pub fn tiff(orientation: u16) -> Vec<u8> {
    let entry = |tag: u16, kind: u16, count: usize, value: [u8; 4]| {
        let count = u32::try_from(count).unwrap().to_le_bytes();
        [&tag.to_le_bytes()[..], &kind.to_le_bytes(), &count, &value].concat()
    };
    let at = |offset: usize| u32::try_from(offset).unwrap().to_le_bytes();
    let text = |text: &str| {
        let mut text = text.as_bytes().to_vec();
        text.resize(text.len() + 2 - text.len() % 2, 0);
        text
    };
    let (description, place) = (text(DESCRIPTION), text(PLACE));
    let gps = 50 + description.len();
    let [low, high] = orientation.to_le_bytes();
    let mut data = b"II*\0\x08\0\0\0\x03\0".to_vec();
    data.extend(entry(0x010E, 2, description.len(), at(50)));
    data.extend(entry(0x0112, 3, 1, [low, high, 0, 0]));
    data.extend(entry(0x8825, 4, 1, at(gps)));
    data.extend([0; 4]);
    data.extend_from_slice(&description);
    data.extend([2, 0]);
    data.extend(entry(0x0001, 2, 2, *b"N\0\0\0"));
    data.extend(entry(0x0012, 2, place.len(), at(gps + 30)));
    data.extend([0; 4]);
    data.extend_from_slice(&place);
    data
}

fn segment(marker: u8, data: &[u8]) -> Vec<u8> {
    let length = u16::try_from(data.len() + 2).unwrap().to_be_bytes();
    [&[0xFF, marker][..], &length, data].concat()
}

/// Puts segments behind the first one (JFIF) of a JPEG.
fn jpeg_with(jpeg: &[u8], segments: &[Vec<u8>]) -> Vec<u8> {
    assert_eq!(jpeg[..4], [0xFF, 0xD8, 0xFF, 0xE0], "JFIF comes first");
    let end = 4 + usize::from(u16::from_be_bytes([jpeg[4], jpeg[5]]));
    [&jpeg[..end], &segments.concat(), &jpeg[end..]].concat()
}

pub fn jpeg_turned(jpeg: &[u8], orientation: u16) -> Vec<u8> {
    let exif = [&b"Exif\0\0"[..], &tiff(orientation)].concat();
    jpeg_with(jpeg, &[segment(0xE1, &exif)])
}

/// EXIF data with a small picture behind it, as cameras write it.
pub fn jpeg_with_thumbnail(jpeg: &[u8], small: &[u8]) -> Vec<u8> {
    let exif = [&b"Exif\0\0"[..], &tiff(1), small].concat();
    jpeg_with(jpeg, &[segment(0xE1, &exif)])
}

/// Everything a phone and an editor leave behind: EXIF with GPS, XMP, a profile, a comment.
pub fn jpeg_with_secrets(jpeg: &[u8], orientation: u16) -> Vec<u8> {
    let exif = [&b"Exif\0\0"[..], &tiff(orientation)].concat();
    let xmp = format!("http://ns.adobe.com/xap/1.0/\0<x:xmpmeta>{COMMENT}</x:xmpmeta>");
    let profile = [&b"ICC_PROFILE\0\x01\x01"[..], PROFILE.as_bytes()].concat();
    jpeg_with(
        jpeg,
        &[
            segment(0xE1, &exif),
            segment(0xE1, xmp.as_bytes()),
            segment(0xE2, &profile),
            segment(0xFE, COMMENT.as_bytes()),
        ],
    )
}

fn riff_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let length = u32::try_from(data.len()).unwrap().to_le_bytes();
    let mut chunk = [&kind[..], &length, data].concat();
    chunk.resize(chunk.len() + data.len() % 2, 0);
    chunk
}

/// Puts EXIF data into a WebP file: the extended form of the format.
pub fn webp_with_secrets(webp: &[u8], width: u32, height: u32, orientation: u16) -> Vec<u8> {
    let mut header = vec![0x08, 0, 0, 0];
    header.extend_from_slice(&(width - 1).to_le_bytes()[..3]);
    header.extend_from_slice(&(height - 1).to_le_bytes()[..3]);
    let body = [
        &b"WEBP"[..],
        &riff_chunk(b"VP8X", &header),
        &webp[12..],
        &riff_chunk(b"EXIF", &tiff(orientation)),
    ]
    .concat();
    riff_chunk(b"RIFF", &body)
}

/// The names of the parts of a WebP file, which must end where it says.
pub fn webp_parts(file: &[u8]) -> Vec<String> {
    assert_eq!((&file[..4], &file[8..12]), (&b"RIFF"[..], &b"WEBP"[..]));
    let length = |at: usize| {
        usize::try_from(u32::from_le_bytes(file[at..at + 4].try_into().unwrap())).unwrap()
    };
    assert_eq!(length(4) + 8, file.len(), "nothing behind the picture");
    let mut parts = Vec::new();
    let mut at = 12;
    while at < file.len() {
        parts.push(String::from_utf8_lossy(&file[at..at + 4]).into_owned());
        at += 8 + length(at + 4).next_multiple_of(2);
    }
    parts
}

pub fn holds(file: &[u8], text: &[u8]) -> bool {
    file.windows(text.len()).any(|part| part == text)
}

pub fn decoded(file: &[u8]) -> RgbImage {
    image::load_from_memory_with_format(file, ImageFormat::WebP)
        .expect("a WebP picture")
        .to_rgb8()
}

pub fn is_near(seen: [u8; 3], wanted: [u8; 3], by: u8) -> bool {
    seen.iter().zip(wanted).all(|(s, w)| s.abs_diff(w) <= by)
}

pub fn assert_pixel(picture: &RgbImage, x: u32, y: u32, wanted: [u8; 3], name: &str) {
    let seen = picture.get_pixel(x, y).0;
    assert!(
        is_near(seen, wanted, 24),
        "{name}: {seen:?} at {x}, {y}, not {wanted:?}"
    );
}

/// The colour as the API writes it.
pub fn css(colour: [u8; 3]) -> String {
    let [r, g, b] = colour;
    format!("#{r:02x}{g:02x}{b:02x}")
}
