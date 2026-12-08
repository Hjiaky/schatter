# Notepad

A page of plain text for one person, as a Schatter app module
(`docs/design/apps-proposal.md`, step 4): the first app that is not a game.
It is written to find out what the app interface still lacks, and uses all
three of its additions: typed text (input kind 8), a blob of its own (`load`,
`save`) and a section that says what it is (`schatter-app`).

- Typed characters go in at a caret; Backspace and Delete take out, Enter
  makes a line, Tab two spaces, the arrows move the caret, a click puts it
  there, the wheel scrolls.
- At most 16 000 bytes. It says when the page is full.
- Lines wrap every 44 characters. A module cannot measure text, so the size
  (20) and the count are chosen so that rows fit the 960 × 640 view even if
  every character were a whole em wide: the widest text clips at the margin,
  it never runs into anything. The caret and a click assume an average
  letter, 11 units wide, and drift from the text by a little in a
  proportional font.
- It saves a moment (1.5 s) after the last change, and at the latest 10 s
  after the first unsaved one; a save the host refuses is tried again after
  5 s, 10 s, … up to a minute. What it loads is anyone's bytes: invalid
  UTF-8 and control characters are dropped, a tab is a space, and at most
  16 000 bytes are read. Where the host keeps nothing it says "Not saved" and
  goes on working.
- It takes one seat, sends nothing to a table, and `game_message` does
  nothing. English and German (input kind 7).

```bash
rustup target add wasm32-unknown-unknown
games/notepad/build.sh            # test, build, copy
games/notepad/build.sh --check    # build twice from nothing; compare with the committed file
```

The built module (about 12 kB) goes to
`native/crates/game/modules/notepad.wasm` with its SHA-256 beside it, where
`native/crates/game/tests/notepad.rs` takes it from. It is not in `client/`
(the web client does not run apps) and not among the games compiled into the
native client. To use it, copy `notepad.wasm` into the `apps` folder of the
native client's directory.

It is its own cargo project, in no workspace, with no dependencies. With
`rustc` 1.97.0 two builds from nothing give the same bytes.

The logic (the page, the caret, the rows, loading, saving by the clock, the
frames) is tested natively here with a fake host; `native/crates/game/tests/notepad.rs`
runs the built module.
