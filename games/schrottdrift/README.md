# Schrottdrift

A turn-based artillery duel on floating islands of scrap, for two to eight
players, as a Schatter game module (`docs/design/games-proposal.md`). Every
player has a team of machines; whoever has machines left when the others
have none wins. Machine appearance is cosmetic. Every machine uses its
team's shared arsenal.

Built for `wasm32-unknown-unknown` into a module of about 94 kB that the
native client includes (`native/crates/game/modules/schrottdrift.wasm`) and
the web client too (`client/src/lib/game/schrottdrift.wasm`):

```bash
rustup target add wasm32-unknown-unknown
games/schrottdrift/build.sh            # test, build, copy, write the SHA-256
games/schrottdrift/build.sh --check    # build twice from nothing; compare with the committed file
```

It is its own cargo project, in no workspace, with no dependencies, no
allocator and no float. With `rustc` 1.97.0 two builds from nothing give
the same bytes; another compiler may not, and the hash an invitation names
would then differ.

## Every client computes the same arena

Only commands travel (a walk, a jump, an action, the end of a turn); every
client computes what they do.

- **No floats.** A length is 1/16384 of a cell of ground, eight cells are
  one U (the width of a machine), a step is 16 ms, a speed a length per
  step; sine and cosine by CORDIC, roots by Newton, all in integers.
- **A fixed step, a fixed order.** A step walks the machine whose turn it
  is, moves every machine, then every shot, then what falls. A fast thing
  moves in parts of half a cell, so that nothing passes through ground.
- **Lockstep.** A command is applied when it comes back from the table, in
  the table's order, the sender's own included, and only while nothing
  moves: commands that arrive meanwhile wait (48 at most; more stops the
  game). So a command is always applied to the same arena everywhere,
  however fast each client's clock runs.
- **Nothing from outside.** `now_ms` only says how many steps to simulate.
  Chance (the wind, who opens, the crates) comes from a seed made of eight
  bytes every player made up and sent with their team.
- **The state hash** is FNV-1a over the ground, every machine, what is
  built, the fields, crates, items, the round, the wind and the seed. Every
  seated player says it after every turn; a difference stops the game:
  "Stopped: your games differ after turn N".

## How a match goes

**The lobby.** The first seat sets how many machines a team has: 1 to 8,
and no more than 16 in the arena (8 with two players, 5 with three, 4 with
four, 2 with eight). Every player puts the eight machines in an order (the
first of it play) then says ready.
At one window each seat does so in turn. The match begins when all have.

**Rounds and turns.** In a round every machine moves once. The teams take
turns; a team with no machine left to move is passed over, so the larger
team may move several times at the end of a round. Who opens is drawn for
round 1 and goes on by one team each round. A turn is: pick a machine of
one's own that has not moved (until its first step), walk, jump and use tools,
then attack. It lasts 30 seconds; then the turn ends where the
machine stands, for the first machine that could have moved if none was
picked. What flies and falls is played out before the next turn.

**Moving.** Walking takes slopes of up to two cells a cell; a jump clears
a ledge of 1 U and a gap of 2 U. Resin slows both. Nobody walks off an
edge more than 2 U deep: that takes a jump. Machines do not stand in each
other's way.

**The grenade** is every machine's, always: it bursts at the first ground
or machine, 35 for a direct hit, else 30 at the middle down to 0 at 2 U,
and takes soft ground within 1.25 U. Steel stays. A burst reaches a machine
only where no ground lies between them, as the ground was before the burst;
it pushes whom it reaches, and hurts everyone alike, the shooter too. The
wind is the round's and shown; the first half second of the flight is
drawn before the shot.

**Falls.** From 3 U a fall costs 5, and 5 more for each U, 25 at most. A
machine below the line at the bottom is out. From round 6 (5 with teams of
three and more) the line rises 1 U a round; where it will be next round is
drawn.

**What stands and falls.** A brittle support (striped) has a strength of
40; blasts take from it by distance. A loose segment falls when none of
its supports stands, becomes ground where it lands, breaks what is brittle
under it (which brings down at most one more segment, and that one nothing)
and puts whoever is in it beside it. Marked ground (brass) leaves a scrap
depot the first time it is broken into.

**Shared skills** are available to every machine. Each use spends one team charge.

| | skill |
|---|---|
| Klink | Hakenlauf: pulls itself to the ground it sees within 8 U, and stands by it |
| Mull | Untergrundpassage: bores up to 5 U through soft ground, along the aim; the tunnel stays |
| Lotse | Windschuss: 30 direct, 25 within 1 U; the wind moves it by 15 % |
| Puls | Rückstoßring: 10 to enemies within 3 U and a push away; ground between blocks it |
| Bastion | Stützmodus: half the damage and the push, until it next moves or the next round ends |
| Sammler | Schrottrecycling: a depot within 3 U becomes a charge of one from the item pool; twice a team a match |
| Echo | Terrainhörer: marks the nearest support within 8 U and one more of the same segment; the team's blasts take half as much again from them until the next round ends, and the team sees where the segment would land |
| Baukerl | Schrottsteg: a walkway of up to 5 U from solid ground within 4 U; strength 40, gone when the next round ends |

**Items** are the team's. Each team starts with 1, 2 or 3 charges per item and skill for team sizes of up to 2, 5 or 8. The two special bombs, the drone and the airstrike each start with one charge:

| | |
|---|---|
| Bohrladung | drills up to 4 U through soft ground from where it lands, then 20 within 1.5 U |
| Schaumfeld | a block of foam 3 × 2 U within 5 U, strength 40, until the next round ends |
| Impulsbombe | 15 within 3 U and a hard push |
| Magnetanker | pulls machines within 2 U towards where it lands |
| Splitterblüte | splits into three at its highest point, 12 each |
| Reparaturdrohne | 25 for one of one's own within 6 U, to 100 at most |
| Seilwinde | pulls one of one's own in sight up to 3 U nearer |
| Schrottschirm | takes up to 30 of the next hit on one of one's own, until the next round ends |
| Klebeharz | a field 3 U wide: a machine that starts its turn in it walks and jumps sideways more slowly |
| Störnebel | a cloud of 3 U in which no flight is drawn |
| Ortungsboje | the team's next shot from within 5 U of it shows 1.25 s of its flight |
| Lichtbogenspule | a straight arc of 5 U: 25 to the first enemy, 10 to another within 2 U of that one |
| Schrottbanane | bursts on impact and scatters three charges that each release two smaller fragments |
| Heilige Nietengranate | bounces and chimes over a three-second fuse, then blasts a 4 U radius |
| Schrottwerfer | a fast rocket on a flatter trajectory |
| Nietenschrot | five short-range rivets |
| Zeitzünderladung | bounces and bursts after two seconds |
| Rostmine | arms where it lands; until the next round ends it bursts when an enemy machine, on its own turn, comes within 1 U with no ground between. It is a field: when all twelve are taken it replaces one, as other fields do |
| Fallsegel | slows the next fall and prevents landing damage |
| Lenkdrohne | flies to two fixed waypoints, where the player can change heading or detonate it. It also explodes on impact or when its flight limit runs out |
| Schrottregen | drops three staggered charges into the marked columns, with terrain blocking the hits |

**Crates** come to the steel pedestals from round 2: one every second
round for teams of up to two, two every second round up to five, two a
round above; a new wave takes the place of what was left, and where the
next comes is written on its pedestal. The machine whose turn it is takes a
crate it touches, one a turn, and may use it at once; everyone sees what it
was. Of every three crates one is of each family (attack, position,
support), in an order of chance, the items of a family in turn.

**Arenas**, by how many machines there are in all, each mirrored so that
neither side stands better:

| | machines | |
|---|---|---|
| Nietgarten | up to 4 | two low islands, a small one with the crate between them, mild wind |
| Kranfriedhof | up to 10 | three levels either side, an island under an updraft in the middle, two booms on brittle supports |
| Schmelzring | up to 16 | eight islands in a ring, ways between them, walkways through the middle, a side wind either side |

**The end.** The last team with a machine wins; none left is a draw. In
the two larger arenas the match is decided after round 9 (everywhere after
round 40): the most machines, then the most strength together, else a
draw.

## Not from the handout, and not there

- As many teams as players (2 to 8), not two; seeded spawn order interleaves teams across the arena.
- **No unlocks and no points between matches**: a module keeps nothing.
  Every team starts with the same arsenal.
- **No rematch** inside a match: a new invitation is a new match, and who
  opens is drawn again.
- A turn's 30 seconds are counted by the client whose turn it is, which
  ends the turn itself. The others end it after 10 seconds more, so that a
  player who left does not hold the match. Nothing checks either clock: a
  client that was changed can take its time, or end another's turn early.
- The eight bytes a player adds to the seed come with their team, so the
  last to say ready could try bytes until the seed suits them.
- What a crate holds is known to every client and only not shown.
- Any seated player can stop the match for everyone, at any moment, by
  saying a wrong hash for a turn played (or one still to come): every
  client then shows "your games differ", as for a real difference. It is
  no more than getting up from the table, which is always possible, but
  it reads as a fault of the game rather than as a player leaving, and with
  more than two players one ends it for all.
- A segment that falls on a machine moves it and does not hurt it.
- No replays and no figures for balance; the same commands give the same
  match (`the_same_presses_give_the_same_match`).

## At the window

A and D or ← → walk while they are held, W or ↑ jumps (the way that is
held, or straight up), Q and E jump to a side. Pressing or dragging in the
arena aims: the way from the machine is the angle, how far the power (all
of it at 10 U), and the point itself is where a hook, a walkway, foam or a
helping item goes. J and L turn the aim by half a degree, I and K or the
wheel change the power. F picks the grenade, G picks Hakenlauf, C goes through
the arsenal; 1 to 8 pick a machine, as pressing on it does. Space or Enter
fires, P ends the turn, Z shows the whole arena, 0 changes the language.
Everything is also a button in the bars. The words come in English and
German: the host says which once (input kind 7), and the button changes it.

## On the wire

The game's own bytes, signed and numbered by the host around them, all
little-endian. Anything else, of another length, for another turn, from a
seat whose turn it is not, or that cannot be done, changes nothing.

| kind | bytes |
|---|---|
| 1 ready | machines a team (u8; the first seat's counts), the eight skins in order, two reserved bytes, eight bytes of chance: 20 |
| 2 walk | turn (u16), machine, way (0 left, else right), how far (u16, 1/16 of a cell, 1 U at most): 7 |
| 3 jump | turn, machine, way (0 left, 1 up, 2 right): 5 |
| 4 act | turn, machine, action (0 grenade, 2 + item or skill), angle (u16, a full turn is 65 536), power (u16, to 1000), a place (two i32): 17 |
| 5 end | turn: 3 |
| 6 settled | turns played (u16), the hash after them (u64): 11 |
| 7 size | machines a team (u8), from the first seat before it is ready: 2 |
| 8 guide | turn (u16), the waiting drone waypoint's simulation tick (u8), angle (u16): 6 |

## Cost

In wasmi a frame of the arena takes 2 to 5 million units of fuel of the 20
million a call may take, most of it the ground: a rectangle for every
stretch of one kind in every column in view, some 1200 to 2200 shapes of
the 10 000 a frame may have (`native/crates/game/tests/schrottdrift.rs`
holds both to half of what there is). The ground is kept column by column
for that, and no row above the highest ground is looked at.
