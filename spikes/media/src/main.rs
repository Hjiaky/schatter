//! The media spike: see README.md.

mod audio;
mod film;
mod music;
mod server;
mod stats;

use std::path::PathBuf;

use anyhow::{Result, anyhow, bail};
use schatter_core::voice::Call;
use schatter_core::{Event, Session};
use tokio::io::AsyncBufReadExt;

/// In `--browser` mode: waits for a line `go` on stdin (the Playwright
/// script writes it once its page is in the call), pumping the bot's
/// session and call meanwhile.
pub async fn browser_gate(bot: &mut Session, call: &mut Call) -> Result<()> {
    let mut lines = tokio::io::BufReader::new(tokio::io::stdin()).lines();
    loop {
        tokio::select! {
            line = lines.next_line() => match line? {
                Some(l) if l.trim() == "go" => return Ok(()),
                Some(_) => {}
                None => bail!("stdin closed before go"),
            },
            e = bot.next() => if let Some(Event::Frame(f)) = e { call.signal(&f); },
            _ = call.next() => {},
        }
    }
}

fn usage() -> ! {
    eprintln!(
        "usage:
  media-spike music FILE [--seconds N] [--bitrate BPS] [--pause AT:FOR]... [--stamp-gaps] [--wav OUT] [--browser]
  media-spike film FILE [--seconds N] [--width W --height H --fps F] [--kbit K] [--browser] [--gop N]
  media-spike churn [--joins N]
  server arguments after `--` (e.g. -- --screen-max-mbit 4)"
    );
    std::process::exit(2)
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let server_args = match args.iter().position(|a| a == "--") {
        Some(i) => {
            let rest = args.split_off(i + 1);
            args.pop();
            rest
        }
        None => Vec::new(),
    };
    let Some(cmd) = args.first().cloned() else {
        usage()
    };
    let flag = |name: &str| args.iter().any(|a| a == name);
    let value = |name: &str| -> Option<String> {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let num = |name: &str, default: f64| -> f64 {
        value(name).and_then(|v| v.parse().ok()).unwrap_or(default)
    };
    let report = match cmd.as_str() {
        "music" => {
            let file = PathBuf::from(args.get(1).ok_or(anyhow!("which file?"))?);
            let mut pauses = Vec::new();
            for (i, a) in args.iter().enumerate() {
                if a == "--pause" {
                    let v = args.get(i + 1).ok_or(anyhow!("--pause AT:FOR"))?;
                    let (at, len) = v.split_once(':').ok_or(anyhow!("--pause AT:FOR"))?;
                    pauses.push((at.parse()?, len.parse()?));
                }
            }
            music::run(music::Opts {
                file,
                seconds: num("--seconds", 60.0),
                bitrate: num("--bitrate", 128_000.0) as i32,
                pauses,
                stamp_gaps: flag("--stamp-gaps"),
                browser: flag("--browser"),
                wav: value("--wav").map(PathBuf::from),
                server_args,
            })
            .await?
        }
        "film" => {
            let file = PathBuf::from(args.get(1).ok_or(anyhow!("which file?"))?);
            film::run(film::Opts {
                file,
                seconds: num("--seconds", 60.0),
                width: num("--width", 1280.0) as u32,
                height: num("--height", 720.0) as u32,
                fps: num("--fps", 30.0) as u32,
                kbit: num("--kbit", 2500.0) as u32,
                gop: value("--gop").and_then(|v| v.parse().ok()),
                pause: value("--pause").and_then(|v| {
                    let (a, b) = v.split_once(':')?;
                    Some((a.parse().ok()?, b.parse().ok()?))
                }),
                pause_silence: flag("--pause-silence"),
                browser: flag("--browser"),
                server_args,
            })
            .await?
        }
        "churn" => film::churn(num("--joins", 140.0) as usize, server_args).await?,
        "serve" => {
            // A server with an owner and nothing else, for browser.mjs's
            // control: prints an invite and stays until stdin closes.
            let p = server::people(&server_args).await?;
            let mut owner = p.owner;
            let code = server::invite(&mut owner).await?;
            println!("BROWSER {}/#invite={code} BOT none", p.server.url);
            let mut lines = tokio::io::BufReader::new(tokio::io::stdin()).lines();
            loop {
                tokio::select! {
                    l = lines.next_line() => if !matches!(l, Ok(Some(_))) { break },
                    _ = owner.next() => {},
                }
            }
            serde_json::json!({"what": "serve"})
        }
        _ => usage(),
    };
    println!("REPORT {}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
