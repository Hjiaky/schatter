//! Shares the screen through the desktop's portal as the program does, for
//! a few seconds, and says what came: `cargo run -p schatter-video --example
//! portal_probe -- [seconds] [out.ppm] [token-file]`. With a token file, the
//! desktop's restore token is read from it and written to it, so that a
//! second run is not asked. Run by `native/wayland-share.sh`.
#[cfg(target_os = "linux")]
fn main() {
    let mut args = std::env::args().skip(1);
    let seconds: u64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(3);
    let out = args.next().filter(|p| !p.is_empty());
    let token_file = args.next();
    let started = std::time::Instant::now();
    let mut request = schatter_video::wayland::Request::new(
        std::env::var_os("PROBE_NO_POINTER").is_none(),
        Default::default(),
    );
    request.restore = token_file
        .as_ref()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .map(|t| t.trim().to_owned());
    println!("PROBE asking with a token: {}", request.restore.is_some());
    let mut portal = match schatter_video::wayland::Portal::start(request) {
        Ok(p) => p,
        Err(why) => {
            println!("PROBE start failed after {:?}: {why}", started.elapsed());
            std::process::exit(2);
        }
    };
    println!("PROBE started in {:?}", started.elapsed());
    println!("PROBE token given: {}", portal.restore_token().is_some());
    if let (Some(file), Some(token)) = (&token_file, portal.restore_token()) {
        let _ = std::fs::write(file, token);
    }
    let end = std::time::Instant::now() + std::time::Duration::from_secs(seconds);
    let (mut n, mut last_size) = (0u32, (0, 0));
    let mut last = None;
    let mut seen: Vec<[u8; 3]> = Vec::new();
    while std::time::Instant::now() < end {
        match portal.grab() {
            Ok(p) => {
                n += 1;
                if (p.width, p.height) != last_size {
                    last_size = (p.width, p.height);
                    println!("PROBE size {}x{}", p.width, p.height);
                }
                let at = (p.width as usize * 5 + 5) * 4;
                let px = [p.bgra[at + 2], p.bgra[at + 1], p.bgra[at]];
                if seen.last() != Some(&px) && seen.len() < 64 {
                    seen.push(px);
                }
                last = Some(p);
            }
            Err(why) => {
                println!("PROBE ended: {why}");
                break;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    println!("PROBE pictures {n}");
    let hex: Vec<String> = seen
        .iter()
        .map(|p| format!("{:02x}{:02x}{:02x}", p[0], p[1], p[2]))
        .collect();
    println!("PROBE colours {}", hex.join(" "));
    if let (Some(p), Some(path)) = (last, out) {
        let mut ppm = format!("P6\n{} {}\n255\n", p.width, p.height).into_bytes();
        for px in p.bgra.as_chunks::<4>().0 {
            ppm.extend_from_slice(&[px[2], px[1], px[0]]);
        }
        let _ = std::fs::write(path, ppm);
    }
}
#[cfg(not(target_os = "linux"))]
fn main() {}
