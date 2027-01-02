# Fuzz targets for encrypted channels

What a server, a member and a disk hand to `mls/`, fuzzed with libFuzzer through `cargo fuzz`. Its own
crate with an empty `[workspace]`, as `fuzz-core/` is.

| target | what it feeds |
|---|---|
| `commit` | commits, as they come and signed as a member or a joiner would: to `Outside::take`, and to a device. Whatever is taken has to leave a group that holds to the rules |
| `state` | a group's public state, the info also signed: `Outside::new`, `Founding::hash` |
| `package` | key packages: `check_package` |
| `welcome` | a welcome and its tree, to a device that was let in |
| `stored` | what a disk gives back: the device, a group, its keys |
| `message` | `meta` and `content`, sealed or not; and the exit, over any frame |
| `frames` | a server as a sequence: frames of a real group and of one the server made itself with a puppet in it, in any order and under any number, with time passing, presses, and starts from the disk. A device never writes for the puppet, and is never "open" with it, before its person said yes |

```sh
rustup toolchain install nightly
cargo install cargo-fuzz --locked
cd fuzz-mls
cargo run --release --example seeds -- --keep     # the seeds, out of fixture.json
cargo +nightly fuzz build --fuzz-dir . -O
./run.sh 600 frames commit                        # seconds, targets
# Sequences without the address sanitizer: 145 a second and not 22. None of our code there is unsafe.
cargo +nightly fuzz build --fuzz-dir . -O --sanitizer none frames && ./run.sh 30000 frames
cargo run --release --example show                # what the numbers in a sequence name
cargo run --release --example show -- artifacts/frames/crash-…   # plays one, step by step
```

`fixture.json` holds the real group: three devices with their disks, what the server sent, its own group. It
is in the repository because keys are made by chance, and a finding counts only with the group it was found
in. After a change to what a device stores, make it anew: `cargo run --release --example seeds`, then the
seeds.

That `frames` sees what it is there to see was tried: with the fault put back in by which a puppet became
known, 25 of the seeds end in it. `found/` holds what the targets found, minimised: three ways in which a
device was open with the puppet in it, and a text that was sealed and opened for nobody. Each has its test in
`mls/tests/hostile.rs`.

What was run in January 2027: commits, states and welcomes 13 minutes each, disks 20, key packages 5,
messages 15; sequences until each finding, and after the last one for eight hours, three side by side: five
million of them, without another. No panic, nothing that hung. Before the long run the faults that had been
found were put back in, to see that the target still ends in them.
