//! The image and video files a thread shows, by extension, and how big they may be. The
//! webview gets the extensions as `MEDIA_EXTENSIONS`.

use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use specta::Type;

/// Images read whole into memory: sent to the model inline, or shown as a data URL. Larger ones
/// go by path (to the model) or through the asset protocol (to the webview).
pub const INLINE_IMAGE_LIMIT: u64 = 5 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum MediaKind {
    Image,
    Video,
}

impl MediaKind {
    /// The largest file of this kind a reply may show (images inline, recordings in a player),
    /// so a stray reference can't copy the agent's whole disk into the app folder.
    pub fn shown_limit(self) -> u64 {
        match self {
            Self::Image => 20 * 1024 * 1024,
            Self::Video => 200 * 1024 * 1024,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct MediaFormat {
    pub kind: MediaKind,
    /// The extension a copy is saved under: `jpeg` files become `jpg`.
    pub canonical: &'static str,
    pub mime: &'static str,
    /// Whether a file's first bytes are this format's, so a renamed text file is refused.
    pub magic: fn(&[u8]) -> bool,
}

impl PartialEq for MediaFormat {
    fn eq(&self, other: &Self) -> bool {
        (self.kind, self.canonical, self.mime) == (other.kind, other.canonical, other.mime)
    }
}

const FORMATS: &[(&str, MediaFormat)] = &[
    (
        "png",
        image("png", "image/png", |head| {
            head.starts_with(&[0x89, 0x50, 0x4E, 0x47])
        }),
    ),
    ("jpg", image("jpg", "image/jpeg", is_jpeg)),
    ("jpeg", image("jpg", "image/jpeg", is_jpeg)),
    (
        "gif",
        image("gif", "image/gif", |head| head.starts_with(b"GIF8")),
    ),
    (
        "webp",
        image("webp", "image/webp", |head| {
            head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP"
        }),
    ),
    ("mp4", video("mp4", "video/mp4", is_iso_media)),
    (
        "webm",
        video("webm", "video/webm", |head| {
            head.starts_with(&[0x1A, 0x45, 0xDF, 0xA3])
        }),
    ),
    ("mov", video("mov", "video/quicktime", is_iso_media)),
    ("m4v", video("m4v", "video/x-m4v", is_iso_media)),
];

fn is_jpeg(head: &[u8]) -> bool {
    head.starts_with(&[0xFF, 0xD8, 0xFF])
}

/// MP4, QuickTime and M4V files open with an `ftyp` box.
fn is_iso_media(head: &[u8]) -> bool {
    head.len() >= 8 && &head[4..8] == b"ftyp"
}

const fn image(
    canonical: &'static str,
    mime: &'static str,
    magic: fn(&[u8]) -> bool,
) -> MediaFormat {
    MediaFormat {
        kind: MediaKind::Image,
        canonical,
        mime,
        magic,
    }
}

const fn video(
    canonical: &'static str,
    mime: &'static str,
    magic: fn(&[u8]) -> bool,
) -> MediaFormat {
    MediaFormat {
        kind: MediaKind::Video,
        canonical,
        mime,
        magic,
    }
}

/// The format of the file at `path`, when its extension names one and its first bytes are that
/// format's. Whether a file is shown or sent as an image or a recording goes by this alone: the
/// model API rejects an image whose bytes aren't its media type, and fails the whole turn.
pub fn sniff(path: &Path) -> Option<MediaFormat> {
    let format = format_of(path.file_name()?.to_str()?)?;
    (format.magic)(&read_head(path, 12)).then_some(format)
}

/// `sniff`'s format when it's an image.
pub fn sniff_image(path: &Path) -> Option<MediaFormat> {
    sniff(path).filter(|format| format.kind == MediaKind::Image)
}

fn read_head(path: &Path, count: usize) -> Vec<u8> {
    use std::io::Read;
    let Ok(mut file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let mut buffer = vec![0u8; count];
    let read = file.read(&mut buffer).unwrap_or(0);
    buffer.truncate(read);
    buffer
}

/// An image's width and height in pixels, read from its header, so the webview can reserve its
/// box before the image loads instead of growing it and moving everything below.
pub fn image_size(path: &Path) -> Option<(u32, u32)> {
    let format = sniff_image(path)?;
    // A JPEG's size marker can sit after large metadata, so it's read further in.
    let head = read_head(
        path,
        if format.canonical == "jpg" {
            256 * 1024
        } else {
            64
        },
    );
    let size = match format.canonical {
        "png" => png_size(&head),
        "gif" => gif_size(&head),
        "webp" => webp_size(&head),
        "jpg" => jpeg_size(&head),
        _ => None,
    }?;
    (size.0 > 0 && size.1 > 0).then_some(size)
}

fn be16(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?) as u32)
}

fn le16(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?) as u32)
}

fn le24(bytes: &[u8], at: usize) -> Option<u32> {
    let b = bytes.get(at..at + 3)?;
    Some(b[0] as u32 | (b[1] as u32) << 8 | (b[2] as u32) << 16)
}

fn png_size(head: &[u8]) -> Option<(u32, u32)> {
    // The IHDR chunk comes first: width and height at 16 and 20.
    if head.get(12..16)? != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes(head.get(16..20)?.try_into().ok()?);
    let height = u32::from_be_bytes(head.get(20..24)?.try_into().ok()?);
    Some((width, height))
}

fn gif_size(head: &[u8]) -> Option<(u32, u32)> {
    Some((le16(head, 6)?, le16(head, 8)?))
}

fn webp_size(head: &[u8]) -> Option<(u32, u32)> {
    match head.get(12..16)? {
        b"VP8 " => Some((le16(head, 26)? & 0x3FFF, le16(head, 28)? & 0x3FFF)),
        b"VP8L" => {
            let bits = u32::from_le_bytes(head.get(21..25)?.try_into().ok()?);
            Some(((bits & 0x3FFF) + 1, ((bits >> 14) & 0x3FFF) + 1))
        }
        b"VP8X" => Some((le24(head, 24)? + 1, le24(head, 27)? + 1)),
        _ => None,
    }
}

fn jpeg_size(head: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2;
    loop {
        while *head.get(at)? != 0xFF {
            at += 1;
        }
        while *head.get(at)? == 0xFF {
            at += 1;
        }
        let marker = *head.get(at)?;
        at += 1;
        // Markers without a length: the start of image, restarts, and padding.
        if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            continue;
        }
        let length = be16(head, at)? as usize;
        // Start-of-frame markers carry the size; C4, C8 and CC are tables, not frames.
        if (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            return Some((be16(head, at + 5)?, be16(head, at + 3)?));
        }
        if length < 2 {
            return None;
        }
        at += length;
    }
}

pub fn image_data_url(path: &Path) -> Option<String> {
    let format = sniff_image(path)?;
    if std::fs::metadata(path).ok()?.len() > INLINE_IMAGE_LIMIT {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    Some(format!(
        "data:{};base64,{}",
        format.mime,
        STANDARD.encode(bytes)
    ))
}

/// The image at `path`, decoded as the format its bytes say it is. `None` for anything else.
pub fn decode_image(path: &Path) -> Option<image::DynamicImage> {
    let format = image::ImageFormat::from_mime_type(sniff_image(path)?.mime)?;
    let bytes = std::fs::read(path).ok()?;
    image::load_from_memory_with_format(&bytes, format).ok()
}

/// Puts a file at `dest` whole or not at all: `write` fills a file beside it under a temporary
/// name, which then takes `dest`'s in one rename. The phone is told stored media never changes
/// and keeps what it downloads for a year, so it must never read a file half written, or one
/// being rewritten in place over a partial copy a crash left.
pub fn put_whole(
    dest: &Path,
    write: impl FnOnce(&Path) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let name = dest
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let temp = dest.with_file_name(format!(".{name}.{}.part", uuid::Uuid::new_v4()));
    let written = write(&temp).and_then(|()| std::fs::rename(&temp, dest));
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written
}

/// The middle square of `picture`, at most `size` on a side, as PNG bytes.
pub fn square_png(picture: &image::DynamicImage, size: u32) -> crate::error::Result<Vec<u8>> {
    let (width, height) = (picture.width(), picture.height());
    let side = width.min(height);
    let mut square = picture.crop_imm((width - side) / 2, (height - side) / 2, side, side);
    if side > size {
        square = square.resize_exact(size, size, image::imageops::FilterType::Lanczos3);
    }
    let mut png = Vec::new();
    square
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|error| crate::error::Error::Workspace(error.to_string()))?;
    Ok(png)
}

pub fn format_of(name: &str) -> Option<MediaFormat> {
    let extension = std::path::Path::new(name)
        .extension()?
        .to_str()?
        .to_ascii_lowercase();
    FORMATS
        .iter()
        .find(|(known, _)| *known == extension)
        .map(|(_, format)| *format)
}

/// Each extension a thread shows, and as what.
pub fn extension_kinds() -> std::collections::BTreeMap<&'static str, MediaKind> {
    FORMATS
        .iter()
        .map(|(extension, format)| (*extension, format.kind))
        .collect()
}

fn extensions(kind: MediaKind) -> Vec<&'static str> {
    FORMATS
        .iter()
        .filter(|(_, format)| format.kind == kind)
        .map(|(extension, _)| *extension)
        .collect()
}

/// Told to the agent when its session starts, so it knows the thread renders the media it
/// references in Markdown (the same fix t3code made for the same problem). Absolute paths work
/// from anywhere: the core copies the file before serving it.
pub fn instruction() -> String {
    format!(
        "Cormux renders this conversation. It shows local images and videos you embed as Markdown: ![short description](/absolute/path/shot.png), or [short description](/absolute/path/demo.mp4) for a video ({}; {}). When the user asked for a change with a visible result (UI, layout, styling, rendered output), your closing reply must embed a screenshot or recording of the finished result, unasked. Otherwise embed one only when it helps, not every file you touch. It also renders fenced mermaid blocks, fenced chart blocks (JSON like {{\"type\":\"bar\",\"title\":\"Size (kB)\",\"labels\":[\"a\",\"b\"],\"series\":[{{\"name\":\"Before\",\"values\":[1,2]}}]}}; type bar or line) and fenced html-preview blocks, which run self-contained HTML, CSS and JavaScript live in a sandboxed frame (outside resources over https only): use one to show a small component or layout, with a new block per revision.",
        extensions(MediaKind::Image).join(", "),
        extensions(MediaKind::Video).join(", "),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_write_that_fails_partway_leaves_what_was_there() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("shot.png");
        let failed = super::put_whole(&dest, |temp| {
            std::fs::write(temp, b"half")?;
            Err(std::io::Error::other("disk full"))
        });
        assert!(failed.is_err());
        assert!(!dest.exists(), "no half-written file under the name");

        std::fs::write(&dest, b"whole").unwrap();
        let failed = super::put_whole(&dest, |temp| {
            std::fs::write(temp, b"ha")?;
            Err(std::io::Error::other("disk full"))
        });
        assert!(failed.is_err());
        assert_eq!(std::fs::read(&dest).unwrap(), b"whole");
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            1,
            "no temp left"
        );

        super::put_whole(&dest, |temp| std::fs::write(temp, b"new")).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"new");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    use super::*;

    fn size_of(name: &str, bytes: &[u8]) -> Option<(u32, u32)> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        image_size(&path)
    }

    #[test]
    fn reads_image_sizes_from_their_headers() {
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&2880u32.to_be_bytes());
        png.extend_from_slice(&1800u32.to_be_bytes());
        assert_eq!(size_of("shot.png", &png), Some((2880, 1800)));

        let mut gif = b"GIF89a".to_vec();
        gif.extend_from_slice(&[0x40, 0x01, 0xF0, 0x00]);
        assert_eq!(size_of("a.gif", &gif), Some((320, 240)));

        // A JFIF header, then the frame: 8-bit, 600 high, 800 wide.
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];
        jpeg.extend_from_slice(&[0; 14]);
        jpeg.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x11, 0x08, 0x02, 0x58, 0x03, 0x20]);
        assert_eq!(size_of("photo.jpeg", &jpeg), Some((800, 600)));

        let mut webp = b"RIFF\0\0\0\0WEBPVP8X".to_vec();
        webp.extend_from_slice(&[0; 8]);
        // 1024 wide and 768 high, each stored less one.
        webp.extend_from_slice(&[0xFF, 0x03, 0x00, 0xFF, 0x02, 0x00]);
        assert_eq!(size_of("a.webp", &webp), Some((1024, 768)));

        assert_eq!(size_of("cut.png", &png[..14]), None);
        assert_eq!(size_of("clip.mp4", b"\0\0\0\x18ftypisom"), None);
    }

    #[test]
    fn formats_go_by_extension_in_any_case() {
        assert_eq!(
            format_of("Shot.PNG").map(|format| format.mime),
            Some("image/png")
        );
        assert_eq!(
            format_of("a.jpeg").map(|format| format.canonical),
            Some("jpg")
        );
        assert_eq!(
            format_of("/tmp/clip.m4v").map(|format| format.kind),
            Some(MediaKind::Video)
        );
        assert_eq!(format_of("notes.pdf"), None);
        assert_eq!(format_of("README"), None);
    }

    #[test]
    fn a_file_is_its_format_only_when_its_bytes_agree() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, bytes: &[u8]| {
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };
        let jpeg = [0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10];
        assert_eq!(
            sniff(&write("Shot.JPEG", &jpeg)).map(|format| format.mime),
            Some("image/jpeg")
        );
        assert_eq!(sniff(&write("x.png", &jpeg)), None);
        assert_eq!(sniff(&write("notes.png", b"hello")), None);
        assert_eq!(sniff(&write("notes.txt", b"hello")), None);
        assert_eq!(sniff(&dir.path().join("gone.png")), None);
        let clip = write("clip.mp4", b"\0\0\0\x18ftypmp42");
        assert_eq!(
            sniff(&clip).map(|format| format.kind),
            Some(MediaKind::Video)
        );
        assert_eq!(sniff_image(&clip), None);
    }
}
