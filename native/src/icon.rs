//! The program's icon: the mark, as the web client's favicon and the
//! desktop app have it (`desktop/icons/app.png`, drawn by
//! `desktop/icons.mjs`).
//!
//! Where a desktop finds it: on Windows in the program's own resources
//! (`build.rs`, with `packaging/windows/schatter.ico`), where the window's
//! icon is taken from. On Linux by the window's app id, which names a
//! desktop entry (Wayland, and the docks of X11), and in the window's
//! `_NET_WM_ICON` (other window managers of X11). An AppImage brings its
//! entry inside, where no desktop looks; so the program writes its own, as
//! the desktop app does.

/// The window's app id; on X11 its `WM_CLASS`. The desktop entry is named
/// after it and names it as `StartupWMClass`.
pub const APP_ID: &str = "schatter-native";

const MARK: &[u8] = include_bytes!("../../desktop/icons/app.png");
/// The identity's file type, for a desktop that reads `mime/packages`.
#[cfg(target_os = "linux")]
const MIME: &[u8] = include_bytes!("../packaging/linux/schatter-native.mime.xml");

/// The mark as the PNG file the desktop app has (a file for what wants
/// one: the picture beside a Windows toast).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn png() -> &'static [u8] {
    MARK
}

/// The mark as a picture of `side` pixels a side, for the window to show
/// (the web client's `/favicon.svg` above its first question).
pub fn mark(side: u32) -> Option<rune::Pixels> {
    let mark = image::load_from_memory_with_format(MARK, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    let small = image::imageops::resize(&mark, side, side, image::imageops::FilterType::Lanczos3);
    let pixels = rune::Pixels::new();
    pixels.set(side, side, small.into_raw());
    Some(pixels)
}

/// Writes the desktop entry and the icon it names under
/// `$XDG_DATA_HOME` (`~/.local/share`), unless they are there as they
/// should be. Errors only say so: the program works without them.
#[cfg(target_os = "linux")]
pub fn install() {
    let Some(data) = std::env::var_os("XDG_DATA_HOME")
        .filter(|d| !d.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".local/share"))
        })
    else {
        return;
    };
    // An AppImage is mounted somewhere new on every start: the entry
    // starts the image, and the icon is a copy outside it.
    let Some(exec) = std::env::var_os("APPIMAGE")
        .filter(|p| !p.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::current_exe().ok())
    else {
        return;
    };
    // A package (deb, rpm, the tarball unpacked into a prefix) brought its
    // own entry to where desktops look: nothing to write then, and nothing
    // left behind once the package is taken away.
    if std::env::var_os("APPIMAGE").is_none_or(|p| p.is_empty())
        && packaged(&exec, &data, std::env::var_os("XDG_DATA_DIRS"))
    {
        return;
    }
    let icon = data.join("icons").join(format!("{APP_ID}.png"));
    let file = data.join("applications").join(format!("{APP_ID}.desktop"));
    let mime = data.join("mime/packages").join(format!("{APP_ID}.xml"));
    let want = entry(&exec.to_string_lossy(), &icon.to_string_lossy());
    let fresh = std::fs::read_to_string(&file).is_ok_and(|have| have == want)
        && std::fs::read(&icon).is_ok_and(|have| have == MARK)
        && std::fs::read(&mime).is_ok_and(|have| have == MIME);
    if fresh {
        return;
    }
    let written = (|| -> std::io::Result<()> {
        std::fs::create_dir_all(data.join("icons"))?;
        std::fs::create_dir_all(data.join("applications"))?;
        std::fs::create_dir_all(data.join("mime/packages"))?;
        std::fs::write(&icon, MARK)?;
        std::fs::write(&mime, MIME)?;
        std::fs::write(&file, &want)
    })();
    if let Err(e) = written {
        eprintln!("could not write {}: {e}", file.display());
        return;
    }
    // The desktop learns the identity's file type from what it made of
    // the folder (once, while this waits; without the tool it does not).
    let _ = std::process::Command::new("update-mime-database")
        .arg(data.join("mime"))
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

/// Whether the program at `exec` lies in a prefix (`<prefix>/bin`) whose
/// `share` desktops read (`dirs`, which is `$XDG_DATA_DIRS`, or `data`,
/// the user's own) and which has the entry.
#[cfg(target_os = "linux")]
fn packaged(
    exec: &std::path::Path,
    data: &std::path::Path,
    dirs: Option<std::ffi::OsString>,
) -> bool {
    let Some(share) = exec
        .parent()
        .and_then(|bin| bin.parent())
        .map(|prefix| prefix.join("share"))
    else {
        return false;
    };
    let dirs = dirs
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let read = std::env::split_paths(&dirs)
        .take(64)
        .chain([data.to_owned()])
        .any(|dir| dir.components().eq(share.components()));
    read && share
        .join("applications")
        .join(format!("{APP_ID}.desktop"))
        .is_file()
}

/// The desktop entry: `packaging/linux/schatter-native.desktop`, with the
/// program and the icon where they are.
#[cfg(target_os = "linux")]
fn entry(exec: &str, icon: &str) -> String {
    // A path in Exec is quoted, and in quotes ", `, $ and \ are escaped.
    let mut quoted = String::from("\"");
    for c in exec.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('"');
    // A line break in a path would end the entry's line.
    let quoted = quoted.replace(['\n', '\r'], " ");
    let icon = icon.replace(['\n', '\r'], " ");
    format!(
        "[Desktop Entry]\nType=Application\nName=Schatter\nComment=Self-hosted voice and text chat\nExec={quoted} %U\nIcon={icon}\nCategories=Network;Chat;InstantMessaging;\nTerminal=false\nMimeType=application/x-schatter-identity;\nStartupWMClass={APP_ID}\n"
    )
}

/// Gives this program's windows the mark as their `_NET_WM_ICON`, in the
/// sizes a window manager of X11 asks for. Nothing on Wayland, where the
/// app id is all.
///
/// The window is marked with `_NET_WM_PID`: the windows of this process are
/// found by that, among the root's children and theirs (a window manager
/// puts a frame around each), and no deeper.
#[cfg(target_os = "linux")]
pub fn set() {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, PropMode};
    use x11rb::wrapper::ConnectionExt as _;

    let Some(pixels) = pixels() else {
        return;
    };
    let pid = std::process::id();
    let set = || -> Option<usize> {
        let (conn, screen) = x11rb::connect(None).ok()?;
        let root = conn.setup().roots.get(screen)?.root;
        let atom = |name: &[u8]| -> Option<u32> {
            Some(conn.intern_atom(false, name).ok()?.reply().ok()?.atom)
        };
        let (icon, wm_pid) = (atom(b"_NET_WM_ICON")?, atom(b"_NET_WM_PID")?);
        let mut level = vec![root];
        let mut found = 0;
        for _ in 0..3 {
            let mut next = Vec::new();
            for parent in level {
                let Some(tree) = conn.query_tree(parent).ok().and_then(|c| c.reply().ok()) else {
                    continue;
                };
                for child in tree.children {
                    let theirs = conn
                        .get_property(false, child, wm_pid, AtomEnum::CARDINAL, 0, 1)
                        .ok()
                        .and_then(|c| c.reply().ok())
                        .and_then(|r| r.value32().and_then(|mut v| v.next()));
                    if theirs == Some(pid) {
                        conn.change_property32(
                            PropMode::REPLACE,
                            child,
                            icon,
                            AtomEnum::CARDINAL,
                            &pixels,
                        )
                        .ok()?;
                        found += 1;
                    } else if next.len() < 4096 {
                        next.push(child);
                    }
                }
            }
            level = next;
        }
        conn.flush().ok()?;
        Some(found)
    };
    if set().is_none() {
        eprintln!("the window's icon could not be set");
    }
}

/// `_NET_WM_ICON`: for each size its width, its height, and its pixels as
/// ARGB, a row after another.
#[cfg(target_os = "linux")]
fn pixels() -> Option<Vec<u32>> {
    let mark = image::load_from_memory_with_format(MARK, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    let mut out = Vec::new();
    for size in [16u32, 32, 48, 64, 128] {
        let small =
            image::imageops::resize(&mark, size, size, image::imageops::FilterType::Lanczos3);
        out.extend([size, size]);
        out.extend(small.pixels().map(|p| {
            let [r, g, b, a] = p.0;
            u32::from_be_bytes([a, r, g, b])
        }));
    }
    Some(out)
}

/// Whether a window can be seen through on this desktop at all (Clear
/// glass). Under Wayland every window is put together by the desktop,
/// and so on Windows. Under X11 only where a compositing manager runs (it
/// holds `_NET_WM_CM_S<screen>`): without one, what should show through
/// is black.
pub fn see_through() -> bool {
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty()) {
            return true;
        }
        use x11rb::protocol::xproto::ConnectionExt;
        let composed = || -> Option<bool> {
            let (conn, screen) = x11rb::connect(None).ok()?;
            let name = format!("_NET_WM_CM_S{screen}");
            let atom = conn
                .intern_atom(false, name.as_bytes())
                .ok()?
                .reply()
                .ok()?
                .atom;
            let owner = conn.get_selection_owner(atom).ok()?.reply().ok()?.owner;
            Some(owner != x11rb::NONE)
        };
        composed().unwrap_or(false)
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn the_entry_quotes_the_path_and_names_the_app_id() {
        let e = entry("/opt/my \"apps\"/$x\nschatter", "/home/a/icon.png");
        assert!(
            e.contains("Exec=\"/opt/my \\\"apps\\\"/\\$x schatter\" %U\n"),
            "{e}"
        );
        assert!(e.contains("StartupWMClass=schatter-native\n"));
        assert!(e.contains(" %U\n") && e.contains("MimeType=application/x-schatter-identity;\n"));
        assert_eq!(e.lines().count(), 10);
    }

    #[test]
    fn a_package_s_own_entry_is_found_only_where_desktops_read() {
        let root = std::env::temp_dir().join(format!("schatter-icon-{}", std::process::id()));
        let (usr, home) = (root.join("usr"), root.join("home/.local/share"));
        let exec = usr.join("bin").join(APP_ID);
        let dirs = |d: &std::path::Path| Some(d.as_os_str().to_owned());
        std::fs::create_dir_all(usr.join("share/applications")).expect("a directory");
        // No entry there yet.
        assert!(!packaged(&exec, &home, dirs(&usr.join("share"))));
        std::fs::write(
            usr.join("share/applications/schatter-native.desktop"),
            "[Desktop Entry]\n",
        )
        .expect("an entry");
        assert!(packaged(&exec, &home, dirs(&usr.join("share"))));
        // Unpacked into the user's own prefix.
        assert!(packaged(&exec, &usr.join("share"), None));
        // Unpacked somewhere no desktop reads: the program writes its own.
        assert!(!packaged(&exec, &home, None));
        assert!(!packaged(&exec, &home, dirs(&root.join("opt/share"))));
        assert!(!packaged(std::path::Path::new("/"), &home, None));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_mark_comes_in_every_size() {
        let p = pixels().expect("the mark decodes");
        let sizes: u32 = [16u32, 32, 48, 64, 128].iter().map(|s| 2 + s * s).sum();
        assert_eq!(p.len(), sizes as usize);
        assert_eq!((p[0], p[1]), (16, 16));
        // The middle of the mark is ink and opaque; its corner clear.
        let at = |x: usize, y: usize| p[2 + y * 16 + x];
        assert_eq!(at(0, 0) >> 24, 0);
        assert_eq!(at(8, 8) >> 24, 0xff);
    }
}
