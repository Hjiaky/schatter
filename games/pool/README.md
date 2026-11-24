# Pool

Eight-ball for two as a Schatter game module
(`docs/design/games-proposal.md`). Built for `wasm32-unknown-unknown` into a
module of about 30 kB that the native client includes
(`native/crates/game/modules/pool.wasm`):

```bash
rustup target add wasm32-unknown-unknown
games/pool/build.sh            # test, build, copy, write the SHA-256
games/pool/build.sh --check    # build twice from nothing; compare with the committed file
```

It is its own cargo project, in no workspace, with no dependencies. With
`rustc` 1.97.0 two builds from nothing give the same bytes; another compiler
may not, and the hash an invitation names would then differ.

## Every client computes the same table

Only shots travel; every client computes what they do. That holds only if
the same shots give the same table everywhere, so:

- **No floats.** Lengths are in 1/1024 µm, velocities in those per
  millisecond, all `i64`; square roots by Newton in integers, sine and
  cosine by CORDIC. The module has no float instruction at all, and the
  host refuses modules that do.
- **A fixed step.** Time goes in steps of 1 ms, each cut into as many
  sub-steps (at most 8) as it takes for no ball to move more than 2 mm in
  one, so that nothing passes through a ball (57 mm) or a cushion. The
  number of sub-steps depends on the table only.
- **A fixed order.** Within a sub-step balls move, then every pair is
  resolved in the order 0–1, 0–2, … 14–15, then cushions and pockets ball
  by ball; friction once per step.
- **Nothing from outside.** `now_ms` only says how many steps to animate in
  a frame (at most 50); the result is the same however they are cut. No
  randomness: the break is seat 0's.
- **Lockstep.** A shot is applied when it comes back from the table, in
  the table's order, the shooter's own included, never when it is made.

**The state hash** is FNV-1a over every ball (on the table, position,
velocity) and the rules (whose turn, groups, shots, outcome). Every shot
names the hash of the table it was aimed at; every seated player says the
hash after each shot. A difference stops the game: "Stopped: your games
differ after shot N".

## The rules, simplified

In:

- Seat 0 breaks. A ball potted on the break keeps the turn; the table stays
  open after the break.
- The first ball potted after the break, without a foul, gives its group
  (solids 1–7, stripes 9–15) to the shooter, the other to the opponent.
- Potting a ball of one's group (any group's while open) keeps the turn;
  otherwise it passes.
- Fouls pass the turn: the cue ball potted, hitting nothing, hitting first
  a ball not of one's group (or not the eight once the group is cleared),
  hitting the eight first on an open table.
- The eight: on the break it comes back to the foot spot; potted with one's
  group cleared before the shot and without a foul, it wins; otherwise it
  loses.
- After 1000 shots the game is a draw (everything has an end).

Out: calling the pocket; ball in hand anywhere after a foul (the cue ball
only comes back to the head spot when it was potted); the "no rail" rule;
the cue ball behind the head string after a scratch; push-outs, three
fouls, a clock per turn; spin (top, back and side) and swerve; balls that
jump; a ball rolling rather than sliding (one rolling resistance for all).

## At the table

The cue ball is aimed with the pointer, or ← and →. Pressing and pulling
back gives the power: how far the pointer goes back along the cue
(sideways counts for nothing), all of it at 250 units of the game's view;
letting go shoots, and letting go without a pull, or Escape, gives the
power back as it was. ↑ and ↓ change the power by 5 %, the wheel by 2.5 %
a notch; space or Enter shoots.

Whoever shoots sees a guide: a line to the first ball or cushion the cue
ball would meet, a ghost of the cue ball there, and from a ball the way it
would go (longer the fuller the hit) and the way the cue ball would glance
off, from a cushion the way back. It is only drawn, in integers like
everything else, and knows nothing of friction or of the balls behind the
first.

Along the bottom: whose turn it is and what the last shot did, in words
(a foul says which: the cue ball in, no ball hit, or the ball hit first);
each player with their group, the balls of it still on the table and the
eight once it is theirs to play, "(you)" by this client's seat; the power,
for whoever shoots; and the shot. The end says how: the eight down after
the group, or potted early or on a foul by the other.

## What it sounds like

The host has a few sounds a game may name (`native/crates/game/src/sound.rs`);
pool asks for them by what its table did, never as part of it:

- the cue, when a shot is played: louder the harder it is;
- for each frame, the hardest meeting of each kind in it: two balls coming
  together (by their speed along the line of their centres), a ball into a
  cushion (by its speed into it), a ball dropping into a pocket (by its
  speed, never quieter than 0.3). Loudness goes by the square root of the
  speed's part of the fastest a ball is struck, so that a soft touch is
  still heard; nothing below 2 cm/s.

A full break asks for some 20 sounds, most in its first second. Both
players' tables are the same, so both hear the same. Nothing of this is
in the state hash.

## Shots on the wire

The game's own bytes, signed and numbered by the host around them:

| kind | bytes |
|---|---|
| 1 shot | number of the shot (u16), angle (u16, a full turn is 65 536), power (u16, 0–1000), hash of the table it was aimed at (u64) — 15 bytes |
| 2 settled | number of shots played (u16), hash of the table after them (u64) — 11 bytes |

All little-endian. Anything else, of another length, from a seat that is
not to shoot, or with the wrong number, is left aside.

## Cost

A millisecond of table early in a full break, the dearest there is, takes
about 130 000 units of fuel in wasmi (some 28 µs in a release build here);
a frame simulates at most 50 such milliseconds and draws the table, about
6.9 million of the 20 million a call may take. A whole break costs about
130 million in all.
