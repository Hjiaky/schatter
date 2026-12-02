//! Any bytes as the answer of an HTTP server to `http::get`: a real
//! connection on 127.0.0.1, the bytes written in pieces of the fuzzer's
//! choosing, then the connection closed. Nothing panics; a body is never
//! longer than was asked for; and since the server has closed, the request
//! ends without waiting for its time to run out.
#![no_main]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use arbitrary::Arbitrary;
use libfuzzer_sys::fuzz_target;
use schatter_core::http::{self, Limits};
use schatter_core::Error;
use schatter_fuzz_core::violated;

#[derive(Arbitrary, Debug)]
struct Input {
    max_body: u16,
    /// The answer, in the pieces it is written in.
    pieces: Vec<Vec<u8>>,
}

static ANSWER: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());

fn server() -> SocketAddr {
    static ADDR: OnceLock<SocketAddr> = OnceLock::new();
    *ADDR.get_or_init(|| {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
                let mut head = Vec::new();
                let mut buf = [0u8; 1024];
                while !head.windows(4).any(|w| w == b"\r\n\r\n") && head.len() < 8192 {
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => head.extend_from_slice(&buf[..n]),
                    }
                }
                let pieces = ANSWER.lock().unwrap().clone();
                for piece in pieces {
                    if stream.write_all(&piece).is_err() {
                        break;
                    }
                    let _ = stream.flush();
                }
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
        });
        addr
    })
}

fn runtime() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
    })
}

fuzz_target!(|input: Input| {
    let addr = server();
    let total: usize = input.pieces.iter().map(Vec::len).sum();
    if total > 1 << 20 {
        return;
    }
    *ANSWER.lock().unwrap() = input.pieces.into_iter().take(64).collect();
    let max_body = usize::from(input.max_body);
    let limits = Limits::new(max_body, Duration::from_secs(3));
    let start = Instant::now();
    let result = runtime().block_on(http::get(&format!("http://{addr}"), "/a", &limits));
    let took = start.elapsed();
    match result {
        Ok(response) => {
            if response.body.len() > max_body {
                violated("http_body_bound", || {
                    format!("a body of {} bytes, {max_body} asked for", response.body.len())
                });
            }
            if response.content_type.as_ref().is_some_and(|t| t.len() > 132) {
                violated("http_type_bound", || "a long content type".into());
            }
        }
        Err(Error::Timeout(_)) => violated("http_hang", || {
            format!("a closed connection timed out after {took:?}")
        }),
        Err(e) => {
            let text = e.to_string();
            if text.len() > 600 {
                violated("http_error_long", || format!("an error of {} bytes", text.len()));
            }
        }
    }
});
