# Identity, design language and themes

Status: built, 2026-11-17. "Not known yet" lists what still needs a person's eye, "Not built" what
was left out. The decisions of taste were put to the operator on 2026-11-17 and are recorded under
[Decisions](#12-decisions).

Schatter looked like one thing before this work: warm dark surfaces, one green accent, no lines.
That look lived in 31 variables at the top of one stylesheet and in the habits of whoever wrote
each component. This document writes the look down as rules, and describes what now holds the app
to them: named tokens, themes, shared parts, and three checks.

## Contents

1. [Intent](#1-intent)
2. [How teams do this](#2-how-teams-do-this)
3. [What was found](#3-what-was-found)
4. [Identity](#4-identity)
5. [Design language](#5-design-language)
6. [Tokens](#6-tokens)
7. [Themes](#7-themes)
8. [Shared parts](#8-shared-parts)
9. [Edge controls](#9-edge-controls)
10. [Keeping it consistent](#10-keeping-it-consistent)
11. [How to](#11-how-to)
12. [Decisions](#12-decisions)
13. [Not known yet](#13-not-known-yet)
14. [Not built](#14-not-built)

---

## 1. Intent

Three results, in this order:

1. **A new screen comes out consistent without anyone trying.** The builder picks from named
   values and existing parts; a made-up value fails a check.
2. **People can choose a theme**, and adding one is a single block of colour values that cannot
   break a layout.
3. **Someone who sees a screenshot knows it is Schatter**, in any theme. This is why a theme
   changes colour and nothing else.

Not goals: a component library for other projects, a design-tool file, Storybook, themes supplied
by a server, user-written CSS.

## 2. How teams do this

The method is the same in every team that does it well, whatever its size. Five layers, each
built on the one before:

| Layer | What it is | Where |
|---|---|---|
| Identity | Name, mark, character, tone of the words | §4 |
| Design language | A handful of rules that decide most visual questions | §5 |
| Tokens | Every colour, size, radius and duration has a name; components use names only | §6 |
| Parts and patterns | One button, one count, one menu, used everywhere | §8, §9 |
| Enforcement | Checks and pictures that make drift visible before it is merged | §10 |

Themes fall out of the token layer: a theme is one set of values for the colour names (§7).

Large teams add things this project does not need: a design tool as the source of truth, a token
build pipeline, a component workshop, a three-level token hierarchy. With 21 components the code
is the source of truth and this document is its description.

## 3. What was found

Counted at `dda5934`, before the work. Each gap names the commit step that closed it (§11 of the
proposal, now the commit history of the branch).

| | Finding | Closed by |
|---|---|---|
| G1 | **Three palettes.** Interface: warm ink and moss. App icon and favicon: blue-black with amber and mint. Tray icons: a third set. | The mark and tray take the interface's colours (§4, §7.4) |
| G2 | **The theme could not be chosen.** It followed the system and nothing else. | Theme setting (§7.2) |
| G3 | **Values outside the scales.** Radii 2, 4, 6, 8, 9, 10, 13, 14 px (two named). Type 11, 13, 15, 20, 22 px (three named). Six `z-index` numbers, none named. | Fixed tokens (§6.3), style check (§10.1) |
| G4 | **A variable nobody defined.** `var(--shadow, …)` used twice with a fallback; other floating surfaces had a ring instead. Two kinds of floating surface. | `--shadow` is a theme token; one float (§8) |
| G5 | **Same thing built twice or three times.** The unread count (two type sizes), the segmented control (three copies). | Shared parts (§8) |
| G6 | **Contrast was tuned on one surface.** Quiet text reached 4.5:1 on the main surface and 3.99:1 on a control (dark), 3.84:1 on the server rail (light). In the light palette danger and accent fell short too. | Theme check (§10.2); four tones moved |
| G7 | **Colours with no name.** White and black on video, in six places. | `--media`, `--on-media`, `--media-scrim`, `--media-veil` |
| G8 | **Surface names were a ramp, used as roles.** `--bg-0` to `--bg-4` read as "darker to lighter", but in the light palette `--bg-2` was the lightest. | Renamed to roles (§6.2) |

## 4. Identity

**Character.** A quiet room. The app stays out of the way; the people in it are the colour.
Three words to test a design against: *quiet, warm, plain*. Loud would be: gradients, glows,
pure black or white, bouncing motion, bold type. The colourful themes (§7.5) tint the room; they
do not change its manners.

**Mark.** Four discs joined by a line: people scattered, still connected. It stands on the ink of
the server rail (`#1b1a17`) with two discs in moss (`#a3b88f`) and two in paper (`#e7e2d7`). The
mark **does not follow the theme**: the launcher, the tray and the tab always show the same thing.
`desktop/icons.mjs` draws the app icon and the tray icons; `client/public/favicon.svg` and
`favicon-live.svg` are the same mark, kept in step by hand.

**Name.** "Schatter", capitalised, never styled. No wordmark typeface: the name is set in the
interface font.

**Words.** The rules the interface's text already followed, written down so they stay:

- Sentence case everywhere, including buttons and titles.
- Say what happens, in the person's words: "Remove location data from photos before they are
  sent", not "EXIF stripping".
- Empty states state the fact and stop: "No files here." "Nobody is banned."
- No exclamation marks, no "please", no "oops", no emoji in interface text.
- British spelling.
- A button names its action ("Delete message"), never "OK" or "Yes".

## 5. Design language

Seven rules. A rule is worth having only if it settles arguments; each has the question it
answers.

| | Rule | Settles |
|---|---|---|
| L1 | **Tone, not lines.** Areas differ by a small step in surface tone and by space. No borders, no dividers. The one hairline is the ring around a floating surface. | "Should this have a border?" No. |
| L2 | **One accent.** It marks what is *yours or new*: your reaction, an unread count, a mention, focus, the primary action. Never decoration. Danger is the only second hue. | "Can this be coloured?" Only if it is one of those. |
| L3 | **Colour belongs to people.** Avatars, group colours, pictures and emoji carry the colour. The interface around them is calm so they read. | "Should the panel be tinted?" The theme tints it, once, evenly. |
| L4 | **Three sizes of type, two weights.** 13 / 15 / 20 px, weight 400 and 500. Emphasis comes from tone (`--text` against `--text-2`), not from bold or size. | "Should this be bigger or bolder?" No, make the rest quieter. |
| L5 | **Controls appear when wanted.** Secondary controls are hidden until the pointer or focus is on their object, and are always reachable by keyboard and on touch. | "Where do I put these four buttons?" |
| L6 | **Small controls ride the edge** of what they belong to (§9). | "Where does the toolbar, the count, the reaction go?" |
| L7 | **Motion settles.** One duration (140 ms), one curve, movement of at most 4 px. Nothing loops except a waiting indicator and the fire of a voice channel (§9.1). Reduced-motion turns all of it off, and so does "Show less motion" in the settings. | "Should this animate?" Only to show where something came from. |

## 6. Tokens

A token is a named value. Components use tokens only; the values live in two files under
`client/src/theme/`.

### 6.1 Two levels

- **Theme tokens: colour** (`themes.css`). Named by role. Every theme sets all of them.
- **Fixed tokens: everything else** (`tokens.css`). Space, type, shape, heights, layers, motion.
  The same in every theme. This is what keeps the app recognisable when the colours change.

A third level (per-component tokens such as `--chip-bg`) is added only when a theme needs a
component to differ from its role. None is needed.

### 6.2 Colour

What a theme sets, 20 names:

| Token | Role |
|---|---|
| `color-scheme` | `dark` or `light`: which native controls and scrollbars the browser draws |
| `--surface-rail` | Server rail; behind the tiles of a voice stage |
| `--surface-side` | Channel list, member list; a hovered message row |
| `--surface` | Main area, dialogs. Written `#rrggbb`: the desktop window takes it as its own background |
| `--fill` | Controls, chips, menus, inputs |
| `--fill-hover` | A hovered control |
| `--ring` | Hairline around a floating surface |
| `--shadow` | Under a floating surface |
| `--text`, `--text-2`, `--text-3` | Body, secondary, quiet |
| `--accent-l`, `--accent-c`, `--accent-h` | The accent as OKLCH: lightness, chroma, hue |
| `--accent-lift` | The step in lightness to the accent's hovered tone (up in dark themes, down in light) |
| `--on-accent` | Writing on the accent |
| `--danger`, `--on-danger` | Destructive actions and errors; writing on them |
| `--live` | Speaking, in voice. Every theme sets it to `var(--accent)` today; the name lets one differ |
| `--veil` | Behind a dialog |

Worked out from those, in `tokens.css`, on every element that carries a theme: `--accent`,
`--accent-strong`, `--accent-soft` (16 % of the accent), `--danger-soft` (14 % of danger).

The same in every theme, because a film is not themed: `--media` (black behind video),
`--on-media` (white on it and on a colour somebody chose), `--media-scrim`, `--media-veil`.
And `--night`, the ground of the crucible while it burns (§9.3).

**Why the accent is three numbers.** A person may choose an accent of their own (§7.3). They
choose hue and strength; the theme sets the lightness, and lightness is what contrast is made
of. Where a strong colour does not exist at that lightness, `theme.js` moves it only as far as
contrast allows (§7.3). The theme check proves it for every hue and strength (§10.2).

### 6.3 Fixed

| Group | Tokens |
|---|---|
| Space | `--s1`…`--s7`: 4 8 12 16 24 32 48 px |
| Type | `--fs-s` 13, `--fs-m` 15, `--fs-l` 20 px; `--w` 400, `--w-strong` 500; `--font`, `--mono`; `--emoji` 22 px (an emoji as a picture to choose) |
| Shape | `--radius-xs` 4, `--radius-s` 8, `--radius` 10, `--radius-l` 14 px, `--radius-full` |
| Heights | `--h-control` 40, `--h-row` 36, `--h-icon` 32, `--h-small` 28, `--h-chip` 26, `--h-count` 18 px |
| Layers | `--z-raised` 5, `--z-scrim` 15, `--z-drawer` 20, `--z-float` 30, `--z-panel` 40, `--z-dialog` 100. Inside one component, `z-index` 0, 1 and -1 are free |
| Motion | `--dur` 140 ms, `--ease` |
| Breakpoints | 640, 760, 1040 px. A media query cannot read a variable; they are written out and the style check holds them to the three |

## 7. Themes

### 7.1 What a theme is

One block in `client/src/theme/themes.css` and one line in `client/src/lib/themes.ts`:

```css
[data-theme='plum'] {
  color-scheme: dark;
  --surface-rail: #241225;
  /* … the other 18 names of §6.2, nothing else */
}
```

```ts
{ id: 'plum', name: 'Plum' },
```

A theme sets **the colour tokens, and nothing else**: no spacing, no shape, no font, no
selectors. That is the whole contract. It is why a theme cannot break a layout, and why the app
is still Schatter in any of them.

The attribute works on any element, not only on `<html>`. The settings use that to draw a small
picture of each theme in its own colours.

### 7.2 Choosing

- Setting `theme`: `'system'` (the default) or a theme's id. Per device, like every setting.
- `'system'` is Moss, dark or light by the system's setting, and follows it while the app is open.
- Settings → **Appearance** (a tab): a picture of each theme, "Same as the system" first.

### 7.3 An accent of one's own

Settings → Appearance → "An accent colour of my own": two sliders, **Colour** (hue, 0–359°) and
**Strength** (chroma, 0–0.3, about the most any hue reaches on a screen), a preview, and eight quick
picks (red, orange, yellow, green, teal, blue, violet, pink) that switch it on at once. Stored as
`accent: { hue, chroma } | null`; a stored value is brought onto the circle and into range on
load, and anything else is none. It starts at the theme's own accent, so switching it on changes
nothing until a slider moves. The slider tracks and the picks are drawn in the colours they would
be worn in, worked out by the same function as the page.

Lightness is not offered; `theme.js` works it out. It starts at the theme's `--accent-l`. A
strength that cannot be shown there (a deep red on a dark ground: at Moss dark's 0.756 the most
red there is, is salmon; a full yellow on a light one) moves the lightness towards where that hue
is strongest, step by step, and stops where writing on the accent or the accent as writing would
fall below 4.5:1 (it asks 4.56, for rounding). What still cannot be shown is taken off the
strength, so the browser never bends the colour and the hue stays the one chosen; the hovered tone
(`--accent-lift`) has to fit as well. The page sets `--accent-l`, `--accent-c` and `--accent-h` on
`<html>`. `--live`, the unread count, focus and the primary button follow, because they are all
the accent.

`theme.js` runs before the stylesheet is loaded, so it carries a small table per theme (accent
lightness and lift, `--on-accent`, the four surfaces); the theme check holds it to `themes.css`.

### 7.4 Before the first paint, and outside the page

- `client/public/theme.js` is a plain script in `<head>`, ahead of the stylesheet. It reads the
  settings from `localStorage`, sets `data-theme` on `<html>` and, for an own accent, the three
  properties (§7.3). Nothing is painted in the wrong theme. It is a file, not an inline script: the
  content security policy is `script-src 'self'` and stays that way.
- The same function is what the app calls when a setting changes (`window.schatterTheme.apply`,
  typed in `lib/themes.ts`). One place turns the setting into what the page wears.
- `<meta name="theme-color">` follows `--surface-side` (the browser's bar on a phone).
- Desktop: the page tells the shell its `--surface` (`setBackground` on the bridge). The window
  takes it as background at once and keeps it in `look.json` in its data directory, so the next
  start is not white before the page has loaded. A first start is Moss dark.
- The mark does not follow the theme (§4). The tray icons show voice state in the hues of the
  accent and of danger, made stronger: a tray icon is 22 pixels on a panel whose colour nobody
  knows, and there "quiet" would mean "unreadable".

### 7.5 The themes

| Id | Name | What it is |
|---|---|---|
| `moss-dark` | Moss | The look the app always had. Also what shows if the attribute is missing |
| `moss-light` | Moss, light | Its light counterpart |
| `contrast-dark` | High contrast | Near-black ground, near-white writing, quiet text at 9:1 and more, a ring one can see. For people who find Moss too faint |
| `slate` | Slate | Cool grey-blue, periwinkle accent |
| `paper` | Paper | A warmer light theme: sepia paper, ink-blue accent |
| `plum` | Plum | Aubergine ground, gold accent |
| `tide` | Tide | Night-sea ground, aqua accent |
| `dawn` | Dawn | Light, peach ground, plum accent |
| `oxblood` | Oxblood | Deep red ground, controls in #550101, gold accent |

Plum, Tide and Dawn are the "colourful" ones. Their grounds carry a hue at a chroma of about 0.04;
writing and controls are tinted the same way, so the room is coloured evenly rather than
decorated (L3). Oxblood, added later, goes further: its ground is a deep red, not a tint.

### 7.6 Colours that people choose

Group colours, soundboard colours and the avatar hue are **data, not theme**. They were picked
against whatever theme the person had and are seen in everyone else's.

- They are shown as a fill (`.swatch`, a soundboard pad, an avatar), never as the colour of text
  on a surface.
- Writing on such a fill is `--on-media`. Avatars keep fixed saturation and lightness and vary
  hue only (`Avatar.svelte`).

### 7.7 What every theme must pass

Checked by `client/scripts/theme.check.mjs`, not by eye:

| Pair | At least |
|---|---|
| `--text`, `--text-2` on every surface, on a control and on a hovered control | 4.5:1 |
| `--text-3` on every surface and on a control | 4.5:1 |
| `--danger` as writing on every surface and on a control; `--on-danger` on `--danger` | 4.5:1 |
| `--accent` as writing on every surface and on a control, **at every hue and every strength up to 0.3, as theme.js wears it** | 4.5:1 |
| `--on-accent` on `--accent` and on `--accent-strong`, likewise | 4.5:1 |
| `--live` against every surface | 3:1 |

Steps between neighbouring surfaces are deliberately small (rule L1) and are not checked.

## 8. Shared parts

Simple things are global classes in `client/src/controls.css`; things with behaviour are Svelte
components. A component's own `<style>` holds layout: grid, flex, gaps, positions.

| Part | Class or component |
|---|---|
| Button, icon button | `.btn` (`.primary`, `.danger`, `.quiet`), `.icon-btn` |
| Field | `.field`, `.label`, `.input`, `.select`, `.hint`, `.error-text`; `.pair`: two fields side by side |
| Checkbox | `.check`: a checkbox and the sentence it belongs to |
| Menu | `.popover` with `.menu-item` |
| Float | `.float`: one corner, a ring and a shadow. A menu stands on `--fill`; a float that holds controls of its own (`.float.ground`: the emoji picker; a dialog) stands on `--surface` |
| Count | `.count`: unread mentions, on a server and on a channel |
| Dot | `.dot`: something new, without a number |
| What it types | `.typed`: a quiet button that shows what to type for it, the signs (`.mark`) standing back from the words: a format in the composer, a command of a bot. The line it stands in has a ground a step apart: `--fill-hover` in the composer, `--fill` under a message |
| Chip | `.chip`: a reaction. `aria-pressed="true"` means it is yours; its ground is the accent mixed into `--fill`, solid |
| Toolbar | `.toolbar`: icon buttons that belong together, on one piece of ground |
| Segmented control | `.seg`: one of a few, all in view |
| Swatch | `.swatch` (`.small`): a colour somebody chose |
| Explained term | `Term` (`.term`, `.tip`): a word that needs explaining. See below |
| Person | `use:person={{ conn, id }}` (`lib/people.svelte.ts`) on whatever shows someone: it opens the one card and the one menu of the app (`PersonCard`, which draws the card with `UserCard` and `SkinBand`). §9.2 |
| Tabs beside a page | `.seg` as a `tablist`, laid out by the component: in a column beside the page, three to a row above it under 640 px (the settings) |
| Dialog, avatar, icon, emoji picker | `Modal`, `Avatar`, `Icon`, `EmojiPicker` |
| A background, the opening of a case, fusing, what came of either, the shelf, giving cases | `SkinBand`, `CaseOpening`, `Crucible`, `Prize`, `ItemGrid`, `GiftCases` (§9.3) |

**A bot's face.** `<Avatar bot>` is always a robot, also where faces are switched off and
whatever picture there is: the same round disc as everyone, square eyes (five pairs, by the key),
and an antenna. The antenna is the one thing that stands out over the edge of an avatar, by a
fifth of its size, so nothing around an avatar may cut it off.

**Explained term.** `<Term tip="…">word</Term>`: a dotted line under the word; its explanation
is a float that opens on hover, on keyboard focus and on a tap, and closes on leaving, on Escape
(which then does not close the dialog around it) and on a tap elsewhere. The term is a button, so
it is in the tab order and a tap on it inside a label does not flip the label's switch; the
explanation is its `aria-describedby`, with `role="tooltip"`. The explanation is fixed to the
window, under the term or above it where there is no room, so a scrolling dialog cannot cut it
off. Rules for its use:

- A clearer label comes first. A term is for a word that is the right one and still not known to
  everyone ("Bitrate", "SHA-256", "Noise suppression"), or for a number that needs a scale ("-45 dB").
- One or two sentences in the words of §4: what it does for the person, and when to change it.
- Never the only way to learn something one needs in order to act safely; that is a `.hint`.
- Not on a heading, not inside a button, not on a whole sentence.

`Modal` comes in five widths: the plain one, `wide` (520 px), `large` (720 px, for a dialog with
tabs beside its page), `huge` (920 px) and `vast` (1240 px and up to 960 px high instead of 720, for
the collection).

The stylesheet is four files, loaded in this order by `main.ts`: `theme/tokens.css`,
`theme/themes.css`, `base.css` (reset, page, focus), `controls.css`.

## 9. Edge controls

The message toolbar sat half on the top edge of its message row. It was the most recognisable
detail the app had, and it was there by accident of one `top: -14px`. It is now a rule (L6).

**The rule.** A small control that belongs to an object sits **centred on the edge** of that
object, is **solid** (no see-through ground and no fading in: the edge must not show through
it), and is cut out of what lies behind it by a ring in that colour: class `.rides`
(`box-shadow: 0 0 0 2px var(--ground, var(--surface))`). `--ground` names what is behind it where
that is not the main surface. Where it sits is the component's business, and is always "on the
edge, moved by half of itself", never a number of pixels.

| Control | Rides | How |
|---|---|---|
| Message toolbar | Top edge of the row, at the end of the line | `top: 0; transform: translateY(-50%)`. Appears on hover and focus (L5). It lies over two rows of different tone, so it keeps its own hairline (`--ring`) in place of the ground-coloured ring. Under a row with reactions that it follows without a gap, it stays inside its own row: the reactions hang there |
| Reactions | Bottom edge of the row, where the writing starts | The row ends at the middle of the chips (`margin-bottom` of half a chip on the row, the same negative on the reactions) and keeps the other half free below, so nothing is ever covered. The row grows by half a chip instead of a whole one |
| Add a reaction | Last in the row of reactions | Shown once a message has a reaction |
| Unread count on a server | The rim of the round picture | `--ground: var(--surface-rail)` |

**Reactions at rest.** A row has no visible edge until it is hovered, marked or mentioned. At
rest the chips sit in the gap between two messages; on hover the row's tone appears and ends at
their centre line, which mirrors the toolbar at the top.

**Where not.** Primary actions, anything in a dialog or a form, anything larger than
`--h-icon`, and anything that is a sentence: "You are looking at older messages. Jump to present"
is a line of writing above the composer with the way back underlined (D7). One edge control per corner. A message whose signature failed, or that failed to
send, keeps its reactions inside the row: the warning comes last and must not be overlapped.

**Touch.** Without hover the toolbar is in the flow and always visible, as before. Reactions are
always visible anyway; the toolbar starts below them, not below the row's edge.

**Later candidates**, if they are ever built: a presence dot on an avatar, a "new messages"
marker. The day label is not one: there is no line between days to ride (L1).

### 9.1 The voice stage

The page of a voice channel (what is written there, feature `voice_text`) shows who is in it,
above the messages: `VoiceStage.svelte`, on `--surface-rail`. The people sit around a fire
drawn in letters, as their faces are (`--mono`, `--fs-s`).

- **The fire says what the room does.** Nobody there: it glows, in `--text-3`. People there: it
  burns low, in `--live`. One of them speaks: it burns high. Only someone in the call is shown
  who speaks, so from outside the fire burns low whoever talks.
- **The fire moves.** It is the one thing besides the waiting indicator that loops (L7): three
  pictures in turn, slowly while it burns low, faster while it burns high. It stands still
  where the system asks for less motion, and where the settings do (below).
- **Seats** are columns of three on either side of the fire, the nearest first; as many
  columns as the width holds. Who finds no seat is counted in the last one ("+2"). Under each
  disc its name in `--fs-s`, and what the channel list says of them: muted, deafened, sharing.
- **A shared screen stands beside the fire**, one for each, and whoever watches it sits in
  front of it and not at the fire; the server says who watches (`viewers`). At most six are
  shown there, the rest counted. The screen shows a picture only where the picture is here
  already: one's own share. Video is sent to those who asked for it and to nobody else
  (ARCHITECTURE.md, "Opt-in"), so to the others it is a dark screen with the sharer's name;
  for someone in the call it is the button that starts watching.
- **Watching takes the stage's place.** While a screen is watched the stage is not shown; the
  channel list still says who is there.
- **One more action: "Join voice"**, the primary button, for someone who is not in the call.
  The controls of a call stay under the channel list, where they are on every page.
- **An empty channel states the fact:** "Nobody is in Lounge."

**Less motion.** Settings → Appearance → "Show less motion" (`lessMotion`, per device) does
what the system's setting does (`data-less-motion` on `<html>`, `base.css`): no fades, no
transitions, the fire stands still, and the faces do not move their mouths.

The first screen (`Welcome.svelte`) shows the mark above the name, in its own colours (§4).

### 9.2 A person's card

Wherever a person is shown, they are the same thing to the pointer, the finger and the
keyboard, and they open the same card. There is one card and one menu in the whole app
(`PersonCard.svelte`, placed once in `App.svelte`); a place that shows someone marks them with
`use:person={{ conn, id }}` (`lib/people.svelte.ts`) and builds nothing of its own.

**The three gestures.**

| Gesture | Does | Why |
|---|---|---|
| Resting the pointer (400 ms) | Opens the card. It goes when the pointer has left both the person and the card | A look costs nothing |
| Click, tap, Enter or Space | Opens the card and keeps it, until Escape, a click elsewhere, or a second click on the person | What one does often is one step away |
| Right click, the menu key, the card's last button | Opens the menu | What one does seldom, and what can hurt, is two steps away |

- **Not on hover: the author of a message and a mention.** Too many pass under the pointer
  while reading. They open the card on a click.
- **Where a click already means something else** (a conversation in the list of direct
  messages, an entry of the inbox) the click keeps its meaning: the card opens on hover, and the
  menu (right click, menu key) has "Show card" as its first entry, so nothing is reachable by
  hover alone.
- **Touch** has no hover: a tap opens the card, and the card's last button (three dots) stands
  in for the right click.
- **Doing something in a card that only passed by keeps it:** a press or the focus inside it
  counts as having asked for it.

**The card** (`UserCard.svelte`, a `.float.ground`, 300 px or the window's width less a margin):

- **The picture** behind the top is, in this order: the picture the person uploaded
  (`background`), else the item they wear (`seed`, `tier`, `heat`, through `lib/look.ts`), else
  `SkinBand` with their key as seed and no tier given, so the commonest: the same for that
  person on every device and to everyone, with nothing stored or sent. **No writing stands on the picture**, so no picture can make a card
  unreadable. Its colours are data (§7.6).
- **The avatar rides the picture's lower edge** (L6, `.rides`), then the name in `--fs-l`, the
  short identity key in `--mono`, the role, and a swatch per group.
- **A contact has a check** beside the name: a disc in the accent, the same in every theme's own
  colours, which says on hover and to a screen reader that it is one's own mark ("Saved by you as
  a contact"). It stands at the card's edge, in a place that is **kept free on the card of
  everyone else**, so no name reaches it; a check inside a name stands before that place, in the
  colour of the name. The picture ends above it, and a group's name (Android) stands below. Is the
  person called something else than when they were saved, the card says "Saved as …" under the name.
- **One status line**, the first of these that holds: in a voice channel and which one, with
  "sharing a screen" or "speaking" (who speaks is known only to someone in the same call);
  no longer a member; not connected; idle for how long; online. A line about now is in `--live`.
- **What one does often:** "Message" (the primary button), "Poke" (it opens its one-line field
  in the card), and while both are in the same call, the slider for how loud they are.
- **One's own card** has neither; it has "Edit profile", which opens the settings on the profile.
- **The last button** opens the menu.

**The menu** (`.popover`, `role="menu"`): "Show card" where it was not opened from the card,
"Copy identity key", "Connection details" (the facts open inside the menu, in a well on
`--surface-rail` that ends where they end; its chevron turns; each fact is one line, with a
name in fewer letters where the whole would not fit and the whole in its `title` and to a
screen reader; what goes up and what comes down share a line, ↑ and ↓), "Save contact" or "Remove
contact" (not on oneself; the card, where it is open, stays), "Block", and for those who may: admin and moderator, groups, and the moderation actions, the ones that cannot be
undone last and in `--danger`. Nothing is offered that the server would refuse; whether it does
refuse is the server's business alone.

**Where they stand.** Both are fixed to the window (`--z-float`, over a drawer and under a
dialog). The card stands beside its person: to the right where there is room, else to the left,
else under or above; never past the window's sides, and it follows its person when the page
scrolls. It stands 12 px off, and a small arrow in the card's own surface and ring, on the edge
that faces its person, points at their middle: also where the window has pushed the card along,
never on a round corner, and not at all where the card could not get clear of them. The arrow
is only drawn; what lies between a card that passes by and its person counts as the card for
the pointer, so the card does not go on the way over. The menu has no arrow. The menu stands where the pointer was, or under what opened it. Neither is open over a
dialog.

**Keyboard and screen reader.** A person that is not a button already becomes one
(`role="button"`, in the tab order), with `aria-haspopup` and `aria-expanded`. Beside the name
of a message's author their picture is a second way in for the pointer only, so that nobody
meets the same person twice. A card that was asked for takes the focus (`role="dialog"`); the
menu's first entry does, and the arrow keys, Home and End walk it. Escape closes the menu
first, then the card, and each gives the focus back to what opened it.

**What it costs the server.** A card that only passes by asks nothing. A card that was asked for
asks once how long the person has been idle. Only "Connection details", open in the menu, asks
again every few seconds, and one menu is open at a time.

**Where a person is one:** the member list, the people in a voice channel (channel list and
stage), the author of a message and of an ephemeral one, a mention, a conversation in the list
of direct messages, an entry of the inbox, a poke. **Where not:** inside the card, in the
settings and the other dialogs (the moderation lists, the file browser), and on a shared screen,
where a name is a label on a film.

### 9.3 Backgrounds, cases and the collection

**A background** is drawn by the browser from three things a server stores for an item: a
tier, a seed and a heat (`lib/skin.ts`; `lib/look.ts` turns the server's numbers into them and
takes nothing on trust).

- **Five tiers, known by their colour:** grey, green, blue, purple, gold, of a hundred cases
  60, 25, 10, 4 and 1. A tier's colour (`TIER_COLOUR`) is data, as a group's colour is (§7.6):
  a bar, a dot, a glow, never writing on a surface. The odds are shown wherever a case is
  opened.
- **Each tier has finishes of its own** (`FINISHES`); none is to be had in two tiers. Which
  finish an item has follows from its seed and the finish's own name, not from its place in
  the list: a finish is **never renamed and never taken out**, and one that is added takes
  only the items its own draw wins. The pattern number (0 to 999) and the colours follow from
  the seed; the heat (0 to 1) says how strong the colours are, and in some finishes more.
- **Two finishes are one sheet each**, the same for everyone: tempered and liquid metal. The
  pattern number says which piece of the sheet an item is. Liquid metal is silver and turns
  to gold only near the top of the heat.
- **What a tier lays over its pictures** (`SkinBand.svelte`): from green up a gloss where the
  pointer is; blue, firelight from below; purple and gold, foil that follows the pointer;
  gold, stars in letters. A small picture among many (`still`) has none of what moves.

**The collection** (`Collection.svelte`, a `Modal`) is reached from the box beside one's name,
which carries a count while cases wait (the accent: something new, L2), from one's own card,
and from the notice of a new case. It holds the cases and how they are earned, said from the
server's limits; the opening; the shelf (`ItemGrid.svelte`), which draws only what is in view
and so may hold hundreds; the chosen item with "Put it on your card" and "Discard…", which
asks once more in place; and one's card as others see it. The chosen item and the card stand in a
column beside the shelf that scrolls by itself: choosing one never moves the shelf. In one column
(under 760 px) the chosen item is above the shelf, and is brought into view.

**Opening a case** (`CaseOpening.svelte`, `lib/unbox.ts`). The button asks the server, and
**nothing moves until its answer is there**: what was in the case is the server's roll, and the
picture only shows it. Then the latch, a strip of backgrounds running past a mark and coming
to rest on the one that was won, a held breath, and the reveal with a glow in the tier's
colour and sparks in letters. The other tiles of the strip are thrown by the published odds,
and where on its tile the strip rests says nothing: there are no staged near misses. A
refusal is said in the interface's words, by the reason the server gives.

- **Motion.** This and fusing (below) are the third thing that moves by itself, with the waiting
  indicator and the fire (L7): about seven seconds, once, on a press. Foil drifts and stars twinkle on the two
  rarest tiers. With "Show less motion" or the system's setting the reveal comes at once and
  nothing drifts.
- **Sound** is made in the browser from tones and noise (`lib/unbox.ts`), no files: a clack for
  every tile that passes, and at the reveal a knock, a drum and struck notes, deeper, longer
  and fuller with the tier, never higher. It follows the sound settings.

**Fusing ten into one** (`Crucible.svelte`, `lib/fuse.ts`; native `ui/fuse.rs`, Android
`Crucible.kt`) is a mode of the collection. "Fuse…" stands with the shelf; where there are not ten
of one tier, it says what there is and what it takes, and does nothing else.

- **The crucible stands where the case did.** People sit round a fire (§9.1), and here the pieces
  do: ten places round a mould, which has the shape of the picture that will come of it and the
  colour of its tier. With every piece the mould glows more and the fire in it (the same letters
  as the voice stage's) burns higher: at first one only guesses the colour, at the tenth it jumps
  once and stands lit. What one is about to get is seen before one gives anything up, and beside
  it stands in words: "10 × Grey become 1 × Green. This cannot be undone."
- **The shelf shows the tier that is fused and nothing else,** the oldest first, so there is
  nothing on it that cannot be picked but the item on the card, which says why. A piece leaves its
  tile and flies to the next free place, and back when it is taken out; its tile stays empty, so
  nothing moves under the pointer. "Fill up" sends the oldest one after another, not all at once.
  The crucible stays in view while the shelf goes by.
- **A press, not a hold.** Holding would suit it, but a screen reader and a switch press and do
  not hold, and one way for everyone is better than two. What protects from a slip is that all
  ten have to lie there.
- **It burns in the dark.** From the press on, the light over the crucible is out in every theme
  (`--night`, tinted a little by the tier to come), and it comes back when the result is left, or
  at once after a refusal. On a pale ground ten times three colours only soil each other; in the
  dark they glow. What is written there is white. The pieces melt to colours of their pictures
  made as bright as a light (`glowing`), each a drop with a small hot core and a short tail. They
  lie over one another and are not added up: added they are white long before they meet, and it is
  the colours of one's own pieces that are to be seen. White is only the one drop (`HOT`).
- **What came of it lights the crucible.** When the strike has faded its colour stays, still, as
  if the piece shone: round it, on the ground under it, on the walls, and a little on the page. So
  the dark is the inside of something, on a pale page too. Where something is written it is dimmed
  (4.5:1 at the least, also on gold).
- **What moves, and when.** The press: the pieces lean in and the fire flickers, for as long as
  the server takes (that is the waiting indicator here). Its answer: they run round the middle and
  into it, their pictures fading into three colours of their own (`molten` in `lib/skin.ts`: what
  one sees in that picture, not the tier's), one after another and all there at the same moment.
  Then nothing, for about a third of a second: one drop, white hot. Then it is struck, and at
  every tier with all there is (`strike` in `lib/fuse.ts`): the whole crucible lit in the colour
  of what came of it, a flash, rings, sparks that fly out from behind the picture, and its own as
  out of a case. Green has one ring and eighteen sparks, and gold four and fifty-two and more than
  twice the time. It brightens once and only fades from there. It is struck where the drop
  was and then makes room for its words. Two to three seconds, longer the rarer; "Skip" or a
  press on the picture goes past it. A refusal lays every piece back where it was.
- **It is seen in the crucible first.** Until it makes room for its words, nothing round the
  crucible tells of it. Then the shelf fades in with it marked, and the buttons change in their
  place, one row gone before the next comes. It stands there once: large in the crucible, not a second time beside the shelf, where
  one's card stays as it was until the result is left. The tiers stay too, and
  the recipe, now done, goes and leaves its place: nothing under the crucible moves, and a tier is
  the way to the next. At that moment, and not before, a screen reader is told
  what came of it, and the focus goes from "Skip" to the first of the new buttons; a press meant
  for "Skip" that comes a moment late does nothing there, nor does the second of a double click on
  "Fuse more". Whoever leaves goes on from the button that led in.
- **Nothing is out of reach.** In a low window the crucible goes by with the shelf, and is brought
  into view when it burns. A full crucible says so, shakes its head at an eleventh, and dims what
  has no place in it. By the keyboard the focus stops short of the crucible that stays in view,
  and goes on to the next piece when one is taken out. The item on the card is barred and its
  words stay readable. A new connection ends the waiting for an answer at once.
- **Less motion:** nothing flies, leans or flickers. The full crucible fades out and what came of
  it fades in. This is the one fade that stays when motion is off: without it one picture would
  be another between two blinks.
- **Sound:** wood on wood for every piece, up the chord of C, two pieces to a note, the tenth
  answered by a low fifth and a drum. Then air that rises with the pieces, cut off; silence that
  is silence, without the breath that is drawn before a rare case; and the notes of the tier, as
  out of a case. On a phone the pieces are felt as well.
- **Cost.** Everything is moved by transforms and opacity the browser runs by itself, and all of
  it once: a crucible that stands draws nothing (`e2e/perf.mjs` holds it to that).

**The owner's side** is in the server's settings: cases on or off, and giving cases
(`GiftCases.svelte`, also "Give cases…" in a person's menu). Who earns follows from the role.

## 10. Keeping it consistent

Rules that nothing checks last about a month. Three checks, all in the repository, none with a
new dependency. `pnpm --dir client check` runs the first two after `svelte-check`.

### 10.1 Style check

`client/scripts/style.check.mjs` reads every `<style>` block and stylesheet and fails on:

- a colour written out (`#…`, `rgb(…)`, a named colour). A colour function built from tokens,
  such as `hsl(var(--h) 16% 42%)`, is a token;
- `font-size`, `font-weight`, `border-radius`, `z-index` or a duration that is not a token
  (allowed: `0`, `50%`, `inherit`, `em` sizes);
- a `height` or `min-height` that is one of the six control heights, written as pixels;
- a `var(--name)` that nothing defines;
- a media query width that is not one of the three breakpoints.

The files under `theme/` are where values are allowed to be. An exception is written where it
is, with its reason, on the line or the line above:

```css
/* style-check: a mask, not a colour */
mask-image: linear-gradient(#000 80%, transparent);
```

There are three: that mask, the level meter (60 ms, it follows a microphone), and the waiting
indicator (1.8 s, the one thing that loops).

### 10.2 Theme check

`client/scripts/theme.check.mjs`: every block of `themes.css` sets the 20 names of §6.2 and no
other; every pair of §7.7 reaches its minimum; the themes in the stylesheet and in
`lib/themes.ts` are the same list; both Moss themes exist, because the system setting needs them.
`--table` prints every measured pair.

For the accent it runs `theme.js` itself (in a sandbox, without a page) and walks the hue circle
in steps of 1° at eleven strengths from 0 to `MAX_CHROMA`, which it reads from `theme.js` and
holds `ACCENT_MAX_CHROMA` in `lib/themes.ts` to. Every accent `theme.js` would wear must keep
the hue, be no stronger than asked, fit the screen at its own and its hovered lightness, and reach
its pairs. It also holds the table in `theme.js` to `themes.css`, and feeds it settings no honest
version writes (a hue of 10⁹, a strength of 5, NaN, strings, objects).

### 10.3 Specimen page

`/#specimen` in a development build (`pnpm --dir client dev`): every token and every shared part
on one page, with a row of chips to switch the theme, and three messages laid out as in the chat
to show the edge controls. A new part is built there first; a theme is judged there. The release
build leaves the page out (`main.ts`).

`node e2e/specimen.mjs DIR` starts the dev server and saves one full-length picture per theme.
`node e2e/smoke.mjs --shots DIR --theme ID` takes the smoke test's screenshots of the real app in
a theme. Nothing compares pictures: fonts differ between machines, and false alarms would teach
everyone to ignore it. The pictures go with a change that touches styles; a person looks.

### 10.4 Habits

- A feature's design document names the tokens and parts it uses. A new token or shared part is
  a line in this document in the same change.
- A value that is not on a scale is a question ("which token is this?") before it is an exception.

## 11. How to

**Add a theme.** One block in `themes.css` with the 20 names, one line in `lib/themes.ts`. Run
`pnpm --dir client check`: it says which pair is too faint and by how much. Look at it:
`/#specimen=<id>`. Nothing else changes: the settings, the specimen page and the pictures pick it
up from the list.

**Add a shared part.** Build it on the specimen page, as a class in `controls.css` using tokens
only. Add a row to §8.

**Add a token.** Fixed: `tokens.css` and §6.3. Colour: every theme block, `TOKENS` in
`theme.check.mjs`, and §6.2. A new colour token is rare; first ask which existing role it is.

**Change the mark.** `desktop/icons.mjs` (then `node icons.mjs`) and the two SVGs in
`client/public/`.

## 12. Decisions

Put to the operator on 2026-11-17.

| | Question | Decision |
|---|---|---|
| D1 | The mark was blue-black, amber and mint; the interface warm ink and moss. Which gives way? | The mark is redrawn in the interface's colours. Shape unchanged. |
| D2 | Which themes ship? | Moss dark and light, High contrast, Slate, a warm light variant (Paper), and three colourful ones, left to the builder to choose (Plum, Tide, Dawn) and to the operator to judge. |
| D3 | May a person pick their own accent colour? | Yes, with a safety clamp (§7.3). |
| D4 | Reactions on the edge? | Built, to be judged from screenshots. |
| D5 | How does the theme follow the system? | One choice: "Same as the system" means Moss dark or light. No separate day and night pick. |
| D6 | Is "recognisable in a screenshot" a goal? | Yes, third of three (§1). |
| D7 | "Jump to present" as a chip on the footer's edge? | No. Tried and seen; it is clickable text. |
| D8 | May an edge control be see-through? | No. The pressed chip stood on a 16 % tint and the toolbar faded in; both let the row's edge show through. The tint is now mixed into the control's tone, and the toolbar appears at once. |

Decided by the builder, open to objection:

- **A server cannot set a theme.** A server shows itself through its name, picture and banner.
  The client is the person's, not the server's: a server that can restyle the client can imitate
  another server or hide a warning.
- **Lightness is not offered for an own accent.** It is the one part that can make writing
  unreadable; `theme.js` moves it only where a colour does not exist at the theme's, and only
  within contrast.

## 13. Not known yet

1. **The desktop app, by eye.** The shell's part (window background from `look.json`, the new
   icons in the tray and the launcher) was written without Electron at hand; `npm run check` in
   `desktop/` and the hand checks in `docs/testing.md` have to be run on a real desktop.
2. **Firefox and Safari.** The checks and pictures use Chromium. The accent needs `oklch()` and
   `color-mix()`: Chrome 111, Firefox 113, Safari 16.2 (all 2023). An older browser gets the text colour as
   accent and the fill as the soft tones (`@supports not` in `tokens.css`), so buttons stay
   readable. Written from the rules of CSS; not seen in such a browser.
3. **Reactions on the edge with many reactions.** Several lines of chips wrap inside the row and
   only the last line rides the edge. Seen with one line; not yet with three.
4. **The three colourful themes, and Oxblood, for hours.** They pass every contrast rule. Whether a tinted
   ground stays pleasant through an evening is a thing only use tells.

## 14. Not built

- Themes from a file or from a server, user CSS.
- A separate theme for day and for night (D5).
- A density setting (compact rows). The height tokens would make it one more attribute; nobody
  has asked.
- A typeface of its own. The system font stays: nothing is downloaded, and it is what the
  person's other apps use.
- Automatic comparison of pictures (§10.3).
- Names coloured by group. If built, the colour is clamped to a lightness range per theme (§7.6).
- A light high-contrast theme.
