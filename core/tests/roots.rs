//! The authorities this computer trusts: a server whose certificate one
//! of them vouches for is connected to without more, and a store that
//! cannot be read stands in nobody's way.
//!
//! Where the store is, is the process's own to say (`SSL_CERT_FILE`), so
//! the test runs itself once more for each store it tries.

// Tests may end on what they did not expect; the code they test may not.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::start_with;
use schatter_core::{Error, Identity, Options, Session};

/// Says to the test that it is the one started by the other: the
/// server's address, and what is tried.
const CHILD: &str = "SCHATTER_ROOTS_TEST";

#[tokio::test]
async fn the_systems_roots_are_trusted_and_a_broken_store_is_no_harm() {
    if let Ok(told) = std::env::var(CHILD) {
        let (address, pem, mode) = {
            let mut parts = told.split('|');
            (
                parts.next().unwrap().to_owned(),
                parts.next().unwrap().to_owned(),
                parts.next().unwrap().to_owned(),
            )
        };
        let olivia = Identity::generate("Olivia").unwrap();
        let plain = Session::connect(&olivia, &Options::new(&address)).await;
        if mode == "store" {
            // Nothing added by hand: the store vouches.
            let (_, ready) = plain.unwrap();
            assert_eq!(ready.me.id, olivia.id());
        } else {
            // No authority vouches, and that is all that is wrong: the
            // server's own key does, which nobody took yet.
            assert!(matches!(&plain, Err(Error::NewServer { .. })), "{plain:?}");
            let mut options = Options::new(&address);
            options.extra_roots = vec![pem_to_der(&std::fs::read_to_string(pem).unwrap())];
            let (_, ready) = Session::connect(&olivia, &options).await.unwrap();
            assert_eq!(ready.me.id, olivia.id());
        }
        return;
    }

    let server = start_with(&["--open", "--tls-self-signed"]).await;
    let address = format!("https://localhost:{}", server.addr.port());
    let pem = server.dir.join("tls/cert.pem");
    let broken = server.dir.join("broken.pem");
    std::fs::write(
        &broken,
        "-----BEGIN CERTIFICATE-----\nnot one\n-----END CERTIFICATE-----\n\0\u{1}garbage",
    )
    .unwrap();
    let nowhere = server.dir.join("nowhere");
    for (mode, store) in [("store", &pem), ("broken", &broken), ("missing", &nowhere)] {
        let told = format!("{address}|{}|{mode}", pem.display());
        let exe = std::env::current_exe().unwrap();
        let (store, nowhere) = (store.clone(), nowhere.clone());
        let out = tokio::task::spawn_blocking(move || {
            std::process::Command::new(exe)
                .args([
                    "--exact",
                    "the_systems_roots_are_trusted_and_a_broken_store_is_no_harm",
                    "--nocapture",
                ])
                .env(CHILD, told)
                .env("SSL_CERT_FILE", store)
                .env("SSL_CERT_DIR", nowhere)
                .output()
                .unwrap()
        })
        .await
        .unwrap();
        assert!(
            out.status.success(),
            "{mode}: {}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

fn pem_to_der(pem: &str) -> Vec<u8> {
    use base64::Engine;
    let body: String = pem.lines().filter(|l| !l.starts_with("-----")).collect();
    base64::engine::general_purpose::STANDARD
        .decode(body)
        .unwrap()
}
