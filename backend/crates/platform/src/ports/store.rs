//! Object store port (PL-01) and the store on the local disk (PL-03).

use std::fmt;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::sync::Arc;

use bytes::Bytes;
use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, Stat};
use rustix::io::Errno;
use time::OffsetDateTime;

use super::PortError;

/// The name of one stored object: `orig/<hash>` for an original and
/// `v/<hash>/<name>.webp` for a variant. The hash has 64 lower-case
/// hexadecimal digits, the name 1 to 32 letters of `[a-z0-9-]`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectKey(String);

impl ObjectKey {
    /// The only way to a key, so no key can lead out of the store.
    pub fn parse(key: &str) -> Result<Self, PortError> {
        let parts: Vec<&str> = key.split('/').collect();
        let valid = match parts[..] {
            ["orig", hash] => is_hex(hash, 64),
            ["v", hash, file] => {
                is_hex(hash, 64) && file.strip_suffix(".webp").is_some_and(is_variant_name)
            }
            _ => false,
        };
        if valid {
            Ok(Self(key.to_owned()))
        } else {
            Err(PortError::Invalid("not the key of a stored object"))
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The folders below the root and the file name. The first four digits
    /// of the hash become two levels of folders, which keeps them small.
    fn place(&self) -> (Vec<&str>, &str) {
        let (kind, rest) = self.0.split_once('/').unwrap_or_default();
        let mut folders = vec![kind, &rest[..2], &rest[2..4]];
        match rest.split_once('/') {
            Some((hash, file)) => {
                folders.push(hash);
                (folders, file)
            }
            None => (folders, rest),
        }
    }
}

fn is_hex(text: &str, length: usize) -> bool {
    text.len() == length && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_variant_name(name: &str) -> bool {
    let known = |b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-');
    (1..=32).contains(&name.len()) && name.bytes().all(known)
}

impl fmt::Display for ObjectKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[async_trait::async_trait]
pub trait ObjectStore: Send + Sync {
    async fn put(&self, key: &ObjectKey, bytes: Bytes) -> Result<(), PortError>;
    async fn get(&self, key: &ObjectKey) -> Result<Option<Bytes>, PortError>;
    async fn delete(&self, key: &ObjectKey) -> Result<(), PortError>;
    async fn list(&self, prefix: &str) -> Result<Vec<ObjectKey>, PortError>;
}

/// There is no usable store: every call fails, nothing is silently dropped.
#[derive(Debug, Default)]
pub struct UnavailableObjectStore;

fn unavailable() -> PortError {
    PortError::Unavailable("object store adapter is not built yet".to_owned())
}

#[async_trait::async_trait]
impl ObjectStore for UnavailableObjectStore {
    async fn put(&self, _key: &ObjectKey, _bytes: Bytes) -> Result<(), PortError> {
        Err(unavailable())
    }

    async fn get(&self, _key: &ObjectKey) -> Result<Option<Bytes>, PortError> {
        Err(unavailable())
    }

    async fn delete(&self, _key: &ObjectKey) -> Result<(), PortError> {
        Err(unavailable())
    }

    async fn list(&self, _prefix: &str) -> Result<Vec<ObjectKey>, PortError> {
        Err(unavailable())
    }
}

/// What stays free on the disk after every write.
const MIN_FREE: u64 = 5_000_000_000;

/// The folder for files that are being written.
const TMP: &str = "tmp";

/// A temporary file older than this belongs to a killed process.
const STALE_SECONDS: i64 = 3_600;

/// Files below one folder, `VOCUC_MEDIA_DIR`. Every folder on the way to a
/// file is opened by itself and never through a symbolic link.
#[derive(Clone, Debug)]
pub struct LocalStore {
    root: Arc<OwnedFd>,
    min_free: u64,
}

fn open_folder(parent: &OwnedFd, name: &str) -> rustix::io::Result<OwnedFd> {
    let flags = [OFlags::DIRECTORY, OFlags::NOFOLLOW, OFlags::CLOEXEC];
    let flags = OFlags::from_iter(flags);
    rustix::fs::openat(parent, name, flags, Mode::empty())
}

/// Another process may make the same folder at the same time.
fn make_folder(parent: &OwnedFd, name: &str) -> rustix::io::Result<()> {
    match rustix::fs::mkdirat(parent, name, Mode::from_raw_mode(0o755)) {
        Err(Errno::EXIST) => Ok(()),
        made => made,
    }
}

/// What a folder holds of one type. A symbolic link is a type of its own.
fn entries(folder: &OwnedFd, wanted: FileType) -> rustix::io::Result<Vec<(String, Stat)>> {
    let mut found = Vec::new();
    for entry in Dir::read_from(folder)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().to_str() else {
            continue;
        };
        match rustix::fs::statat(folder, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(stat) if FileType::from_raw_mode(stat.st_mode) == wanted => {
                found.push((name.to_owned(), stat));
            }
            // Another type, or gone since the folder was read.
            Ok(_) | Err(Errno::NOENT) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(found)
}

/// A time in the future counts as young.
fn is_stale(modified: i64, now: i64) -> bool {
    now.saturating_sub(modified) > STALE_SECONDS
}

fn port_error(error: &io::Error) -> PortError {
    if error.kind() == io::ErrorKind::StorageFull {
        PortError::StorageFull
    } else {
        // The text of the system holds no path.
        PortError::Unavailable(format!("file store: {error}"))
    }
}

impl LocalStore {
    /// The folder must exist: a disk that is not mounted is an error, not an
    /// empty store. Deletes what a killed process has left in `tmp`.
    pub fn open(root: PathBuf) -> Result<Self, PortError> {
        Self::opened(root).map_err(|e| port_error(&e))
    }

    /// For tests: how many bytes stay free after a write.
    #[must_use]
    pub fn with_min_free(self, bytes: u64) -> Self {
        Self {
            min_free: bytes,
            ..self
        }
    }

    fn opened(root: PathBuf) -> io::Result<Self> {
        let flags = OFlags::from_iter([OFlags::DIRECTORY, OFlags::CLOEXEC]);
        let store = Self {
            root: Arc::new(rustix::fs::open(root, flags, Mode::empty())?),
            min_free: MIN_FREE,
        };
        make_folder(&store.root, TMP)?;
        let tmp = store.folder(&[TMP])?;
        let now = OffsetDateTime::now_utc().unix_timestamp();
        for (name, stat) in entries(&tmp, FileType::RegularFile)? {
            if is_stale(stat.st_mtime, now) {
                // Another process may clean up at the same time.
                let _ = rustix::fs::unlinkat(&tmp, name, AtFlags::empty());
            }
        }
        Ok(store)
    }

    fn folder(&self, path: &[&str]) -> rustix::io::Result<OwnedFd> {
        let mut folder = open_folder(&self.root, ".")?;
        for name in path {
            folder = open_folder(&folder, name)?;
        }
        Ok(folder)
    }

    fn write(&self, key: &ObjectKey, bytes: &[u8]) -> io::Result<()> {
        let disk = rustix::fs::fstatvfs(&*self.root)?;
        let length = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        if disk.f_bavail.saturating_mul(disk.f_frsize) < self.min_free.saturating_add(length) {
            return Err(Errno::NOSPC.into());
        }
        let tmp = self.folder(&[TMP])?;
        let name = format!("{:032x}", rand::random::<u128>());
        let written = self.write_and_rename(&tmp, &name, key, bytes);
        if written.is_err() {
            let _ = rustix::fs::unlinkat(&tmp, &name, AtFlags::empty());
        }
        written
    }

    /// A reader sees the whole file or none, and after `Ok` it outlasts a
    /// power cut: the file is on the disk before its name, and the names of
    /// all folders on the way are before the answer.
    fn write_and_rename(
        &self,
        tmp: &OwnedFd,
        name: &str,
        key: &ObjectKey,
        bytes: &[u8],
    ) -> io::Result<()> {
        let flags = [
            OFlags::WRONLY,
            OFlags::CREATE,
            OFlags::EXCL,
            OFlags::CLOEXEC,
        ];
        let flags = OFlags::from_iter(flags);
        let mode = Mode::from_raw_mode(0o644);
        let mut file = File::from(rustix::fs::openat(tmp, name, flags, mode)?);
        file.write_all(bytes)?;
        file.sync_all()?;
        let (path, file_name) = key.place();
        let mut folder = self.folder(&[])?;
        let mut above = Vec::new();
        for part in path {
            make_folder(&folder, part)?;
            let next = open_folder(&folder, part)?;
            above.push(std::mem::replace(&mut folder, next));
        }
        rustix::fs::renameat(tmp, name, &folder, file_name)?;
        rustix::fs::fsync(&folder)?;
        // Always all of them: another process may have made one just now and
        // not have reached this point.
        for folder in above.iter().rev() {
            rustix::fs::fsync(folder)?;
        }
        Ok(())
    }

    fn read(&self, key: &ObjectKey) -> io::Result<Option<Bytes>> {
        let (path, name) = key.place();
        let flags = OFlags::from_iter([OFlags::NOFOLLOW, OFlags::CLOEXEC]);
        let opened = self
            .folder(&path)
            .and_then(|folder| rustix::fs::openat(folder, name, flags, Mode::empty()));
        let mut file = match opened {
            Ok(file) => File::from(file),
            Err(Errno::NOENT) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        Ok(Some(bytes.into()))
    }

    /// Leaves the folders: another process may be about to use them.
    fn remove(&self, key: &ObjectKey) -> io::Result<()> {
        let (path, name) = key.place();
        let removed = self
            .folder(&path)
            .and_then(|folder| rustix::fs::unlinkat(folder, name, AtFlags::empty()));
        match removed {
            Err(Errno::NOENT) => Ok(()),
            removed => Ok(removed?),
        }
    }

    /// The names of one type in a folder; none if it is gone, no folder, a
    /// link, or closed to this program.
    fn names(&self, path: &[&str], wanted: FileType) -> io::Result<Vec<String>> {
        let found = self
            .folder(path)
            .and_then(|folder| entries(&folder, wanted));
        match found {
            Ok(found) => Ok(found.into_iter().map(|(name, _)| name).collect()),
            Err(Errno::NOENT | Errno::NOTDIR | Errno::LOOP | Errno::ACCESS) => Ok(Vec::new()),
            Err(error) => Err(error.into()),
        }
    }

    /// The names of the folders for two digits of the hash.
    fn digits(&self, path: &[&str]) -> io::Result<Vec<String>> {
        let mut names = self.names(path, FileType::Directory)?;
        names.retain(|name| is_hex(name, 2));
        Ok(names)
    }

    fn keys(&self, prefix: &str) -> io::Result<Vec<ObjectKey>> {
        let mut keys = Vec::new();
        for (kind, wanted) in [("orig", FileType::RegularFile), ("v", FileType::Directory)] {
            for first in self.digits(&[kind])? {
                for second in self.digits(&[kind, &first])? {
                    let digits = format!("{first}{second}");
                    // Does any key in here begin with the prefix?
                    let start = format!("{kind}/{digits}");
                    if !(start.starts_with(prefix) || prefix.starts_with(&start)) {
                        continue;
                    }
                    let mut hashes = self.names(&[kind, &first, &second], wanted)?;
                    // Elsewhere `get` would not find it.
                    hashes.retain(|hash| hash.starts_with(&digits));
                    for hash in hashes {
                        let found = if kind == "orig" {
                            vec![format!("orig/{hash}")]
                        } else {
                            let path = [kind, &first, &second, &hash];
                            let files = self.names(&path, FileType::RegularFile)?;
                            files.iter().map(|f| format!("v/{hash}/{f}")).collect()
                        };
                        let wanted = found.iter().filter(|key| key.starts_with(prefix));
                        keys.extend(wanted.filter_map(|key| ObjectKey::parse(key).ok()));
                    }
                }
            }
        }
        keys.sort();
        Ok(keys)
    }

    /// File work blocks, so it never runs on the async threads.
    async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Self) -> io::Result<T> + Send + 'static,
    ) -> Result<T, PortError> {
        let store = self.clone();
        tokio::task::spawn_blocking(move || work(&store))
            .await
            .map_err(|_| PortError::Unavailable("file store: the work was stopped".to_owned()))?
            .map_err(|e| port_error(&e))
    }
}

#[async_trait::async_trait]
impl ObjectStore for LocalStore {
    async fn put(&self, key: &ObjectKey, bytes: Bytes) -> Result<(), PortError> {
        let key = key.clone();
        self.run(move |store| store.write(&key, &bytes)).await
    }

    async fn get(&self, key: &ObjectKey) -> Result<Option<Bytes>, PortError> {
        let key = key.clone();
        self.run(move |store| store.read(&key)).await
    }

    async fn delete(&self, key: &ObjectKey) -> Result<(), PortError> {
        let key = key.clone();
        self.run(move |store| store.remove(&key)).await
    }

    async fn list(&self, prefix: &str) -> Result<Vec<ObjectKey>, PortError> {
        let prefix = prefix.to_owned();
        self.run(move |store| store.keys(&prefix)).await
    }
}

#[cfg(feature = "testing")]
#[derive(Debug, Default)]
pub struct FakeObjectStore {
    pub objects: std::sync::Mutex<std::collections::BTreeMap<ObjectKey, Bytes>>,
}

#[cfg(feature = "testing")]
#[async_trait::async_trait]
impl ObjectStore for FakeObjectStore {
    async fn put(&self, key: &ObjectKey, bytes: Bytes) -> Result<(), PortError> {
        self.objects
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(key.clone(), bytes);
        Ok(())
    }

    async fn get(&self, key: &ObjectKey) -> Result<Option<Bytes>, PortError> {
        Ok(self
            .objects
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(key)
            .cloned())
    }

    async fn delete(&self, key: &ObjectKey) -> Result<(), PortError> {
        self.objects
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(key);
        Ok(())
    }

    async fn list(&self, prefix: &str) -> Result<Vec<ObjectKey>, PortError> {
        Ok(self
            .objects
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .keys()
            .filter(|key| key.as_str().starts_with(prefix))
            .cloned()
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_temporary_file_is_stale_after_an_hour() {
        let now = 1_800_000_000;
        for (modified, stale) in [
            (now - 3_601, true),
            (now - 3_600, false),
            (now, false),
            (now + 86_400, false),
            (i64::MIN, true),
        ] {
            assert_eq!(is_stale(modified, now), stale, "{modified}");
        }
    }

    #[test]
    fn a_program_started_by_the_server_gets_no_open_folder() {
        let root = std::env::temp_dir().join(format!("pl03-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir(&root).unwrap();
        let store = LocalStore::open(root.clone()).unwrap();
        for folder in [&*store.root, &store.folder(&[TMP]).unwrap()] {
            let flags = rustix::io::fcntl_getfd(folder).unwrap();
            assert!(flags.contains(rustix::io::FdFlags::CLOEXEC));
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
