# Pool

Eight-ball for two as a Schatter game module
(`docs/design/games-proposal.md`). Built for `wasm32-unknown-unknown` into a
module of about 38 kB that the native client includes
(`native/crates/game/modules/pool.wasm`) and the web client too
(`client/src/lib/game/pool.wasm`):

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
  by ball; the cloth once per step.
- **Nothing from outside.** `now_ms` only says how many steps to simulate
  in a frame; the result is the same however they are cut. No randomness:
  the break is seat 0's.
- **Lockstep.** A shot is applied when it comes back from the table, in
  the table's order, the shooter's own included, never when it is made.

**The state hash** is FNV-1a over every ball (on the table, position,
velocity, roll) and the rules (whose turn, groups, shots, outcome). Every
shot names the hash of the table it was aimed at; every seated player says
the hash after each shot. A difference stops the game: "Stopped: your
games differ after shot N".
A seated player whose client was changed can say a wrong hash on purpose,
for any shot up to the current one, and so stop the game for both at any
moment; it reads as a fault of the game, but is no more than getting up
from the table.

## How the balls move

As on a table, in what a player feels of it; the numbers are those
measured on real ones (Alciatore's, `billiards.colostate.edu`), but for
the cloth, which is slower.

- **A ball slides, then rolls.** Beside its velocity a ball has a roll:
  the velocity its spin would roll it at. Where the two differ it slides,
  and the cloth (friction 0.2) takes 1.96 m/s² off the velocity and gives
  5/2 of it to the roll, until they are the same; from then it rolls, and
  the cloth takes 0.22 m/s². (A club's cloth takes half of that, and a
  ball rolls for ten seconds; here two people wait for every ball.) A ball
  struck in the middle so slides off at first and rolls at 5/7 of its
  speed after some way: 1 m at 3 m/s.
- **Two balls** keep 0.94 of their speed towards each other, along the
  line of their centres, and leave each other's roll alone. So a cue ball
  that still slides without spin stops dead where it hits a ball full; one
  that rolls by then follows it; one struck low, that turns backwards when
  it gets there, comes back. On a cut the cue ball leaves across the line
  of centres and its roll bends its way from there: forward, or back.
- **Where the cue strikes** the cue ball is the shooter's to choose, up
  and down: at most half the radius above the middle (it leaves with a
  roll of 5/4 of its speed) or below it (the same backwards); 2/5 above,
  it rolls from the start. Side is not there.
- **The power** is not the speed: the lower half of the power is the lower
  third of the speed (3 m/s at half, 9 m/s at full), since a little more
  or less matters most in a soft shot.
- **A cushion** gives back 3/4 of the speed into it and keeps 19/20 of the
  speed along it; the ball leaves it rolling.
- **The pockets** are gaps in the cushions, 134 mm between the points at a
  corner and 144 mm at the middle of a long side: wide ones. The end of a
  cushion is a point a ball can meet, and is turned by (it gives back
  half): a ball that comes in badly rattles, and may stay out. A ball
  drops when its centre is over the hole, which at the middle pockets lies
  behind the line of the cushion: a ball running along the cushion passes
  them, and drops in the corner.
- **As fast as life.** A millisecond of the clock is a millisecond of the
  table. A frame call simulates what has passed since the last, at most
  40 ms a call; what is left it owes to the next calls (and says so, so
  that a host may call again at once), up to a quarter of a second: after
  a longer wait the balls go on from where they were. A table that has
  shots waiting (this client was slow, or came late) does 40 ms at every
  call whatever the clock says, until it has caught up.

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
fouls, a clock per turn; side spin, swerve and the throw of one ball by
another; balls that jump.

## At the table

The cue ball is aimed with the pointer, or ← and → (a tenth of a degree a
press). Pressing and pulling back gives the power: how far the pointer
goes back along the cue (sideways counts for nothing), all of it at 750
units of the game's view; letting go shoots, and letting go without a
pull, or Escape, gives the power back as it was. ↑ and ↓ change the power
by 5 %, the wheel by 2.5 % a notch; space or Enter shoots. W and S strike
the cue ball higher and lower, a tenth of the way a press; so does
pressing or dragging on the cue ball in the panel, whose dot is where the
cue will strike. Once a shot is played the next is struck in the middle
again.

Whoever shoots sees a guide: a line to the first ball or cushion the cue
ball would meet, a ghost of the cue ball there, from a ball the way it
would go (longer the fuller the hit) and the way the cue ball would go on
from it, bent as its roll will bend it at this power and this height of
the cue; from a cushion the way back. A cue ball that would stop before it
gets anywhere is shown where it stops. It is only drawn, in integers like
everything else, and knows nothing of the balls behind the first.

The picture is laid out in steps of 2 mm of table and drawn three times as
fine (a view of 3600 × 2160): finer than a pixel of most panels, so that a
slow ball glides rather than hops. Balls are drawn as they lie: each has a
number and, if it is striped, a stripe, which turn with its roll (the cue
ball has six red spots, to see what it does); a ball that drops is seen
going down. The cue is drawn back by the power while it aims, strikes when
the shot is let go of (the ball leaves when the shot comes back from the
table), and is seen for a moment after any strike, another seat's too.
None of this is in the state hash.

Along the bottom: whose turn it is and what the last shot did, in words
(a foul says which: the cue ball in, no ball hit, or the ball hit first);
each player with their group, the balls of it still on the table and the
eight once it is theirs to play, "(you)" by this client's seat; where the
cue strikes and the power, for whoever shoots; and the shot. The end says
how: the eight down after the group, or potted early or on a foul by the
other.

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
| 1 shot | number of the shot (u16), angle (u16, a full turn is 65 536), power (u16, 0–1000), where the cue strikes (i16, -1000 low to 1000 high; more is held to that), hash of the table it was aimed at (u64) — 17 bytes |
| 2 settled | number of shots played (u16), hash of the table after them (u64) — 11 bytes |

All little-endian. Anything else, of another length, from a seat that is
not to shoot, or with the wrong number, is left aside.

## Cost

A millisecond of table early in a full break, the dearest there is, takes
about 160 000 units of fuel in wasmi; a frame call simulates at most 40
such milliseconds and draws the table, about 6.4 million of the 20 million
a call may take. A whole break, 5.7 s of table, costs about 336 million in
all, and took 131 ms in a release build where it was measured (some 0.4 ns
a unit, so that 20 million of pool's code are about 8 ms):
`native/crates/game/tests/pool.rs` (`what_a_shot_costs`) prints it.
