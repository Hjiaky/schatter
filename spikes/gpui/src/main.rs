//! Can GPUI carry Schatter's interface? Three questions, one window:
//!
//! 1. A channel of 10 000 messages with mixed formatting: does it scroll?
//! 2. A 1080p picture replaced 60 times a second: can a screen share be shown?
//! 3. A tray icon and a key that works in other programs (`desk.rs`).
//!
//! `--auto` runs through the phases by itself, prints what it measured and
//! quits. Without it the window stays: scroll, press V for the video, M to
//! mute.

mod desk;
mod messages;
mod video;

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    App, Application, Bounds, Context, FocusHandle, Hsla, ImageSource, KeyBinding, ListAlignment,
    ListOffset, ListState, RenderImage, SharedString, StyledText, Window, WindowBounds,
    WindowOptions, actions, div, hsla, img, list, prelude::*, px, rgb, size,
};

use messages::Message;

actions!(spike, [ToggleVideo, ToggleMute, Quit]);

/// What the automatic run does, in order, and for how long.
const PHASES: &[(&str, Duration)] = &[
    ("warm-up", Duration::from_secs(2)),
    ("messages, still", Duration::from_secs(4)),
    ("messages, scrolling", Duration::from_secs(6)),
    ("video", Duration::from_secs(6)),
    ("video and scrolling", Duration::from_secs(6)),
];

#[derive(Default)]
struct Measured {
    /// Time from one frame to the next.
    frames: Vec<Duration>,
    /// Time the main thread was on a CPU from one frame to the next: all
    /// of GPUI's own work (layout, text, painting, handing the scene to
    /// the graphics card), without waiting for the picture to be drawn.
    cpu: Vec<Duration>,
    /// Pictures the video source made that were never shown.
    skipped: u64,
    shown: u64,
    /// Memory the process holds when the phase ends.
    memory_mb: u64,
}

struct Spike {
    focus: FocusHandle,
    messages: Arc<Vec<Message>>,
    list: ListState,
    video: Option<video::Source>,
    picture: Option<Arc<RenderImage>>,
    muted: bool,
    desk: desk::Desk,
    auto: Option<Instant>,
    phase: usize,
    measured: Vec<Measured>,
    last_frame: Option<Instant>,
    last_cpu: Option<Duration>,
    /// Shown in the corner, refreshed twice a second.
    fps: (Instant, u32, SharedString),
}

impl Spike {
    fn new(auto: bool, cx: &mut Context<Self>) -> Self {
        let messages = Arc::new(messages::generate(10_000));
        // Like a chat: anchored at the bottom. Rows are measured as they
        // come into view, so nothing is laid out that is not shown.
        let list = ListState::new(messages.len(), ListAlignment::Bottom, px(600.));
        Self {
            focus: cx.focus_handle(),
            messages,
            list,
            video: None,
            picture: None,
            muted: false,
            desk: desk::Desk::start(),
            auto: auto.then(Instant::now),
            phase: 0,
            measured: PHASES.iter().map(|_| Measured::default()).collect(),
            last_frame: None,
            last_cpu: None,
            fps: (Instant::now(), 0, "".into()),
        }
    }

    fn set_video(&mut self, on: bool, window: &mut Window) {
        if on == self.video.is_some() {
            return;
        }
        self.video = on.then(video::Source::start);
        if !on && let Some(old) = self.picture.take() {
            let _ = window.drop_image(old);
        }
    }

    fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
        self.desk.show(muted);
    }

    /// The automatic run: which phase is it, and what does that phase do
    /// in this frame?
    fn drive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(began) = self.auto else { return };
        let mut at = began.elapsed();
        let mut phase = 0;
        while phase < PHASES.len() && at >= PHASES[phase].1 {
            at -= PHASES[phase].1;
            phase += 1;
        }
        if phase != self.phase {
            self.measured[self.phase].memory_mb = memory_mb();
        }
        if phase >= PHASES.len() {
            self.report();
            cx.quit();
            return;
        }
        if phase != self.phase {
            self.phase = phase;
            self.last_frame = None;
            self.last_cpu = None;
            match PHASES[phase].0 {
                "video" => {
                    // Back to the newest message, as after a jump in a chat.
                    self.list.scroll_to(ListOffset {
                        item_ix: self.messages.len(),
                        offset_in_item: px(0.),
                    });
                    self.set_video(true, window);
                }
                "messages, scrolling" => {
                    // A jump into the middle of the history first: nothing
                    // around there has been measured yet.
                    self.list.scroll_to(ListOffset {
                        item_ix: self.messages.len() / 2,
                        offset_in_item: px(0.),
                    });
                }
                _ => {}
            }
        }
        if PHASES[phase].0.contains("scrolling") {
            // About two screens a second, towards older messages.
            self.list.scroll_by(px(-30.));
        }
    }

    fn report(&self) {
        println!(
            "\n{:<24}{:>7}{:>9}{:>9}{:>9}{:>11}{:>9}{:>9}",
            "phase", "fps", "median", "95th", "worst", "cpu median", "skipped", "memory"
        );
        for (measured, (name, time)) in self.measured.iter().zip(PHASES) {
            let ms = |d: Duration| format!("{:.1} ms", d.as_secs_f64() * 1000.0);
            let pick = |list: &[Duration], share: f64| {
                let mut sorted = list.to_vec();
                sorted.sort();
                sorted
                    .get(
                        ((sorted.len() as f64 * share) as usize)
                            .min(sorted.len().saturating_sub(1)),
                    )
                    .copied()
                    .unwrap_or_default()
            };
            println!(
                "{:<24}{:>7.1}{:>9}{:>9}{:>9}{:>11}{:>9}{:>6} MB",
                name,
                measured.frames.len() as f64 / time.as_secs_f64(),
                ms(pick(&measured.frames, 0.5)),
                ms(pick(&measured.frames, 0.95)),
                ms(pick(&measured.frames, 1.0)),
                ms(pick(&measured.cpu, 0.5)),
                if measured.shown > 0 {
                    format!("{}/{}", measured.skipped, measured.skipped + measured.shown)
                } else {
                    "".into()
                },
                measured.memory_mb,
            );
        }
        println!("global key presses seen: {}", self.desk.presses());
        println!("{}", self.desk.status());
    }
}

impl Render for Spike {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        if let Some(last) = self.last_frame.replace(now) {
            self.measured[self.phase].frames.push(now - last);
        }
        if let Some(cpu) = thread_cpu()
            && let Some(last) = self.last_cpu.replace(cpu)
        {
            self.measured[self.phase].cpu.push(cpu.saturating_sub(last));
        }
        self.drive(window, cx);

        // The key that works in other programs.
        if self.desk.take_presses() % 2 == 1 {
            self.set_muted(!self.muted);
        }

        // The newest picture replaces the one on screen; the one replaced
        // has to be taken out of the atlas by hand or it stays for good.
        if let Some(source) = &self.video {
            let (newest, skipped) = source.newest();
            self.measured[self.phase].skipped += skipped;
            if let Some(newest) = newest {
                self.measured[self.phase].shown += 1;
                if let Some(old) = self.picture.replace(newest) {
                    let _ = window.drop_image(old);
                }
            }
        }

        self.fps.1 += 1;
        if self.fps.0.elapsed() >= Duration::from_millis(500) {
            let fps = f64::from(self.fps.1) / self.fps.0.elapsed().as_secs_f64();
            self.fps = (now, 0, format!("{fps:.0} frames a second").into());
        }

        let messages = self.messages.clone();
        let tree = div()
            .id("spike")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ToggleVideo, window, _| {
                this.set_video(this.video.is_none(), window)
            }))
            .on_action(cx.listener(|this, _: &ToggleMute, _, _| this.set_muted(!this.muted)))
            .size_full()
            .flex()
            .bg(rgb(0x1b1d22))
            .text_color(rgb(0xd7dae0))
            .text_size(px(14.))
            .child(sidebar(self.muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(44.))
                            .flex_none()
                            .px_4()
                            .flex()
                            .items_center()
                            .justify_between()
                            .border_b_1()
                            .border_color(rgb(0x2b2e36))
                            .child(div().font_weight(gpui::FontWeight::BOLD).child("# general"))
                            .child(div().text_color(rgb(0x8b90a0)).child(self.fps.2.clone())),
                    )
                    .child(
                        list(self.list.clone(), move |ix, _window, _cx| {
                            row(&messages[ix]).into_any_element()
                        })
                        .flex_1()
                        .w_full(),
                    ),
            )
            .child(stage(
                self.picture.clone(),
                PHASES[self.phase].0,
                self.auto.is_some(),
            ));

        // Frame after frame, to see how many there can be. An application
        // would only ask for the next one while something moves.
        window.request_animation_frame();
        tree
    }
}

fn sidebar(muted: bool) -> impl IntoElement {
    let channel = |name: &'static str, active: bool| {
        div()
            .px_3()
            .py_1()
            .rounded_md()
            .when(active, |d| d.bg(rgb(0x2f333d)))
            .child(name)
    };
    div()
        .w(px(220.))
        .flex_none()
        .h_full()
        .bg(rgb(0x16181c))
        .p_2()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .px_3()
                .py_2()
                .font_weight(gpui::FontWeight::BOLD)
                .child("Harbour"),
        )
        .child(channel("# general", true))
        .child(channel("# plans", false))
        .child(channel("# pictures", false))
        .child(
            div()
                .px_3()
                .pt_4()
                .text_color(rgb(0x8b90a0))
                .child("Lounge"),
        )
        .child(
            div()
                .px_3()
                .py_1()
                .flex()
                .gap_2()
                .items_center()
                .child(div().size(px(10.)).rounded_full().bg(if muted {
                    rgb(0xd9534f)
                } else {
                    rgb(0x4caf6a)
                }))
                .child(if muted { "Olivia (muted)" } else { "Olivia" }),
        )
}

/// One message: a round picture, who and when, and the text with its
/// formatting as highlights over one run of text, which wraps.
fn row(m: &Message) -> impl IntoElement {
    div()
        .w_full()
        .px_4()
        .py_1p5()
        .flex()
        .gap_3()
        .child(div().size(px(36.)).flex_none().rounded_full().bg(m.color))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .items_baseline()
                        .child(
                            div()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(m.color)
                                .child(m.author.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(0x8b90a0))
                                .child(m.time.clone()),
                        ),
                )
                .child(StyledText::new(m.text.clone()).with_highlights(m.highlights.clone())),
        )
}

fn stage(picture: Option<Arc<RenderImage>>, phase: &'static str, auto: bool) -> impl IntoElement {
    let dim: Hsla = hsla(0., 0., 1., 0.55);
    div()
        .w(px(640.))
        .flex_none()
        .h_full()
        .bg(rgb(0x121317))
        .p_3()
        .flex()
        .flex_col()
        .gap_2()
        .child(div().text_color(dim).child("Olivia's screen, 1920 × 1080"))
        .child(match picture {
            // The picture is scaled to the width it is given.
            Some(picture) => img(ImageSource::Render(picture))
                .w_full()
                .h(px(346.))
                .into_any_element(),
            None => div()
                .w_full()
                .h(px(346.))
                .bg(rgb(0x0b0c0f))
                .flex()
                .items_center()
                .justify_center()
                .text_color(dim)
                .child("no share (V starts one)")
                .into_any_element(),
        })
        .when(auto, |d| d.child(div().text_color(dim).child(phase)))
}

/// How long this thread has been on a CPU, from the kernel's bookkeeping.
fn thread_cpu() -> Option<Duration> {
    let stat = std::fs::read_to_string("/proc/thread-self/schedstat").ok()?;
    Some(Duration::from_nanos(stat.split(' ').next()?.parse().ok()?))
}

/// Resident memory of this process.
fn memory_mb() -> u64 {
    std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|s| s.split(' ').nth(1)?.parse::<u64>().ok())
        .map_or(0, |pages| pages * 4096 / 1_000_000)
}

struct Stderr;

impl log::Log for Stderr {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Warn
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            eprintln!("[{}] {}: {}", r.level(), r.target(), r.args());
        }
    }
    fn flush(&self) {}
}

fn main() {
    log::set_logger(&Stderr).ok();
    log::set_max_level(log::LevelFilter::Warn);
    let auto = std::env::args().any(|a| a == "--auto");

    Application::new().run(move |cx: &mut App| {
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.bind_keys([
            KeyBinding::new("v", ToggleVideo, None),
            KeyBinding::new("m", ToggleMute, None),
            KeyBinding::new("ctrl-q", Quit, None),
        ]);
        let bounds = Bounds::centered(None, size(px(1500.), px(900.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |window, cx| {
                let spike = cx.new(|cx| Spike::new(auto, cx));
                spike.read(cx).focus.focus(window);
                spike
            },
        )
        .expect("a window");
        cx.activate(true);
    });
}
