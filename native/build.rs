//! The words of the window come from where the web client keeps them
//! (`client/src/locales/<language>/*.ts`), so that both say the same thing
//! in the same languages; words only this program needs are in
//! `locales/<language>.ts`, in the same form. Each file is one object of
//! `'key': 'text'` pairs (either quote); this reads that much TypeScript and no more, and
//! writes the tables into `words.rs`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

const LANGUAGES: [&str; 2] = ["en", "de"];

fn main() {
    let here = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets this"));
    let client = here.join("../client/src/locales");
    let mut out = String::new();
    for language in LANGUAGES {
        let mut words = BTreeMap::new();
        let shared = client.join(language);
        println!("cargo:rerun-if-changed={}", shared.display());
        let mut files: Vec<PathBuf> = std::fs::read_dir(&shared)
            .unwrap_or_else(|e| panic!("{}: {e}", shared.display()))
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "ts"))
            .filter(|p| p.file_name().is_some_and(|n| n != "index.ts"))
            .collect();
        files.sort();
        let own = here.join("locales").join(format!("{language}.ts"));
        println!("cargo:rerun-if-changed={}", own.display());
        files.push(own);
        for file in files {
            read(&file, &mut words);
        }
        let name = language.to_uppercase();
        let _ = writeln!(out, "pub static {name}: &[(&str, &str)] = &[");
        for (key, text) in &words {
            let _ = writeln!(out, "    ({key:?}, {text:?}),");
        }
        let _ = writeln!(out, "];");
    }
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets this"));
    std::fs::write(out_dir.join("words.rs"), out).expect("words.rs written");
    icons(&here, &out_dir);
    resources(&here, &out_dir);
    build_id(&here);
    let emoji = here.join("../client/src/data/emoji.json");
    println!("cargo:rerun-if-changed={}", emoji.display());
    std::fs::copy(&emoji, out_dir.join("emoji.json")).expect("emoji.json copied");
}

/// Which build this is, for Settings → About, found as the web client
/// finds its own (`client/vite.config.ts`): a `build-id` file where a
/// package brings one, else the commit, else just "native".
fn build_id(here: &Path) {
    println!("cargo:rerun-if-changed={}", here.join("build-id").display());
    println!(
        "cargo:rerun-if-changed={}",
        here.join("../.git/HEAD").display()
    );
    let from_file = std::fs::read_to_string(here.join("build-id")).ok();
    let from_git = std::process::Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .current_dir(here)
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok());
    let id = [from_file, from_git]
        .into_iter()
        .flatten()
        .map(|id| id.trim().to_owned())
        .find(|id| {
            !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_alphanumeric())
        })
        .unwrap_or_else(|| "native".to_owned());
    println!("cargo:rustc-env=SCHATTER_BUILD={id}");
}

/// On Windows, the program's resources: its icon as number 1, where the
/// window and Explorer take it from (`src/icon.rs`), what the file's
/// properties and the task manager say of it (its name and version), and
/// its manifest (`packaging/windows/schatter.manifest`: it draws at each
/// monitor's scale, per-monitor DPI aware from the start).
/// `packaging/windows/schatter.ico` is `desktop/icons/app.png` in the
/// sizes Windows asks for:
///   convert ../desktop/icons/app.png -define icon:auto-resize=256,128,64,48,32,24,16 packaging/windows/schatter.ico
fn resources(here: &Path, out_dir: &Path) {
    let ico = here.join("packaging/windows/schatter.ico");
    let manifest = here.join("packaging/windows/schatter.manifest");
    println!("cargo:rerun-if-changed={}", ico.display());
    println!("cargo:rerun-if-changed={}", manifest.display());
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let var = |name: &str| std::env::var(name).expect("cargo sets this");
    let version = var("CARGO_PKG_VERSION");
    let numbers = format!(
        "{},{},{},0",
        var("CARGO_PKG_VERSION_MAJOR"),
        var("CARGO_PKG_VERSION_MINOR"),
        var("CARGO_PKG_VERSION_PATCH")
    );
    // VS_FF_PRERELEASE where the version says so (`0.1.0-rc.2`).
    let flags = if var("CARGO_PKG_VERSION_PRE").is_empty() {
        "0x0L"
    } else {
        "0x2L"
    };
    // In a resource script a backslash in a string is doubled.
    let ico = ico.to_string_lossy().replace('\\', "\\\\");
    let manifest = manifest.to_string_lossy().replace('\\', "\\\\");
    // The manifest is resource 1 of type 24 (RT_MANIFEST), which Windows
    // reads as the program starts.
    let rc = format!(
        r#"1 ICON "{ico}"
1 24 "{manifest}"
1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEFLAGSMASK 0x3fL
FILEFLAGS {flags}
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "Schatter"
      VALUE "FileDescription", "Schatter"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "schatter-native"
      VALUE "LegalCopyright", "AGPL-3.0-or-later"
      VALUE "OriginalFilename", "schatter-native.exe"
      VALUE "ProductName", "Schatter"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    let file = out_dir.join("schatter.rc");
    std::fs::write(&file, rc).expect("schatter.rc written");
    embed_resource::compile(&file, embed_resource::NONE)
        .manifest_optional()
        .expect("the resources compile");
}

/// The icons of the web client (`components/Icon.svelte`): one path each
/// on a grid of 24, drawn with a line of 1.6. Written out as SVG for Rune,
/// which draws each in the colour it is given (`currentColor`: a colour
/// named here would be drawn as named).
fn icons(here: &Path, out_dir: &Path) {
    let source = here.join("../client/src/components/Icon.svelte");
    println!("cargo:rerun-if-changed={}", source.display());
    let text =
        std::fs::read_to_string(&source).unwrap_or_else(|e| panic!("{}: {e}", source.display()));
    let start = text.find("const paths = {").expect("the icons' paths");
    let end = start
        + text[start..]
            .find("} as const")
            .expect("the end of the paths");
    let mut out = String::from("pub static ICONS: &[rune::Icon] = &[\n");
    // One icon to a line, `name: 'path',`; or, where the path is long, the
    // name on a line and the path on the next, as the formatter puts it.
    let mut lines = Vec::new();
    let mut named: Option<String> = None;
    for line in text[start..end].lines().skip(1) {
        let line = line.trim();
        match named.take() {
            Some(name) if line.starts_with('\'') => lines.push(format!("{name} {line}")),
            _ if line.ends_with(':') && !line.contains(' ') => named = Some(line.to_owned()),
            _ => lines.push(line.to_owned()),
        }
    }
    for line in &lines {
        let Some((name, path)) = line.split_once(": '") else {
            continue;
        };
        let name = name.trim_matches('\'');
        let path = path.trim_end_matches(',').trim_end_matches('\'');
        let svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.6\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"{path}\"/></svg>"
        );
        let _ = writeln!(out, "    rune::Icon::svg({name:?}, {svg:?}),");
    }
    // Drawn only here: the web client's check boxes are the browser's, and
    // these it took out once it drew them nowhere (where it had them).
    for (name, path) in [
        ("check", "M5 12.5l4.5 4.5L19 7.5"),
        (
            "link",
            "M10 14a4 4 0 0 0 5.7 0l3-3A4 4 0 0 0 13 5.3l-1 1M14 10a4 4 0 0 0-5.7 0l-3 3A4 4 0 0 0 11 18.7l1-1",
        ),
        ("crown", "M4 18.5h16M4.5 18.5 3 8l5 4 4-7 4 7 5-4-1.5 10.5"),
        (
            "shield",
            "M12 3l8 3v6c0 4.5-3.4 8-8 9-4.6-1-8-4.5-8-9V6l8-3z",
        ),
        (
            "retry",
            "M4 12a8 8 0 0 1 13.7-5.6L20 9M20 4v5h-5M20 12a8 8 0 0 1-13.7 5.6L4 15M4 20v-5h5",
        ),
        ("signal", "M5 19v-3M10 19v-7M15 19V8M20 19V4"),
        // The player's (`ui/film.rs`): pause, and a sound turned off.
        ("pause", "M8 5v14M16 5v14"),
        ("speaker-off", "M11 5 6 9H3v6h3l5 4V5zM16 9l5 6M21 9l-5 6"),
        (
            "key",
            "M14 9a4.5 4.5 0 1 1-4.2 6.1L3 15v-3h3v-2h3l.9-.9A4.5 4.5 0 0 1 14 9zM15.5 12.5v.1",
        ),
        // The file browser's folders (`ui/dialogs.rs`).
        (
            "folder",
            "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7z",
        ),
        (
            "logout",
            "M10 4H6a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h4M15 8l4 4-4 4M19 12H9",
        ),
    ] {
        if !out.contains(&format!("svg({name:?},")) {
            let svg = format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.6\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"{path}\"/></svg>"
            );
            let _ = writeln!(out, "    rune::Icon::svg({name:?}, {svg:?}),");
        }
    }
    out.push_str("];\n");
    std::fs::write(out_dir.join("icons.rs"), out).expect("icons.rs written");
}

/// The string literals of a file, in order, and whether a `:` follows each.
fn read(file: &Path, words: &mut BTreeMap<String, String>) {
    let text = std::fs::read_to_string(file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    let mut literals: Vec<(String, bool)> = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                let mut last = ' ';
                for c in chars.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
            }
            '\'' | '"' => {
                let quote = c;
                let mut s = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '\\' => match chars.next() {
                            Some('n') => s.push('\n'),
                            Some(other) => s.push(other),
                            None => break,
                        },
                        c if c == quote => break,
                        c => s.push(c),
                    }
                }
                while chars.peek().is_some_and(|c| c.is_whitespace()) {
                    chars.next();
                }
                let key = chars.peek() == Some(&':');
                literals.push((s, key));
            }
            _ => {}
        }
    }
    let mut it = literals.into_iter();
    while let Some((key, is_key)) = it.next() {
        if !is_key {
            continue;
        }
        match it.next() {
            Some((value, false)) => {
                let twice = words.insert(key.clone(), value).is_some();
                assert!(!twice, "{}: {key} is there twice", file.display());
            }
            _ => panic!("{}: {key} has no text", file.display()),
        }
    }
}
