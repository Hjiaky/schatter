//! What the pointer leaves behind on Wayland: a message row's hover fill
//! and toolbar show while the pointer is over the row and are gone once it
//! has moved on, with no other input and nothing arriving to cause a
//! frame. On X11 the change is drawn as a train of frames. On Wayland Rune
//! asked for no frame after the first of a motion, and the fade stopped
//! there until the window's clock woke it, up to a second later: a row the
//! pointer had left kept its toolbar, part faded (change 4 of
//! `../third_party/rune`, which this found). Before the change five to
//! seven of the 47 pictures here were wrong in each run; it looks many
//! times because one move shows it about one time in six.
//!
//! A real server, one member who wrote twenty lines in `general`, and the
//! program as a Wayland client of a headless Sway (pixman, no graphics
//! card), its pointer a virtual one (`wayland-input.py`, whose FIFO is
//! `HOVER_WL_CTL`); the screen is read with `grim`. Run by `./wayland.sh`.
//!
//! The picture of the window with the pointer off the list, and with the
//! pointer at rest over each of some rows (each reached from off the list),
//! are taken first. A row's picture must differ from the bare one in one
//! band of lines, which holds the pointer: the row's fill, and its toolbar
//! riding its top edge. Then the pointer goes from row to row, quickly and
//! slowly, off the list and back, and after each move and a second of
//! nothing the screen must be exactly the picture of where it stands (but
//! for the pointer itself, which the pictures hold). Last,
//! a message arrives as the pointer moves, which moves the rows: then the
//! screen must differ from the one with the pointer off the list, taken
//! after, in one band holding the pointer and nowhere else.

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use clap::Parser;
use schatter_core::wire::{Action, Frame};
use schatter_core::{Event, Identity, Options, Session};
use schatter_server::Server;
use schatter_server::config::Config;
use tokio::sync::mpsc;

/// Where the pointer is put on the list: past the end of the short lines
/// and short of the toolbar, so it is over a row and over nothing in it.
const X: u32 = 900;
/// Off the list: the chat's header, which has nothing that hovers there.
const OFF: (u32, u32) = (900, 20);
/// A second of nothing after a move: the fade is long over by then.
const SETTLE: Duration = Duration::from_secs(1);

fn wl(line: &str) {
    let fifo = std::env::var_os("HOVER_WL_CTL").expect("HOVER_WL_CTL: run ./wayland.sh");
    let mut fifo = std::fs::OpenOptions::new()
        .write(true)
        .open(fifo)
        .expect("the input helper's FIFO");
    writeln!(fifo, "{line}").expect("a line to the input helper");
}

fn point(x: u32, y: u32) {
    wl(&format!("move {x} {y}"));
}

/// The pointer from one place to another through `steps` places between,
/// `gap` apart: a hand, not a jump.
fn glide(from: (u32, u32), to: (u32, u32), steps: u32, gap: Duration) {
    for k in 1..=steps {
        let at =
            |a: u32, b: u32| (a as i64 + (b as i64 - a as i64) * k as i64 / steps as i64) as u32;
        point(at(from.0, to.0), at(from.1, to.1));
        std::thread::sleep(gap);
    }
}

/// The output as it is now.
fn shot(dir: &Path, name: &str) -> image::RgbaImage {
    let path = dir.join(format!("{name}.png"));
    let status = Command::new("grim").arg(&path).status().expect("grim runs");
    assert!(status.success(), "grim failed");
    image::open(&path).expect("grim's picture").to_rgba8()
}

/// The lines (y) where two pictures differ. The pointer is in grim's
/// pictures (the headless output draws it into the screen), always at `X`:
/// the columns around it are not compared. A row's fill spans the list.
fn differing(a: &image::RgbaImage, b: &image::RgbaImage) -> Vec<u32> {
    assert_eq!(a.dimensions(), b.dimensions(), "the output changed size");
    let pointer = X.saturating_sub(16)..X + 48;
    (0..a.height())
        .filter(|&y| {
            (0..a.width()).any(|x| !pointer.contains(&x) && a.get_pixel(x, y) != b.get_pixel(x, y))
        })
        .collect()
}

/// Whether two pictures are the same but for the pointer.
fn same(a: &image::RgbaImage, b: &image::RgbaImage) -> bool {
    differing(a, b).is_empty()
}

/// The runs of consecutive lines, as (first, last).
fn bands(lines: &[u32]) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::new();
    for &y in lines {
        match out.last_mut() {
            Some(last) if y == last.1 + 1 => last.1 = y,
            _ => out.push((y, y)),
        }
    }
    out
}

/// How the screen differs from `want`, if it does; and whether it still
/// does three seconds later, with nothing done in between.
async fn unlike(dir: &Path, name: &str, want: &image::RgbaImage) -> Option<String> {
    let now = shot(dir, name);
    if same(&now, want) {
        return None;
    }
    let lines = bands(&differing(&now, want));
    tokio::time::sleep(Duration::from_secs(3)).await;
    let later = shot(dir, &format!("{name}-later"));
    let lasts = if same(&later, want) {
        "right 3 s later"
    } else {
        "still 3 s later"
    };
    Some(format!("differs in lines {lines:?}, {lasts}"))
}

/// What is wrong with `now` as the picture of a row hovered at `y`, the
/// bare picture being `bare`: nothing if it differs in one band that
/// holds `y`.
fn one_band_at(now: &image::RgbaImage, bare: &image::RgbaImage, y: u32) -> Option<String> {
    let b = bands(&differing(now, bare));
    match b.as_slice() {
        [] => Some(format!("nothing hovered at y {y}")),
        [(first, last)] if (*first..=*last).contains(&y) => None,
        _ => Some(format!("pointer at y {y}, changed lines {b:?}")),
    }
}

/// The program, and what it prints with `--trace`.
struct App {
    child: Child,
    lines: Receiver<String>,
    /// Frames drawn, as the last `TRACE drawn` line (once a second) said.
    frames: u64,
}

impl App {
    fn start(args: &[&str], dir: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_schatter-native"))
            .args(args)
            .arg("--trace")
            .env("SCHATTER_NATIVE_DIR", dir)
            .env("SCHATTER_AUDIO", "null")
            .env_remove("DISPLAY")
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("the program starts");
        let stdout = child.stdout.take().unwrap();
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stdout)
                .lines()
                .map_while(Result::ok)
            {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            lines,
            frames: 0,
        }
    }

    fn expect(&mut self, what: &str) {
        let deadline = Instant::now() + Duration::from_secs(60);
        while Instant::now() < deadline {
            if let Ok(line) = self.lines.recv_timeout(Duration::from_millis(100))
                && line == what
            {
                return;
            }
        }
        panic!("the program never said: {what}");
    }

    /// Lines since last asked: the count of frames is taken from them, the
    /// rest dropped so that they do not pile up.
    fn drain(&mut self) {
        while let Ok(line) = self.lines.try_recv() {
            if let Some(n) = line
                .strip_prefix("TRACE drawn frames=")
                .and_then(|rest| rest.split(' ').next())
                .and_then(|n| n.parse().ok())
            {
                self.frames = n;
            }
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A member who writes what it is told and reads what comes.
async fn writer(session: Session, mut todo: mpsc::UnboundedReceiver<(String, String)>) {
    let mut session = session;
    loop {
        tokio::select! {
            asked = todo.recv() => match asked {
                Some((channel, text)) => { let _ = session.say(&channel, &text, None).await; }
                None => break,
            },
            event = session.next() => if event.is_none() { break },
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a headless Sway, grim and wayland-input.py: run ./wayland.sh"]
async fn the_hover_leaves_nothing_behind() {
    let scratch = std::env::temp_dir().join(format!("schatter-hover-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    let shots: PathBuf =
        std::env::var_os("HOVER_SHOTS").map_or_else(|| scratch.join("shots"), PathBuf::from);
    std::fs::create_dir_all(&shots).unwrap();
    let data = scratch.join("server");
    std::fs::create_dir_all(&data).unwrap();

    // ---- a server, an owner and a member who writes
    let args = [
        "schatter".to_owned(),
        "--listen=127.0.0.1:0".to_owned(),
        "--voice-port=0".to_owned(),
        "--voice-ip=127.0.0.1".to_owned(),
        format!("--data-dir={}", data.display()),
        "--guest-mode=off".to_owned(),
        "--max-connects-per-minute=0".to_owned(),
        "--max-connections-per-ip=0".to_owned(),
    ];
    let server = Server::bind(Config::parse_from(args)).await.unwrap();
    let url = format!("http://{}", server.addr);
    let claim = server
        .claim_token
        .clone()
        .expect("a new server has a claim");
    let (_stop, stopped) = tokio::sync::oneshot::channel::<()>();
    tokio::spawn(async move {
        let _ = server
            .serve(async {
                let _ = stopped.await;
            })
            .await;
    });
    let olivia = Identity::generate("Olivia").unwrap();
    let mut options = Options::new(&url);
    options.claim = Some(claim);
    let (mut owner, ready) = Session::connect(&olivia, &options).await.unwrap();
    let general = ready
        .channels
        .iter()
        .find(|c| c.name == "general")
        .map(|c| c.id.clone())
        .expect("a general channel");
    owner
        .act(&Action::InviteCreate {
            max_uses: None,
            expires_in: None,
        })
        .await
        .unwrap();
    let invite = loop {
        match tokio::time::timeout(Duration::from_secs(20), owner.next()).await {
            Ok(Some(Event::Frame(Frame::Invite { code }))) => break code,
            Ok(Some(_)) => {}
            _ => panic!("no invite"),
        }
    };
    tokio::spawn(async move { while owner.next().await.is_some() {} });
    let ben = Identity::generate("Ben").unwrap();
    let mut options = Options::new(&url);
    options.invite = Some(invite.clone());
    let (session, _) = Session::connect(&ben, &options).await.unwrap();
    let (say, todo) = mpsc::unbounded_channel();
    tokio::spawn(writer(session, todo));
    // Eight at once, then two a second: what the server lets a member.
    for i in 0..20 {
        say.send((general.clone(), format!("line {i} of the harbour log")))
            .unwrap();
        if i >= 6 {
            tokio::time::sleep(Duration::from_millis(600)).await;
        }
    }
    tokio::time::sleep(Duration::from_secs(2)).await;

    // ---- the program, in general, the pointer off the list
    point(OFF.0, OFF.1);
    let dir = scratch.join("app");
    std::fs::create_dir_all(&dir).unwrap();
    let mut app = App::start(
        &["--address", &url, "--invite", &invite, "--name", "Mo"],
        &dir,
    );
    app.expect("TRACE usable");
    tokio::time::sleep(Duration::from_secs(3)).await;
    app.drain();
    let bare = shot(&shots, "bare");

    // ---- each row's picture, reached from off the list
    let mut failures: Vec<String> = Vec::new();
    let mut rows: Vec<(u32, (u32, u32))> = Vec::new();
    let mut pictures: HashMap<u32, image::RgbaImage> = HashMap::new();
    let mut y = 120;
    while y < 900 && rows.len() < 10 {
        let was = y;
        point(X, y);
        tokio::time::sleep(SETTLE).await;
        let now = shot(&shots, &format!("row-{y}"));
        point(OFF.0, OFF.1);
        let b = bands(&differing(&now, &bare));
        match b.as_slice() {
            [(first, last)] if (*first..=*last).contains(&y) => {
                println!("row at y {y}: lines {first}..={last}");
                rows.push((y, (*first, *last)));
                pictures.insert(y, now);
                // The next row: past this one's band, which begins with
                // the toolbar above it.
                y = last + 12;
            }
            [] => y += 20,
            _ => {
                failures.push(format!("calibrating at y {y}: changed lines {b:?}"));
                y += 6;
            }
        }
        tokio::time::sleep(SETTLE).await;
        if let Some(wrong) = unlike(&shots, &format!("back-{was}"), &bare).await {
            failures.push(format!("off the list after y {was}: {wrong}"));
        }
    }
    assert!(
        rows.len() >= 6,
        "found {} rows to point at, not six: {rows:?} ({failures:?})",
        rows.len()
    );
    let calibrated = failures.len();
    println!(
        "off the list after each row: {calibrated} of {} wrong",
        rows.len()
    );

    // ---- moves: thirty-six tries, of which those that would not move are
    // left out; the screen read after each
    app.drain();
    let frames_before = app.frames;
    let at = |k: usize| rows[k % rows.len()].0;
    let n = rows.len();
    let mut here = OFF;
    let mut rounds = 0;
    let check = async |rounds: &mut usize, here: (u32, u32), what: &str| {
        *rounds += 1;
        let want = if here == OFF {
            &bare
        } else {
            &pictures[&here.1]
        };
        unlike(&shots, &format!("round-{rounds}"), want)
            .await
            .map(|wrong| format!("round {rounds} ({what}, pointer at {here:?}): {wrong}"))
    };
    for k in 0..36 {
        let (what, to) = match k % 6 {
            // A jump to the next row.
            0 => ("jump to the next row", (X, at(k / 6 + 1))),
            // A jump across the list.
            1 => ("jump across", (X, at(k / 6 + n / 2))),
            // A slow glide to a row three on, through the ones between.
            2 => ("slow glide", (X, at(k / 6 + 3))),
            // A quick glide.
            3 => ("quick glide", (X, at(k / 6 + 1))),
            // Off the list.
            4 => ("off the list", OFF),
            // Back onto it, gliding.
            _ => ("onto the list", (X, at(k / 6 + 2))),
        };
        // From a row to a row: first to a row, so that there is one to leave.
        if here == to {
            continue;
        }
        match k % 6 {
            2 | 5 => glide(here, to, 20, Duration::from_millis(30)),
            3 => glide(here, to, 6, Duration::from_millis(4)),
            _ => point(to.0, to.1),
        }
        here = to;
        tokio::time::sleep(SETTLE).await;
        app.drain();
        if let Some(wrong) = check(&mut rounds, here, what).await {
            failures.push(wrong);
        }
    }
    let moved = rounds;
    app.drain();
    let frames = app.frames.saturating_sub(frames_before);
    let moved_failures = failures.len() - calibrated;

    // ---- moves while a message arrives: the rows move under the pointer
    let mut arrived = 0;
    for k in 0..6 {
        let from = (X, at(k));
        point(from.0, from.1);
        tokio::time::sleep(SETTLE).await;
        let to = (X, at(k + 2));
        say.send((general.clone(), format!("news {k} from the pier")))
            .unwrap();
        glide(from, to, 10, Duration::from_millis(15));
        tokio::time::sleep(SETTLE).await;
        let now = shot(&shots, &format!("arrived-{k}"));
        point(OFF.0, OFF.1);
        tokio::time::sleep(SETTLE).await;
        let bare_now = shot(&shots, &format!("arrived-bare-{k}"));
        arrived += 1;
        if let Some(wrong) = one_band_at(&now, &bare_now, to.1) {
            failures.push(format!(
                "a message arrived as the pointer moved ({k}): {wrong}"
            ));
        }
        // Two a second at most from one member.
        tokio::time::sleep(Duration::from_millis(600)).await;
    }
    app.drain();
    println!(
        "hover: about {:.1} frames drawn a move (the second's clock in it)",
        frames as f64 / moved.max(1) as f64
    );
    println!(
        "hover: {} rows, {moved} moves with {moved_failures} wrong, {arrived} with a message arriving with {} wrong (pictures in {})",
        rows.len(),
        failures.len() - moved_failures - calibrated,
        shots.display()
    );
    assert!(
        failures.is_empty(),
        "{} of {} wrong: {failures:#?}",
        failures.len(),
        rows.len() + moved + arrived
    );
    drop(app);
    let _ = std::fs::remove_dir_all(&scratch);
}
