# Design: identity, design language and themes

Status: **proposal, 2026-11-17.** Nothing here is implemented. Written against commit `dda5934`.

Schatter already looks like one thing: warm dark surfaces, one green accent, no lines. That look
lives in the 31 variables at the top of `client/src/app.css` and in the habits of whoever wrote
each component. This document writes the look down as rules, names the gaps, adds themes,
and says how to keep it consistent as the app grows.

## Contents

1. [Intent](#1-intent)
2. [How teams do this](#2-how-teams-do-this)
3. [What exists today](#3-what-exists-today)
4. [Identity](#4-identity)
5. [Design language](#5-design-language)
6. [Tokens](#6-tokens)
7. [Themes](#7-themes)
8. [Shared components](#8-shared-components)
9. [Edge controls](#9-edge-controls)
10. [Keeping it consistent](#10-keeping-it-consistent)
11. [Build order](#11-build-order)
12. [Decisions for the operator](#12-decisions-for-the-operator)
13. [Not built](#13-not-built)

---

## 1. Intent

Three results, in this order of importance:

1. **Someone who sees a screenshot knows it is Schatter**, in any theme.
2. **A new screen comes out consistent without anyone trying.** The builder picks from named
   values and existing parts; a made-up value fails a check.
3. **People can choose a theme**, and adding one is a single block of colour values that cannot
   break layout.

Not goals: a component library for other projects, a Figma file, Storybook, themes supplied by a
server, user-written CSS.

## 2. How teams do this

The method is the same in every team that does it well, whatever its size. Five layers, each
built on the one before:

| Layer | What it is | Where it lives here |
|---|---|---|
| Identity | Name, mark, character, tone of the words | §4 |
| Design language | A handful of rules that decide most visual questions | §5 |
| Tokens | Every colour, size, radius and duration has a name; components use names only | §6 |
| Components and patterns | One button, one badge, one menu, used everywhere | §8, §9 |
| Enforcement | Checks and pictures that make drift visible before it is merged | §10 |

Themes fall out of the token layer: a theme is one set of values for the colour names (§7).

Large teams add things this project does not need: a separate design tool as the source of
truth, a token build pipeline, a component workshop like Storybook, a three-level token
hierarchy. With 21 components and one stylesheet, the code is the source of truth, and this
document is its description.

## 3. What exists today

Counted at `dda5934`.

**What is already right**

- `app.css` defines 31 variables: five surface tones, three text tones, accent and danger, a
  4/8 spacing scale, three type sizes, two radii, one easing curve. Dark is the default; a light
  palette follows the system setting.
- Components use them. Across about 2,100 lines of component styles there are about 440 uses of a
  variable and 24 colours written out by hand.
- Shared controls are global classes: `.btn`, `.icon-btn`, `.input`, `.select`, `.field`,
  `.popover`, `.menu-item`.
- One icon set (`Icon.svelte`: 24 px grid, 1.6 px stroke, round ends), no icon font.
- Interface text is consistent: sentence case, short, British spelling, no exclamation marks.

**Gaps**

| | Finding | Where |
|---|---|---|
| G1 | **Three palettes.** The interface is warm ink with moss green. The app icon and favicon are blue-black `#171a21` with amber and mint. The tray icons are a third set (grey `#8a8a8a`, green `#5fb760`, red `#d9534f`). | `client/public/favicon*.svg`, `desktop/icons/`, `desktop/icons.mjs` |
| G2 | **The theme cannot be chosen.** It follows the system and nothing else. There is no setting and no hook to set one. | `app.css:49` |
| G3 | **Values outside the scales.** Radii in use: 2, 4, 6, 8, 9, 10, 13, 14 px (two are named). Type sizes: 11, 13, 15, 20, 22 px (three are named; the header comment says "three sizes"). Control heights: 18, 26, 28, 32, 36, 40 px (none named). Layers: `z-index` 5, 15, 20, 30, 40, 100 (none named). | all components |
| G4 | **A variable that does not exist.** `var(--shadow, …)` is used twice with a fallback; `--shadow` is never defined. Other floating surfaces use a hairline ring instead of a shadow. So there are two kinds of floating surface. | `Chat.svelte:859`, `EmojiPicker.svelte:81` vs `.popover`, `Modal.svelte:81` |
| G5 | **Same thing built twice.** The unread count exists twice with different type sizes (11 px on the server rail, 13 px in the channel list). Both write the number in `--bg-1` although `--accent-ink` exists for text on the accent. | `ServerRail.svelte:50`, `Sidebar.svelte:698` |
| G6 | **Contrast was tuned on one surface.** Quiet text (`--text-3`, 13 px) reaches 4.5:1 on the main surface and falls short on others: 3.99:1 on a control (dark), 3.95:1 on a control and 3.84:1 on the server rail (light). Quiet text on a control is the placeholder in every input. | measured, §10.2 |
| G7 | **Colours with no name.** White text and black scrims on video, black behind a screen share, eight soundboard colours, the default group colour. Correct in themselves; unnamed, so a theme cannot reach them and a check cannot tell them from mistakes. | `ScreenTile`, `ScreenStage`, `Soundboard`, `Sidebar:559`, `Dialogs:101` |
| G8 | **Surface names are a ramp, used as roles.** `--bg-0` to `--bg-4` read as "darker to lighter", but in the light palette `--bg-2` is the lightest. They are really roles (rail, side, main, control, control hovered). A theme author has to find that out. | `app.css:11`, `:52` |

None of this is visible as a bug. All of it is where the next ten components will drift.

## 4. Identity

**Character.** A quiet room. The app stays out of the way; the people in it are the colour.
Three words to test a design against: *quiet, warm, plain*. Loud would be: gradients, glows,
pure black or white, saturated colour, bouncing motion, bold type.

**Mark.** Four discs joined by a line: people scattered, still connected. The shape stays. Its
colours are decision D1 (§12): today the mark and the interface do not share one colour.
Whatever is chosen, the mark has fixed colours that do **not** change with the theme, so the
launcher, the tray and the tab always show the same thing.

**Name.** "Schatter", capitalised, never styled. No wordmark typeface: the name is set in the
interface font.

**Words.** The rules today's text already follows, written down so they stay:

- Sentence case everywhere, including buttons and titles.
- Say what happens, in the words of the person: "Remove location data from photos before they
  are sent", not "EXIF stripping".
- Empty states state the fact and stop: "No files here." "Nobody is banned."
- No exclamation marks, no "please", no "oops", no emoji in interface text.
- British spelling.
- A button names its action ("Delete message"), never "OK" or "Yes".

## 5. Design language

Seven rules. The first four are the header comment of `app.css`, kept. A rule is worth having
only if it settles arguments; each has the question it answers.

| | Rule | Settles |
|---|---|---|
| L1 | **Tone, not lines.** Areas differ by a small step in surface tone and by space. No borders, no dividers. The one hairline is the ring around a floating surface. | "Should this have a border?" No. |
| L2 | **One accent.** Moss marks what is *yours or new*: your reaction, an unread count, a mention, focus, the primary action. Never decoration. Danger is the only second hue. | "Can this be coloured?" Only if it is one of those. |
| L3 | **Colour belongs to people.** Avatars, group colours, pictures and emoji carry the colour. The interface around them is neutral so they read. | "Should the panel be tinted?" No. |
| L4 | **Three sizes of type, two weights.** 13 / 15 / 20 px, weight 400 and 500. Emphasis comes from tone (`--text` against `--text-2`), not from bold or size. | "Should this be bigger or bolder?" No, make the rest quieter. |
| L5 | **Controls appear when wanted.** Secondary controls are hidden until the pointer or focus is on their object, and are always reachable by keyboard and on touch. | "Where do I put these four buttons?" |
| L6 | **Small controls ride the edge** of what they belong to (§9). | "Where does the toolbar, the count, the reaction go?" |
| L7 | **Motion settles.** One duration (140 ms), one curve, movement of at most 4 px. Nothing loops except a waiting indicator. Reduced-motion turns all of it off. | "Should this animate?" Only to show where something came from. |

## 6. Tokens

A token is a named value. Components use tokens only; the values live in two files.

### 6.1 Two levels, not three

- **Theme tokens: colour.** Named by role. Every theme sets all of them (§7).
- **Fixed tokens: everything else.** Space, type, radius, size, layer, motion. The same in every
  theme. This is what keeps the app recognisable when the colours change.

A third level (per-component tokens such as `--chip-bg`) is added only when a theme needs a
component to differ from its role. None is needed today.

### 6.2 Colour roles

Renamed from the ramp to roles (G8). The rename is mechanical: one search-and-replace per name.

| Token | Today | Role |
|---|---|---|
| `--surface-rail` | `--bg-0` | Server rail; behind tiles in a voice stage |
| `--surface-side` | `--bg-1` | Channel list, member list; a hovered message row |
| `--surface` | `--bg-2` | Main area, dialogs |
| `--fill` | `--bg-3` | Controls, chips, menus, inputs |
| `--fill-hover` | `--bg-4` | A hovered control; scrollbar thumb |
| `--ring` | `--hairline` | Ring around floating surfaces |
| `--text`, `--text-2`, `--text-3` | same | Body, secondary, quiet |
| `--accent`, `--accent-strong` | same | Accent, hovered accent |
| `--on-accent` | `--accent-ink` | Text and icons on the accent (also the unread count, G5) |
| `--accent-soft` | same | Tint behind a mention or a marked message |
| `--danger`, `--danger-soft`, `--on-danger` | first two exist | Destructive actions and errors |
| `--live` | new | Speaking, in voice, sharing. Today the accent does this job; a separate name lets a theme keep them equal or not |
| `--veil` | same | Behind a dialog |
| `--media`, `--on-media`, `--media-scrim` | new (G7) | Black behind video, white text on it, the gradient under that text. Same in every theme: a film is not themed |
| `--shadow` | new (G4) | See below |

**One kind of floating surface (G4).** Menus, the emoji picker, the mention list and dialogs
all get: `--fill` or `--surface` background, the `--ring` hairline, and `--shadow`. In dark
themes the shadow is nearly invisible and the ring does the work; in light themes it is the
other way round. Both are always set, so no theme has to choose.

**Derived, not listed.** `--accent-soft` and `--danger-soft` are computed from their base colour
with `color-mix()`, so a theme sets about 16 values instead of 20, and an accent chosen by the
user (D3) would be one value.

### 6.3 Fixed tokens

| Group | Tokens | Change from today |
|---|---|---|
| Space | `--s1`…`--s7`: 4 8 12 16 24 32 48 | none |
| Type | `--fs-s` 13, `--fs-m` 15, `--fs-l` 20 | 11 px (count on the rail) becomes 13; 22 px (emoji in the picker) is a size of an image, not of type, and becomes `--emoji` |
| Weight | `--w` 400, `--w-strong` 500 | named |
| Radius | `--radius-xs` 4, `--radius-s` 8, `--radius` 10, `--radius-l` 14, `--radius-full` | 2 and 6 fold into 4 or 8; 9 and 13 (half of a height) become `--radius-full` |
| Height | `--h-control` 40, `--h-row` 36, `--h-icon` 32, `--h-chip` 26, `--h-count` 18 | named; 28 px goes to 26 or 32 case by case |
| Layer | `--z-raised` 5, `--z-drawer` 20, `--z-float` 30, `--z-dialog` 100 | six numbers become four names |
| Motion | `--dur` 140 ms, `--ease` | duration named |
| Breakpoints | 640, 760, 1040 px | CSS variables do not work in media queries; listed here and in a comment, checked by §10.1 |

## 7. Themes

### 7.1 What a theme is

One block in `client/src/theme/themes.css`:

```css
:root[data-theme='moss-dark'] {
  color-scheme: dark;
  --surface-rail: #1b1a17;
  --surface-side: #201f1c;
  /* … every colour token from §6.2, nothing else */
}
```

A theme sets **colour tokens and `color-scheme`, and nothing else**. No spacing, no radius, no
font, no selectors. That is the whole contract: it is why a theme cannot break a layout, and why
the app is still Schatter in any of them.

### 7.2 Choosing

- New setting `theme: 'system' | <theme id>` in `SettingsData`, default `'system'`. Per device,
  like every setting.
- `'system'` resolves to `moss-dark` or `moss-light` by `prefers-color-scheme` and follows
  changes while the app is open.
- Settings gets an **Appearance** section: a row of swatches, each a small picture of the
  theme's surfaces and accent, with "Same as the system" first.

### 7.3 No flash at start

The page must have the right colours before the first paint, or a person with a light theme on a
dark system sees a dark flash on every start.

- A small classic script, `client/public/theme.js`, loaded in `<head>` before the stylesheet. It
  reads the setting from `localStorage` and sets `data-theme` on `<html>`. It is a file, not an
  inline script: the content security policy is `script-src 'self'` (`server/src/web.rs:27`,
  `desktop/main.js:120`) and stays that way.
- The same module that the app uses later sets the attribute when the setting changes, so there
  is one function that maps setting to attribute, imported by both.
- Desktop: the window is created with `backgroundColor` set to the theme's `--surface`, so the
  window is not white before the page loads. The renderer tells the shell the colour over the
  existing bridge when the theme changes; the shell keeps it for the next start.
- `<meta name="theme-color">` follows `--surface-side` (colours the browser bar on phones).

### 7.4 Outside the page

The mark does not follow the theme (§4). The tray icons show voice state and take their colours
from the same source as `--live`, `--danger` and `--text-3` of the default dark theme, written
into `desktop/icons.mjs` as constants with a comment that names the tokens. The script is run by
hand today; it stays that way.

### 7.5 Colours that people choose

Group colours, soundboard colours and the avatar hue are **data, not theme**. They were picked
against whatever theme the person had and are seen in everyone else's.

- They are shown as a fill (swatch, tag, button), never as the colour of text on a surface.
- Text on such a fill is `--on-media` white with the existing 1 px text shadow, or the fill is
  clamped: avatars keep fixed saturation and lightness and vary hue only, as today
  (`Avatar.svelte:69`).
- If names are ever coloured by group, the colour is clamped to a lightness range per theme at
  render time. Not built.

### 7.6 Themes that ship

Decision D2. Proposed for the first release of this work: **Moss dark** and **Moss light** (the
two palettes of today, unchanged except for G6) and one more, to prove that the mechanism holds
with a palette it was not written for. Proposed third: a **high-contrast dark**, because it
is also the answer for people who find the quiet text too quiet.

### 7.7 What every theme must pass

Checked by a script (§10.2), not by eye:

| Pair | Minimum |
|---|---|
| `--text`, `--text-2` on every surface and fill | 4.5:1 |
| `--text-3` on every surface and fill | 4.5:1 |
| `--on-accent` on `--accent`; `--on-danger` on `--danger` | 4.5:1 |
| `--accent`, `--danger` as text on every surface | 4.5:1 |
| `--accent` as a focus ring against every surface | 3:1 |

Steps between neighbouring surfaces are deliberately small (1.06 to 1.3:1 today, rule L1) and
are not checked.

## 8. Shared components

Kept as today: simple things are global classes, things with behaviour are Svelte components.

| Part | Today | After |
|---|---|---|
| Button, icon button, input, select, field, menu item | global classes | unchanged |
| Modal, Avatar, Icon, EmojiPicker | components | unchanged |
| **Count** (unread number) | built twice (G5) | one class `.count` |
| **Dot** (unread, presence) | scoped in Sidebar | one class `.dot` |
| **Chip** (reaction; later: a tag, a filter) | scoped in Chat | one class `.chip`, pressed state = accent ring |
| **Toolbar** (group of icon buttons on one fill) | scoped in Chat as `.tools` | one class `.toolbar` |
| **Float** (menu, picker, suggestion list) | `.popover` plus two private copies (G4) | one class, one look |
| **Swatch** (a chosen colour) | scoped in Dialogs, Members, Soundboard | one class `.swatch` |

`app.css` splits into four files, loaded in this order: `theme/tokens.css` (fixed tokens),
`theme/themes.css` (colour), `base.css` (reset, body, focus, selection), `controls.css` (the
classes above). A component's own `<style>` holds layout only: grid, flex, gaps, positions.

## 9. Edge controls

The message toolbar sits half on the top edge of its message row. It is the most recognisable
detail the app has, and it is there by accident of one `top: -14px`. This section makes it a
rule (L6) and applies it to the other small controls.

**The rule.** A small control that belongs to an object sits **centred on the edge** of that
object, on its own fill, with a ring in the colour of what is behind it, so it reads as a
separate piece laid over the edge.

**Geometry.** The control's centre line is the edge: offset = half its height, taken from the
height tokens, never a number. Inline end (right) for actions, inline start (left, aligned with
the text) for state.

| Control | Rides | Today | Change |
|---|---|---|---|
| Message toolbar | top edge of the row, right | −14 px with 32 px buttons, background `--bg-2`, no ring | exactly half of `--h-icon`; `--fill` background; ring |
| **Reactions** | bottom edge of the row, left, aligned with the text | inside the row, below the text | centred on the bottom edge; the row reserves half a chip below so no text is covered |
| Unread count on a server | corner of the server picture | −2 px in from the corner | centred on the corner; ring in `--surface-rail` |
| "Jump to present" | top edge of the composer, centred | an underlined line of text above the composer | a chip centred on the composer's top edge |

**Reactions in detail.** A row has no visible edge until it is hovered, marked or mentioned, or
carries a picture. At rest the chips sit in the gap between two messages; on hover the row's
tone appears and ends at their centre line, which mirrors the toolbar at the top. The row with
reactions grows by half a chip instead of a whole one. The "add reaction" button joins the row
of chips as its last, quiet member once a message has at least one reaction.

**Later candidates**, if they are ever built: a presence dot on the corner of an avatar, a
"new messages" marker. The day label is not one: there is no line between days to ride (L1).

**Where not.** Primary actions, anything in a dialog or a form, anything larger than
`--h-icon`. One edge control per corner. If two would meet (a narrow message with many
reactions and the toolbar), the toolbar wins the top, reactions the bottom; they never share an
edge.

**Touch and keyboard.** As today: without hover the toolbar is in the flow and always visible.
Reactions are always visible anyway. Focus inside an edge control shows it.

This is the one part of the document that has to be seen before it is decided. It is built first
on the specimen page (§10.3) and judged there, in every theme.

## 10. Keeping it consistent

Rules that nothing checks last about a month. Three checks, all in the repository, none with a
new dependency.

### 10.1 Style check

`client/scripts/style.check.mjs`, run by `pnpm check` next to `svelte-check`. It reads every
`<style>` block and CSS file outside `theme/` and fails on:

- a colour written out (`#…`, `rgb(…)`, `hsl(…)` without a token inside);
- `font-size`, `border-radius`, `z-index` or a duration that is not a token (allowed: `0`,
  `50%`, `inherit`, `em` sizes inside message text);
- a `var(--name)` that no file defines (would have caught G4);
- a media query width that is not one of the three breakpoints.

An exception is written at the line, with its reason: `/* style-check: avatar hue is data */`.

### 10.2 Theme check

`client/scripts/theme.check.mjs`, same place. For every theme: it sets every colour token and no
other property; and every pair in §7.7 reaches its minimum. The measurement behind G6 is this
check's first run.

### 10.3 Specimen page

One page in the client, reached at `#specimen` in a development build and left out of the
release build: every shared part in every state (rest, hover, focus, pressed, disabled), a
message with every decoration (reply, reactions, attachment, mention, pending), the token
tables as swatches. It is where a new part is built first and where a theme is judged.

`e2e/smoke.mjs --shots` already saves screenshots in a chosen colour scheme. It gains a pass
over the specimen page in every theme. The pictures are attached to a pull request that touches
styles; the reviewer looks at them. No automatic pixel comparison: fonts differ between
machines, and the false alarms would teach everyone to ignore it.

### 10.4 Habits

- A feature's design document names the tokens and parts it uses. A new token or shared part is
  a line in this document in the same change.
- When built, this document's status changes to "built" and it becomes the reference, the way
  `desktop.md` did.

## 11. Build order

Each step is one pull request and leaves the app working. Steps 1 to 3 change nothing a person
can see; the screenshots before and after prove it.

| | Step | Visible change |
|---|---|---|
| 1 | Split `app.css`; rename colour tokens to roles; name radii, heights, layers, duration; define `--shadow`, `--media…`, `--live` | none |
| 2 | Style check and theme check in `pnpm check`; fix what they find (G3, G4, G6, G7) | quiet text slightly stronger on controls |
| 3 | Specimen page; screenshots per theme | none |
| 4 | Shared parts: count, dot, chip, toolbar, float, swatch (G5) | count on the rail 2 px larger; floats look alike |
| 5 | Theme choice: `data-theme`, setting, `theme.js`, Appearance section, window background (G2) | new setting |
| 6 | Edge controls: toolbar to the rule, reactions on the edge, the rest of §9 | yes |
| 7 | Mark and tray colours by D1 (G1) | yes |
| 8 | Third theme by D2 | new theme |

Steps 6, 7 and 8 do not depend on each other.

## 12. Decisions for the operator

Taste, not engineering. Each has a proposal; the document assumes it until decided otherwise.

| | Question | Proposal | Why |
|---|---|---|---|
| D1 | The mark is blue-black, amber and mint; the interface is warm ink and moss. Which gives way? | **Redraw the mark in the interface's colours**: `--surface-rail` ground, moss and paper discs. | The interface palette is the more deliberate of the two and is what people look at for hours. Two SVGs, one PNG, one script. The other way round means repainting the whole app. |
| D2 | Which themes ship? | Moss dark, Moss light, one high-contrast dark. | §7.6. More can follow at one block each. |
| D3 | May a person pick their own accent colour? | **Not yet.** Build tokens so it is one value (§6.2); offer it only together with a contrast clamp. | A free colour picker is the fastest way to an unreadable app. |
| D4 | Reactions on the edge (§9)? | **Yes, after seeing it on the specimen page.** | It is the detail this document was started for; it should be judged by eye, not by argument. |
| D5 | May a server set a theme for its members? | **No.** A server shows itself through its name, picture and banner. | The client is the person's, not the server's: a server that can restyle the client can imitate another server or hide a warning. |

## 13. Not built

- Themes from a file or from a server, user CSS.
- Density setting (compact rows). The height tokens of §6.3 would make it one more attribute,
  `data-density`; nobody has asked.
- A typeface of its own. The system font stays: nothing is downloaded, and it is what the
  person's other apps use.
- Automatic screenshot comparison (§10.3).
- Names coloured by group (§7.5).
