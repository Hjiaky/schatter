//! This program updating itself, as the desktop app does (`desktop/update.js`,
//! `docs/ARCHITECTURE.md` → "Desktop app download"): a server it is on
//! offers a newer release of it (`offer.rs`), and only when the person
//! presses Update is the package loaded, and only when they press Restart
//! is it put in place and started.
//!
//! What is checked, in order:
//!
//! - the offer: signed with the release key over its name, version, size
//!   and SHA-256 (`offer.rs`: any other is none and is not shown), HTTPS, the server's own host, the path exactly
//!   `/desktop/<the name this system's package of that version has>`, a
//!   release above this build's version (never back, never a
//!   pre-release), a SHA-256 of 64 hex digits, a size of 1 byte to 1 GiB;
//! - the download: from that host only, no redirect followed, nothing of
//!   the person sent (no identity, no cookie, the same `User-Agent` every
//!   copy sends), into a file of its own made new (never one that was
//!   there), ended when the server is silent for 30 seconds, after 30
//!   minutes, or at the first byte beyond the size it named; a file whose
//!   size or SHA-256 is not the one named is removed;
//! - before it is started: the size and the SHA-256 once more (the file
//!   lay in a folder of the person's), what it is (an ELF file that is an
//!   AppImage; a Windows program), and on Linux the version the new
//!   program says it is (`--version`), which has to be the one offered.
//!
//! So a server can pass on only what the release key signed, and the hash
//! says that this is what arrived. What it can still do is name no newer
//! release, or one that is not the newest (known gap 18).
//!
//! Where it is put: an AppImage (`$APPIMAGE`) in a folder it may write to
//! is replaced in that folder and started; on Windows a copy that the
//! installer put in place (`uninstall.exe` beside it) runs the installer
//! silently, which waits for this program to end, replaces it and starts
//! it again (`packaging/windows/schatter.nsi`, `--updated`). Anything else
//! (a build of one's own, a copy unpacked by hand, a distribution's
//! package) cannot replace itself, and the notice keeps the link to the
//! download, which opens in the browser.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::offer::Offer;

/// No package is taken above this, whatever a server says.
pub const MAX_SIZE: u64 = 1 << 30;
/// The longest a server may be silent while it sends.
pub const IDLE: Duration = Duration::from_secs(30);
/// The longest a download may take.
pub const WHOLE: Duration = Duration::from_secs(30 * 60);
/// The longest the new program may take to say its version.
const VERSION_WAIT: Duration = Duration::from_secs(20);

/// The name this system's package of `version` has, as `native.yml`
/// names it and the server lists it.
pub fn file_name(version: &str) -> String {
    if cfg!(windows) {
        format!("schatter-native-{version}-windows-x86_64-setup.exe")
    } else {
        format!("schatter-native-{version}-x86_64.AppImage")
    }
}

/// An offer that may be loaded, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub version: String,
    /// The server's origin (`https://host[:port]`) and the path there.
    pub origin: String,
    pub path: String,
    pub host: String,
    pub sha256: String,
    pub size: u64,
}

/// The offer as a package to load, if everything about it holds; `own`
/// is this build's version.
pub fn package(offer: &Offer, own: &str) -> Option<Package> {
    let origin = offer
        .href
        .strip_suffix(&format!("/desktop/{}", file_name(&offer.version)))?;
    let host = origin.strip_prefix("https://")?;
    if host.is_empty() || host.contains(['/', '@', '?', '#']) || host != offer.host {
        return None;
    }
    let hex = offer.sha256.len() == 64 && offer.sha256.bytes().all(|b| b.is_ascii_hexdigit());
    if !hex || !(1..=MAX_SIZE).contains(&offer.size) || !crate::offer::newer(&offer.version, own) {
        return None;
    }
    Some(Package {
        version: offer.version.clone(),
        origin: origin.to_owned(),
        path: format!("/desktop/{}", file_name(&offer.version)),
        host: host.to_owned(),
        sha256: offer.sha256.to_ascii_lowercase(),
        size: offer.size,
    })
}

/// How this copy replaces itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// The AppImage that is running, by its path.
    AppImage(PathBuf),
    /// Installed by the installer: it is loaded into this folder.
    Installer(PathBuf),
}

impl Place {
    /// Where the package is loaded to: beside the AppImage, since a rename
    /// does not leave its file system.
    pub fn file(&self) -> PathBuf {
        match self {
            Place::AppImage(current) => current.with_file_name(".schatter-native-update"),
            Place::Installer(dir) => dir.join("schatter-native-update.exe"),
        }
    }

    /// Removes what an earlier download left behind. On Windows the
    /// installer that started this copy runs from that file until it has
    /// ended, and a running program cannot be removed: then it is tried
    /// again on a thread of its own (`sweep`), for a minute at most, and
    /// only while it is the file that was there, so that nothing loaded
    /// since is taken.
    pub fn sweep(&self) {
        let file = self.file();
        let Some(was) = Seen::of(&file) else {
            return;
        };
        if std::fs::remove_file(&file).is_ok() {
            return;
        }
        let _ = std::thread::Builder::new()
            .name("sweep".into())
            .spawn(move || {
                for _ in 0..SWEEP_TRIES {
                    std::thread::sleep(SWEEP_PAUSE);
                    if Seen::of(&file) != Some(was) || std::fs::remove_file(&file).is_ok() {
                        return;
                    }
                }
            });
    }
}

/// How often, and how far apart, a file that could not be swept is tried
/// again: a minute.
const SWEEP_TRIES: u32 = 120;
const SWEEP_PAUSE: Duration = Duration::from_millis(500);

/// A file as it was seen: by its length and when it was last written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Seen {
    len: u64,
    written: Option<std::time::SystemTime>,
}

impl Seen {
    fn of(file: &Path) -> Option<Seen> {
        let m = std::fs::symlink_metadata(file).ok()?;
        Some(Seen {
            len: m.len(),
            written: m.modified().ok(),
        })
    }
}

/// How this copy can replace itself, if it can: `kept` is where the
/// program keeps its files.
pub fn place(kept: &Path) -> Option<Place> {
    if cfg!(windows) {
        let exe = std::env::current_exe().ok()?;
        // Put there by the installer, which leaves its uninstaller beside it.
        exe.parent()?
            .join("uninstall.exe")
            .is_file()
            .then(|| Place::Installer(kept.join("update")))
    } else if cfg!(target_os = "linux") {
        // Set by the AppImage's runtime, which mounts the image elsewhere.
        let image = PathBuf::from(std::env::var_os("APPIMAGE").filter(|v| !v.is_empty())?);
        if !image.is_absolute() || !std::fs::metadata(&image).is_ok_and(|m| m.is_file()) {
            return None;
        }
        writable(image.parent()?).then_some(Place::AppImage(image))
    } else {
        None
    }
}

/// Whether a file can be made in `dir`.
fn writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".schatter-native-probe-{}", std::process::id()));
    let made = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .is_ok();
    if made {
        let _ = std::fs::remove_file(&probe);
    }
    made
}

/// What a download says while it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    /// Whole per cent.
    Part(u8),
    Ready,
    Failed(String),
}

/// Loads `package` into `to` on a thread of its own (`update`), saying how
/// far it got whenever a whole per cent more is there, and how it ended.
pub fn load(
    package: Package,
    to: PathBuf,
    tell: impl Fn(Progress) + Send + 'static,
) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("update".into())
        .spawn(move || {
            let tell = std::sync::Mutex::new(tell);
            let say = |p: Progress| {
                if let Ok(tell) = tell.lock() {
                    tell(p);
                }
            };
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            let ended = match runtime {
                Ok(rt) => rt.block_on(download(
                    &package,
                    &package.origin,
                    &to,
                    IDLE,
                    WHOLE,
                    &mut |part| say(Progress::Part(part)),
                )),
                Err(e) => Err(e.to_string()),
            };
            say(match ended {
                Ok(()) => Progress::Ready,
                Err(why) => Progress::Failed(why),
            });
        })
        .map(|_| ())
}

/// Loads `package` from the server at `address` into the new file `to`.
/// Ok when it is there with the size and the hash that were named;
/// otherwise nothing is left behind (a file that was there before is not
/// this call's, and is neither written nor removed).
pub async fn download(
    package: &Package,
    address: &str,
    to: &Path,
    idle: Duration,
    whole: Duration,
    progress: &mut (dyn FnMut(u8) + Send),
) -> Result<(), String> {
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let mut out = new_file(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let size = package.size;
    let max = usize::try_from(size).map_err(|_| "too large".to_owned())?;
    let mut hash = Sha256::new();
    let mut got = 0u64;
    let mut told = None;
    let limits = schatter_core::http::Limits::new(max, whole);
    let result = {
        let mut sink = |data: &[u8]| -> schatter_core::Result<()> {
            got += data.len() as u64;
            if got > size {
                return Err(schatter_core::Error::Protocol("longer than it said".into()));
            }
            hash.update(data);
            out.write_all(data)
                .map_err(|e| schatter_core::Error::Network(e.to_string()))?;
            let part = u8::try_from(got * 100 / size).unwrap_or(100);
            if told != Some(part) {
                told = Some(part);
                progress(part);
            }
            Ok(())
        };
        schatter_core::http::get_to(address, &package.path, &limits, idle, &mut sink).await
    };
    let ended = match result {
        Ok(200) if got == size && hex(&hash.finalize()) == package.sha256 => {
            out.sync_all().map_err(|e| e.to_string())
        }
        Ok(200) => Err("not what the server said it is".to_owned()),
        Ok(status) => Err(format!("the server answered {status}")),
        Err(e) => Err(e.to_string()),
    };
    drop(out);
    if ended.is_err() {
        let _ = std::fs::remove_file(to);
    }
    ended
}

/// A file made new for this download, readable by its owner only.
fn new_file(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether `file` is still the package: its size and its SHA-256, read
/// no further than the size.
pub fn intact(package: &Package, file: &Path) -> bool {
    let Ok(f) = std::fs::File::open(file) else {
        return false;
    };
    if !f
        .metadata()
        .is_ok_and(|m| m.is_file() && m.len() == package.size)
    {
        return false;
    }
    let mut hash = Sha256::new();
    let mut reader = f.take(package.size.saturating_add(1));
    let mut buf = vec![0u8; 64 * 1024];
    let mut got = 0u64;
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                got += n as u64;
                hash.update(&buf[..n]);
            }
            Err(_) => return false,
        }
    }
    got == package.size && hex(&hash.finalize()) == package.sha256
}

/// Whether `file` is the kind of program it has to be where it goes: an
/// AppImage (an ELF file marked `AI` 2) or a Windows program (`MZ`).
fn kind_holds(place: &Place, file: &Path) -> bool {
    let mut head = [0u8; 11];
    let read = std::fs::File::open(file).and_then(|mut f| f.read_exact(&mut head));
    read.is_ok()
        && match place {
            Place::AppImage(_) => head[..4] == *b"\x7fELF" && head[8..11] == *b"AI\x02",
            Place::Installer(_) => head[..2] == *b"MZ",
        }
}

/// What the program at `file` says its version is (`--version`): what it
/// prints within `wait`, at most 256 bytes of it.
fn says_version(file: &Path, wait: Duration) -> Option<String> {
    let mut child = std::process::Command::new(file)
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let started = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(None) if started.elapsed() < wait => {
                std::thread::sleep(Duration::from_millis(50));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut said = String::new();
    child
        .stdout
        .take()?
        .take(256)
        .read_to_string(&mut said)
        .ok()?;
    Some(said.trim().to_owned())
}

/// Renames the loaded AppImage `file` over the running one, `current`,
/// and says where it is now. One still under the name it was released
/// by takes the new version's name, so that the name keeps telling the
/// truth; one the person named stays under that name.
fn put_in_place(file: &Path, current: &Path, own: &str, version: &str) -> Result<PathBuf, String> {
    let named = current.file_name().is_some_and(|n| *n == *file_name(own));
    let dest = if named {
        current.with_file_name(file_name(version))
    } else {
        current.to_owned()
    };
    std::fs::rename(file, &dest).map_err(|e| e.to_string())?;
    if dest != current {
        let _ = std::fs::remove_file(current);
    }
    Ok(dest)
}

/// Puts the loaded package (`place.file()`) in place and starts it with
/// `args`; the caller then ends this program. An error says why it was
/// not, and what was loaded is removed.
pub fn install(package: &Package, place: &Place, own: &str, args: &[String]) -> Result<(), String> {
    let file = place.file();
    let refuse = |why: &str| {
        place.sweep();
        Err(why.to_owned())
    };
    // It lay in a folder of the person's since it was checked.
    if !intact(package, &file) {
        return refuse("not what the server said it is");
    }
    if !kind_holds(place, &file) {
        return refuse("not a program for this system");
    }
    match place {
        Place::AppImage(current) => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755))
                    .map_err(|e| e.to_string())?;
            }
            let said = says_version(&file, VERSION_WAIT);
            if said.as_deref() != Some(&format!("schatter-native {}", package.version)) {
                return refuse("it does not say it is the version offered");
            }
            let dest = put_in_place(&file, current, own, &package.version)?;
            std::process::Command::new(&dest)
                .args(args)
                .spawn()
                .map(|_| ())
                .map_err(|e| e.to_string())
        }
        Place::Installer(_) => {
            // The installer's own switch for no windows, and ours for
            // starting the program when it is done.
            std::process::Command::new(&file)
                .args(["/S", "--updated"])
                .spawn()
                .map(|_| ())
                .map_err(|e| e.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn offer(version: &str, href: &str, sha256: &str, size: u64) -> Offer {
        Offer {
            version: version.into(),
            href: href.into(),
            host: "chat.example.org".into(),
            sha256: sha256.into(),
            size,
        }
    }

    fn sha(data: &[u8]) -> String {
        hex(&Sha256::digest(data))
    }

    #[test]
    fn a_sweep_takes_what_was_left_and_only_that() {
        let dir = std::env::temp_dir().join(format!("schatter-sweep-{}", std::process::id()));
        let place = Place::Installer(dir.clone());
        place.sweep();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(place.file(), b"loaded before").unwrap();
        let was = Seen::of(&place.file()).unwrap();
        place.sweep();
        assert!(!place.file().exists());
        // One loaded since, in its place, is not the file that was seen.
        std::fs::write(place.file(), b"loaded since, and longer").unwrap();
        assert_ne!(Seen::of(&place.file()), Some(was));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_a_newer_release_for_this_system_over_https_is_loaded() {
        let file = file_name("0.2.0");
        let good = format!("https://chat.example.org/desktop/{file}");
        let h = "ab".repeat(32);
        let p = package(&offer("0.2.0", &good, &h, 10), "0.1.0").unwrap();
        assert_eq!(p.origin, "https://chat.example.org");
        assert_eq!(p.path, format!("/desktop/{file}"));
        // Older, the same, a pre-release, not a version.
        for (version, own) in [("0.1.0", "0.2.0"), ("0.2.0", "0.2.0"), ("x", "0.1.0")] {
            let href = format!("https://chat.example.org/desktop/{}", file_name(version));
            assert!(
                package(&offer(version, &href, &h, 10), own).is_none(),
                "{version}"
            );
        }
        // Not over HTTPS, another host, another file, another version's file.
        for href in [
            format!("http://chat.example.org/desktop/{file}"),
            format!("https://elsewhere.example/desktop/{file}"),
            format!("https://chat.example.org/desktop/other-{file}"),
            format!("https://chat.example.org/desktop/{}", file_name("0.1.9")),
            format!("https://x@chat.example.org/desktop/{file}"),
        ] {
            assert!(
                package(&offer("0.2.0", &href, &h, 10), "0.1.0").is_none(),
                "{href}"
            );
        }
        // A hash that is none, no size, too large.
        assert!(package(&offer("0.2.0", &good, "zz", 10), "0.1.0").is_none());
        assert!(package(&offer("0.2.0", &good, &h, 0), "0.1.0").is_none());
        assert!(package(&offer("0.2.0", &good, &h, MAX_SIZE + 1), "0.1.0").is_none());
    }

    /// A server that answers every request with `answer(n)`, `n` counting
    /// requests; says how many there were.
    async fn server(
        answer: impl Fn(usize) -> Vec<Vec<u8>> + Send + Sync + 'static,
        pause: Duration,
    ) -> (String, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        let answer = Arc::new(answer);
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                let n = count.fetch_add(1, Ordering::SeqCst);
                let answer = answer.clone();
                tokio::spawn(async move {
                    let mut request = vec![0u8; 4096];
                    let got = s.read(&mut request).await.unwrap_or(0);
                    request.truncate(got);
                    // Nothing that tells who is asking.
                    let text = String::from_utf8_lossy(&request).to_ascii_lowercase();
                    assert!(!text.contains("cookie") && !text.contains("authorization"));
                    for piece in answer(n) {
                        if s.write_all(&piece).await.is_err() {
                            return;
                        }
                        tokio::time::sleep(pause).await;
                    }
                });
            }
        });
        (address, asked)
    }

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("schatter-update-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn pkg(body: &[u8], size: u64) -> Package {
        Package {
            version: "0.2.0".into(),
            origin: String::new(),
            path: format!("/desktop/{}", file_name("0.2.0")),
            host: "127.0.0.1".into(),
            sha256: sha(body),
            size,
        }
    }

    async fn get(
        address: &str,
        p: &Package,
        to: &Path,
        idle: Duration,
    ) -> (Result<(), String>, Vec<u8>) {
        let mut parts = Vec::new();
        let r = download(p, address, to, idle, Duration::from_secs(10), &mut |n| {
            parts.push(n)
        })
        .await;
        (r, parts)
    }

    #[tokio::test]
    async fn a_package_is_loaded_whole_and_checked() {
        let body: Vec<u8> = (0..200_000u32).map(|i| (i * 7) as u8).collect();
        let b = body.clone();
        let (address, _) = server(
            move |_| {
                vec![
                    format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", b.len()).into_bytes(),
                    b[..100_000].to_vec(),
                    b[100_000..].to_vec(),
                ]
            },
            Duration::from_millis(10),
        )
        .await;
        let dir = scratch("whole");
        let to = dir.join("package");
        let p = pkg(&body, body.len() as u64);
        let (r, parts) = get(&address, &p, &to, Duration::from_secs(5)).await;
        assert_eq!(r, Ok(()));
        assert_eq!(std::fs::read(&to).unwrap(), body);
        assert_eq!(parts.last(), Some(&100));
        assert!(parts.windows(2).all(|w| w[0] < w[1]));
        assert!(intact(&p, &to));
        // Changed after it was checked: no longer intact.
        let mut changed = body.clone();
        changed[5] ^= 1;
        std::fs::write(&to, &changed).unwrap();
        assert!(!intact(&p, &to));
        // A file that is there is not written over, nor removed.
        std::fs::write(&to, b"mine").unwrap();
        let (r, _) = get(&address, &p, &to, Duration::from_secs(5)).await;
        assert!(r.is_err());
        assert_eq!(std::fs::read(&to).unwrap(), b"mine");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_server_that_lies_leaves_nothing_behind() {
        let body = b"the real package".to_vec();
        let dir = scratch("lies");
        let to = dir.join("package");
        let fail = |answer: Vec<Vec<u8>>, p: Package, idle: Duration| {
            let to = to.clone();
            async move {
                let (address, _) = server(move |_| answer.clone(), Duration::from_millis(5)).await;
                let (r, _) = get(&address, &p, &to, idle).await;
                assert!(r.is_err(), "{r:?}");
                assert!(!to.exists(), "a file was left behind");
            }
        };
        let head =
            |n: usize| format!("HTTP/1.1 200 OK\r\nContent-Length: {n}\r\n\r\n").into_bytes();
        // Another body under the hash that was named.
        fail(
            vec![head(body.len()), b"another package!".to_vec()],
            pkg(&body, body.len() as u64),
            Duration::from_secs(5),
        )
        .await;
        // Shorter than named.
        fail(
            vec![head(4), body[..4].to_vec()],
            pkg(&body, body.len() as u64),
            Duration::from_secs(5),
        )
        .await;
        // A body without end: cut at the size named.
        fail(
            vec![
                b"HTTP/1.1 200 OK\r\n\r\n".to_vec(),
                vec![b'x'; 1 << 20],
                vec![b'x'; 1 << 20],
            ],
            pkg(&body, body.len() as u64),
            Duration::from_secs(5),
        )
        .await;
        // Says it is longer than named.
        fail(
            vec![head(1 << 20)],
            pkg(&body, body.len() as u64),
            Duration::from_secs(5),
        )
        .await;
        // Silent after its head.
        fail(
            vec![head(body.len()), Vec::new()],
            pkg(&body, body.len() as u64),
            Duration::from_millis(200),
        )
        .await;
        // Sent elsewhere: a redirect is not followed.
        fail(
            vec![b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/x\r\nContent-Length: 0\r\n\r\n".to_vec()],
            pkg(&body, body.len() as u64),
            Duration::from_secs(5),
        )
        .await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_appimage_is_put_in_place_only_if_it_is_whole_and_one() {
        let dir = scratch("install");
        let own = "0.1.0";
        let current = dir.join(file_name(own));
        std::fs::write(&current, b"old").unwrap();
        let place = Place::AppImage(current.clone());
        let try_one = |data: &[u8], said: &[u8]| {
            std::fs::write(place.file(), data).unwrap();
            let p = Package {
                version: "0.2.0".into(),
                origin: String::new(),
                path: String::new(),
                host: String::new(),
                sha256: sha(said),
                size: data.len() as u64,
            };
            install(&p, &place, own, &[])
        };
        // Not an AppImage: refused, and what was loaded is gone.
        let script = b"#!/bin/sh\necho schatter-native 0.2.0\n";
        assert!(try_one(script, script).is_err());
        assert!(!place.file().exists());
        // Changed after it was loaded.
        let image = b"\x7fELF\x02\x01\x01\x00AI\x02 and the rest";
        assert!(try_one(image, b"something else").is_err());
        assert!(!place.file().exists());
        // An AppImage that is no program here says no version: refused.
        assert!(try_one(image, image).is_err());
        assert!(!place.file().exists());
        assert_eq!(std::fs::read(&current).unwrap(), b"old");

        // Put in place: under the new version's name, the old one gone.
        std::fs::write(place.file(), b"new").unwrap();
        let dest = put_in_place(&place.file(), &current, own, "0.2.0").unwrap();
        assert_eq!(dest, dir.join(file_name("0.2.0")));
        assert!(!current.exists());
        assert_eq!(std::fs::read(&dest).unwrap(), b"new");
        // One the person named keeps its name.
        let mine = dir.join("Schatter.AppImage");
        std::fs::write(&mine, b"old").unwrap();
        std::fs::write(place.file(), b"newer").unwrap();
        assert_eq!(
            put_in_place(&place.file(), &mine, "0.2.0", "0.3.0").unwrap(),
            mine
        );
        assert_eq!(std::fs::read(&mine).unwrap(), b"newer");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn the_new_program_is_asked_its_version_and_given_an_end() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("version");
        let run = |name: &str, body: &str, wait: Duration| {
            let path = dir.join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            let started = std::time::Instant::now();
            let said = says_version(&path, wait);
            (said, started.elapsed())
        };
        let (said, _) = run(
            "says",
            "echo \"schatter-native $1 0.2.0\" | sed 's/--version //'",
            Duration::from_secs(10),
        );
        assert_eq!(said.as_deref(), Some("schatter-native 0.2.0"));
        // One that never ends, one that talks without end, one that fails.
        let (said, took) = run("hangs", "sleep 30", Duration::from_millis(500));
        assert!(said.is_none() && took < Duration::from_secs(5));
        let (said, took) = run("talks", "yes", Duration::from_millis(500));
        assert!(said.is_none() && took < Duration::from_secs(5));
        let (said, _) = run(
            "fails",
            "echo schatter-native 0.2.0; exit 1",
            Duration::from_secs(10),
        );
        assert!(said.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
