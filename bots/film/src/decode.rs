//! A film as H.264 pictures and Opus sound: two `ffmpeg` processes decode
//! the file (pictures scaled, sound as 48 kHz stereo), OpenH264 and libopus
//! encode on threads of their own, each a few frames ahead.
//!
//! The file and what ffmpeg makes of it are not trusted: every read is of
//! a fixed size (one picture, 20 ms of sound), ffmpeg gets nothing on its
//! standard input and its errors go nowhere, and the processes are killed
//! and reaped whenever the film is dropped, however it ends. A process that
//! hangs stalls only its own thread, which ends when the process is killed.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use openh264::Timestamp;
use openh264::encoder::{
    BitRate, Complexity, Encoder, EncoderConfig, FrameRate, FrameType, IntraFramePeriod, Profile,
    RateControlMode, SpsPpsStrategy, UsageType,
};
use openh264::formats::YUVSlices;
use schatter_bot_media::ahead::{Ahead, Busy, Feed, Pool};
use schatter_bot_media::opus::{FRAME, music_encoder};

/// What the picture is made into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shape {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub kbit: u32,
}

/// One encoded picture.
pub struct Picture {
    /// H.264, Annex B, constrained baseline.
    pub data: Vec<u8>,
    /// Its number from where the film was started.
    pub index: u64,
}

/// Pictures decoded ahead: a tenth of a second, so that a keyframe asked
/// for comes soon.
const PICTURES_AHEAD: usize = 3;
/// Sound decoded ahead: half a second.
const SOUND_AHEAD: usize = 25;

/// The processes of a film, killed and reaped when dropped.
struct Children(Vec<Child>);

impl Drop for Children {
    fn drop(&mut self) {
        for child in &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// A film being decoded from a place in it on.
pub struct Film {
    pub video: Ahead<Picture>,
    pub audio: Ahead<Vec<u8>>,
    /// Set to have the next picture a keyframe.
    pub keyframe: Arc<AtomicBool>,
    // Dropped last: the threads see their readers gone, then their input.
    _children: Children,
}

fn ffmpeg(ffmpeg: &Path, args: &[String]) -> Result<Child, String> {
    Command::new(ffmpeg)
        .args(["-nostdin", "-loglevel", "error", "-threads", "2"])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("ffmpeg could not be started ({e}); is it installed?"))
}

/// Starts decoding `file` from `from` on.
pub fn start(
    pool: &Pool,
    bin: &Path,
    file: &Path,
    from: Duration,
    shape: Shape,
) -> Result<Film, String> {
    let at = format!("{:.3}", from.as_secs_f64());
    let path = file.display().to_string();
    let (w, h, fps) = (shape.width, shape.height, shape.fps);
    let filter = format!(
        "scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,fps={fps},format=yuv420p"
    );
    let mut children = Children(Vec::new());
    let mut video = ffmpeg(
        bin,
        &[
            "-ss", &at, "-i", &path, "-an", "-sn", "-dn", "-vf", &filter, "-f", "rawvideo",
            "pipe:1",
        ]
        .map(String::from),
    )?;
    let video_out = video.stdout.take();
    children.0.push(video);
    let mut audio = ffmpeg(
        bin,
        &[
            "-ss", &at, "-i", &path, "-vn", "-sn", "-dn", "-ac", "2", "-ar", "48000", "-f",
            "f32le", "pipe:1",
        ]
        .map(String::from),
    )?;
    let audio_out = audio.stdout.take();
    children.0.push(audio);
    let (Some(video_out), Some(audio_out)) = (video_out, audio_out) else {
        return Err("ffmpeg gave no output".into());
    };
    let keyframe = Arc::new(AtomicBool::new(false));
    let wanted = keyframe.clone();
    let busy = |_: Busy| "still busy with what came before".to_owned();
    let video = Ahead::start(pool, "h264", PICTURES_AHEAD, move |feed| {
        pictures(video_out, shape, wanted, feed)
    })
    .map_err(busy)?;
    let audio = Ahead::start(pool, "opus", SOUND_AHEAD, move |feed| {
        sound(audio_out, feed)
    })
    .map_err(busy)?;
    Ok(Film {
        video,
        audio,
        keyframe,
        _children: children,
    })
}

/// Pictures from ffmpeg, encoded as the core sends them.
fn pictures(mut out: ChildStdout, shape: Shape, keyframe: Arc<AtomicBool>, feed: Feed<Picture>) {
    let config = EncoderConfig::new()
        .usage_type(UsageType::CameraVideoRealTime)
        .profile(Profile::Baseline)
        .rate_control_mode(RateControlMode::Bitrate)
        .bitrate(BitRate::from_bps(shape.kbit.saturating_mul(1000)))
        .max_frame_rate(FrameRate::from_hz(shape.fps as f32))
        .skip_frames(false)
        .sps_pps_strategy(SpsPpsStrategy::ConstantId)
        // A keyframe at least every ten seconds, so a viewer who lost one
        // does not wait for long; more on request and at every cut.
        .intra_frame_period(IntraFramePeriod::from_num_frames(
            shape.fps.saturating_mul(10),
        ))
        .complexity(Complexity::Medium)
        .num_threads(1);
    let Ok(mut encoder) = Encoder::with_api_config(openh264::OpenH264API::from_source(), config)
    else {
        return;
    };
    let (w, h) = (shape.width as usize, shape.height as usize);
    let mut frame = vec![0u8; w * h * 3 / 2];
    let mut index: u64 = 0;
    while out.read_exact(&mut frame).is_ok() {
        let (y, chroma) = frame.split_at(w * h);
        let (u, v) = chroma.split_at((w / 2) * (h / 2));
        let source = YUVSlices::new((y, u, v), (w, h), (w, w / 2, w / 2));
        if keyframe.swap(false, Ordering::AcqRel) && index > 0 {
            encoder.force_intra_frame();
        }
        let ms = index.saturating_mul(1000) / u64::from(shape.fps.max(1));
        let Ok(stream) = encoder.encode_at(&source, Timestamp::from_millis(ms)) else {
            return;
        };
        let this = index;
        index += 1;
        if stream.frame_type() == FrameType::Skip {
            continue;
        }
        let data = stream.to_vec();
        if data.is_empty() {
            continue;
        }
        if !feed.put(Picture { data, index: this }) {
            return;
        }
    }
}

/// Sound from ffmpeg, as stereo Opus frames of 20 ms.
fn sound(mut out: ChildStdout, feed: Feed<Vec<u8>>) {
    let Ok(mut encoder) = music_encoder(128) else {
        return;
    };
    let mut raw = vec![0u8; FRAME * 2 * 4];
    let mut pcm = vec![0f32; FRAME * 2];
    let mut packet = vec![0u8; 4000];
    while out.read_exact(&mut raw).is_ok() {
        for (s, b) in pcm.iter_mut().zip(raw.chunks_exact(4)) {
            let x = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            *s = if x.is_finite() {
                x.clamp(-1.0, 1.0)
            } else {
                0.0
            };
        }
        let Ok(len) = encoder.encode_float(&pcm, &mut packet) else {
            return;
        };
        if !feed.put(packet[..len].to_vec()) {
            return;
        }
    }
}

/// How long the film is, as `ffprobe` (beside `ffmpeg`) says, within ten
/// seconds and in at most 256 bytes; `None` if it cannot say.
pub async fn length(ffprobe: &Path, file: &Path) -> Option<Duration> {
    use tokio::io::AsyncReadExt;
    let mut child = tokio::process::Command::new(ffprobe)
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=nw=1:nk=1",
        ])
        .arg(file)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let mut out = child.stdout.take()?.take(256);
    let mut text = String::new();
    let read = tokio::time::timeout(Duration::from_secs(10), out.read_to_string(&mut text)).await;
    let _ = child.kill().await;
    let _ = child.wait().await;
    read.ok()?.ok()?;
    let secs: f64 = text.trim().parse().ok()?;
    (secs.is_finite() && secs > 0.0 && secs < 86_400.0 * 7.0).then(|| Duration::from_secs_f64(secs))
}

/// `ffprobe` next to the `ffmpeg` given (or on the path, for a bare name).
pub fn ffprobe_beside(ffmpeg: &Path) -> PathBuf {
    match ffmpeg.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.join("ffprobe"),
        _ => PathBuf::from("ffprobe"),
    }
}
