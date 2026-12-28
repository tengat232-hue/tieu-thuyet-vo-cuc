//! Acceptance tests for PL-03: the file store on the local disk.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/PL-03/` and checks
//! that every test below runs and passes.
//!
//! Needs the right to mount a small file system in a namespace of its own:
//! `unshare` as an ordinary user, or `sudo` without a password.
#![allow(clippy::pedantic)]
// `ObjectKey::new` of PL-01 must be gone; see `Refused`.
#![allow(clippy::new_ret_no_self)]

#[path = "support/pl03.rs"]
mod support;

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::marker::PhantomData;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::task::Poll;
use std::time::{Duration, Instant, SystemTime};

use bytes::Bytes;
use futures::future::join_all;
use platform::ports::{LocalStore, ObjectKey, ObjectStore, PortError};
use platform::{Config, Ports};
use serde::de::DeserializeOwned;

use support::{Logs, PART, random};

const MB: u64 = 1 << 20;
const BIG: usize = 20 * MB as usize;

// --- keys ------------------------------------------------------------------------

fn random_hash() -> String {
    (0..64)
        .map(|_| char::from(b"0123456789abcdef"[random(16) as usize]))
        .collect()
}

fn key(text: &str) -> ObjectKey {
    ObjectKey::parse(text).unwrap_or_else(|error| panic!("{text}: {error:?}"))
}

/// The rule of the spec, written a second time.
fn is_key(text: &str) -> bool {
    let hash = |part: &str| {
        let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
        part.len() == 64 && part.bytes().all(hex)
    };
    let name = |part: &str| {
        let good = |b: u8| b.is_ascii_digit() || b.is_ascii_lowercase() || b == b'-';
        (1..=32).contains(&part.len()) && part.bytes().all(good)
    };
    let parts: Vec<&str> = text.split('/').collect();
    match parts[..] {
        ["orig", h] => hash(h),
        ["v", h, file] => hash(h) && file.strip_suffix(".webp").is_some_and(name),
        _ => false,
    }
}

/// Where the file of a key lies, from the spec.
fn path_of(root: &Path, key: &str) -> PathBuf {
    let parts: Vec<&str> = key.split('/').collect();
    let hash = parts[1];
    let folder = root.join(parts[0]).join(&hash[..2]).join(&hash[2..4]);
    parts[2..]
        .iter()
        .fold(folder.join(hash), |path, name| path.join(name))
}

/// Asks for a way around `ObjectKey::parse`. The method of the type itself
/// exists only if `ObjectKey` still has the conversion, and then it is taken;
/// otherwise the trait answers `None`.
struct FromStrWay<T>(PhantomData<T>);
struct FromStringWay<T>(PhantomData<T>);
struct SerdeWay<T>(PhantomData<T>);

trait Closed {
    fn build(&self, _text: &'static str) -> Option<String> {
        None
    }
}

impl<T> Closed for FromStrWay<T> {}
impl<T> Closed for FromStringWay<T> {}
impl<T> Closed for SerdeWay<T> {}

#[allow(dead_code)]
impl<T: From<&'static str> + ToString> FromStrWay<T> {
    fn build(&self, text: &'static str) -> Option<String> {
        Some(T::from(text).to_string())
    }
}

#[allow(dead_code)]
impl<T: From<String> + ToString> FromStringWay<T> {
    fn build(&self, text: &'static str) -> Option<String> {
        Some(T::from(text.to_owned()).to_string())
    }
}

#[allow(dead_code)]
impl<T: DeserializeOwned + ToString> SerdeWay<T> {
    fn build(&self, text: &'static str) -> Option<String> {
        let built = serde_json::from_value::<T>(text.into()).ok()?;
        Some(built.to_string())
    }
}

/// Stands in for `ObjectKey::new`, which must not exist any more: a method of
/// the type itself would be called instead, and answer with a key.
struct Refused;

trait NoNew {
    fn new(_text: &'static str) -> Refused {
        Refused
    }
}

impl NoNew for ObjectKey {}

trait Built {
    fn built(&self) -> bool;
}

impl Built for Refused {
    fn built(&self) -> bool {
        false
    }
}

impl Built for ObjectKey {
    fn built(&self) -> bool {
        true
    }
}

fn no_way_around() {
    const BAD: &str = "../../etc/passwd";
    assert_eq!(FromStrWay::<ObjectKey>(PhantomData).build(BAD), None);
    assert_eq!(FromStringWay::<ObjectKey>(PhantomData).build(BAD), None);
    assert_eq!(SerdeWay::<ObjectKey>(PhantomData).build(BAD), None);
    assert!(!ObjectKey::new(BAD).built(), "ObjectKey::new takes all");
}

fn only_two_forms() {
    let hash = random_hash();
    let (upper, short) = (hash.to_uppercase(), &hash[1..]);
    let with_a = format!("a{short}");
    let long_name = "a".repeat(32);
    for good in [
        format!("orig/{hash}"),
        format!("v/{hash}/m.webp"),
        format!("v/{hash}/w-480.webp"),
        format!("v/{hash}/-.webp"),
        format!("v/{hash}/{long_name}.webp"),
    ] {
        assert!(is_key(&good));
        assert_eq!(key(&good).as_str(), good);
    }
    let mut bad: Vec<String> = [
        "",
        "/",
        ".",
        "..",
        "orig",
        "orig/",
        "v",
        "v/",
        "tmp/x",
        "covers/x.jpg",
        "../../etc/passwd",
        "/etc/passwd",
        "orig/..",
        "orig/../orig",
        "orig/%2e%2e",
    ]
    .map(str::to_owned)
    .to_vec();
    bad.extend([
        format!("orig/A{short}"),
        format!("orig/{short}"),
        format!("orig/{hash}0"),
        format!("orig/g{short}"),
        format!("orig/{with_a}/"),
        format!("orig//{with_a}"),
        format!("/orig/{hash}"),
        format!("./orig/{hash}"),
        format!("orig/./{hash}"),
        format!("orig/../orig/{hash}"),
        format!("orig/%2e%2e/{hash}"),
        format!("orig\\{hash}"),
        format!("orig/{}\0", &hash[..63]),
        format!("orig/{hash}\0"),
        format!("orig/{hash}\n"),
        format!("orig/{hash} "),
        format!(" orig/{hash}"),
        format!("ORIG/{hash}"),
        format!("orig\u{ff0f}{hash}"),
        format!("orig/\u{ff10}{short}"),
        format!("orig/\u{430}{short}"),
        format!("orig/{hash}.webp"),
        format!("orig/{hash}/m.webp"),
        hash.clone(),
        format!("v/{hash}"),
        format!("v/{hash}/"),
        format!("v/{hash}/m"),
        format!("v/{hash}/.webp"),
        format!("v/{hash}/m.webp.exe"),
        format!("v/{hash}/m.exe.webp"),
        format!("v/{hash}/m.webpx"),
        format!("v/{hash}/m.WEBP"),
        format!("v/{hash}/M.webp"),
        format!("v/{hash}/m_1.webp"),
        format!("v/{hash}/é.webp"),
        format!("v/{hash}/a{long_name}.webp"),
        format!("v/{hash}/m.webp\n"),
        format!("v/{hash}/m\n.webp"),
        format!("v/{hash}/m\0.webp"),
        format!("v/{hash}/m.webp/"),
        format!("v/{hash}//m.webp"),
        format!("v/{hash}/../m.webp"),
        format!("v/{hash}/...webp"),
        format!("v/{hash}/%2e%2e.webp"),
        format!("v/{hash}/..\\m.webp"),
        format!("v/{hash}\u{ff0f}m.webp"),
        format!("v/{short}/m.webp"),
        format!("v/{hash}0/m.webp"),
        format!("v/A{short}/m.webp"),
        format!("v/../{hash}/m.webp"),
    ]);
    if upper != hash {
        bad.push(format!("orig/{upper}"));
    }
    for text in bad {
        assert!(!is_key(&text), "{text:?}");
        let error = ObjectKey::parse(&text).expect_err(&format!("{text:?} is no key"));
        assert!(
            matches!(error, PortError::Invalid(_)),
            "{text:?}: {error:?}"
        );
    }

    // Good keys with up to three random changes, against the second rule.
    let letters: Vec<char> = "0afgAFGz9-_./\\%:~ \0\n\r\u{e9}\u{ff0f}\u{430}"
        .chars()
        .collect();
    let mut kept = 0;
    for _ in 0..50_000 {
        let start = if random(2) == 0 {
            format!("orig/{hash}")
        } else {
            format!("v/{hash}/{}.webp", &long_name[random(32) as usize..])
        };
        let mut text: Vec<char> = start.chars().collect();
        for _ in 0..random(4) {
            let at = random(text.len() as u64) as usize;
            let letter = letters[random(letters.len() as u64) as usize];
            match random(3) {
                0 => text[at] = letter,
                1 => text.insert(at, letter),
                _ => {
                    text.remove(at);
                }
            }
        }
        let text: String = text.into_iter().collect();
        let parsed = ObjectKey::parse(&text);
        assert_eq!(parsed.is_ok(), is_key(&text), "{text:?}");
        kept += usize::from(parsed.is_ok_and(|key| key.as_str() == text));
    }
    assert!(kept > 5_000, "good keys are among them: {kept}");
}

// --- files ------------------------------------------------------------------------

/// A folder that is removed at the end. It lies on the disk of the build, not
/// in a file system in memory.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        let name = format!("pl03-{:016x}", random(u64::MAX));
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        fs::create_dir_all(&path).expect("a new folder");
        Self(path)
    }

    fn folder(&self, name: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir(&path).expect("a new folder");
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A store for tests: the disk of the test machine may have less than 5 GB.
fn open(root: &Path) -> LocalStore {
    let store = LocalStore::open(root.to_owned()).expect("the store opens");
    store.with_min_free(MB)
}

/// Bytes that belong to one key: nobody can mistake a part for the whole.
fn content(key: &str, length: usize) -> Bytes {
    let mut state = key.bytes().fold(7_u64, |sum, b| {
        sum.wrapping_mul(0x0100_0000_01b3) ^ u64::from(b)
    });
    let mut bytes = Vec::with_capacity(length + 8);
    while bytes.len() < length {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        bytes.extend_from_slice(&(state >> 8).to_le_bytes());
    }
    bytes.truncate(length);
    bytes.into()
}

/// Every file and link below a folder, as text relative to it.
fn files(root: &Path) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut folders = vec![root.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).expect("a folder") {
            let entry = entry.expect("an entry");
            if entry.file_type().expect("a type").is_dir() {
                folders.push(entry.path());
            } else {
                let path = entry.path();
                let path = path.strip_prefix(root).expect("below the root");
                found.insert(path.to_string_lossy().into_owned());
            }
        }
    }
    found
}

fn in_tmp(root: &Path) -> BTreeSet<String> {
    files(&root.join("tmp"))
}

async fn stored(store: &LocalStore, name: &str) -> Option<Bytes> {
    store.get(&key(name)).await.expect("the store answers")
}

async fn listed(store: &LocalStore, prefix: &str) -> Vec<String> {
    let keys = store.list(prefix).await.expect("a list");
    keys.iter().map(|key| key.as_str().to_owned()).collect()
}

/// Files lie where the spec says, and nothing else is ever touched.
async fn files_in_their_places() {
    let folder = Folder::new();
    let root = folder.folder("media");
    let store = open(&root);
    let (one, two) = (random_hash(), random_hash());
    let names = [
        format!("orig/{one}"),
        format!("orig/{two}"),
        format!("v/{one}/m.webp"),
        format!("v/{one}/a.webp"),
        // As text this one comes before `a.webp`, unlike the names alone.
        format!("v/{one}/a-b.webp"),
        format!("v/{two}/m.webp"),
    ];
    for name in &names {
        assert_eq!(stored(&store, name).await, None, "not there yet");
        assert_eq!(store.delete(&key(name)).await, Ok(()), "nothing to do");
    }
    for _ in 0..2 {
        for name in &names {
            let put = store.put(&key(name), content(name, 5_000)).await;
            assert_eq!(put, Ok(()), "{name}");
        }
    }
    let empty = format!("orig/{}", random_hash());
    assert_eq!(store.put(&key(&empty), Bytes::new()).await, Ok(()));
    assert_eq!(stored(&store, &empty).await, Some(Bytes::new()));
    assert_eq!(store.delete(&key(&empty)).await, Ok(()));
    let mut expected = BTreeSet::new();
    for name in &names {
        let path = path_of(&root, name);
        assert_eq!(fs::read(&path).ok(), Some(content(name, 5_000).to_vec()));
        assert_eq!(stored(&store, name).await, Some(content(name, 5_000)));
        let path = path.strip_prefix(&root).expect("below the root");
        expected.insert(path.to_string_lossy().into_owned());
    }
    assert_eq!(files(&root), expected, "these files and no others");

    // Files that are no keys, and a folder that nobody may read, as every
    // ext4 disk has one.
    let near = path_of(&root, &names[0]);
    let near = near.parent().expect("a folder");
    let views = path_of(&root, &names[2]);
    let views = views.parent().expect("a folder");
    for path in [
        root.join("README"),
        root.join("orig/README"),
        root.join("tmp").join(&one),
        near.join("notes.txt"),
        near.join(format!("{one}.bak")),
        near.join(one.to_uppercase() + "A"),
        views.join("m.webp.part"),
        views.join("M.webp"),
    ] {
        fs::write(path, "no key").expect("written");
    }
    let closed = root.join("lost+found");
    fs::create_dir(&closed).expect("a new folder");
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).expect("closed");
    let mut sorted = names.to_vec();
    sorted.sort();
    for prefix in [
        "",
        "o",
        "orig",
        "orig/",
        "v/",
        "x",
        "/",
        "../",
        "tmp",
        "tmp/",
        "orig/..",
        &names[0],
        &names[0][..8],
        &names[2][..5],
        &format!("v/{one}/a"),
        &format!("v/{one}/"),
    ] {
        let wanted: Vec<String> = sorted
            .iter()
            .filter(|name| name.starts_with(prefix))
            .cloned()
            .collect();
        assert_eq!(listed(&store, prefix).await, wanted, "prefix {prefix:?}");
    }
    let _ = fs::set_permissions(&closed, fs::Permissions::from_mode(0o700));
    for name in &names {
        assert_eq!(store.delete(&key(name)).await, Ok(()));
        assert!(!path_of(&root, name).exists(), "{name}");
        assert_eq!(stored(&store, name).await, None);
    }
    assert!(listed(&store, "").await.is_empty());
    assert_eq!(files(&folder.0).len(), 8, "the other files are still there");
}

/// A symbolic link below the root is not a way out of it.
async fn links_lead_nowhere() {
    let folder = Folder::new();
    let outside = folder.folder("outside");
    let hash = random_hash();
    let name = format!("orig/{hash}");
    let (first, second) = (&hash[..2], &hash[2..4]);
    fs::create_dir_all(outside.join(first).join(second)).expect("folders");
    for path in [
        outside.join(first).join(second).join(&hash),
        outside.join(&hash),
    ] {
        fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
        fs::write(path, "secret").expect("written");
    }
    let before = files(&outside);
    // A link in place of `orig`, of `ab`, of `cd` and of the file itself.
    let places = [
        ("orig".to_owned(), outside.clone()),
        (format!("orig/{first}"), outside.join(first)),
        (format!("orig/{first}/{second}"), outside.clone()),
        (format!("orig/{first}/{second}/{hash}"), outside.join(&hash)),
    ];
    for (depth, (link, target)) in places.iter().enumerate() {
        let root = folder.folder(&format!("root{depth}"));
        let store = open(&root);
        let link = root.join(link);
        fs::create_dir_all(link.parent().expect("a folder")).expect("folders");
        symlink(target, &link).expect("a link");
        let read = store.get(&key(&name)).await;
        assert!(!matches!(read, Ok(Some(_))), "{link:?} was followed");
        assert!(listed(&store, "").await.is_empty(), "{link:?} is listed");
        let put = store.put(&key(&name), Bytes::from_static(b"new")).await;
        if depth < 3 {
            assert!(put.is_err(), "{link:?}: written through the link");
        }
        let _ = store.delete(&key(&name)).await;
        assert_eq!(files(&outside), before, "{link:?}");
        for file in &before {
            let text = fs::read(outside.join(file)).expect("still there");
            assert_eq!(text, b"secret", "{link:?}");
        }
    }
    // `tmp` as a link: the cleanup at the start does not reach out either.
    let root = folder.folder("root-tmp");
    make_old(&outside.join(&hash), Duration::from_secs(7_200));
    symlink(&outside, root.join("tmp")).expect("a link");
    if let Ok(store) = LocalStore::open(root.clone()) {
        let store = store.with_min_free(MB);
        let _ = store.put(&key(&name), Bytes::from_static(b"new")).await;
    }
    assert_eq!(files(&outside), before, "tmp as a link");
}

/// The server uses the store of its settings; a wrong folder stops nothing.
async fn from_the_settings() {
    let logs = Logs::capture();
    let folder = Folder::new();
    let root = folder.folder("media");
    let name = format!("orig/{}", random_hash());
    let put = open(&root).put(&key(&name), content(&name, 100)).await;
    assert_eq!(put, Ok(()));
    let ports = |root: &Path| {
        let settings = [
            ("VOCUC_DATABASE_URL", "postgres://app:pw@127.0.0.1:1/vocuc"),
            ("VOCUC_PUBLIC_ORIGIN", "http://localhost:3000"),
            ("VOCUC_MEDIA_DIR", root.to_str().expect("a text")),
        ];
        let map: HashMap<String, String> = settings
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        Ports::from_config(&Config::from_map(&map).expect("valid settings"))
    };
    let read = ports(&root).store.get(&key(&name)).await;
    assert_eq!(read, Ok(Some(content(&name, 100))));

    let wrong = folder.0.join("a-file");
    fs::write(&wrong, "").expect("written");
    let mark = logs.mark();
    let ports = ports(&wrong);
    let lines = logs.lines(mark, "ERROR");
    let about: Vec<&String> = lines
        .iter()
        .filter(|line| line.contains("VOCUC_MEDIA_DIR"))
        .collect();
    assert_eq!(about.len(), 1, "one ERROR line: {lines:?}");
    assert!(!about[0].contains("a-file"), "without the value: {about:?}");
    let read = ports.store.get(&key(&name)).await;
    assert!(matches!(read, Err(PortError::Unavailable(_))), "{read:?}");
}

// --- processes ----------------------------------------------------------------------

/// This program again, with one test and another part to play.
fn part_command(part: &str, root: &Path) -> Vec<String> {
    let program = std::env::current_exe().expect("this program");
    vec![
        "env".to_owned(),
        format!("{PART}={part}"),
        format!("VOCUC_PL03_ROOT={}", root.display()),
        program.display().to_string(),
        "store::atomic_write_under_kill".to_owned(),
        "--exact".to_owned(),
        "--nocapture".to_owned(),
    ]
}

/// A process that writes the key it is told, and says when.
struct Writer {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Writer {
    fn start(root: &Path) -> Self {
        let command = part_command("writer", root);
        let mut child = Command::new(&command[0])
            .args(&command[1..])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("it starts");
        let input = child.stdin.take().expect("its input");
        let output = BufReader::new(child.stdout.take().expect("its output"));
        let mut writer = Self {
            child,
            input,
            output,
        };
        writer.hears("ready");
        writer
    }

    fn tell(&mut self, line: &str) {
        writeln!(self.input, "{line}").expect("it listens");
    }

    /// Skips what the test runner prints, up to the wanted line.
    fn hears(&mut self, wanted: &str) {
        let mut line = String::new();
        loop {
            line.clear();
            let read = self.output.read_line(&mut line).expect("it speaks");
            assert!(read > 0, "the writer ended before `{wanted}`");
            assert!(!line.contains("failed: "), "{line}");
            if line.trim_end().ends_with(wanted) {
                return;
            }
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        // On Unix this is SIGKILL.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The folder of a part. Nothing hangs: the process ends after 4 minutes, and
/// whoever waits for it fails.
fn part_root() -> PathBuf {
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(240));
        std::process::exit(1);
    });
    std::env::var_os("VOCUC_PL03_ROOT").expect("a root").into()
}

/// The other side of `Writer`: `<copies> <length> <key>` for each line.
async fn play_writer() {
    let store = open(&part_root());
    println!("ready");
    for line in std::io::stdin().lines() {
        let line = line.expect("a line");
        let mut words = line.split(' ');
        let mut number = || words.next().and_then(|w| w.parse().ok()).expect("a number");
        let (copies, length): (usize, usize) = (number(), number());
        let name = words.next().expect("a key");
        let (key, bytes) = (key(name), content(name, length));
        println!("begin");
        let puts = (0..copies).map(|_| store.put(&key, bytes.clone()));
        for result in join_all(puts).await {
            if let Err(error) = result {
                println!("failed: {error:?}");
            }
        }
        println!("done");
    }
}

/// Kills a writer of 20 MB at random moments. A reader looks at the file all
/// the time: it is not there, or it is whole.
async fn killed_while_writing(root: &Path) {
    let line = |name: &str| format!("1 {BIG} {name}");
    // Once without a kill: this is how long it takes.
    let name = format!("orig/{}", random_hash());
    let mut writer = Writer::start(root);
    writer.tell(&line(&name));
    writer.hears("begin");
    let start = Instant::now();
    writer.hears("done");
    let whole = start.elapsed();
    drop(writer);
    let store = open(root);
    let expected = content(&name, BIG);
    assert!(fs::read(path_of(root, &name)).ok() == Some(expected.to_vec()));
    assert!(stored(&store, &name).await == Some(expected));
    assert!(in_tmp(root).is_empty(), "nothing is left behind");

    let (mut rounds, mut unfinished) = (0, 0);
    let mut there = vec![name];
    while rounds < 20 || ((unfinished < 5 || in_tmp(root).is_empty()) && rounds < 100) {
        rounds += 1;
        let name = format!("orig/{}", random_hash());
        let path = path_of(root, &name);
        let mut writer = Writer::start(root);
        writer.tell(&line(&name));
        writer.hears("begin");
        let start = Instant::now();
        let moment = whole.mul_f64(random(1_000) as f64 / 1_000.0);
        while start.elapsed() < moment {
            if let Ok(data) = fs::metadata(&path) {
                assert_eq!(data.len(), BIG as u64, "a half file under a real key");
            }
        }
        drop(writer);
        match fs::read(&path) {
            Ok(bytes) => {
                assert!(content(&name, BIG) == bytes, "damaged after {moment:?}");
                there.push(name);
            }
            Err(_) => {
                unfinished += 1;
                assert_eq!(stored(&store, &name).await, None);
            }
        }
    }
    assert!(
        unfinished >= 5,
        "{unfinished} of {rounds} kills came in time"
    );
    there.sort();
    assert_eq!(
        listed(&store, "").await,
        there,
        "only whole files are shown"
    );
    let real = files(&root.join("orig")).len();
    assert_eq!(real, there.len(), "half files lie only in tmp");
}

fn make_old(path: &Path, age: Duration) {
    let file = fs::File::options().write(true).open(path).expect("a file");
    let time = SystemTime::now() - age;
    file.set_modified(time).expect("a new time");
}

/// The next start deletes what is older than 1 hour, and nothing younger: that
/// may belong to a process that is still working.
async fn next_start_cleans_up(root: &Path) {
    let left = in_tmp(root);
    assert!(!left.is_empty(), "a killed writer leaves its file in tmp");
    let tmp = root.join("tmp");
    let minutes = |n: u64| Duration::from_secs(60 * n);
    let dead = left.first().expect("one").clone();
    make_old(&tmp.join(&dead), minutes(61));
    for (name, age) in [
        ("young", 0),
        ("59-minutes", 59),
        ("61-minutes", 61),
        ("days", 5_000),
    ] {
        fs::write(tmp.join(name), name).expect("written");
        make_old(&tmp.join(name), minutes(age));
    }
    // A clock that was set back.
    let early = fs::File::create(tmp.join("tomorrow")).expect("a file");
    let time = SystemTime::now() + minutes(1_440);
    early.set_modified(time).expect("a new time");

    let store = open(root);
    let mut wanted = left;
    wanted.remove(&dead);
    wanted.extend(["young", "59-minutes", "tomorrow"].map(str::to_owned));
    assert_eq!(in_tmp(root), wanted);
    for name in listed(&store, "").await {
        assert!(name.starts_with("orig/"), "{name}");
    }
    assert!(listed(&store, "tmp").await.is_empty());
}

/// Two processes, each with two writers, for the same key at the same time.
async fn same_key_at_once(root: &Path) {
    let store = open(root);
    let mut writers = [Writer::start(root), Writer::start(root)];
    for round in 0..50 {
        let name = format!("v/{}/m.webp", random_hash());
        for writer in &mut writers {
            writer.tell(&format!("2 {MB} {name}"));
        }
        for writer in &mut writers {
            writer.hears("done");
        }
        let whole = stored(&store, &name).await == Some(content(&name, MB as usize));
        assert!(whole, "round {round}");
        assert_eq!(store.delete(&key(&name)).await, Ok(()));
    }
    drop(writers);
    assert_eq!(in_tmp(root), BTreeSet::new(), "nothing is left behind");
}

/// File work does not stop the async threads: a call that takes long gives
/// the thread back at once.
async fn outside_the_async_threads(store: &LocalStore) {
    let name = format!("orig/{}", random_hash());
    let (key, bytes) = (key(&name), content(&name, BIG));
    // A loaded machine may finish the work before the first look at it.
    let (mut put_waits, mut get_waits) = (false, false);
    for _ in 0..5 {
        let mut put = store.put(&key, bytes.clone());
        let ready = futures::poll!(&mut put);
        put_waits |= ready.is_pending();
        let done = match ready {
            Poll::Ready(done) => done,
            Poll::Pending => put.await,
        };
        assert_eq!(done, Ok(()));
        let mut get = store.get(&key);
        let ready = futures::poll!(&mut get);
        get_waits |= ready.is_pending();
        let read = match ready {
            Poll::Ready(read) => read,
            Poll::Pending => get.await,
        };
        assert!(read == Ok(Some(bytes.clone())));
        if put_waits && get_waits {
            break;
        }
    }
    assert!(put_waits, "put blocks its thread");
    assert!(get_waits, "get blocks its thread");
    assert_eq!(store.delete(&key).await, Ok(()));
}

// --- a small disk ---------------------------------------------------------------------

/// Mounts three file systems in memory, in a namespace that only the child
/// sees and that ends with it, and starts this program there. `small` holds
/// 32 MB and 64 files; the other two say that they have 4.9 and 5.5 GB.
fn on_small_disks() {
    const MOUNT: &str = r#"
set -e
mount -t tmpfs -o size=32m,nr_inodes=64,mode=0777 tmpfs "$0/small"
mount -t tmpfs -o size=4900000000,mode=0777 tmpfs "$0/less"
mount -t tmpfs -o size=5500000000,mode=0777 tmpfs "$0/more"
exec "$@""#;
    let folder = Folder::new();
    for name in ["small", "less", "more"] {
        folder.folder(name);
    }
    let owner = fs::metadata(&folder.0).expect("a folder");
    let (user, group) = (owner.uid().to_string(), owner.gid().to_string());
    let (user, group) = (format!("--reuid={user}"), format!("--regid={group}"));
    let base = folder.0.to_str().expect("a text");
    let run = |command: Vec<String>, own_user: bool| {
        let mut words: Vec<&str> = if own_user {
            vec!["unshare", "--user", "--map-root-user", "--mount"]
        } else {
            vec!["sudo", "--non-interactive", "unshare", "--mount"]
        };
        words.extend(["sh", "-c", MOUNT, base]);
        if !own_user {
            words.extend(["setpriv", &user, &group, "--clear-groups"]);
        }
        words.extend(command.iter().map(String::as_str));
        let output = Command::new(words[0]).args(&words[1..]).output();
        output.map_or((false, String::new()), |output| {
            let mut said = String::from_utf8_lossy(&output.stdout).into_owned();
            said.push_str(&String::from_utf8_lossy(&output.stderr));
            (output.status.success(), said)
        })
    };
    let works = |own_user| run(vec!["true".to_owned()], own_user).0;
    let own_user = works(true);
    assert!(
        own_user || works(false),
        "this test must mount a small file system: allow user namespaces, or sudo without a password"
    );
    let (passed, said) = run(part_command("small", &folder.0), own_user);
    assert!(passed, "{said}");
    assert!(said.contains("small disks are checked"), "{said}");
}

fn free(root: &Path) -> u64 {
    let state = rustix::fs::statvfs(root).expect("the state of the disk");
    state.f_bavail * state.f_frsize
}

async fn put_new(store: &LocalStore, length: u64) -> (String, Result<(), PortError>) {
    let name = format!("orig/{}", random_hash());
    let bytes = content(&name, length as usize);
    let result = store.put(&key(&name), bytes).await;
    (name, result)
}

/// After a write: the whole file, or `StorageFull` and nothing at all.
fn whole_or_nothing(root: &Path, length: u64, put: &(String, Result<(), PortError>)) -> bool {
    let (name, result) = put;
    let there = fs::read(path_of(root, name)).ok();
    match result {
        Ok(()) => assert!(there == Some(content(name, length as usize).to_vec())),
        Err(error) => {
            assert_eq!(*error, PortError::StorageFull);
            assert!(there.is_none(), "a file after StorageFull");
        }
    }
    assert_eq!(in_tmp(root), BTreeSet::new(), "a temporary file is left");
    result.is_ok()
}

async fn play_small_disks() {
    let base = part_root();
    let plain = |name: &str| LocalStore::open(base.join(name)).expect("the store opens");
    // 5 GB must stay free, if nobody says otherwise.
    for (name, enough) in [("small", false), ("less", false), ("more", true)] {
        let put = put_new(&plain(name), 1_000).await;
        let stored = whole_or_nothing(&base.join(name), 1_000, &put);
        assert_eq!(stored, enough, "{name}");
    }

    let root = base.join("small");
    let clear = || {
        for name in ["orig", "fill"] {
            let _ = fs::remove_dir_all(root.join(name));
        }
    };
    clear();
    // What counts is the space that is left afterwards.
    let now = free(&root);
    for (length, min_free, enough) in [
        (4 * MB, now - 3 * MB, false),
        (4 * MB, now - 4 * MB + 1, false),
        (4 * MB, now - 4 * MB, true),
        (4 * MB, now - 5 * MB, true),
        (now + MB, 0, false),
        (MB, u64::MAX, false),
    ] {
        let store = plain("small").with_min_free(min_free);
        let put = put_new(&store, length).await;
        let stored = whole_or_nothing(&root, length, &put);
        assert_eq!(stored, enough, "{length} bytes, {min_free} must stay");
        clear();
    }

    // No more files, though there is space: the disk itself says no, and at
    // another step with each file that is free.
    let store = plain("small").with_min_free(0);
    for spare in 0..8 {
        fs::create_dir(root.join("fill")).expect("a folder");
        let filler = |n: usize| root.join("fill").join(n.to_string());
        let full = (0..100).find(|n| fs::File::create(filler(*n)).is_err());
        let full = full.expect("the number of files is limited");
        for n in full - spare..full {
            fs::remove_file(filler(n)).expect("removed");
        }
        let put = put_new(&store, 1_000).await;
        let stored = whole_or_nothing(&root, 1_000, &put);
        if spare == 0 || spare == 7 {
            assert_eq!(stored, spare == 7, "{spare} files are free");
        }
        clear();
    }

    // Six writers at once, each of whom sees enough space at the start. What
    // they write is ready before, so that they really work side by side.
    let length = 12 * MB;
    let six: Vec<(String, Bytes)> = (0..6)
        .map(|_| format!("orig/{}", random_hash()))
        .map(|name| (name.clone(), content(&name, length as usize)))
        .collect();
    for _ in 0..20 {
        let store = &store;
        let puts = six.iter().map(|(name, bytes)| async move {
            let result = store.put(&key(name), bytes.clone()).await;
            (name.clone(), result)
        });
        let puts = join_all(puts).await;
        let stored: Vec<bool> = puts
            .iter()
            .map(|put| whole_or_nothing(&root, length, put))
            .collect();
        let stored = stored.iter().filter(|stored| **stored).count();
        assert!(stored <= 2, "32 MB hold two of them, not {stored}");
        clear();
    }
    let put = put_new(&store, 12 * MB).await;
    assert!(
        whole_or_nothing(&root, 12 * MB, &put),
        "there is space again"
    );
    println!("small disks are checked");
}

mod store {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn key_validation() {
        no_way_around();
        only_two_forms();
        let all = async {
            files_in_their_places().await;
            links_lead_nowhere().await;
            from_the_settings().await;
        };
        let done = tokio::time::timeout(Duration::from_secs(120), all).await;
        assert!(done.is_ok(), "the test takes too long");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn atomic_write_under_kill() {
        match std::env::var(PART).as_deref() {
            Ok("writer") => play_writer().await,
            Ok("small") => play_small_disks().await,
            Ok(part) => panic!("unknown part {part}"),
            Err(_) => {
                let folder = Folder::new();
                let root = folder.folder("media");
                killed_while_writing(&root).await;
                next_start_cleans_up(&root).await;
                let root = folder.folder("race");
                same_key_at_once(&root).await;
                outside_the_async_threads(&open(&root)).await;
                on_small_disks();
                assert!(in_tmp(&root).is_empty(), "nothing is left behind");
            }
        }
    }
}
