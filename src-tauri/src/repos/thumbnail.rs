//! A repo's thumbnail: an image picked in Settings, cropped square and shrunk once, so every
//! place that names the repo, on the Mac and on a paired phone, can show it small. The copy
//! lives in the media folder, which the webview may load and the runner serves at
//! `/v1/media/<name>`; its name follows its bytes, so a new pick is a new name and nothing
//! caches a stale one.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::error::{Error, Result};
use crate::media::{self, MediaKind};
use crate::state::AppState;
use crate::store::types::RepoRecord;

/// Pixels on a side: twice the largest place it's drawn (a 64pt badge on a 2x screen).
pub const SIZE: u32 = 128;

/// What every thumbnail's file name starts with, so only thumbnails are ever deleted as one.
const PREFIX: &str = "repo-thumbnail-";

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SetRepoThumbnailInput {
    pub repo_id: String,
    /// The image to use; `None` goes back to the letter badge.
    pub path: Option<String>,
}

/// Where the webview loads a repo's thumbnail from, for repos with one.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RepoThumbnail {
    pub repo_id: String,
    pub path: String,
}

pub fn paths(media_dir: &Path, repos: &[RepoRecord]) -> Vec<RepoThumbnail> {
    repos
        .iter()
        .filter_map(|repo| {
            Some(RepoThumbnail {
                repo_id: repo.id.clone(),
                path: media_dir
                    .join(repo.thumbnail.as_deref()?)
                    .display()
                    .to_string(),
            })
        })
        .collect()
}

/// Makes the thumbnail for the image at `source` in `media_dir`, and returns its file name.
pub fn make(media_dir: &Path, source: &Path) -> Result<String> {
    let refuse = |why: &str| Error::Workspace(why.into());
    let Some(format) = media::sniff_image(source) else {
        return Err(refuse("Pick a PNG, JPEG, GIF or WebP image."));
    };
    let len = std::fs::metadata(source)
        .map_err(|error| Error::Workspace(error.to_string()))?
        .len();
    if len > MediaKind::Image.shown_limit() {
        return Err(refuse("That image is over 20 MB. Pick a smaller one."));
    }
    let image_format = image::ImageFormat::from_mime_type(format.mime)
        .ok_or_else(|| refuse("Pick a PNG, JPEG, GIF or WebP image."))?;
    let bytes = std::fs::read(source).map_err(|error| Error::Workspace(error.to_string()))?;
    let picture = image::load_from_memory_with_format(&bytes, image_format)
        .map_err(|_| refuse("That image couldn't be read. Pick another."))?;
    let png = square_png(&picture)?;

    let mut hasher = DefaultHasher::new();
    png.hash(&mut hasher);
    let name = format!("{PREFIX}{:016x}.png", hasher.finish());
    std::fs::create_dir_all(media_dir).map_err(|error| Error::Workspace(error.to_string()))?;
    let stored = media_dir.join(&name);
    if !stored.exists() {
        std::fs::write(&stored, &png).map_err(|error| Error::Workspace(error.to_string()))?;
    }
    Ok(name)
}

/// The middle square of `picture`, at most [`SIZE`] on a side, as PNG bytes.
fn square_png(picture: &image::DynamicImage) -> Result<Vec<u8>> {
    let (width, height) = (picture.width(), picture.height());
    let side = width.min(height);
    let mut square = picture.crop_imm((width - side) / 2, (height - side) / 2, side, side);
    if side > SIZE {
        square = square.resize_exact(SIZE, SIZE, image::imageops::FilterType::Lanczos3);
    }
    let mut png = Vec::new();
    square
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|error| Error::Workspace(error.to_string()))?;
    Ok(png)
}

/// Deletes the thumbnail `name` unless a repo in `repos` still shows it (the same image picked
/// for two). A file this module didn't make is never touched.
pub fn discard(media_dir: &Path, name: &str, repos: &[RepoRecord]) {
    if !name.starts_with(PREFIX) || name.contains(['/', '\\']) {
        return;
    }
    if repos
        .iter()
        .any(|repo| repo.thumbnail.as_deref() == Some(name))
    {
        return;
    }
    let path: PathBuf = media_dir.join(name);
    if let Err(error) = std::fs::remove_file(&path)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        log::warn!("could not delete thumbnail {}: {error}", path.display());
    }
}

pub async fn set(state: &AppState, input: SetRepoThumbnailInput) -> Result<()> {
    let mut repo = state.store.repo(&input.repo_id)?;
    let media_dir = state.data_dir.media();
    let made = match input.path {
        Some(path) => {
            let media_dir = media_dir.clone();
            let source = crate::paths::expand_tilde(&path);
            // Decoding and resampling a large photo takes a moment; not on an async worker.
            Some(
                tokio::task::spawn_blocking(move || make(&media_dir, &source))
                    .await
                    .map_err(|error| Error::Workspace(error.to_string()))??,
            )
        }
        None => None,
    };
    let previous = std::mem::replace(&mut repo.thumbnail, made);
    state.store.upsert_repo(&repo)?;
    if let Some(previous) = previous.filter(|name| repo.thumbnail.as_deref() != Some(name)) {
        discard(&media_dir, &previous, &state.store.repos()?);
    }
    state.out.changed();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::fixtures::repo;

    fn write_png(path: &Path, width: u32, height: u32) {
        // Left half red, right half blue, so the crop's position shows in the result.
        let picture = image::RgbImage::from_fn(width, height, |x, _| {
            if x < width / 2 {
                image::Rgb([255, 0, 0])
            } else {
                image::Rgb([0, 0, 255])
            }
        });
        picture.save(path).unwrap();
    }

    #[test]
    fn a_wide_image_becomes_its_middle_square_at_thumbnail_size() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("wide.png");
        write_png(&source, 800, 400);
        let media = dir.path().join("media");

        let name = make(&media, &source).unwrap();

        assert!(name.starts_with(PREFIX) && name.ends_with(".png"));
        let made = image::open(media.join(&name)).unwrap().to_rgb8();
        assert_eq!(made.dimensions(), (SIZE, SIZE));
        // The middle 400px of 800 straddle the colour change, so both halves are still there.
        assert_eq!(made.get_pixel(4, SIZE / 2), &image::Rgb([255, 0, 0]));
        assert_eq!(made.get_pixel(SIZE - 4, SIZE / 2), &image::Rgb([0, 0, 255]));
    }

    #[test]
    fn a_small_image_keeps_its_size_and_the_same_pick_reuses_its_file() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("small.png");
        write_png(&source, 40, 60);
        let media = dir.path().join("media");

        let first = make(&media, &source).unwrap();
        let again = make(&media, &source).unwrap();

        assert_eq!(first, again);
        let made = image::open(media.join(&first)).unwrap();
        assert_eq!((made.width(), made.height()), (40, 40));
        assert_eq!(std::fs::read_dir(&media).unwrap().count(), 1);
    }

    #[test]
    fn files_that_arent_images_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("notes.png");
        std::fs::write(&fake, b"hello").unwrap();
        let text = dir.path().join("notes.txt");
        std::fs::write(&text, b"hello").unwrap();
        let media = dir.path().join("media");

        assert!(make(&media, &fake).is_err());
        assert!(make(&media, &text).is_err());
        assert!(make(&media, &dir.path().join("gone.png")).is_err());
    }

    #[test]
    fn discarding_keeps_a_thumbnail_another_repo_shows_and_other_media() {
        let dir = tempfile::tempdir().unwrap();
        let name = format!("{PREFIX}abc.png");
        std::fs::write(dir.path().join(&name), b"x").unwrap();
        std::fs::write(dir.path().join("shot.png"), b"x").unwrap();
        let other = RepoRecord {
            thumbnail: Some(name.clone()),
            ..repo("r2")
        };

        discard(dir.path(), &name, std::slice::from_ref(&other));
        assert!(dir.path().join(&name).exists());

        discard(dir.path(), &name, &[repo("r2")]);
        assert!(!dir.path().join(&name).exists());

        discard(dir.path(), "shot.png", &[]);
        assert!(dir.path().join("shot.png").exists());
    }

    #[tokio::test]
    async fn setting_and_clearing_a_thumbnail_records_it_and_cleans_up() {
        let dir = tempfile::tempdir().unwrap();
        let (state, _recording) =
            AppState::recorded(crate::paths::DataDir::new(dir.path().join("data")));
        state.store.upsert_repo(&repo("r1")).unwrap();
        let first = dir.path().join("a.png");
        write_png(&first, 300, 300);
        let second = dir.path().join("b.png");
        write_png(&second, 200, 100);

        let pick = |path: Option<&Path>| SetRepoThumbnailInput {
            repo_id: "r1".into(),
            path: path.map(|path| path.display().to_string()),
        };
        set(&state, pick(Some(&first))).await.unwrap();
        let shown = state.store.repo("r1").unwrap().thumbnail.unwrap();
        let shown_path = state.data_dir.media().join(&shown);
        assert!(shown_path.exists());

        set(&state, pick(Some(&second))).await.unwrap();
        let replaced = state.store.repo("r1").unwrap().thumbnail.unwrap();
        assert_ne!(shown, replaced);
        assert!(!shown_path.exists());

        set(&state, pick(None)).await.unwrap();
        assert_eq!(state.store.repo("r1").unwrap().thumbnail, None);
        assert!(!state.data_dir.media().join(&replaced).exists());
    }
}
