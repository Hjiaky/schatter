//! What one look at the X11 screen costs, as the share thread makes it, for
//! a screen that is still, one where a small part changes, and one where
//! everything does:
//!
//! ```text
//! xvfb-run -a -s "-screen 0 1920x1080x24" \
//!   cargo run --release -p schatter-video --example look -- 300 pointer
//! ```
//!
//! (the number of looks for each, and `pointer` to draw the pointer in;
//! `SERVER_PID=<the X server's>` adds what the server spent).
//! The example paints the root window itself between two looks, through a
//! connection of its own, and waits until the server has done so; only the
//! look is timed.

#[cfg(target_os = "linux")]
fn main() {
    use std::time::{Duration, Instant};

    use schatter_video::capture::Capturer;
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{ChangeGCAux, ConnectionExt, CreateGCAux, Rectangle};

    let mut args = std::env::args().skip(1);
    let looks: usize = args.next().and_then(|n| n.parse().ok()).unwrap_or(300);
    let pointer = args.next().is_some_and(|a| a == "pointer");

    let (painter, number) = x11rb::connect(None).expect("an X display");
    let screen = &painter.setup().roots[number];
    let (root, width, height) = (screen.root, screen.width_in_pixels, screen.height_in_pixels);
    let gc = painter.generate_id().unwrap();
    painter
        .create_gc(
            gc,
            root,
            &CreateGCAux::new()
                .subwindow_mode(x11rb::protocol::xproto::SubwindowMode::INCLUDE_INFERIORS),
        )
        .unwrap();
    let paint = |colour: u32, rect: Rectangle| {
        painter
            .change_gc(gc, &ChangeGCAux::new().foreground(colour))
            .unwrap();
        painter.poly_fill_rectangle(root, gc, &[rect]).unwrap();
        // Done once the server answers what was asked after it.
        painter.get_input_focus().unwrap().reply().unwrap();
    };
    let whole = Rectangle {
        x: 0,
        y: 0,
        width,
        height,
    };
    paint(0x336699, whole);

    let mut capturer = Capturer::new().expect("a screen that can be captured");
    capturer.aim("screen", pointer).unwrap();
    println!(
        "{width}x{height}, {looks} looks each, pointer {}, shared memory {}, damage {}",
        if pointer { "drawn" } else { "not drawn" },
        capturer.look().is_ok() && capturer.shared(),
        capturer.watched()
    );

    let cases: [(&str, &dyn Fn(usize)); 3] = [
        ("still", &|_| {}),
        ("small", &|i| {
            // 64 × 64 that changes colour in the middle of the screen, as a
            // blinking caret or a clock would.
            paint(
                if i % 2 == 0 { 0xe01020 } else { 0x20e010 },
                Rectangle {
                    x: width as i16 / 2,
                    y: height as i16 / 2,
                    width: 64,
                    height: 64,
                },
            )
        }),
        ("all", &|i| paint(0x101010 * (i as u32 % 15 + 1), whole)),
    ];
    for (name, change) in cases {
        paint(0x336699, whole);
        capturer.look().unwrap();
        let mut times = Vec::with_capacity(looks);
        let mut changed = 0;
        let cpu = cpu_time();
        let server = server_time();
        for i in 0..looks {
            change(i);
            let at = Instant::now();
            let (_, differs) = capturer.look().unwrap();
            times.push(at.elapsed());
            changed += usize::from(differs);
        }
        let cpu = cpu_time() - cpu;
        let server = server_time().zip(server).map(|(b, a)| b - a);
        times.sort();
        let mean = times.iter().sum::<Duration>().as_secs_f64() * 1000.0 / looks as f64;
        let at = |q: usize| times[(looks * q / 100).min(looks - 1)].as_secs_f64() * 1000.0;
        println!(
            "{name:<6} mean {mean:6.3} ms  median {:6.3}  p95 {:6.3}  changed {changed}/{looks}  \
             cpu: this process {:6.3} ms a look, the X server {}",
            at(50),
            at(95),
            cpu.as_secs_f64() * 1000.0 / looks as f64,
            server.map_or("?".into(), |s| format!(
                "{:6.3} ms",
                s.as_secs_f64() * 1000.0 / looks as f64
            )),
        );
    }

    /// What the X server has spent on the processor, where `SERVER_PID`
    /// names it (in ticks of 10 ms, so only a sum over many looks says much).
    fn server_time() -> Option<Duration> {
        let pid = std::env::var("SERVER_PID").ok()?;
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
        let ticks: u64 =
            fields.get(11)?.parse::<u64>().ok()? + fields.get(12)?.parse::<u64>().ok()?;
        Some(Duration::from_millis(ticks * 10))
    }

    /// What this process has spent on the processor, all its threads.
    fn cpu_time() -> Duration {
        let mut t = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: a plain system call that writes into `t`.
        unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut t) };
        Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {
    println!("X11 only");
}
