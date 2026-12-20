//! The sound of a shared screen, on Linux, as the desktop app makes it
//! (`desktop/main.js`, `shareAudio`): a virtual sink of its own
//! (`schatter_share`, by `pactl`), every other program's output linked into
//! it (by `pw-link`, again every two seconds for programs that start
//! later), this program's own left out, so that nobody watching hears
//! themselves. What reaches the sink is read with `parec` and handed on in
//! frames of 20 ms, stereo, at 48 kHz.
//!
//! Without PipeWire and its tools the share goes on without sound. What
//! the tools print is read with a bound: `pw-dump` at most 64 MB.

use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const SINK: &str = "schatter_share";
/// Samples per channel in a frame of 20 ms.
pub const FRAME: usize = 960;
/// The most of `pw-dump` read.
const MAX_DUMP: usize = 64 << 20;

/// The sound of the screen while it is shared. Dropping it stops reading,
/// cuts the links and takes the sink away.
pub struct ShareSound {
    stop: Arc<AtomicBool>,
    reader: Option<Child>,
    /// Where the tools are found; `None` for `PATH`.
    tools: Option<PathBuf>,
}

impl Drop for ShareSound {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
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
    let Ok(out) = tool(tools, "pactl")
        .args(["list", "short", "modules"])
        .output()
    else {
        return;
    };
    let list = String::from_utf8_lossy(&out.stdout);
    for line in list
        .lines()
        .filter(|l| l.contains(&format!("sink_name={SINK}")))
    {
        if let Some(id) = line
            .split('\t')
            .next()
            .filter(|id| id.bytes().all(|b| b.is_ascii_digit()))
        {
            let _ = tool(tools, "pactl").args(["unload-module", id]).output();
        }
    }
}

impl ShareSound {
    /// Makes the sink, links the programs into it, and calls `frame` with
    /// every 20 ms of it (interleaved stereo) from a thread of its own.
    pub fn start(frame: impl FnMut(&[f32]) + Send + 'static) -> Result<Self, String> {
        Self::start_with(None, frame)
    }

    /// As [`ShareSound::start`], with the tools from `tools`. Whatever
    /// fails once the sink is made takes the sink, the links' thread and
    /// `parec` away again: the half made is held in a `ShareSound` from
    /// the start, and dropped on the way out.
    fn start_with(
        tools: Option<PathBuf>,
        mut frame: impl FnMut(&[f32]) + Send + 'static,
    ) -> Result<Self, String> {
        unload(tools.as_deref());
        let made = tool(tools.as_deref(), "pactl")
            .args([
                "load-module",
                "module-null-sink",
                "media.class=Audio/Source/Virtual",
                &format!("sink_name={SINK}"),
                "channel_map=front-left,front-right",
                "sink_properties=device.description=Schatter-share",
            ])
            .output()
            .map_err(|e| format!("pactl: {e}"))?;
        if !made.status.success() {
            return Err("no virtual sink for the screen's sound".into());
        }
        let mut sound = Self {
            stop: Arc::new(AtomicBool::new(false)),
            reader: None,
            tools,
        };
        let stop = sound.stop.clone();
        {
            let stop = stop.clone();
            std::thread::Builder::new()
                .name("share-links".into())
                .spawn(move || {
                    let mut done: HashSet<(u64, u64)> = HashSet::new();
                    while !stop.load(Ordering::Relaxed) {
                        sweep(&mut done);
                        for _ in 0..20 {
                            if stop.load(Ordering::Relaxed) {
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(100));
                        }
                    }
                })
                .map_err(|e| e.to_string())?;
        }
        let reader = tool(sound.tools.as_deref(), "parec")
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
        let reader = sound.reader.insert(reader);
        let mut out = reader.stdout.take().ok_or("parec gave no output")?;
        {
            let stop = stop.clone();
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
        Ok(sound)
    }
}

/// Links every other program's output to the sink, channel to channel (mono
/// to both), and cuts the links of programs that are gone.
fn sweep(done: &mut HashSet<(u64, u64)>) {
    let Some(dump) = dump() else { return };
    let want = links(&dump, std::process::id());
    for &(out, inp) in want.difference(&done.clone()) {
        let _ = Command::new("pw-link")
            .args([out.to_string(), inp.to_string()])
            .output();
        done.insert((out, inp));
    }
    for &(out, inp) in done.clone().difference(&want) {
        let _ = Command::new("pw-link")
            .args(["-d".to_owned(), out.to_string(), inp.to_string()])
            .output();
        done.remove(&(out, inp));
    }
}

fn dump() -> Option<serde_json::Value> {
    let mut child = Command::new("pw-dump")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut text = Vec::new();
    let read = child
        .stdout
        .take()?
        .take(MAX_DUMP as u64)
        .read_to_end(&mut text);
    let _ = child.kill();
    let _ = child.wait();
    read.ok()?;
    serde_json::from_slice(&text).ok()
}

/// The pairs of ports to link, as the desktop app chooses them.
fn links(dump: &serde_json::Value, own_pid: u32) -> HashSet<(u64, u64)> {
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
        if p.get("media.class").and_then(|v| v.as_str()) != Some("Stream/Output/Audio") {
            continue;
        }
        let pid = p.get("application.process.id").and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        });
        if pid == Some(u64::from(own_pid)) {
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

    /// With a PipeWire session (`share-sound.sh` makes one): a tone played
    /// by another program arrives through the sink.
    #[test]
    #[ignore = "needs a PipeWire session with pactl, pw-link, parec and pw-play: native/share-sound.sh"]
    fn another_programs_sound_arrives() {
        let frames = Arc::new(std::sync::Mutex::new(Vec::<f32>::new()));
        let got = frames.clone();
        let sound = ShareSound::start(move |pcm| {
            let mut got = got.lock().unwrap();
            if got.len() < 48_000 * 2 * 8 {
                got.extend_from_slice(pcm);
            }
        })
        .unwrap();
        // Six seconds of 1000 Hz, as a WAV, played by pw-play.
        let dir = std::env::temp_dir().join(format!("schatter-share-sound-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("tone.wav");
        let mut pcm = Vec::new();
        for i in 0..48_000u32 * 6 {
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
        let mut player = Command::new("pw-play").arg(&wav).spawn().unwrap();
        std::thread::sleep(Duration::from_secs(5));
        let _ = player.kill();
        let _ = player.wait();
        drop(sound);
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
        let got = links(&dump, 42);
        let want: HashSet<(u64, u64)> = [(20, 10), (21, 11), (40, 10), (40, 11)].into();
        assert_eq!(got, want);
        // What is not a dump links nothing.
        assert!(links(&json!({"x": 1}), 42).is_empty());
        assert!(links(&json!([]), 42).is_empty());
    }

    // fix-09: R13-8, a start that fails leaves no sink and no thread.
    #[test]
    fn a_start_that_fails_takes_the_sink_and_its_thread_away() {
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
        let started = ShareSound::start_with(Some(dir.clone()), |_| {});
        assert!(started.is_err());
        let said = std::fs::read_to_string(&log).unwrap();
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
}
