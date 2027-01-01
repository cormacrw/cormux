//! Media an agent shares from its reply by referencing a local file (a screenshot or a
//! recording a browser tool saved). The referenced file is copied into the app's media
//! folder — the only folder the asset protocol may serve — so it survives worktree
//! teardown and the webview never loads an arbitrary path.
//!
//! Each version copied is recorded in `media_versions`, and a reply asks for its media as of
//! when it was written: a screenshot overwritten later, or gone with its worktree, still shows
//! in the reply that showed it. Versions are recorded when a turn ends too, so a reply nobody
//! had open keeps its version as well.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::bus::DomainEvent;
use crate::error::Result;
use crate::media::{self, MediaKind};
use crate::state::AppState;
use crate::store::Store;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ThreadMedia {
    pub kind: MediaKind,
    pub name: String,
    /// The copy inside the media folder, loaded through the asset protocol.
    pub path: String,
    /// No longer filled: the desktop loads `path`, and the phone loads the copy from the
    /// runner, which is a third smaller than the data URL it was sent inline. Kept, always
    /// `None`, for phones built when it was.
    pub preview_url: Option<String>,
    /// An image's size in pixels, so its box is reserved before it loads; `None` for a
    /// recording or a header that couldn't be read.
    pub width: Option<u32>,
    pub height: Option<u32>,
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (
                (bytes[index + 1] as char).to_digit(16),
                (bytes[index + 2] as char).to_digit(16),
            )
        {
            out.push((hi * 16 + lo) as u8);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn source_path(source: &str) -> PathBuf {
    let trimmed = source.trim();
    if let Some(rest) = trimmed.strip_prefix("file://") {
        let rest = rest.strip_prefix("localhost").unwrap_or(rest);
        PathBuf::from(percent_decode(rest))
    } else {
        PathBuf::from(percent_decode(trimmed))
    }
}

fn resolve_path(source: &str, workdir: Option<&Path>) -> Option<PathBuf> {
    let path = source_path(source);
    let joined = if path.is_absolute() {
        path
    } else {
        workdir?.join(path)
    };
    joined.canonicalize().ok().filter(|path| path.is_file())
}

fn safe_stem(name: &str) -> String {
    let stem = Path::new(name)
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "media".into());
    let cleaned: String = stem
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches('-');
    if cleaned.is_empty() {
        "media".into()
    } else {
        cleaned.chars().take(60).collect()
    }
}

/// The reference made absolute against the worktree, without following links or touching the
/// disk: the key its versions are recorded under, which still works once the file is gone.
fn absolute(source: &str, workdir: Option<&Path>) -> Option<PathBuf> {
    let path = source_path(source);
    if path.is_absolute() {
        Some(path)
    } else {
        Some(workdir?.join(path))
    }
}

/// `Ok(None)` when the reference isn't a showable image or recording (missing, oversized, or a
/// file whose bytes don't match its name); the reply then keeps its prose.
#[cfg(test)]
pub fn resolve(
    media_dir: &Path,
    source: &str,
    workdir: Option<&Path>,
) -> Result<Option<ThreadMedia>> {
    resolve_with(media_dir, source, workdir)
}

#[cfg(test)]
fn resolve_with(
    media_dir: &Path,
    source: &str,
    workdir: Option<&Path>,
) -> Result<Option<ThreadMedia>> {
    let Some(path) = resolve_path(source, workdir) else {
        return Ok(None);
    };
    copy_in_with(media_dir, &path)
}

/// The media a reply written at `as_of` (Unix ms) showed for `source`: the file as it is if it
/// hasn't changed since, else the newest version recorded by then. A file changed since with no
/// version recorded shows as it is now, as before versions were kept. With no `as_of`, the file
/// as it is now. Whatever is copied in is recorded.
pub fn resolve_at(
    store: &Store,
    media_dir: &Path,
    source: &str,
    workdir: Option<&Path>,
    as_of: Option<i64>,
) -> Result<Option<ThreadMedia>> {
    let Some(key) = absolute(source, workdir) else {
        return Ok(None);
    };
    let key = key.display().to_string();
    let current = resolve_path(source, workdir).and_then(|path| {
        let version = version_of(&path)?;
        Some((path, version))
    });
    if let Some((path, (modified_ms, size))) = &current
        && as_of.is_none_or(|as_of| *modified_ms <= as_of)
    {
        return copy_and_record(store, media_dir, &key, path, (*modified_ms, *size));
    }
    if let Some(as_of) = as_of
        && let Some(stored) = store.media_version_at(&key, as_of)?
        && let Some(media) = from_stored(Path::new(&stored), &key)
    {
        return Ok(Some(media));
    }
    match current {
        Some((path, version)) => copy_and_record(store, media_dir, &key, &path, version),
        None => Ok(None),
    }
}

/// A file's modified time in Unix ms and its size.
fn version_of(path: &Path) -> Option<(i64, i64)> {
    let metadata = std::fs::metadata(path).ok()?;
    let modified = metadata
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_millis();
    Some((i64::try_from(modified).ok()?, metadata.len() as i64))
}

fn copy_and_record(
    store: &Store,
    media_dir: &Path,
    key: &str,
    path: &Path,
    (modified_ms, size): (i64, i64),
) -> Result<Option<ThreadMedia>> {
    let Some(copied) = copy_version(media_dir, path)? else {
        return Ok(None);
    };
    // The version copied, which is the one looked at unless the file changed since.
    let (modified_ms, size) = copied.version.unwrap_or((modified_ms, size));
    if let Err(error) = store.record_media_version(key, modified_ms, size, &copied.media.path) {
        log::warn!("recording a version of {key}: {error}");
    }
    Ok(Some(copied.media))
}

/// A copy already in the media folder, shown under the name it was referenced by.
fn from_stored(stored: &Path, source: &str) -> Option<ThreadMedia> {
    let format = media::sniff(stored)?;
    let size = match format.kind {
        MediaKind::Image => media::image_size(stored),
        MediaKind::Video => None,
    };
    Some(ThreadMedia {
        kind: format.kind,
        name: Path::new(source)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        path: stored.display().to_string(),
        preview_url: None,
        width: size.map(|(width, _)| width),
        height: size.map(|(_, height)| height),
    })
}

/// Copies the image or recording at `path` into the media folder, with no inline data URL.
/// `Ok(None)` when it isn't one the thread may show.
pub fn copy_in(media_dir: &Path, path: &Path) -> Result<Option<ThreadMedia>> {
    let Ok(path) = path.canonicalize() else {
        return Ok(None);
    };
    copy_in_with(media_dir, &path)
}

fn copy_in_with(media_dir: &Path, path: &Path) -> Result<Option<ThreadMedia>> {
    Ok(copy_version(media_dir, path)?.map(|copied| copied.media))
}

struct Copied {
    media: ThreadMedia,
    /// The copied file's modified time in Unix ms and its size, as `media_versions` keys it.
    version: Option<(i64, i64)>,
}

/// What a stored copy's name is keyed on besides the path: the size, and the modified and
/// changed times to the nanosecond. `cp -p`, `touch -r` and `rsync -t` set a modified time back,
/// so two contents at one path can share one; the changed time moves on every write and can't be
/// set, so no two do. The runner tells the phone a stored name never changes, so a name must
/// never be given other bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct FileVersion {
    len: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl FileVersion {
    fn of(metadata: &std::fs::Metadata) -> Self {
        use std::os::unix::fs::MetadataExt;
        Self {
            len: metadata.len(),
            modified: (metadata.mtime(), metadata.mtime_nsec()),
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        }
    }

    fn as_recorded(self) -> Option<(i64, i64)> {
        let ms = self.modified.0.checked_mul(1000)? + self.modified.1 / 1_000_000;
        Some((ms, i64::try_from(self.len).ok()?))
    }
}

/// Copies a file still being written are retried this many times before giving up.
const COPY_ATTEMPTS: usize = 3;

/// Changes the file being copied, for a test.
#[cfg(test)]
type Change = Box<dyn FnOnce(&Path)>;

#[cfg(test)]
thread_local! {
    /// Runs once between a copy and the check after it, for a test to change the file there.
    static WHILE_COPYING: std::cell::RefCell<Option<Change>> =
        const { std::cell::RefCell::new(None) };
}

fn copy_version(media_dir: &Path, path: &Path) -> Result<Option<Copied>> {
    if !path.is_file() {
        return Ok(None);
    }
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let Some(format) = media::sniff(path) else {
        return Ok(None);
    };
    std::fs::create_dir_all(media_dir)
        .map_err(|error| crate::error::Error::Workspace(error.to_string()))?;

    // One copy per file version: re-renders of a thread reuse it, an overwritten screenshot
    // lands as a fresh copy. The name is settled from the version before the copy, and the
    // copy only takes it if the file is still that version after, so a file rewritten
    // mid-copy can't leave another version's bytes, or a mix, under it.
    let mut attempt = 0;
    let (stored, version) = loop {
        let Ok(metadata) = std::fs::metadata(path) else {
            return Ok(None);
        };
        if metadata.len() > format.kind.shown_limit() {
            return Ok(None);
        }
        let version = FileVersion::of(&metadata);
        let mut hasher = DefaultHasher::new();
        path.hash(&mut hasher);
        version.hash(&mut hasher);
        let stored = media_dir.join(format!(
            "{:016x}-{}.{}",
            hasher.finish(),
            safe_stem(&name),
            format.canonical
        ));
        if std::fs::metadata(&stored).is_ok_and(|meta| meta.len() == version.len) {
            break (stored, version);
        }
        let copied = media::put_whole(&stored, |temp| {
            std::fs::copy(path, temp)?;
            #[cfg(test)]
            if let Some(change) = WHILE_COPYING.with(|hook| hook.borrow_mut().take()) {
                change(path);
            }
            let after = std::fs::metadata(path).map(|metadata| FileVersion::of(&metadata))?;
            if after == version {
                Ok(())
            } else {
                Err(std::io::Error::other("it changed while being copied"))
            }
        });
        match copied {
            Ok(()) => break (stored, version),
            Err(error) => {
                attempt += 1;
                if attempt == COPY_ATTEMPTS {
                    return Err(crate::error::Error::Workspace(format!(
                        "copying {}: {error}",
                        path.display()
                    )));
                }
            }
        }
    };
    let size = match format.kind {
        MediaKind::Image => media::image_size(&stored),
        MediaKind::Video => None,
    };
    Ok(Some(Copied {
        media: ThreadMedia {
            preview_url: None,
            width: size.map(|(width, _)| width),
            height: size.map(|(_, height)| height),
            kind: format.kind,
            name,
            path: stored.display().to_string(),
        },
        version: version.as_recorded(),
    }))
}

/// Copies a media file an agent referenced in its reply into the app's media folder,
/// where the webview may load it, as it was when the reply was written (`as_of_ms`; see
/// [`resolve_at`]). `None` when it isn't a showable image or recording.
#[tauri::command]
#[specta::specta]
pub async fn resolve_thread_media(
    source: String,
    workdir: Option<String>,
    as_of_ms: Option<f64>,
    state: tauri::State<'_, crate::state::AppState>,
) -> Result<Option<ThreadMedia>> {
    let media_dir = state.data_dir.media();
    let store = state.store.clone();
    // Copies a file of up to hundreds of megabytes; not on an async worker.
    tokio::task::spawn_blocking(move || {
        resolve_at(
            &store,
            &media_dir,
            &source,
            workdir.as_deref().map(Path::new),
            as_of_ms.map(|ms| ms as i64),
        )
    })
    .await?
}

/// The local files a reply references that could be media: Markdown link targets and `src`
/// attributes with a media extension and no remote scheme. Which of them really are is for
/// `resolve_at` to find out.
fn referenced(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut push = |target: &str| {
        let target = target.trim();
        let local = target.starts_with("file://")
            || !target
                .split_once(':')
                .is_some_and(|(scheme, _)| !scheme.is_empty() && !scheme.contains('/'));
        if local && media::format_of(target).is_some() && !found.iter().any(|seen| seen == target) {
            found.push(target.to_string());
        }
    };
    for (at, _) in text.match_indices("](") {
        let rest = text[at + 2..].trim_start();
        let target = match rest.strip_prefix('<') {
            Some(bracketed) => bracketed.split_once('>').map(|(target, _)| target),
            None => rest
                .split_once(')')
                .map(|(target, _)| target.split_whitespace().next().unwrap_or("")),
        };
        if let Some(target) = target {
            push(target);
        }
    }
    for (at, _) in text.match_indices("src=") {
        let rest = &text[at + 4..];
        if let Some(quote) = rest.chars().next().filter(|c| *c == '"' || *c == '\'')
            && let Some((target, _)) = rest[1..].split_once(quote)
        {
            push(target);
        }
    }
    found
}

/// Records the version of each file a turn's replies showed, for the life of the app, so a
/// reply keeps its screenshot even if nobody had the thread open before it was overwritten.
pub fn start(state: &AppState) {
    let state = state.clone();
    state
        .bus
        .clone()
        .listen(crate::bus::Listener::Media, move |event| {
            let state = state.clone();
            async move {
                let DomainEvent::TurnEnded {
                    thread_id, span, ..
                } = event
                else {
                    return;
                };
                if let Err(error) = record_turn(&state, &thread_id, span).await {
                    log::warn!("recording {thread_id}'s media: {error}");
                }
            }
        });
}

async fn record_turn(state: &AppState, thread_id: &str, span: crate::bus::TurnSpan) -> Result<()> {
    let reply = state
        .transcript
        .turn_reply(thread_id, span.since, span.through)?;
    let sources = referenced(&reply);
    if sources.is_empty() {
        return Ok(());
    }
    let Some(thread) = state.store.thread_by_id(thread_id)? else {
        return Ok(());
    };
    let workdir = state.workspaces.get(&thread.workspace_id).await?.worktree();
    let (store, media_dir) = (state.store.clone(), state.data_dir.media());
    // Apart from the bus, so a long recording being copied doesn't hold up other listeners.
    tokio::task::spawn_blocking(move || {
        for source in sources {
            if let Err(error) = resolve_at(&store, &media_dir, &source, Some(&workdir), None) {
                log::warn!("recording a version of {source}: {error}");
            }
        }
    });
    Ok(())
}

impl Store {
    pub fn record_media_version(
        &self,
        source: &str,
        modified_ms: i64,
        size: i64,
        stored: &str,
    ) -> Result<()> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO media_versions (source, modified_ms, size, stored)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(source, modified_ms, size) DO UPDATE SET stored = excluded.stored",
                rusqlite::params![source, modified_ms, size, stored],
            )?;
            Ok(())
        })
    }

    /// The newest copy of `source` modified by `as_of`, if one was recorded.
    pub fn media_version_at(&self, source: &str, as_of: i64) -> Result<Option<String>> {
        self.with_conn(|conn| {
            Ok(rusqlite::OptionalExtension::optional(conn.query_row(
                "SELECT stored FROM media_versions WHERE source = ?1 AND modified_ms <= ?2
                 ORDER BY modified_ms DESC LIMIT 1",
                rusqlite::params![source, as_of],
                |row| row.get(0),
            ))?)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_path_buf();
        (dir, path)
    }

    const PNG: &[u8] = &[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3, 4];

    #[test]
    fn copies_a_screenshot_into_the_media_folder() {
        let (_dir, root) = root();
        let work = root.join("work");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(work.join("after.png"), PNG).unwrap();
        let media_dir = root.join("media");

        let by_absolute = resolve(&media_dir, work.join("after.png").to_str().unwrap(), None)
            .unwrap()
            .unwrap();
        assert_eq!(by_absolute.kind, MediaKind::Image);
        assert_eq!(by_absolute.name, "after.png");
        assert!(Path::new(&by_absolute.path).starts_with(&media_dir));
        assert!(
            by_absolute.preview_url.is_none(),
            "the phone loads the copy"
        );

        // Relative references resolve against the worktree, and reuse the same copy.
        let by_relative = resolve(&media_dir, "after.png", Some(&work))
            .unwrap()
            .unwrap();
        assert_eq!(by_relative.path, by_absolute.path);
        let by_file_url = resolve(
            &media_dir,
            &format!("file://{}", work.join("after.png").display()),
            None,
        )
        .unwrap()
        .unwrap();
        assert_eq!(by_file_url.path, by_absolute.path);
    }

    /// Bug: a stored copy left part-written (a crash, a second resolve racing a slow copy) was
    /// truncated and rewritten in place, so a phone reading it, which keeps media for a year,
    /// could cache half a file. The new copy now takes the name whole; the old file, and a
    /// reader partway through it, are left alone.
    #[test]
    fn a_partial_copy_is_replaced_whole_not_rewritten_in_place() {
        use std::io::Read;
        use std::os::unix::fs::MetadataExt;
        let (_dir, root) = root();
        let source = root.join("shot.png");
        let mut png = PNG.to_vec();
        png.resize(64 * 1024, 7);
        std::fs::write(&source, &png).unwrap();
        let media = root.join("media");
        let first = resolve_with(&media, source.to_str().unwrap(), None)
            .unwrap()
            .unwrap();
        let stored = PathBuf::from(&first.path);
        std::fs::write(&stored, &png[..1000]).unwrap();
        let partial = std::fs::metadata(&stored).unwrap().ino();
        let mut reader = std::fs::File::open(&stored).unwrap();

        let again = resolve_with(&media, source.to_str().unwrap(), None)
            .unwrap()
            .unwrap();
        assert_eq!(again.path, first.path);
        assert_eq!(std::fs::read(&stored).unwrap(), png);
        assert_ne!(
            std::fs::metadata(&stored).unwrap().ino(),
            partial,
            "rewritten in place"
        );
        let mut read = Vec::new();
        reader.read_to_end(&mut read).unwrap();
        assert_eq!(
            read,
            &png[..1000],
            "a reader partway through keeps its file"
        );
        assert_eq!(
            std::fs::read_dir(&media).unwrap().count(),
            1,
            "no temp left"
        );
    }

    #[test]
    fn the_desktop_gets_a_path_and_a_size_but_no_data_url() {
        let (_dir, root) = root();
        let mut png = PNG[..8].to_vec();
        png.extend_from_slice(&[0, 0, 0, 13]);
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&1440u32.to_be_bytes());
        png.extend_from_slice(&900u32.to_be_bytes());
        std::fs::write(root.join("shot.png"), &png).unwrap();
        let source = root.join("shot.png");
        let media = resolve_with(&root.join("media"), source.to_str().unwrap(), None)
            .unwrap()
            .unwrap();
        assert!(media.preview_url.is_none());
        assert_eq!((media.width, media.height), (Some(1440), Some(900)));
    }

    #[test]
    fn refuses_files_that_are_not_what_they_claim() {
        let (_dir, root) = root();
        std::fs::write(root.join("fake.png"), b"just some text").unwrap();
        std::fs::write(root.join("notes.txt"), b"hi").unwrap();
        assert!(
            resolve(
                &root.join("media"),
                root.join("fake.png").to_str().unwrap(),
                None
            )
            .unwrap()
            .is_none()
        );
        assert!(
            resolve(
                &root.join("media"),
                root.join("notes.txt").to_str().unwrap(),
                None
            )
            .unwrap()
            .is_none()
        );
        assert!(
            resolve(&root.join("media"), "/no/such/shot.png", None)
                .unwrap()
                .is_none()
        );
        // A relative reference without a worktree can't resolve.
        assert!(
            resolve(&root.join("media"), "after.png", None)
                .unwrap()
                .is_none()
        );
    }

    fn write_at(path: &Path, bytes: &[u8], modified_ms: u64) {
        std::fs::write(path, bytes).unwrap();
        let at = std::time::UNIX_EPOCH + std::time::Duration::from_millis(modified_ms);
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(at)
            .unwrap();
    }

    /// Bug: an agent that saved each screenshot to the same path changed every earlier reply's
    /// screenshot to the newest, so agents were told to pick a new path every time.
    #[test]
    fn a_reply_keeps_the_version_it_showed() {
        let (_dir, root) = root();
        let store = Store::in_memory().unwrap();
        let media_dir = root.join("media");
        let shot = root.join("shot.png");
        let source = shot.to_str().unwrap();
        let first = [PNG, b"first"].concat();
        let second = [PNG, b"second!"].concat();
        let shown = |as_of| {
            let media = resolve_at(&store, &media_dir, source, None, as_of)
                .unwrap()
                .unwrap();
            std::fs::read(media.path).unwrap()
        };

        write_at(&shot, &first, 1_000);
        assert_eq!(shown(Some(2_000)), first, "written before the reply");
        write_at(&shot, &second, 3_000);
        assert_eq!(
            shown(Some(2_000)),
            first,
            "the earlier reply keeps its version"
        );
        assert_eq!(shown(Some(4_000)), second);
        assert_eq!(shown(None), second);

        std::fs::remove_file(&shot).unwrap();
        assert_eq!(shown(Some(2_000)), first, "the worktree is gone");
        assert_eq!(shown(Some(4_000)), second);
        assert!(
            resolve_at(&store, &media_dir, source, None, Some(500))
                .unwrap()
                .is_none(),
            "nothing was there yet"
        );
    }

    /// Bug: a stored copy's name was keyed on the path, size and modified time, which `cp -p`
    /// or `touch -r` can repeat for other bytes. The second content then resolved to the first's
    /// copy, and a phone told the name never changes kept the wrong picture.
    #[test]
    fn other_bytes_with_the_same_size_and_modified_time_get_their_own_copy() {
        let (_dir, root) = root();
        let media_dir = root.join("media");
        let shot = root.join("shot.png");
        let first = [PNG, b"first"].concat();
        let other = [PNG, b"other"].concat();
        write_at(&shot, &first, 1_000);
        let one = resolve_with(&media_dir, shot.to_str().unwrap(), None)
            .unwrap()
            .unwrap();
        write_at(&shot, &other, 1_000);
        let two = resolve_with(&media_dir, shot.to_str().unwrap(), None)
            .unwrap()
            .unwrap();
        assert_ne!(one.path, two.path);
        assert_eq!(std::fs::read(&one.path).unwrap(), first);
        assert_eq!(std::fs::read(&two.path).unwrap(), other);
    }

    /// Bug: a file rewritten while it was being copied left the new bytes under the name of
    /// the version stat'd before the copy, and that version was recorded for them, so a reply
    /// from before the rewrite could show the rewrite. The copy now only lands if the file is
    /// the version it was named for, and what's recorded is the version copied.
    #[test]
    fn a_file_rewritten_mid_copy_is_stored_under_its_own_version() {
        let (_dir, root) = root();
        let store = Store::in_memory().unwrap();
        let media_dir = root.join("media");
        let shot = root.join("shot.png");
        let source = shot.to_str().unwrap();
        let first = [PNG, b"first"].concat();
        let second = [PNG, b"second!"].concat();
        write_at(&shot, &first, 1_000);
        let rewrite = second.clone();
        WHILE_COPYING.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move |path: &Path| write_at(path, &rewrite, 3_000)));
        });

        let media = resolve_at(&store, &media_dir, source, None, None)
            .unwrap()
            .unwrap();
        assert_eq!(std::fs::read(&media.path).unwrap(), second);
        assert_eq!(
            store.media_version_at(source, 2_000).unwrap(),
            None,
            "the rewrite isn't recorded as the version from before it"
        );
        assert_eq!(
            store.media_version_at(source, 3_000).unwrap(),
            Some(media.path.clone())
        );
        let names: Vec<_> = std::fs::read_dir(&media_dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names.len(), 1, "one copy, no temp: {names:?}");
    }

    #[test]
    fn a_file_changed_with_no_version_recorded_shows_as_it_is() {
        let (_dir, root) = root();
        let store = Store::in_memory().unwrap();
        let shot = root.join("shot.png");
        write_at(&shot, PNG, 5_000);
        let media = resolve_at(
            &store,
            &root.join("media"),
            "shot.png",
            Some(&root),
            Some(1_000),
        )
        .unwrap()
        .unwrap();
        assert_eq!(std::fs::read(media.path).unwrap(), PNG);
    }

    #[test]
    fn finds_the_local_media_a_reply_references() {
        let reply = "Before ![before](/tmp/a.png) and [the flow](<my demo.webm>), \
            a [link](https://example.com/x.png), [notes](notes.md), \
            <img src=\"file:///tmp/b.jpg\" alt=\"b\"> and ![again](/tmp/a.png \"title\")";
        assert_eq!(
            referenced(reply),
            ["/tmp/a.png", "my demo.webm", "file:///tmp/b.jpg"]
        );
    }

    #[test]
    fn accepts_a_recording_by_its_ftyp_box() {
        let (_dir, root) = root();
        let mut mp4 = b"\0\0\0\x18".to_vec();
        mp4.extend_from_slice(b"ftypisom");
        std::fs::write(root.join("flow.mp4"), &mp4).unwrap();
        let media = resolve(
            &root.join("media"),
            root.join("flow.mp4").to_str().unwrap(),
            None,
        )
        .unwrap()
        .unwrap();
        assert_eq!(media.kind, MediaKind::Video);
        assert!(media.preview_url.is_none());
    }
}
