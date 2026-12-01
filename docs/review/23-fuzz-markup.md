# Review 23 — fuzzing the parsers of member-written text

Scope: what turns text another member wrote (relayed by a server) into what
a client shows. Native: `native/src/ui/markup.rs`, `rich.rs`, `emoji.rs`,
`time.rs`, link detection. Web: `client/src/lib/markup.ts`, `copy.ts`,
`unbox.ts`, `skin.ts`/`look.ts`, `themes.ts`. No production code was
changed. Harnesses, minimised inputs and plain reproductions are in
`fuzz-markup/`.

## 1. Setup

**Native (Rust).** `native/` does not build here: the desktop libraries in
`native/README.md` are missing (`xkbcommon`, `wayland-client`, `vulkan`,
`alsa`, `libpipewire-0.3`), and `schatter-native` is a binary with no
library target, so a fuzz crate could not depend on it anyway.
`markup.rs` needs nothing but `std`, so the fuzz crate
(`fuzz-markup/rust`, its own workspace) compiles **that file from where it
lives** with `#[path = "../../../native/src/ui/markup.rs"]`. Nothing was
copied or extracted; `native/Cargo.lock` is untouched and nothing was
added to `native/`. `rich.rs`, `emoji.rs` and `time.rs` depend on Rune or
on `super::i18n` and could not be compiled on their own (section 5).

- Toolchain: `rustc 1.97.0` stable for the harness binaries; nightly +
  `cargo-fuzz 0.13.2` (libFuzzer, ASan off) for the fuzz target.
- Target `markup_parse`: bytes → `String::from_utf8_lossy` (a server's
  frame is UTF-8 JSON, so nothing else reaches the parser) → `check()` in
  `fuzz-markup/rust/src/lib.rs`, which asserts, besides "no panic":
  the text shown is never longer than the input (no blowup); marks nest at
  most `MAX_DEPTH` (8); every `Link` starts with `http://`/`https://`,
  holds none of the characters that end one and was written in the input;
  `plain()` stays within 2× the input; `mentions()` gives 64-character keys;
  the parse is deterministic. libFuzzer `-timeout=2` turns a hang into a
  finding; `-max_len=40000` (10 000 four-byte characters, `MAX_TEXT`);
  a dictionary of marks, schemes, `<@`, a hex key and awkward UTF-8
  (combining acute, ZWJ, RLO, BOM, NEL, an emoji); 11 seeds.
- `markup_slow`: times adversarial shapes at 1000, 4000 (the server's
  `MAX_CONTENT_LEN`) and 10 000 characters (the most the native client
  reads, `MAX_TEXT`). `markup_diff`: the native tree as JSON, one per line,
  for the differential.

**Web (TypeScript).** Node 22.23 runs the client's `.ts` files directly
(type stripping; `ts/loader.mjs` adds the `.ts` that Vite-style imports
leave out). fast-check 4.3.0 and jsdom 26.1.0 are installed in
`fuzz-markup/ts` only, not in `client/`.

- Generator (`ts/gen.mjs`): messages of up to 4000 (differential) or
  10 000 code units built from ~120 tokens (every mark, fences, quotes,
  schemes in mixed case, `javascript:`/`data:`/`vbscript:`/`file:`,
  HTML and attribute-injection fragments, entities, Markdown links, bidi
  overrides and isolates, ZWJ sequences, combining marks, flags,
  keycaps, BOM, NEL, U+2028/9, NUL, lone surrogates, mention keys valid and
  not) mixed with arbitrary binary/grapheme strings and long runs
  (10–1500×) of a single piece.
- `fuzz-markup.mjs`: `parseMarkup` + `plainText` on each input, timed (an
  input over 50 ms for ≤ 10 kB is re-run and recorded if it is slow again);
  every link's text equals its href and parses to `http:`/`https:`; the
  tree is rendered into jsdom **as `Rich.svelte` renders it** (elements and
  text nodes, `href`/`target`/`rel` set as attributes) and checked: only
  the elements and attributes `Rich.svelte` makes, every `href` http(s)
  and absolute. Then the **DOM-parse oracle**: the rendered tree is
  serialised (`innerHTML`) and parsed again; the reparse must pass the same
  checks and have the same element count and text — so no text in a message
  became markup on the way.
- `fuzz-copy.mjs`: `blocksText` and `formatCopy` on 1–4 messages, and
  `selectedIn` on a random `Range` between two random text positions over a
  rendered message list (as the copy handler sees it).
- `fuzz-look.mjs`: what a server says a member wears (`lookOf`, `cardLook`
  on any JSON value and any key) through `factsOf`, `skinPicture` (the SVG
  `data:` URL put into a stylesheet), `stars`, `unbox.plan`, and
  `themes.cleanAccent` on `fc.anything()`. The SVG must hold no
  `<script`, `on*=`, `javascript:`, `<foreignObject`, `<use`, `<a`,
  `xlink:href`, entity, `NaN`/`undefined`/`Infinity`, no `href` but the
  locally drawn PNG, and never the member's key itself.
- `differential.mjs`: the same well-formed message through `markup.ts` and
  `markup_diff`; trees compared after joining adjacent text; differences
  sorted into kinds (link only in one client, link differs, blocks differ,
  marks differ, text differs), the first four of each kind minimised by
  delta debugging on code points.

Lone surrogates and NUL never reach a client from an honest server (serde
refuses lone surrogates in JSON strings; `check_content` refuses `\0`), so
the reparse oracle maps them as a browser would; they are still fed to the
parsers themselves.

## 2. Findings

| ID | Severity | Where | What |
|---|---|---|---|
| R23-1 | medium | `client/src/lib/markup.ts:47`, `native/src/ui/markup.rs:118` | quadratic time on marks that never close (both clients); a page of history freezes the web client for about a second |
| R23-2 | medium | `client/src/lib/markup.ts:24` | the trailing-punctuation regex backtracks quadratically (web only) |
| R23-3 | low | both renderers (`Rich.svelte`, `rich.rs` `paragraph`) | a direction override before an address draws a link to one host as another |
| R23-4 | low | `client/src/lib/markup.ts:113`, `native/src/ui/markup.rs:233` | quadratic time on code fences that never close |
| R23-5 | info | `native/src/ui/markup.rs:41` | native makes links of addresses the web's URL parser refuses (incl. bidi controls in the host) |
| R23-6 | info | `client/src/lib/markup.ts:15` vs `markup.rs:83` | "start of a word" differs: `\b` is ASCII in JS, `is_alphanumeric` is Unicode |
| R23-7 | info | `markup.ts:15,51,53` vs `markup.rs:35,51` | "whitespace" differs: JS `\s` has U+FEFF and not U+0085; Rust the reverse |
| R23-8 | info | `markup.ts:64–68` vs `markup.rs:64` | an address of only punctuation is taken whole on the web and not natively, so marks inside it count in one client only |

Nothing panicked, threw, hung or grew: no crash of either client, no
exception in any TypeScript target, and **no executable sink**: every
rendered link is an absolute `http:`/`https:` URL, no element or attribute
appears that `Rich.svelte` does not make, the serialise-and-reparse oracle
never found text turned into markup, and no skin SVG carried anything that
runs or anything of the member's text. `rich.rs` hands a link to Rune's
`Tx::open_url`, which itself refuses everything but `http`, `https` and
`mailto` and anything with whitespace or control characters; the desktop
shell opens only `^https?:` (`desktop/main.js:604`).

### R23-1 — quadratic time on marks that never close (medium)

- **Where:** `client/src/lib/markup.ts:47` (`closing`) and
  `native/src/ui/markup.rs:118` (`closing`), called from every position
  where a mark could open.
- **Input** (`fuzz-markup/inputs/R23-1-marks-quadratic.txt`): `"*a "`
  repeated 1333 times (3999 characters, within the server's limit).
  `R23-1-marks-nested.txt` opens eight spans first, so the parse at each
  level reparses the inside again.
- **Result:** each `*` followed by a letter opens and searches to the end
  of the text for a `*` not preceded by a space; none qualifies, so
  n/3 searches of ~n/3 candidates. Measured on an idle machine:

  | | 1 200 ch | 4 000 ch | 10 000 ch |
  |---|---|---|---|
  | web `parseMarkup` (`*a `) | 2 ms | 18–35 ms | 120–220 ms |
  | web `parseMarkup`, 50 such messages (one history page) | | **≈ 1.1 s** | |
  | native `parse` (`*a `) | 0.7–1.0 ms | 11 ms | 80–100 ms |
  | native `parse`, nested 8 | 1 ms | 12–15 ms | 57–100 ms |

  Doubling the text quadruples the time (4 500 → 9 000 chars:
  13.8 → 47.1 ms, 3.4×). The web client parses every message whole
  (`Rich.svelte:13`; long ones are only clamped by CSS, `Chat.svelte:801`)
  and `plainText` again for notifications and previews
  (`server.svelte.ts:1764`, `app.svelte.ts:406`), so one member who posts a
  page of these freezes every reader's tab for about a second each time the
  channel is opened. The native client cuts what it shows of a long
  message to 1 200 characters until expanded (`chat.rs:177`), but
  `make_rows` (`chat.rs:387`) parses **every loaded message again on each
  rebuild**, and a rebuild follows every frame that touches the open
  channel (`ui.rs:1791`): 50 such messages cost ~50 ms per incoming
  message, reaction or edit; an expanded one 11 ms more (100 ms from a
  hostile server, which may send 10 000 characters).
- **Suggested fix:** make the parse linear: one left-to-right pass with a
  stack of open marks (the usual delimiter-run algorithm), or precompute,
  per mark, the positions of its valid closers once (a list per mark kind,
  consumed with a moving index) so `closing` is O(1) amortised. A cheap
  stopgap: give up on a mark kind for the rest of the text once one opener
  of it has failed to find a closer (if the first `*` that hugs text finds
  no closer to the end, no later one can either, since the set of closers
  only shrinks) — that alone makes the shapes above linear. Natively, also
  keep the parsed blocks per message id and content (`MsgRow` is rebuilt
  from scratch on every frame).
- **Suggested test:** in `client/src/lib/markup.test.ts` and
  `markup.rs`'s `anything_a_server_sends_is_read`: `"*a ".repeat(1333)`,
  `"**a ".repeat(1000)`, `"||a ".repeat(1000)` and the nested shape each
  parse in under 5 ms (or: 4000 → 8000 chars costs less than 3× the
  time, which does not depend on the machine).

### R23-2 — the trailing-punctuation regex backtracks (medium)

- **Where:** `client/src/lib/markup.ts:24`,
  `m[0].replace(/[.,;:!?)\]}*|]+$/, '')`.
- **Input** (`R23-2-regex-backtrack.txt`): `"https://a" + ".".repeat(3990) + "a"`.
- **Result:** the regex is unanchored at the start; from each of the
  3990 dots it consumes the run of punctuation, fails `$` on the final
  `a`, and backtracks through the run: 7–16 ms at 4000 characters,
  44–84 ms at 10 000; the regex alone, outside the parser, takes the same.
  Runs of any of the eleven characters work (`".|*)".repeat(…)`).
  Added to R23-1 in the same page. The Rust side uses
  `trim_end_matches`, which is linear.
- **Suggested fix:** strip trailing punctuation by walking back from the
  end (`while (end > 0 && PUNCT.includes(url[end - 1])) end--`), or
  anchor the work to the end with a sticky search from the last
  non-punctuation character; do not use `[...]+$` on untrusted text.
- **Suggested test:** in `markup.test.ts`, `"https://a" + ".".repeat(4000) + "a"`
  parses in under 5 ms and gives one link of the whole text.

### R23-3 — a direction override draws a link to one host as another (low)

- **Where:** both renderers: the web `<a>` in `Rich.svelte` and the
  native link span in `rich.rs` (`paragraph`) sit in the same bidi
  paragraph as the text before them. The server keeps overrides out of
  names, topics, reasons, file names and pokes (`is_deceptive`,
  `ws.rs:3722`), but not out of messages.
- **Input** (`R23-3-bidi-link.txt`): `"‮https://evil.example/moc.knab.www//:sptth"`
  — U+202E RIGHT-TO-LEFT OVERRIDE, then an ordinary address.
- **Result:** both parsers give `Text("‮")` and the link
  `https://evil.example/moc.knab.www//:sptth` (same tree in both clients;
  link text equals href). Chromium draws it as
  **`https://www.bank.com/elpmaxe.live//:sptth`**
  (`fuzz-markup/inputs/bidi-link-web.png`); a click opens
  `evil.example`. The desktop app shows no status bar with the real
  target. Natively the tree is the same; Rune lays text out with bidi
  (parley), so the same reversal is expected, but it was **not confirmed
  on screen** (the native client does not build here). Severity by the
  rubric is "low" (no script, no crash), but this is the finding an
  attacker would use.
- **Suggested fix:** isolate every link from the text around it and show
  it left to right: web `<a dir="ltr">` (which sets `unicode-bidi:
  isolate`), native a `U+2066 … U+2069` (LRI … PDI) around the link's run
  in `flatten`. And end an address at any of `is_deceptive`'s characters in
  both `linked` functions, so an override inside an address cannot reverse
  part of it either. (Refusing overrides in messages on the server, as for
  pokes, is the other option; it costs right-to-left writers nothing that
  marks U+200E/F do not give.)
- **Suggested test:** `markup.test.ts`/`markup.rs`: an address followed or
  preceded by U+202E/U+2067 is a link that does not contain the override;
  an e2e screenshot check that `Rich.svelte` renders `<a dir="ltr">`.

### R23-4 — quadratic time on code fences that never close (low)

- **Where:** `client/src/lib/markup.ts:113` (`lines.findIndex` from the
  start for every line that begins with ` ``` `) and
  `native/src/ui/markup.rs:233` (`find` to the end).
- **Input** (`R23-4-fences-quadratic.txt`): ` ```x\n ` × 800.
- **Result:** 2.4–3 ms (web) and 0.5 ms (native) at 4000 characters,
  15 ms / 2.6–4.8 ms at 10 000. Small at the server's limit, but the same
  shape of mistake as R23-1.
- **Suggested fix:** find the closing lines once (a list of the indices of
  lines that are exactly ` ``` `) and take the first one after `i`; the TS
  `findIndex` also walks from line 0, so start it at `i + 1`.
- **Suggested test:** 4000 characters of ` ```x\n ` parse in under 2 ms.

### R23-5 — native makes links the web refuses (info)

- **Where:** `native/src/ui/markup.rs:41` (`url_at` checks only scheme and
  length) vs `markup.ts:25-30` (`new URL`).
- **Input:** `http://[` (`R23-5-native-only-link-1.txt`), `http://‮x`
  (`…-2.txt`), `http://𸯙`, `http://‏`.
- **Result:** a link natively, text on the web. Harmless to open — Rune's
  `open_url` refuses what is not a URL and the system's browser fails on
  the rest — but a native link may carry bidi controls in its host, which
  the web's URL parser (IDNA) refuses.
- **Suggested fix:** with R23-3, end an address at a deceptive character;
  optionally check the host natively (`url` crate, or the rules of
  `new URL`: no forbidden host code points, IDNA). Count in the 21-minute
  differential: 57 679 of 967 337 inputs (the commonest difference).
- **Suggested test:** `markup.rs`: `parse("http://\u{202E}x")` is text.

### R23-6 — "start of a word" differs (info)

- **Where:** `markup.ts:15` (`\b`, ASCII word characters) vs
  `markup.rs:83` (`at_word`: `!is_alphanumeric() && != '_'`, Unicode).
- **Input:** `ßhttp://a.b` (`R23-6-web-only-link.txt`); any non-ASCII
  letter or digit before the scheme.
- **Result:** a link on the web (`ß` + link), plain text natively. The
  link's text and target agree in both; only whether there is one differs.
- **Suggested fix:** in TS, `(?<![\p{L}\p{N}_])https?://…` with the `u`
  flag instead of `\b`.
- **Suggested test:** shared fixture: `ßhttp://a.b`, `中http://x`,
  `𝚈http://a` give the same tree in both.

### R23-7 — "whitespace" differs (info)

- **Where:** `markup.ts:15` (`[^\s…]`), `:51`, `:53` (`/\s/`) vs
  `markup.rs:35` (`char::is_whitespace`) and `:51`.
- **Input:** `http://x﻿` (`R23-7-space-feff.txt`): web link
  `http://x` then text; native link `http://x﻿`.
  `*a\u0085*` (`R23-7-space-nel.txt`): italic on the web, plain natively.
  `*_﻿***` (`R23-7-marks-feff.txt`): italic `_﻿*` on the web,
  `_﻿` natively.
- **Result:** JS `\s` includes U+FEFF and excludes U+0085 (NEL); Rust's
  `is_whitespace` (White_Space property) is the other way round.
  In the 21-minute differential: 27 "text differs", 1 287 "link differs",
  1 "blocks differ" of 967 337 inputs.
- **Suggested fix:** one explicit class in both (also for the fence's
  `trimEnd`/`trim_end`): e.g. TS
  `/[\s\u0085]/u` minus `﻿`, or Rust `is_whitespace() || c == '\u{FEFF}'`
  — whichever is chosen, written once in each and named the same.
- **Suggested test:** shared fixture of U+FEFF, U+0085, U+180E, U+200B
  around marks and after an address.

### R23-8 — an address of only punctuation (info)

- **Where:** `markup.ts:64-68` (`URL_AT` takes `https?://[^\s…]+` whole,
  whatever it ends with) vs `markup.rs:64` (`url_span` only when `url_at`
  finds an address after trimming).
- **Input:** `http://*****` (`R23-8-url-marks.txt`); `nhttp://x*|*`.
- **Result:** web: plain `http://*****`; native: `http://` and a bold `*`.
  `nhttp://x*|*`: web italic `|`, native plain (the web skips the address
  only at a word start, native always).
- **Suggested fix:** decide one rule ("an address is skipped whole when it
  would be a link") and make `URL_AT` and `url_span` both follow it.
- **Suggested test:** shared fixture with both inputs.

## 3. Rust vs TypeScript differential

`differential.mjs`, 4000-code-unit well-formed messages, trees compared
after joining adjacent text nodes:

| kind | inputs (of 967 337, 1 260 s) | finding |
|---|---|---|
| no difference | 902 012 | |
| link only in native | 57 679 | R23-5 (and R23-7 at an address's end) |
| link only in web | 5 769 | R23-6 |
| link differs (where it ends) | 1 287 | R23-7 |
| marks differ | 562 | R23-8 |
| text differs | 27 | R23-7 (U+FEFF, U+0085 before a closing mark) |
| blocks differ | 1 | R23-7 (U+FEFF after a closing fence) |

Minimised examples of each kind are in `fuzz-markup/ts/findings/diff-*.jsonl`
when the harness is run (not committed: regenerated each run), and the
representative ones are the R23-5…8 inputs in `fuzz-markup/inputs/`.

Every difference found falls into R23-5…R23-8: whether something is a
link, where an address ends (by the whitespace class), and whether marks
inside a punctuation-only address count. **In no input did a link's shown
text differ from its target in either client**: both render the address
itself as the link's text. The only way found to make a link *look* like
another host is R23-3, and it works the same in both clients. Native text
is never cut differently on a multi-byte boundary (UTF-8 byte offsets vs
UTF-16 indices): astral characters, ZWJ sequences and combining marks
around marks gave the same trees except where R23-7's whitespace class was
involved.

## 4. Coverage and run times

| target | time | executions | result |
|---|---|---|---|
| Rust `markup_parse`, length growing (libFuzzer default) | 1 261 s | 2 155 692 (1 709/s) | no crash, no timeout (2 s), no slow unit ≥ 1 s; cov 1 131 edges, 7 201 features, corpus 2 187 (650 kB), inputs grew to 2 612 bytes |
| Rust `markup_parse`, `-len_control=0` (up to 40 000 bytes from the start) | 1 261 s | 899 198 (713/s) | no crash, no timeout; cov 1 134 edges, 7 508 features, corpus 1 997 (1.3 MB) |
| TS `fuzz-markup.mjs` (parseMarkup, plainText, jsdom render, reparse oracle) | 1 260 s | 258 000 | no exception, no sink, no reparse difference; 3 706 inputs over 50 ms under load, 2 417 still over 50 ms re-run alone — **all** of them the R23-1 shapes (3 306 marks only, the rest marks with R23-2 punctuation runs or R23-4 fences); none of another shape. Slowest: 288 ms at 10 000 code units, 84 ms at 3 968 |
| TS `fuzz-copy.mjs` (blocksText, formatCopy, selectedIn in jsdom) | 1 260 s | 103 200 | no exception, no growth; the slow records are jsdom's rendering and `parseMarkup` (≤ 19 ms re-run alone); `blocksText` + `formatCopy` themselves ≤ 0.3 ms |
| TS `fuzz-look.mjs` (lookOf, cardLook, factsOf, skinPicture, stars, plan, cleanAccent) | 1 260 s | 13 189 500 | no exception, no SVG sink, no NaN, the key never in the SVG; slowest 134 ms under load (not investigated) |
| differential | 1 260 s | 967 337 | section 3 |

Line coverage of `markup.rs` was not measured with `cargo fuzz coverage`;
the edge counts above include libstd and the checks in `lib.rs`, so they
say nothing exact about the file's own branches. In the first run
edges grew slowly to the end (748 at start, 1 084 after 100 000 runs, 1 131 at 2.16 M), mostly as longer inputs were allowed.

Each long run lasted 1 260 s, all five side by side on 4 cores, so the
per-target rates are lower than on an idle machine. Timings in R23-1/2/4
were taken again on an idle machine (`markup_slow`, `ts/slow.mjs`,
`repro/ts.mjs`, `rust/tests/repro.rs`).

## 5. Targets not written, and why

- **`native/src/ui/rich.rs`** — everything in it builds Rune elements
  (`rich`, `Span`, `Link`), which needs the `rune` crate and the native
  build. Read instead: `flatten` takes byte ranges from what it pushed
  itself, so they are always on char boundaries; a mention's name is the
  member list's (cut to 64) or the first 8 characters of the key; links
  open through `Tx::open_url`, which re-checks the scheme. `marked` parses
  the translations' `<name>…</name>` marks, not member text.
- **`native/src/ui/time.rs`** — uses `super::i18n` for the language, so the
  file does not compile alone. Read instead: every input is an `i64` from
  a server; `Local.timestamp_millis_opt(..).single()` gives `None` out of
  range (shown as nothing, tested in the file), `month0() % 12`, `hour %
  24`, `(ms / 1000).max(0)`: no panic or overflow for any `i64`
  (`i64::MIN / 1000` does not overflow). `day()` subtracts from the local
  clock, not from the server's number.
- **`native/src/ui/emoji.rs`** — parses no member text: the search is the
  user's own (capped at 40 characters) over the built-in list.
- **`client/src/lib/unbox.ts` `sound`** — needs a Web Audio context; its
  only input is a `Plan` whose item has passed `lookOf` (tier one of
  `TIERS`), so `rank` is never −1. `plan` is fuzzed.
- **`client/src/lib/themes.ts`** — the accent is the user's own setting,
  not member data; `cleanAccent` is fuzzed anyway; `applyTheme`/
  `accentColour` need the page's `schatterTheme` bridge.
- **`client/src/lib/copy.ts` with a real browser selection** — fuzzed in
  jsdom, whose `Range` implements `cloneContents` and
  `compareBoundaryPoints` but does no layout; a selection that crosses
  shadow roots or a `user-select: none` element was not modelled.
- **Native rendering of R23-3** — not confirmed on screen (no build).
- **Throughput limits outside the parsers**: how often the native client
  rebuilds rows (R23-1) was read from the code, not measured in the
  running program.
