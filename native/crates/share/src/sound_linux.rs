//! The sound of a shared screen, on Linux, as the desktop app makes it
//! (`desktop/main.js`, `shareAudio`): a virtual sink of its own
//! (`schatter_share`, by `pactl`), every other program's output linked into
//! it (by `pw-link`, again every two seconds for programs that start
//! later), this program's own left out, so that nobody watching hears
//! themselves. What reaches the sink is read with `parec` and handed on in
//! frames of 20 ms, stereo, at 48 kHz.
//!
//!
//! Not every program has to be heard: a share is told which, by the names
//! [`playing`] lists them under (`shareSources` and `sharePick` there),
//! and follows a new choice at its next look, at once. The names are
//! compared with the names of what plays and never reach a command.
//!
//! Without PipeWire and its tools the share goes on without sound. What
//! the tools print is read with a bound: `pw-dump` at most 64 MB and for
//! at most five seconds, of which at most 32 programs are listed, each
//! name cut to 80 characters.

use std::collections::{BTreeMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::{FRAME, MAX_PROGRAM_NAME, MAX_PROGRAMS, Pick};

const SINK: &str = "schatter_share";
/// The most read of what a tool prints, and the longest it is waited for.
const MAX_DUMP: usize = 64 << 20;
const WITHIN: Duration = Duration::from_secs(5);
/// How long what plays is taken as known before it is asked again:
/// longer than a share's links take from one look to the next.
const LISTED_FOR: Duration = Duration::from_secs(3);

/// A program that plays sound, and what one of its streams says it plays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub name: String,
    pub title: String,
}

/// What the sound system held when it was last asked.
struct Listed {
    at: Option<Instant>,
    /// `None`: it could not be asked (no PipeWire, no `pw-dump`).
    programs: Option<Vec<Program>>,
    /// A thread is asking now.
    asking: bool,
}

static LISTED: Mutex<Listed> = Mutex::new(Listed {
    at: None,
    programs: None,
    asking: false,
});

fn listed(programs: Option<Vec<Program>>) {
    let mut listed = LISTED.lock().unwrap_or_else(PoisonError::into_inner);
    listed.at = Some(Instant::now());
    listed.programs = programs;
    listed.asking = false;
}

/// The programs playing sound, as last known, without waiting: `None`
/// where they cannot be told apart, or have not been yet. What is older
/// than three seconds is asked again on a thread of its own
/// (`share-list`, one at a time). While a share runs with sound its
/// links' thread asks every two seconds anyway, and nothing is started
/// here unless that one is held up.
pub fn playing() -> Option<Vec<Program>> {
    let mut listed = LISTED.lock().unwrap_or_else(PoisonError::into_inner);
    if !listed.asking && listed.at.is_none_or(|at| at.elapsed() >= LISTED_FOR) {
        listed.asking = true;
        let asked = std::thread::Builder::new()
            .name("share-list".into())
            .spawn(|| self::listed(dump(None).map(|d| programs(&d, std::process::id()))));
        if asked.is_err() {
            listed.asking = false;
            listed.at = Some(Instant::now());
        }
    }
    listed.programs.clone()
}

/// The sound of the screen while it is shared. Dropping it stops the
/// sound at once; its thread then cuts the links and takes the sink away.
pub struct ShareSound {
    stop: Arc<AtomicBool>,
    /// Which programs are heard, where the links' thread reads it.
    pick: Arc<Mutex<Pick>>,
    /// Set for the links' thread to look again now.
    again: Arc<AtomicBool>,
}

impl Drop for ShareSound {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Held while there is a sink: all have one name, so the last one is taken
/// away before the next is made.
static ONE: Mutex<()> = Mutex::new(());
/// The program ends ([`finish`]).
static OVER: AtomicBool = AtomicBool::new(false);

/// For the end of the program: no sound is shared from here on, and the
/// sink is waited for to be taken away, `within` at most. Otherwise it
/// would stay in the sound system, where it looks like a microphone.
pub fn finish(within: Duration) {
    OVER.store(true, Ordering::Relaxed);
    gone(within);
}

/// Whether there is no sink any more, `within` at most.
fn gone(within: Duration) -> bool {
    let until = Instant::now() + within;
    while matches!(ONE.try_lock(), Err(std::sync::TryLockError::WouldBlock)) {
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    true
}

/// The sink, and `parec` reading it. Dropping it takes both away.
struct Sink {
    reader: Option<Child>,
    /// Where the tools are found; `None` for `PATH`.
    tools: Option<PathBuf>,
}

impl Drop for Sink {
    fn drop(&mut self) {
        if let Some(mut reader) = self.reader.take() {
            let _ = reader.kill();
            let _ = reader.wait();
        }
        unload(self.tools.as_deref());
    }
}

/// The tool `name`, from `dir` or else from `PATH`.
fn tool(dir: Option<&Path>, name: &str) -> Command {
    match dir {
        Some(dir) => Command::new(dir.join(name)),
        None => Command::new(name),
    }
}

/// Takes away what an earlier run left behind, or this one made.
fn unload(tools: Option<&Path>) {
    let mut list = tool(tools, "pactl");
    let Some((_, list)) = output(list.args(["list", "short", "modules"]), WITHIN) else {
        return;
    };
    let list = String::from_utf8_lossy(&list);
    for line in list
        .lines()
        .filter(|l| l.contains(&format!("sink_name={SINK}")))
    {
        if let Some(id) = line
            .split('\t')
            .next()
            .filter(|id| id.bytes().all(|b| b.is_ascii_digit()))
        {
            let _ = output(tool(tools, "pactl").args(["unload-module", id]), WITHIN);
        }
    }
}

impl ShareSound {
    /// Makes the sink, links the programs into it, and calls `frame` with
    /// every 20 ms of it (interleaved stereo), all from threads of its own:
    /// the sound system may be slow, or never answer, and whoever shares
    /// does not wait for it. Where there is no sink to be had, `frame` is
    /// not called. With a `pick`, only the programs of those names are
    /// linked.
    pub fn start(pick: Pick, frame: impl FnMut(&[f32]) + Send + 'static) -> Result<Self, String> {
        Self::start_with(None, pick, frame)
    }

    /// Which programs are heard from now on: the links follow at once,
    /// those of a program no longer picked are cut. The share goes on.
    pub fn hear(&self, pick: Pick) {
        let mut held = self.pick.lock().unwrap_or_else(PoisonError::into_inner);
        if *held != pick {
            *held = pick;
            self.again.store(true, Ordering::Relaxed);
        }
    }

    /// As [`ShareSound::start`], with the tools from `tools`.
    fn start_with(
        tools: Option<PathBuf>,
        pick: Pick,
        frame: impl FnMut(&[f32]) + Send + 'static,
    ) -> Result<Self, String> {
        let sound = Self {
            stop: Arc::new(AtomicBool::new(false)),
            pick: Arc::new(Mutex::new(pick)),
            again: Arc::new(AtomicBool::new(false)),
        };
        let (stop, pick, again) = (sound.stop.clone(), sound.pick.clone(), sound.again.clone());
        std::thread::Builder::new()
            .name("share-links".into())
            .spawn(move || {
                let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
                let sink = match Sink::start(tools, stop.clone(), frame) {
                    Ok(sink) => sink,
                    Err(why) => {
                        log::info!("the screen is shared without its sound: {why}");
                        return;
                    }
                };
                let mut done: HashSet<(u64, u64)> = HashSet::new();
                while !stop.load(Ordering::Relaxed) && !OVER.load(Ordering::Relaxed) {
                    again.store(false, Ordering::Relaxed);
                    let pick = pick.lock().unwrap_or_else(PoisonError::into_inner).clone();
                    sweep(sink.tools.as_deref(), &mut done, pick.as_deref());
                    for _ in 0..20 {
                        if [&stop, &again, &OVER]
                            .iter()
                            .any(|f| f.load(Ordering::Relaxed))
                        {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(sound)
    }
}

impl Sink {
    /// Whatever fails once the sink is made takes it and `parec` away
    /// again: the half made is held in a `Sink` from the start, and
    /// dropped on the way out.
    fn start(
        tools: Option<PathBuf>,
        stop: Arc<AtomicBool>,
        mut frame: impl FnMut(&[f32]) + Send + 'static,
    ) -> Result<Self, String> {
        let stopped = || stop.load(Ordering::Relaxed);
        if stopped() {
            return Err("not shared any more".into());
        }
        unload(tools.as_deref());
        if stopped() {
            return Err("not shared any more".into());
        }
        // Before the sink is there: one that is made after all, later than
        // it was waited for, is taken away too.
        let mut sink = Self {
            reader: None,
            tools,
        };
        let made = output(
            tool(sink.tools.as_deref(), "pactl").args([
                "load-module",
                "module-null-sink",
                "media.class=Audio/Source/Virtual",
                &format!("sink_name={SINK}"),
                "channel_map=front-left,front-right",
                "sink_properties=device.description=Schatter-share",
            ]),
            WITHIN,
        );
        if !made.is_some_and(|(done, _)| done) {
            return Err("no virtual sink for the screen's sound".into());
        }
        let reader = tool(sink.tools.as_deref(), "parec")
            .args([
                "-d",
                SINK,
                "--format=float32le",
                "--rate=48000",
                "--channels=2",
                "--raw",
                "--latency-msec=20",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("parec: {e}"))?;
        let reader = sink.reader.insert(reader);
        let mut out = reader.stdout.take().ok_or("parec gave no output")?;
        {
            std::thread::Builder::new()
                .name("share-sound".into())
                .spawn(move || {
                    let mut bytes = vec![0u8; FRAME * 2 * 4];
                    let mut samples = vec![0f32; FRAME * 2];
                    while !stop.load(Ordering::Relaxed) {
                        if out.read_exact(&mut bytes).is_err() {
                            break;
                        }
                        for (s, b) in samples.iter_mut().zip(bytes.as_chunks::<4>().0.iter()) {
                            let v = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                            *s = if v.is_finite() {
                                v.clamp(-1.0, 1.0)
                            } else {
                                0.0
                            };
                        }
                        frame(&samples);
                    }
                })
                .map_err(|e| e.to_string())?;
        }
        Ok(sink)
    }
}

/// Links the output of every other program, or of those picked, to the
/// sink, channel to channel (mono to both), and cuts the links of programs
/// that are gone or no longer picked. What plays is kept for [`playing`].
fn sweep(tools: Option<&Path>, done: &mut HashSet<(u64, u64)>, pick: Option<&[String]>) {
    let dump = dump(tools);
    listed(dump.as_ref().map(|d| programs(d, std::process::id())));
    let Some(dump) = dump else { return };
    let want = links(&dump, std::process::id(), pick);
    for &(out, inp) in want.difference(&done.clone()) {
        // No such tool, or it does not answer: not asked for each.
        if output(
            tool(tools, "pw-link").args([out.to_string(), inp.to_string()]),
            WITHIN,
        )
        .is_none()
        {
            return;
        }
        done.insert((out, inp));
    }
    for &(out, inp) in done.clone().difference(&want) {
        if output(
            tool(tools, "pw-link").args(["-d".to_owned(), out.to_string(), inp.to_string()]),
            WITHIN,
        )
        .is_none()
        {
            return;
        }
        done.remove(&(out, inp));
    }
}

/// What the sound system holds, as `pw-dump` prints it.
fn dump(tools: Option<&Path>) -> Option<serde_json::Value> {
    dump_within(tools, WITHIN)
}

fn dump_within(tools: Option<&Path>, within: Duration) -> Option<serde_json::Value> {
    let (_, text) = output(&mut tool(tools, "pw-dump"), within)?;
    serde_json::from_slice(&text).ok()
}

/// Whether a tool did what it was asked, and what it printed: read on a
/// thread of its own (`share-dump`), which ends with the tool, and the tool
/// is ended here when it has printed too much or taken too long, which is
/// `None`, as is no tool.
fn output(tool: &mut Command, within: Duration) -> Option<(bool, Vec<u8>)> {
    let until = Instant::now() + within;
    let mut child = tool
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let reading = child.stdout.take().and_then(|out| {
        std::thread::Builder::new()
            .name("share-dump".into())
            .spawn(move || {
                let mut text = Vec::new();
                let read = out.take(MAX_DUMP as u64).read_to_end(&mut text);
                let _ = tx.send(read.ok().map(|_| text));
            })
            .ok()
    });
    let text = reading.and_then(|_| rx.recv_timeout(within).ok().flatten());
    // It has closed what it prints to: it is about to end.
    let mut ended = None;
    while text.is_some() && ended.is_none() && Instant::now() < until {
        ended = child.try_wait().ok()?;
        if ended.is_none() {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    if ended.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    Some((ended?.success(), text?))
}

/// Whether `c` turns the text after it around, or breaks the line (U+202A
/// to U+202E, U+2066 to U+2069, U+2028, U+2029): a program's name is not to
/// rearrange the line it is listed in.
fn turns(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{2028}' | '\u{2029}')
}

/// A name or title as it is shown and compared: nothing that is not
/// drawn, no space around it, 80 characters at most.
fn clean(text: &str) -> String {
    let shown: String = text
        .chars()
        .take(4 * MAX_PROGRAM_NAME)
        .filter(|c| !c.is_control() && !turns(*c))
        .collect();
    shown.trim().chars().take(MAX_PROGRAM_NAME).collect()
}

/// What a program that plays sound is called: as it told the sound system,
/// else by its file. Empty for one without a name.
fn program_of(props: &serde_json::Value) -> String {
    [
        "application.name",
        "application.process.binary",
        "node.name",
    ]
    .iter()
    .filter_map(|key| props.get(key).and_then(|v| v.as_str()))
    .map(clean)
    .find(|name| !name.is_empty())
    .unwrap_or_default()
}

/// Whether this is the stream of another program that plays sound.
fn plays(props: &serde_json::Value, own_pid: u32) -> bool {
    let pid = props.get("application.process.id").and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
    });
    props.get("media.class").and_then(|v| v.as_str()) == Some("Stream/Output/Audio")
        && pid != Some(u64::from(own_pid))
}

/// The programs playing sound now, each once, by name: 32 at most.
fn programs(dump: &serde_json::Value, own_pid: u32) -> Vec<Program> {
    let objects = dump.as_array().map(|a| a.as_slice()).unwrap_or_default();
    let mut found: BTreeMap<String, String> = BTreeMap::new();
    for o in objects {
        if found.len() >= MAX_PROGRAMS {
            break;
        }
        if o.get("type").and_then(|t| t.as_str()) != Some("PipeWire:Interface:Node") {
            continue;
        }
        let Some(props) = o.pointer("/info/props") else {
            continue;
        };
        if !plays(props, own_pid) {
            continue;
        }
        let name = program_of(props);
        if name.is_empty() || found.contains_key(&name) {
            continue;
        }
        // A player names the file it plays, with the way to it; the name
        // is enough.
        let title = props
            .get("media.name")
            .and_then(|v| v.as_str())
            .and_then(|t| t.rsplit('/').next())
            .map(clean)
            .filter(|title| *title != name)
            .unwrap_or_default();
        found.insert(name, title);
    }
    found
        .into_iter()
        .map(|(name, title)| Program { name, title })
        .collect()
}

/// The pairs of ports to link, as the desktop app chooses them. With
/// `pick`, only the programs of those names.
fn links(dump: &serde_json::Value, own_pid: u32, pick: Option<&[String]>) -> HashSet<(u64, u64)> {
    let objects = dump.as_array().map(|a| a.as_slice()).unwrap_or_default();
    let props = |o: &serde_json::Value| o.pointer("/info/props").cloned().unwrap_or_default();
    let kind = |o: &serde_json::Value| {
        o.get("type")
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .to_owned()
    };
    let id = |o: &serde_json::Value| o.get("id").and_then(|i| i.as_u64());
    let nodes: Vec<&serde_json::Value> = objects
        .iter()
        .filter(|o| kind(o) == "PipeWire:Interface:Node")
        .collect();
    let ports: Vec<&serde_json::Value> = objects
        .iter()
        .filter(|o| kind(o) == "PipeWire:Interface:Port")
        .collect();
    let of = |node: u64, direction: &str| -> Vec<&serde_json::Value> {
        ports
            .iter()
            .filter(|p| props(p).get("node.id").and_then(|n| n.as_u64()) == Some(node))
            .filter(|p| p.pointer("/info/direction").and_then(|d| d.as_str()) == Some(direction))
            .copied()
            .collect()
    };
    let Some(me) = nodes
        .iter()
        .find(|n| props(n).get("node.name").and_then(|v| v.as_str()) == Some(SINK))
        .and_then(|n| id(n))
    else {
        return HashSet::new();
    };
    let mut out = HashSet::new();
    for n in &nodes {
        let p = props(n);
        if !plays(&p, own_pid) {
            continue;
        }
        if pick.is_some_and(|pick| !pick.contains(&program_of(&p))) {
            continue;
        }
        let Some(node) = id(n) else { continue };
        for o in of(node, "output") {
            let channel = props(o)
                .get("audio.channel")
                .and_then(|c| c.as_str())
                .map(str::to_owned);
            for i in of(me, "input") {
                let theirs = props(i)
                    .get("audio.channel")
                    .and_then(|c| c.as_str())
                    .map(str::to_owned);
                if (channel.as_deref() == Some("MONO") || channel == theirs)
                    && let (Some(a), Some(b)) = (id(o), id(i))
                {
                    out.insert((a, b));
                }
            }
        }
        if out.len() > 4096 {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// `seconds` of 1000 Hz, as a WAV in `dir`.
    fn tone(dir: &Path, seconds: u32) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let wav = dir.join("tone.wav");
        let mut pcm = Vec::new();
        for i in 0..48_000u32 * seconds {
            let s =
                ((i as f32 * 1000.0 * std::f32::consts::TAU / 48_000.0).sin() * 16_000.0) as i16;
            pcm.extend_from_slice(&s.to_le_bytes());
        }
        let mut file = b"RIFF".to_vec();
        file.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
        file.extend_from_slice(b"WAVEfmt ");
        file.extend_from_slice(&16u32.to_le_bytes());
        file.extend_from_slice(&1u16.to_le_bytes());
        file.extend_from_slice(&1u16.to_le_bytes());
        file.extend_from_slice(&48_000u32.to_le_bytes());
        file.extend_from_slice(&96_000u32.to_le_bytes());
        file.extend_from_slice(&2u16.to_le_bytes());
        file.extend_from_slice(&16u16.to_le_bytes());
        file.extend_from_slice(b"data");
        file.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
        file.extend_from_slice(&pcm);
        std::fs::write(&wav, file).unwrap();
        wav
    }

    /// With a PipeWire session, as above: a program that is not picked is
    /// not heard, is listed by its name, and is heard once it is picked,
    /// in the share that runs; let go again, it falls silent.
    #[test]
    #[ignore = "needs a PipeWire session with pactl, pw-link, parec and pw-play"]
    fn only_a_picked_programs_sound_arrives() {
        let frames = Arc::new(Mutex::new(Vec::<f32>::new()));
        let got = frames.clone();
        let sound = ShareSound::start(Some(vec!["nobody".into()]), move |pcm| {
            let mut got = got.lock().unwrap();
            if got.len() < 48_000 * 2 * 30 {
                got.extend_from_slice(pcm);
            }
        })
        .unwrap();
        let dir = std::env::temp_dir().join(format!("schatter-share-pick-{}", std::process::id()));
        let wav = tone(&dir, 20);
        let mut player = Command::new("pw-play").arg(&wav).spawn().unwrap();
        // Samples heard so far, and how many of them were loud.
        let heard = |from: usize| {
            let got = frames.lock().unwrap();
            let loud = got[from.min(got.len())..]
                .iter()
                .filter(|s| s.abs() > 0.05)
                .count();
            (got.len(), loud)
        };
        std::thread::sleep(Duration::from_secs(4));
        let (unpicked, loud) = heard(0);
        assert!(unpicked > 48_000 * 2, "only {unpicked} samples read");
        assert_eq!(loud, 0, "heard without being picked");
        // The links' thread has looked by now: the player is listed.
        let listed = playing().expect("nothing listed");
        assert_eq!(listed.len(), 1, "{listed:?}");
        sound.hear(Some(vec![listed[0].name.clone()]));
        std::thread::sleep(Duration::from_secs(3));
        let (picked, loud) = heard(unpicked);
        assert!(loud > 48_000, "only {loud} loud samples once picked");
        sound.hear(Some(Vec::new()));
        // What was on its way when the links were cut is let pass.
        std::thread::sleep(Duration::from_secs(1));
        let (cut, _) = heard(picked);
        std::thread::sleep(Duration::from_secs(2));
        let (all, loud) = heard(cut);
        assert!(all > cut + 48_000, "nothing read after the cut");
        assert_eq!(loud, 0, "heard after it was let go");
        let _ = player.kill();
        let _ = player.wait();
        drop(sound);
        assert!(gone(WITHIN), "the sink is left");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// With a PipeWire session (`share-sound.sh` makes one): a tone played
    /// by another program arrives through the sink.
    #[test]
    #[ignore = "needs a PipeWire session with pactl, pw-link, parec and pw-play"]
    fn another_programs_sound_arrives() {
        let frames = Arc::new(std::sync::Mutex::new(Vec::<f32>::new()));
        let got = frames.clone();
        let sound = ShareSound::start(None, move |pcm| {
            let mut got = got.lock().unwrap();
            if got.len() < 48_000 * 2 * 8 {
                got.extend_from_slice(pcm);
            }
        })
        .unwrap();
        // Six seconds of 1000 Hz, as a WAV, played by pw-play.
        let dir = std::env::temp_dir().join(format!("schatter-share-sound-{}", std::process::id()));
        let wav = tone(&dir, 6);
        let mut player = Command::new("pw-play").arg(&wav).spawn().unwrap();
        std::thread::sleep(Duration::from_secs(5));
        let _ = player.kill();
        let _ = player.wait();
        drop(sound);
        assert!(gone(WITHIN), "the sink is left");
        let got = frames.lock().unwrap().clone();
        // The left channel: loud, and crossing zero about 2000 times a second.
        let left: Vec<f32> = got.as_chunks::<2>().0.iter().map(|f| f[0]).collect();
        let loud: Vec<f32> = left.iter().copied().filter(|s| s.abs() > 0.05).collect();
        assert!(
            loud.len() > 24_000,
            "only {} loud samples of {}",
            loud.len(),
            left.len()
        );
        // From a tenth of a second after it began (a program that starts
        // playing is linked within two seconds), a second of it.
        let first = left.iter().position(|s| s.abs() > 0.05).unwrap_or(0);
        let from = (first + 4_800).min(left.len());
        let window = &left[from..(from + 48_000).min(left.len())];
        assert!(
            window.len() == 48_000,
            "{} samples of the tone",
            window.len()
        );
        let crossings = window
            .windows(2)
            .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
            .count();
        assert!((1900..2100).contains(&crossings), "{crossings} crossings");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn other_programs_are_linked_and_this_one_is_not() {
        let port = |id: u64, node: u64, dir: &str, ch: &str| {
            json!({"id": id, "type": "PipeWire:Interface:Port",
                   "info": {"direction": dir, "props": {"node.id": node, "audio.channel": ch}}})
        };
        let node = |id: u64, name: &str, class: &str, pid: u64| {
            json!({"id": id, "type": "PipeWire:Interface:Node",
                   "info": {"props": {"node.name": name, "media.class": class, "application.process.id": pid}}})
        };
        let dump = json!([
            node(1, SINK, "Audio/Source/Virtual", 0),
            port(10, 1, "input", "FL"),
            port(11, 1, "input", "FR"),
            node(2, "player", "Stream/Output/Audio", 500),
            port(20, 2, "output", "FL"),
            port(21, 2, "output", "FR"),
            node(3, "us", "Stream/Output/Audio", 42),
            port(30, 3, "output", "FL"),
            node(4, "mono", "Stream/Output/Audio", 600),
            port(40, 4, "output", "MONO"),
            node(5, "mic", "Audio/Source", 700),
            port(50, 5, "output", "FL"),
        ]);
        let got = links(&dump, 42, None);
        let want: HashSet<(u64, u64)> = [(20, 10), (21, 11), (40, 10), (40, 11)].into();
        assert_eq!(got, want);
        // Only what is picked, by the name it is listed under; this
        // program is not heard for being picked.
        let pick = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let got = links(&dump, 42, Some(&pick(&["mono", "us", "mic", "nobody"])));
        assert_eq!(got, [(40, 10), (40, 11)].into());
        assert!(links(&dump, 42, Some(&[])).is_empty());
        let listed: Vec<String> = programs(&dump, 42).into_iter().map(|p| p.name).collect();
        assert_eq!(listed, ["mono", "player"]);
        assert_eq!(links(&dump, 42, Some(&listed)), want);
        // What is not a dump links nothing.
        assert!(links(&json!({"x": 1}), 42, None).is_empty());
        assert!(links(&json!([]), 42, None).is_empty());
    }

    fn stream(id: u64, props: serde_json::Value) -> serde_json::Value {
        let mut props = props;
        props["media.class"] = json!("Stream/Output/Audio");
        json!({"id": id, "type": "PipeWire:Interface:Node", "info": {"props": props}})
    }

    #[test]
    fn programs_are_listed_once_by_their_name_with_what_they_play() {
        let dump = json!([
            stream(1, json!({"application.name": "Firefox", "media.name": "A film",
                             "application.process.id": 7})),
            stream(2, json!({"application.name": "Firefox", "media.name": "Another",
                             "application.process.id": 7})),
            // Named by its file where it said no name; the way to what it
            // plays is left out.
            stream(3, json!({"application.process.binary": "mpv",
                             "media.name": "/home/mo/music/song.flac", "node.name": "x"})),
            stream(4, json!({"node.name": "aplay", "media.name": "aplay"})),
            // This program, by number or by text; one without a name; what
            // is no stream of a program.
            stream(5, json!({"application.name": "Schatter", "application.process.id": 42})),
            stream(6, json!({"application.name": "Schatter", "application.process.id": "42"})),
            stream(7, json!({"media.name": "nameless"})),
            {"id": 8, "type": "PipeWire:Interface:Node",
             "info": {"props": {"application.name": "A microphone", "media.class": "Audio/Source"}}},
            {"id": 9, "type": "PipeWire:Interface:Port",
             "info": {"props": {"application.name": "A port", "media.class": "Stream/Output/Audio"}}},
        ]);
        let listed = programs(&dump, 42);
        let program = |name: &str, title: &str| Program {
            name: name.into(),
            title: title.into(),
        };
        assert_eq!(
            listed,
            [
                program("Firefox", "A film"),
                program("aplay", ""),
                program("mpv", "song.flac"),
            ]
        );
    }

    /// Whatever the sound system says, the list has an end and nothing in
    /// it that is not drawn.
    #[test]
    fn a_dump_that_lies_is_listed_within_bounds() {
        // Thousands of programs: 32 are listed.
        let many: Vec<_> = (0..5000u64)
            .map(|n| stream(n, json!({"application.name": format!("program {n}")})))
            .collect();
        let listed = programs(&json!(many), 42);
        assert_eq!(listed.len(), MAX_PROGRAMS);
        // Names without end, with what turns a line around, moves the
        // cursor or is not drawn at all: cut, and cleaned.
        let dump = json!([
            stream(
                1,
                json!({"application.name": "x".repeat(1 << 20),
                             "media.name": "é".repeat(1 << 16)})
            ),
            stream(
                2,
                json!({"application.name": "  evil\u{1b}[2J\n\r\t\u{0}\u{202e}gpj.exe\u{7f} ",
                             "media.name": "a/b/\u{2066}c\n"})
            ),
            stream(
                3,
                json!({"application.name": "\n\u{0}  ", "application.process.binary": "\t",
                             "node.name": "fallback"})
            ),
            stream(4, json!({"application.name": "\u{0}\n"})),
        ]);
        let listed = programs(&dump, 42);
        assert_eq!(listed.len(), 3, "{listed:?}");
        assert_eq!(listed[0].name, "evil[2Jgpj.exe");
        assert_eq!(listed[0].title, "c");
        assert_eq!(listed[1].name, "fallback");
        assert_eq!(listed[2].name, "x".repeat(MAX_PROGRAM_NAME));
        assert_eq!(listed[2].title, "é".repeat(MAX_PROGRAM_NAME));
        // The name that is listed is the name that is picked.
        let port = |id: u64, node: u64, dir: &str| {
            json!({"id": id, "type": "PipeWire:Interface:Port",
                   "info": {"direction": dir, "props": {"node.id": node, "audio.channel": "FL"}}})
        };
        let mut objects = dump.as_array().unwrap().clone();
        objects.extend([
            json!({"id": 9, "type": "PipeWire:Interface:Node", "info": {"props": {"node.name": SINK}}}),
            port(90, 9, "input"),
            port(10, 1, "output"),
            port(20, 2, "output"),
        ]);
        let pick = vec![listed[0].name.clone()];
        assert_eq!(links(&json!(objects), 42, Some(&pick)), [(20, 90)].into());
        // Wrong types, everywhere: nothing listed, nothing linked, no panic.
        for dump in [
            json!(null),
            json!("pw-dump"),
            json!({"type": "PipeWire:Interface:Node"}),
            json!([null, 1, "x", [], {}, {"type": 7}, {"type": "PipeWire:Interface:Node"},
                   {"type": "PipeWire:Interface:Node", "info": 3},
                   {"type": "PipeWire:Interface:Node", "info": {"props": []}},
                   {"type": "PipeWire:Interface:Node", "id": -1, "info": {"props": {
                       "media.class": "Stream/Output/Audio", "application.name": {"a": 1},
                       "application.process.binary": 7, "node.name": null,
                       "application.process.id": -5, "media.name": [1, 2]}}}]),
        ] {
            assert!(programs(&dump, 42).is_empty(), "{dump}");
            assert!(links(&dump, 42, None).is_empty(), "{dump}");
        }
    }

    /// The tests that write stand-ins for the tools and start them, one at
    /// a time: a program started by one while another still writes its own
    /// inherits the open file, and what is open for writing cannot be
    /// started ("text file busy").
    fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
        static TOOLS: Mutex<()> = Mutex::new(());
        TOOLS.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A stand-in for one of the tools in `dir`.
    fn script(dir: &Path, name: &str, body: &str) {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn a_new_pick_is_followed_at_the_next_look_and_what_is_let_go_is_cut() {
        let _alone = one_at_a_time();
        let dir = std::env::temp_dir().join(format!("schatter-share-pick-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let port = |id: u64, node: u64, dir: &str| {
            json!({"id": id, "type": "PipeWire:Interface:Port",
                   "info": {"direction": dir, "props": {"node.id": node, "audio.channel": "FL"}}})
        };
        let dump = json!([
            {"id": 1, "type": "PipeWire:Interface:Node", "info": {"props": {"node.name": SINK}}},
            port(10, 1, "input"),
            stream(2, json!({"application.name": "player"})),
            port(20, 2, "output"),
            stream(3, json!({"application.name": "game"})),
            port(30, 3, "output"),
        ]);
        std::fs::write(dir.join("dump.json"), dump.to_string()).unwrap();
        script(
            &dir,
            "pw-dump",
            &format!("cat '{}'", dir.join("dump.json").display()),
        );
        let log = dir.join("links.log");
        script(
            &dir,
            "pw-link",
            &format!("echo \"$*\" >> '{}'", log.display()),
        );
        let said = || {
            let mut said: Vec<String> = std::fs::read_to_string(&log)
                .unwrap_or_default()
                .lines()
                .map(str::to_owned)
                .collect();
            let _ = std::fs::remove_file(&log);
            said.sort();
            said
        };
        let pick = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let mut done = HashSet::new();
        sweep(Some(&dir), &mut done, None);
        assert_eq!(said(), ["20 10", "30 10"]);
        // Nothing changed: nothing is linked or cut again.
        sweep(Some(&dir), &mut done, None);
        assert_eq!(said(), [""; 0]);
        sweep(Some(&dir), &mut done, Some(&pick(&["game"])));
        assert_eq!(said(), ["-d 20 10"]);
        sweep(Some(&dir), &mut done, Some(&pick(&["player", "gone"])));
        assert_eq!(said(), ["-d 30 10", "20 10"]);
        sweep(Some(&dir), &mut done, Some(&[]));
        assert_eq!(said(), ["-d 20 10"]);
        assert!(done.is_empty());
        sweep(Some(&dir), &mut done, None);
        assert_eq!(said(), ["20 10", "30 10"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_dump_that_never_ends_or_is_no_dump_is_given_up() {
        let _alone = one_at_a_time();
        let dir = std::env::temp_dir().join(format!("schatter-share-dump-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // One that says nothing and stays.
        script(&dir, "pw-dump", "exec sleep 600");
        let asked = Instant::now();
        assert!(dump_within(Some(&dir), Duration::from_millis(300)).is_none());
        assert!(asked.elapsed() < Duration::from_secs(5));
        // One that prints without end.
        script(&dir, "pw-dump", "exec yes '[1,'");
        let asked = Instant::now();
        assert!(dump_within(Some(&dir), Duration::from_millis(300)).is_none());
        assert!(asked.elapsed() < Duration::from_secs(5));
        // What is not JSON, and no tool at all.
        script(&dir, "pw-dump", "echo '[{\"id\": 1}, {'");
        assert!(dump(Some(&dir)).is_none());
        script(&dir, "pw-dump", "echo '[{\"id\": 1}]'");
        assert_eq!(dump(Some(&dir)), Some(json!([{"id": 1}])));
        std::fs::remove_file(dir.join("pw-dump")).unwrap();
        assert!(dump(Some(&dir)).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    // fix-09: R13-8, a start that fails leaves no sink and no thread.
    #[test]
    fn a_start_that_fails_takes_the_sink_and_its_thread_away() {
        let _alone = one_at_a_time();
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("schatter-share-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("pactl.log");
        // A `pactl` that makes the sink and lists it; no `parec` at all.
        let pactl = dir.join("pactl");
        std::fs::write(
            &pactl,
            format!(
                "#!/bin/sh\necho \"$*\" >> '{}'\nif [ \"$1\" = list ]; then printf '42\\tmodule-null-sink\\tsink_name={SINK}\\n'; fi\n",
                log.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&pactl, std::fs::Permissions::from_mode(0o755)).unwrap();
        let threads = || {
            std::fs::read_dir("/proc/self/task")
                .unwrap()
                .filter_map(|t| std::fs::read_to_string(t.ok()?.path().join("comm")).ok())
                .filter(|name| name.trim() == "share-links")
                .count()
        };
        let _started = ShareSound::start_with(Some(dir.clone()), None, |_| {}).unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        let said = loop {
            let said = std::fs::read_to_string(&log).unwrap_or_default();
            if said.contains("unload-module") && said.contains("load-module module") {
                let made = said.find("load-module module-null-sink").unwrap();
                if said[made..].contains("unload-module") || Instant::now() > deadline {
                    break said;
                }
            }
            assert!(Instant::now() < deadline, "no sink was made: {said}");
            std::thread::sleep(Duration::from_millis(20));
        };
        let made = said.find("load-module module-null-sink").expect(&said);
        assert!(
            said[made..].contains("unload-module 42"),
            "the sink is left: {said}"
        );
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while threads() > 0 && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(threads(), 0, "the links' thread is left");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Whoever shares carries the calls and every connection on the same
    /// thread: a sound system that does not answer must not stop it.
    #[test]
    fn a_sound_system_that_does_not_answer_holds_nobody_up() {
        let _alone = one_at_a_time();
        let dir = std::env::temp_dir().join(format!("schatter-share-hung-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        script(&dir, "pactl", "exec sleep 600");
        let asked = Instant::now();
        let sound = ShareSound::start_with(Some(dir.clone()), None, |_| {}).unwrap();
        // Its thread is waiting for the tool by now.
        std::thread::sleep(Duration::from_millis(200));
        drop(sound);
        assert!(asked.elapsed() < Duration::from_secs(1));
        // And the tool is given up.
        let asked = Instant::now();
        let mut hung = tool(Some(&dir), "pactl");
        assert!(output(&mut hung, Duration::from_millis(200)).is_none());
        assert!(asked.elapsed() < Duration::from_secs(2));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
