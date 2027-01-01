//! With the path of an input of `frames`, plays it step by step. Without, what is in `fixture.json`, one line for each frame: the numbers a sequence of `frames` names.
use schatter_fuzz_mls::FIXTURE;
use schatter_mls::wire::Frame;

fn main() {
    if let Some(path) = std::env::args().nth(1) {
        return schatter_fuzz_mls::sequence::play(&std::fs::read(path).unwrap(), true);
    }
    for (name, all) in [("honest", &FIXTURE.honest), ("own", &FIXTURE.own)] {
        for (n, frame) in all.iter().enumerate() {
            let what = match frame {
                Frame::MlsReady { channels, .. } => format!("ready {channels:?}"),
                Frame::MlsGroup {
                    generation, epoch, ..
                } => format!("group {generation}/{epoch}"),
                Frame::MlsLog {
                    generation,
                    epoch,
                    commits,
                    cut,
                    restart,
                    ..
                } => {
                    format!(
                        "log {generation}/{epoch}: {}, cut {cut}, restart {}",
                        commits.len(),
                        restart.is_some()
                    )
                }
                Frame::MlsCommit {
                    generation, epoch, ..
                } => format!("commit {generation}/{epoch}"),
                Frame::MlsWelcome {
                    generation, epoch, ..
                } => format!("welcome {generation}/{epoch}"),
                other => format!("{other:?}").chars().take(60).collect(),
            };
            println!("{name} {n}: {what}");
        }
    }
}
