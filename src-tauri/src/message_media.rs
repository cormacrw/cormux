//! The images and recordings a user sends with a message, as the thread shows them. Each is
//! copied into the media folder, so it outlives the file it came from and the webview and the
//! runner may load it, with a small square thumbnail beside it. A recording's thumbnail is its
//! poster frame, which QuickLook draws.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::media::{self, MediaKind};

/// Pixels on a side: twice the 80pt tile the thread draws it in.
pub const THUMBNAIL_SIZE: u32 = 160;

/// How long QuickLook may take over a poster frame before the recording goes without one.
const POSTER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MessageMedia {
    pub kind: MediaKind,
    pub name: String,
    /// The copy in the media folder, which opens when the thumbnail is clicked.
    pub path: String,
    /// A square PNG in the media folder; `None` when no frame could be drawn (a WebM recording,
    /// or an image that wouldn't decode), and the thread shows a plain tile instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub thumbnail: Option<String>,
}

/// Copies the attachment at `source` into `media_dir` with its thumbnail. `None` when it isn't
/// an image or recording the thread may show (the wrong bytes for its name, or too big), which
/// the message then only names.
pub fn store(media_dir: &Path, source: &Path, name: &str) -> Option<MessageMedia> {
    let copied = match crate::thread_media::copy_in(media_dir, source) {
        Ok(copied) => copied?,
        Err(error) => {
            log::warn!("couldn't keep {name} for the thread: {error}");
            return None;
        }
    };
    let stored = PathBuf::from(&copied.path);
    let frame = match copied.kind {
        MediaKind::Image => media::decode_image(&stored),
        MediaKind::Video => poster_frame(&stored),
    };
    let thumbnail = frame.and_then(|frame| match save_thumbnail(&stored, &frame) {
        Ok(path) => Some(path.display().to_string()),
        Err(error) => {
            log::warn!("couldn't make {name}'s thumbnail: {error}");
            None
        }
    });
    Some(MessageMedia {
        kind: copied.kind,
        name: name.to_string(),
        path: copied.path,
        thumbnail,
    })
}

/// Saves `frame`'s thumbnail beside `stored`, named after it, so sending the same file again
/// reuses both.
fn save_thumbnail(stored: &Path, frame: &image::DynamicImage) -> crate::error::Result<PathBuf> {
    let stem = stored
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let path = stored.with_file_name(format!("{stem}.thumb.png"));
    if !path.exists() {
        let png = media::square_png(frame, THUMBNAIL_SIZE)?;
        media::put_whole(&path, |temp| std::fs::write(temp, png))
            .map_err(|error| crate::error::Error::Workspace(error.to_string()))?;
    }
    Ok(path)
}

/// A recording's first frame, as QuickLook draws it. QuickLook hangs on WebM rather than
/// failing, so that is never asked for, and anything else gets [`POSTER_TIMEOUT`].
#[cfg(target_os = "macos")]
fn poster_frame(path: &Path) -> Option<image::DynamicImage> {
    use std::process::{Command, Stdio};

    let extension = path.extension()?.to_string_lossy().to_ascii_lowercase();
    if extension == "webm" {
        return None;
    }
    let out = std::env::temp_dir().join(format!("cormux-poster-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&out).ok()?;
    let frame = (|| {
        let mut child = Command::new("/usr/bin/qlmanage")
            .arg("-t")
            .args(["-s", &(THUMBNAIL_SIZE * 2).to_string()])
            .arg("-o")
            .arg(&out)
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let deadline = std::time::Instant::now() + POSTER_TIMEOUT;
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if std::time::Instant::now() < deadline => {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    log::warn!("QuickLook gave no poster frame for {}", path.display());
                    return None;
                }
            }
        }
        let made = out.join(format!("{}.png", path.file_name()?.to_string_lossy()));
        image::open(made).ok()
    })();
    let _ = std::fs::remove_dir_all(&out);
    frame
}

#[cfg(not(target_os = "macos"))]
fn poster_frame(_path: &Path) -> Option<image::DynamicImage> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_png(path: &Path, width: u32, height: u32) {
        image::RgbImage::from_pixel(width, height, image::Rgb([10, 200, 30]))
            .save(path)
            .unwrap();
    }

    #[test]
    fn an_image_is_kept_with_a_square_thumbnail() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("shot.png");
        write_png(&source, 640, 320);
        let media = dir.path().join("media");

        let kept = store(&media, &source, "shot.png").unwrap();

        assert_eq!(kept.kind, MediaKind::Image);
        assert_eq!(kept.name, "shot.png");
        assert!(Path::new(&kept.path).starts_with(&media));
        let thumbnail = kept.thumbnail.unwrap();
        assert!(Path::new(&thumbnail).starts_with(&media));
        let made = image::open(&thumbnail).unwrap();
        assert_eq!(
            (made.width(), made.height()),
            (THUMBNAIL_SIZE, THUMBNAIL_SIZE)
        );

        // The original can go: the thread still has its copies.
        std::fs::remove_file(&source).unwrap();
        assert!(Path::new(&kept.path).is_file());
    }

    #[test]
    fn sending_the_same_file_again_reuses_its_copies() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("shot.png");
        write_png(&source, 50, 50);
        let media = dir.path().join("media");

        let first = store(&media, &source, "shot.png").unwrap();
        let again = store(&media, &source, "shot.png").unwrap();

        assert_eq!(first, again);
        assert_eq!(std::fs::read_dir(&media).unwrap().count(), 2);
    }

    #[test]
    fn files_that_arent_media_are_only_named() {
        let dir = tempfile::tempdir().unwrap();
        let notes = dir.path().join("notes.txt");
        std::fs::write(&notes, "hi").unwrap();
        let fake = dir.path().join("fake.png");
        std::fs::write(&fake, "hi").unwrap();
        let media = dir.path().join("media");

        assert_eq!(store(&media, &notes, "notes.txt"), None);
        assert_eq!(store(&media, &fake, "fake.png"), None);
        assert_eq!(
            store(&media, &dir.path().join("gone.png"), "gone.png"),
            None
        );
    }

    /// Runs QuickLook, which CI's sandbox may not allow: `CORMUX_TEST_MP4=/path/clip.mp4 cargo
    /// test poster -- --ignored`.
    #[test]
    #[ignore]
    fn an_mp4_recording_gets_its_poster_frame() {
        let source = PathBuf::from(std::env::var("CORMUX_TEST_MP4").unwrap());
        let dir = tempfile::tempdir().unwrap();

        let kept = store(dir.path(), &source, "clip.mp4").unwrap();

        let made = image::open(kept.thumbnail.unwrap()).unwrap();
        assert_eq!(
            (made.width(), made.height()),
            (THUMBNAIL_SIZE, THUMBNAIL_SIZE)
        );
    }

    #[test]
    fn a_webm_recording_is_kept_without_a_poster() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("flow.webm");
        std::fs::write(&source, [0x1A, 0x45, 0xDF, 0xA3, 0, 0, 0, 0]).unwrap();
        let media = dir.path().join("media");

        let kept = store(&media, &source, "flow.webm").unwrap();

        assert_eq!(kept.kind, MediaKind::Video);
        assert_eq!(kept.thumbnail, None);
    }
}
