use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use super::handoff::{KeptToken, Reopens, TOKEN_ARG, launch, reopens};

#[test]
fn a_launch_token_leaves_the_arguments() {
    let got = launch(vec![format!("{TOKEN_ARG}compositor-token"), "myapp://open?id=1".into(), "--flag".into()]);
    assert_eq!(got.token.as_deref(), Some("compositor-token"));
    assert_eq!(got.args, ["myapp://open?id=1", "--flag"], "a relaunch doesn't pass the token on");
    assert_eq!(got.links, ["myapp://open?id=1"]);
    assert!(got.files.is_empty());

    let file = launch(vec!["file:///tmp/a.torrent".into()]);
    assert_eq!((file.links.len(), file.files.as_slice()), (0, &[PathBuf::from("/tmp/a.torrent")][..]), "a later launch's %U file reaches on_open_files");
    assert!(!reopens(&file.links, &file.files));

    let empty = launch(vec![TOKEN_ARG.to_owned()]);
    assert_eq!((empty.token, empty.args.len()), (None, 0), "an empty token is none");
}

#[test]
fn a_kept_token_is_used_once_and_lapses() {
    let now = crate::time::now();
    let mut kept = KeptToken::default();
    kept.keep(Some(String::new()), now);
    assert!(!kept.waiting(now), "an empty token isn't kept");

    kept.keep(Some("t1".into()), now);
    assert!(kept.waiting(now + Duration::from_secs(19)));
    assert_eq!(kept.take(now + Duration::from_secs(1)).as_deref(), Some("t1"));
    assert_eq!(kept.take(now + Duration::from_secs(1)), None, "used once");

    kept.keep(Some("t2".into()), now);
    assert!(!kept.waiting(now + Duration::from_secs(20)), "lapsed");
    assert_eq!(kept.take(now + Duration::from_secs(20)), None);
}

#[test]
fn files_alone_dont_reopen() {
    let files = [PathBuf::from("/tmp/a.torrent")];
    assert!(!reopens(&[], &files), "files go to on_open_files, not a reopen");
    assert!(!reopens(&["myapp://open".to_owned()], &[]), "links go to on_open_url");
    assert!(reopens(&[], &[]), "a launch with neither reopens");
}

/// Schatter's change: a launch without links that comes before the loop runs (the first window
/// still being made) waits for it and reaches `App::on_reopen` then; it isn't taken for one that
/// came after the loop ended (`exited`), which only a loop that is gone is.
#[test]
fn a_reopen_before_the_loop_runs_waits_for_it() {
    let mut reopens = Reopens::new();
    assert!(!reopens.started());
    assert!(reopens.reopen(), "before the loop: kept, not taken for a loop that ended");
    assert!(reopens.reopen(), "a second one is kept with it");

    let sent = Arc::new(AtomicUsize::new(0));
    let counted = sent.clone();
    assert!(reopens.start(Box::new(move || { counted.fetch_add(1, Ordering::Relaxed); true })));
    assert!(reopens.started());
    assert_eq!(sent.load(Ordering::Relaxed), 1, "sent once the loop runs, as one");

    assert!(reopens.reopen());
    assert_eq!(sent.load(Ordering::Relaxed), 2, "from then on sent at once");

    let mut gone = Reopens::new();
    assert!(gone.start(Box::new(|| false)), "nothing kept: nothing to send");
    assert!(!gone.reopen(), "a loop that is gone doesn't take it");

    let mut late = Reopens::new();
    assert!(late.reopen());
    assert!(!late.start(Box::new(|| false)), "a kept reopen the loop couldn't take is said so");
}
