<script module lang="ts">
  /** Someone chosen from the list while typing `@`. */
  interface Pick {
    label: string;
    /** A member id, or everyone / everyone online. */
    id?: string;
    group?: 'all' | 'here';
  }

  // Unsent text by server and channel, each with the people picked in it: a name in a draft
  // means nobody without its pick. Kept outside the view, which is built anew for every server
  // looked at, and gone with the page.
  const drafts = new Map<string, { text: string; picks: Pick[] }>();
</script>

<script lang="ts">
  import { tick, untrack } from 'svelte';
  import { app } from '../lib/app.svelte';
  import { limitOf, type Channel } from '../lib/protocol';
  import { compareAt, isEncrypted } from '../lib/mls/exit';
  import type { Line } from '../lib/mls/desk';
  import { lineText, shutText, standing } from '../lib/mls/words';
  import { REACT_NAMES, type EphItem, type ServerConn, type ShownReaction, type UiMessage } from '../lib/server.svelte';
  import { parseMarkup, plainText } from '../lib/markup';
  import { commandsFor, commandsIn } from '../lib/commands';
  import { FORMATS, format, formatted, type Format } from '../lib/format';
  import { blocksText, formatCopy, selectedIn, type CopyPart } from '../lib/copy';
  import { t, tn } from '../lib/i18n.svelte';
  import { filesLabel } from '../lib/files';
  import { STAGED_CHANNELS, type StagedFile } from '../lib/staged';
  import { copyText, dayKey, formatDay, formatFull, formatTime, formatBytes } from '../lib/util';
  import EmojiPicker from './EmojiPicker.svelte';
  import Inbox from './Inbox.svelte';
  import Rich from './Rich.svelte';
  import { person } from '../lib/people.svelte';
  import Avatar from './Avatar.svelte';
  import Icon from './Icon.svelte';
  import Attachments from './Attachments.svelte';
  import ContextMenu, { ours, pointOf, type Point } from './ContextMenu.svelte';
  import Commands from './Commands.svelte';
  import GameInvite from './GameInvite.svelte';
  import GameMenu from './GameMenu.svelte';
  import GamePanel from './GamePanel.svelte';
  import Ephemeral from './Ephemeral.svelte';
  import ScreenStage from './ScreenStage.svelte';
  import VoiceStage from './VoiceStage.svelte';
  import T from './T.svelte';

  let { conn, channel }: { conn: ServerConn; channel: Channel } = $props();

  const GROUP_MS = 5 * 60 * 1000;

  interface Row {
    m: UiMessage;
    /** Starts a new author block (avatar + name). */
    head: boolean;
    /** Day label shown above, or null. */
    day: string | null;
    /** Ephemeral messages that came before this message. */
    before: EphItem[];
    /** What happened in an encrypted channel before it: who came, who went. */
    lines: Line[];
    /** It and the ones after it, so many, are from before this device had the channel's keys: one line stands for all. */
    closed: number;
  }

  const log = $derived(conn.logs[channel.id]);
  const items = $derived(log?.items ?? []);
  const ephs = $derived(conn.ephemeral[channel.id] ?? []);
  /** The channel is an encrypted one, by its id and whatever the server says of it; and how it stands. */
  const encrypted = $derived(isEncrypted(channel.id));
  const stands = $derived(encrypted ? standing(conn, channel.id) : null);
  const happenings = $derived(stands && stands.is !== 'closed' ? (conn.enc.lines[channel.id] ?? []) : []);
  const readers = $derived(encrypted ? (conn.enc.held[channel.id]?.readers ?? null) : null);
  const keeper = $derived(!!readers?.keepers.includes(conn.me?.id ?? ''));
  // Ephemeral messages stand among the messages where they came, by the server's clock.
  const shown = $derived.by(() => {
    const rows: Row[] = [];
    let prev: UiMessage | undefined;
    let k = 0;
    const first = items.find((m) => m.written)?.written;
    // What happened before the oldest message there is stands further up, once that is loaded.
    const happened = happenings.filter((l) => !(log?.more && first && compareAt(l.at, first) <= 0));
    let h = 0;
    for (const m of items) {
      const run = rows[rows.length - 1];
      if (m.why === 'no_key' && run?.closed) {
        run.closed += 1;
        prev = m;
        continue;
      }
      const lines: Line[] = [];
      while (h < happened.length && (!m.written || compareAt(happened[h].at, m.written) <= 0)) lines.push(happened[h++]);
      const newDay = !prev || dayKey(prev.at) !== dayKey(m.at);
      // A reply starts a group of its own, as in the native client: who answers stands above it.
      const head = newDay || prev!.author !== m.author || m.at - prev!.at > GROUP_MS || !!m.re;
      const before: EphItem[] = [];
      while (k < ephs.length && ephs[k].at <= m.at && !m.pending) before.push(ephs[k++]);
      rows.push({ m, head: head || before.length > 0 || lines.length > 0, day: newDay ? formatDay(m.at) : null, before, lines, closed: m.why === 'no_key' ? 1 : 0 });
      prev = m;
    }
    return { rows, tail: ephs.slice(k), lines: happened.slice(h) };
  });
  const rows = $derived(shown.rows);

  // The time an ephemeral message has left, counted down while there are any.
  let clock = $state(Date.now());
  $effect(() => {
    if (!ephs.length) return;
    clock = Date.now();
    const timer = setInterval(() => (clock = Date.now()), 1000);
    return () => clearInterval(timer);
  });

  let scroller = $state<HTMLDivElement>();
  let input = $state<HTMLTextAreaElement>();
  let draft = $state('');

  // Plain (non-reactive) scroll bookkeeping.
  let stick = true;
  let lastChannel = '';
  let lastFirst: string | undefined;
  // The view was scrolled away from the newest message: the way back is offered.
  let away = $state(false);
  // The notice above the composer, the room it leaves behind (see where it fades), and whether
  // the pointer is on the messages.
  let noticeLine = $state<HTMLElement>();
  let noticeRoom = $state(0);
  let pointerOnMessages = false;

  function onScroll() {
    const el = scroller;
    if (!el) return;
    const fromEnd = el.scrollHeight - el.scrollTop - el.clientHeight;
    // After a jump the view shows an older place and does not follow.
    stick = fromEnd < 64 && !log?.moreAfter;
    away = fromEnd >= 64;
    if (el.scrollTop < 160) conn.loadOlder(channel.id);
    if (fromEnd < 160) conn.loadNewer(channel.id);
    lookForReactions();
  }

  // Copying from the list (#75): the text of each message the selection touches, as
  // "Name (time): text", without the names, times, labels and empty rows of the layout. A
  // selection inside one message's text is left to the browser, which keeps its links.
  function onCopy(e: ClipboardEvent) {
    const sel = window.getSelection();
    if (!sel || sel.isCollapsed || sel.rangeCount === 0 || !e.clipboardData || !scroller) return;
    const range = sel.getRangeAt(0);
    const common = range.commonAncestorContainer;
    const start = common.nodeType === 1 ? (common as Element) : common.parentElement;
    if (start?.closest('.msg .text, .eph .text, input, textarea, [contenteditable]')) return;
    const parts: CopyPart[] = [];
    for (const row of scroller.querySelectorAll<HTMLElement>('article.msg, article.eph')) {
      const text = row.querySelector<HTMLElement>(':scope > .body > .text');
      if (!text || text.hidden || !range.intersectsNode(row)) continue;
      const got = selectedIn(range, text);
      if (!got) continue;
      const id = row.dataset.id;
      const m = row.classList.contains('msg') ? items.find((x) => x.id === id) : undefined;
      const eph = m ? undefined : ephs.find((x) => x.id === id);
      const found = m ?? eph;
      if (!found) continue;
      let body = got.text;
      if (got.whole) {
        body = found.content ? blocksText(parseMarkup(found.content), nameOf) : '';
        if (!body && m) body = filesLabel(m.meta, (n) => tn('files.count', n));
        if (!body && eph?.files.length)
          body = eph.files.length === 1 ? `📎 ${eph.files[0].n}` : `📎 ${tn('files.count', eph.files.length)}`;
      }
      parts.push({ name: conn.memberName(found.author), time: formatTime(found.at), text: body, selected: got.text });
    }
    const out = formatCopy(parts);
    if (!out) return;
    e.clipboardData.setData('text/plain', out);
    e.preventDefault();
  }

  // Reaction counts that come with history are the server's word. The connection fetches the
  // signed reactions and counts them itself, for the messages on screen only: each one is a
  // request, a page can hold fifty, and the server gives every member a budget.
  let looking = false;
  function lookForReactions() {
    if (looking) return;
    looking = true;
    requestAnimationFrame(() => {
      looking = false;
      const el = scroller;
      if (!el) return;
      const view = el.getBoundingClientRect();
      const ids: string[] = [];
      for (const row of el.querySelectorAll<HTMLElement>('.msg[data-reactions="unchecked"]')) {
        const r = row.getBoundingClientRect();
        if (r.bottom > view.top && r.top < view.bottom && row.dataset.id) ids.push(row.dataset.id);
      }
      // The newest first: that is where a reader of a chat looks.
      conn.watchReactions(channel.id, ids.reverse());
    });
  }

  // Messages came or went, or a count was checked: what is on screen may be another set now.
  $effect(() => {
    void items.length;
    void items[0]?.id;
    if (items.some((m) => m.reactions?.length && !m.reactionsChecked)) lookForReactions();
  });

  // Nothing is on screen once the channel is left.
  $effect(() => {
    const [from, id] = [conn, channel.id];
    return () => from.watchReactions(id, []);
  });

  /** For the tooltip of a reaction: who gave it, or that the count is still the server's word. */
  function reactedBy(r: ShownReaction): string {
    if (!r.by) return t('chat.reactionUnchecked');
    const names = r.by.slice(0, REACT_NAMES).map(nameOf).join(', ');
    const more = r.by.length - REACT_NAMES;
    return more > 0 ? tn('chat.reactionMore', more, { names }) : names;
  }

  // What the composer is doing besides writing a new message.
  let replyTo = $state<UiMessage | null>(null);
  let editing = $state<UiMessage | null>(null);
  let pickerFor = $state<UiMessage | null>(null);
  /** The button the emoji picker was opened with. */
  let pickerOpener = $state<HTMLElement | null>(null);
  let marked = $state<string | null>(null);
  let beforeEdit = '';
  /** Whether a reply also pings the person it answers. */
  let replyPing = $state(true);

  // Mentions. The textarea shows `@Name`; what is sent says who is meant. The picks belong to
  // the text in the composer and are put aside and brought back with it.
  let picks: Pick[] = [];
  let picksBeforeEdit: Pick[] = [];
  let suggest = $state<{ start: number; end: number; query: string } | null>(null);
  let suggestAt = $state(0);

  const candidates = $derived.by((): Pick[] => {
    if (!suggest || !conn.has('mention')) return [];
    const q = suggest.query.toLowerCase();
    const members = Object.values(conn.members)
      .filter((m) => m.id !== conn.me?.id && m.name.toLowerCase().includes(q))
      .sort(
        (a, b) =>
          Number(b.name.toLowerCase().startsWith(q)) - Number(a.name.toLowerCase().startsWith(q)) ||
          Number(b.online) - Number(a.online) ||
          a.name.localeCompare(b.name),
      )
      .slice(0, 8)
      .map((m): Pick => ({ label: m.name, id: m.id }));
    const groups: Pick[] = (encrypted ? conn.callsAll(channel.id, conn.me?.id ?? '') : conn.has('acl') ? conn.can(channel.id, 'mention_everyone') : conn.canModerate)
      ? ([
          { label: 'everyone', group: 'all' },
          { label: 'here', group: 'here' },
        ] satisfies Pick[]).filter((g) => g.label.startsWith(q))
      : [];
    return [...members, ...groups];
  });

  function findSuggest() {
    const el = input;
    if (!el || el.selectionStart !== el.selectionEnd) return (suggest = null);
    const end = el.selectionStart;
    const m = /(?:^|\s)@([^\s@]{0,32})$/.exec(draft.slice(0, end));
    suggest = m ? { start: end - m[1].length - 1, end, query: m[1] } : null;
    suggestAt = 0;
  }

  function choose(p: Pick) {
    if (!suggest) return;
    const insert = `@${p.label} `;
    draft = draft.slice(0, suggest.start) + insert + draft.slice(suggest.end);
    const caret = suggest.start + insert.length;
    if (!picks.some((x) => x.label === p.label && x.id === p.id)) picks.push(p);
    suggest = null;
    void tick().then(() => {
      input?.focus();
      input?.setSelectionRange(caret, caret);
    });
  }

  /** What to send for the text as typed: tokens instead of names, and who is pinged. */
  function resolveMentions(text: string): { content: string; at: string[]; all: boolean; here: boolean } {
    const at: string[] = [];
    let all = false;
    let here = false;
    // Longer names first, so `@Ann` does not eat the start of `@Anna`.
    for (const p of [...picks].sort((a, b) => b.label.length - a.label.length)) {
      const shown = `@${p.label}`;
      if (!text.includes(shown)) continue;
      if (p.id) {
        text = text.split(shown).join(`<@${p.id}>`);
        at.push(p.id);
      } else if (p.group === 'all') all = true;
      else here = true;
    }
    return { content: text, at, all, here };
  }

  /** The reverse, for editing: names instead of tokens. */
  function showMentions(content: string): string {
    return content.replace(/<@([0-9a-f]{64})>/g, (_, id: string) => {
      const label = conn.memberName(id);
      if (!picks.some((x) => x.id === id)) picks.push({ label, id });
      return `@${label}`;
    });
  }

  const nameOf = (id: string) => conn.memberName(id);

  const dm = $derived(channel.kind === 'dm');
  /** Whether what is written here goes out sealed: from the first time the other one was seen to be able to open it. */
  const sealed = $derived(dm && conn.seals(channel.id));
  const other = $derived(dm ? conn.channelLabel(channel) : '');
  /** Why it does not, as far as anyone can say. */
  const clearWhy = $derived(conn.has('dm_enc') ? t('chat.sealed.offWhy', { name: other }) : t('chat.sealed.offServer'));
  // A page a server hands out is only as good as the server; the app brings its own.
  const inBrowser = !window.schatterDesktop;
  /** How long a message may be here, as the server says. */
  const maxContent = $derived(limitOf(conn.info, 'content'));
  const label = $derived(dm ? conn.channelLabel(channel) : channel.kind === 'voice' ? channel.name : `#${channel.name}`);
  /** Messages of blocked people the reader chose to look at anyway. */
  let unfolded = $state<Record<string, boolean>>({});
  let expanded = $state<Record<string, boolean>>({});
  // ponytail: judged from the text, not measured; a narrow window can show a shorter message taller than the limit.
  const isLong = (text: string) => text.length > 1200 || text.split('\n').length > 16;

  const active = $derived(conn.connected && !conn.timedOutUntil);
  const canWrite = $derived(active && conn.can(channel.id, 'send') && (!stands || stands.writes));
  const canReact = $derived(active && conn.can(channel.id, 'react') && (!stands || stands.writes));

  function startReply(m: UiMessage) {
    cancelEdit();
    if (eph) toggleEph();
    replyTo = m;
    replyPing = true;
    input?.focus();
  }

  function startEdit(m: UiMessage) {
    if (eph) toggleEph();
    replyTo = null;
    if (!editing) {
      beforeEdit = draft;
      picksBeforeEdit = picks;
    }
    editing = m;
    picks = [];
    draft = showMentions(m.content);
    input?.focus();
  }

  function cancelEdit() {
    if (!editing) return;
    editing = null;
    draft = beforeEdit;
    picks = picksBeforeEdit;
  }

  /** Opens the emoji picker for a message; the button that opened it puts it away again. */
  function togglePicker(m: UiMessage, button: HTMLElement) {
    const again = pickerFor?.id === m.id && pickerOpener === button;
    pickerFor = again ? null : m;
    pickerOpener = again ? null : button;
  }

  // An edit the server refused comes back into the composer, with what was typed.
  $effect(() => {
    const refused = conn.editRefused;
    if (!refused || refused.channel !== channel.id) return;
    untrack(() => {
      conn.editRefused = null;
      const m = log?.items.find((x) => x.id === refused.id);
      if (!m) return;
      startEdit(m);
      draft = showMentions(refused.content);
    });
  });

  function preview(id: string): string {
    const p = conn.preview(channel.id, id);
    if (p === undefined) return '…';
    // To a guest, one from before they came looks like one that is gone.
    if (p === null) return t(conn.isGuest && channel.kind !== 'dm' ? 'chat.preview.unseen' : 'chat.preview.deleted');
    if (p === 'unsigned') return t('chat.preview.unsigned');
    if (p.seal === 'shut') return `${conn.memberName(p.author)}: ${shutText(p.why)}`;
    return `${conn.memberName(p.author)}: ${p.content ? plainText(p.content, nameOf, ' · ').slice(0, 140) : filesLabel(p.meta)}`;
  }

  // Scroll to a message that was jumped to, and mark it for a moment.
  $effect(() => {
    const id = conn.highlight;
    if (!id || !items.some((x) => x.id === id)) return;
    conn.highlight = null;
    stick = false;
    marked = id;
    void tick().then(() =>
      requestAnimationFrame(() => {
        scroller?.querySelector(`[data-id="${CSS.escape(id)}"]`)?.scrollIntoView({ block: 'center' });
      }),
    );
    const timer = setTimeout(() => (marked = null), 2500);
    return () => clearTimeout(timer);
  });

  // Keep the view anchored: bottom when following, in place when history is prepended.
  $effect.pre(() => {
    const id = channel.id;
    const first = items[0]?.id;
    void items.length;
    void items[items.length - 1]?.id;
    const el = scroller;
    if (!el) return;
    const switched = id !== lastChannel;
    const prepended = !switched && lastFirst !== undefined && first !== lastFirst;
    const oldHeight = el.scrollHeight;
    const oldTop = el.scrollTop;
    const wasStick = stick && !log?.moreAfter;
    lastChannel = id;
    if (switched) {
      replyTo = null;
      pickerFor = null;
      noticeRoom = 0;
      cancelEdit();
    }
    lastFirst = first;
    void tick().then(() => {
      if (switched) {
        stick = true;
        // Said here too: a channel too short to scroll sends no scroll event.
        away = false;
        el.scrollTop = el.scrollHeight;
      } else if (prepended && !wasStick) {
        el.scrollTop = oldTop + (el.scrollHeight - oldHeight);
      } else if (wasStick) {
        el.scrollTop = el.scrollHeight;
      }
      // A short channel does not scroll: fetch more until the view is filled.
      if (el.scrollTop < 160) conn.loadOlder(id);
    });
  });

  // Back to the newest message: fetched where a jump left it unloaded, a scroll away otherwise.
  function toPresent() {
    if (log?.moreAfter) {
      conn.present(channel.id);
      return;
    }
    stick = true;
    away = false;
    if (scroller) scroller.scrollTop = scroller.scrollHeight;
  }

  // When the list itself changes size (a screen opens above it, the window
  // resizes), someone following the conversation stays at its end.
  $effect(() => {
    const el = scroller;
    if (!el || typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(() => {
      if (stick) el.scrollTop = el.scrollHeight;
      lookForReactions();
    });
    ro.observe(el);
    return () => ro.disconnect();
  });

  // Remember unsent text per channel, with its picks.
  $effect.pre(() => {
    const key = `${conn.base}\n${channel.id}`;
    const kept = drafts.get(key);
    draft = kept?.text ?? '';
    picks = kept?.picks ?? [];
    return () => {
      // An edit under way is not the draft: what was there before it is. What was typed to be
      // ephemeral is kept by nobody, and would come back as an ordinary message.
      const left = eph ? null : editing ? { text: beforeEdit, picks: picksBeforeEdit } : { text: draft, picks };
      if (left?.text) drafts.set(key, left);
      else drafts.delete(key);
      eph = false;
    };
  });

  $effect(() => {
    void channel.id;
    if (window.matchMedia('(hover: hover)').matches) input?.focus();
  });

  function grow() {
    const el = input;
    if (!el) return;
    el.style.height = 'auto';
    el.style.height = `${Math.min(el.scrollHeight, 200)}px`;
  }

  $effect(() => {
    void draft;
    grow();
  });

  // Files waiting in the composer. They wait in their channel as drafts do, and go on uploading
  // while the person looks elsewhere (staged.ts).
  const chips = $derived(app.staged.of(conn.base, channel.id));
  let fileInput = $state<HTMLInputElement>();

  /** How long the files of the next message are kept, in seconds; 0 for good. */
  let keep = $state(0);
  const KEEPS = [
    [0, 'chat.file.keep.always'],
    [3600, 'chat.eph.ttl.hour'],
    [86_400, 'chat.eph.ttl.day'],
    [604_800, 'chat.file.keep.week'],
  ] as const;
  // Ephemeral: to whoever is here now, kept by nobody. Its files stay here until it is sent.
  let eph = $state(false);
  let ttl = $state(600);
  const TTLS = [
    [60, 'chat.eph.ttl.minute'],
    [600, 'chat.eph.ttl.tenMinutes'],
    [3600, 'chat.eph.ttl.hour'],
    [86400, 'chat.eph.ttl.day'],
  ] as const;
  let ephChips = $state<{ file: File; spoiler: boolean }[]>([]);
  const canEph = $derived(conn.has('eph') && !editing);
  const canAttach = $derived(
    !encrypted && (eph
      ? !!conn.info?.limits?.eph_files && !conn.isGuest && (dm || conn.can(channel.id, 'attach'))
      : !dm && !editing && conn.has('files') && !!conn.info?.limits?.upload && conn.can(channel.id, 'attach')),
  );
  // One that failed does not hold the message back: it says why, and is not sent.
  const waiting = $derived(!eph && chips.some((c) => !c.done && !c.error));

  function toggleEph() {
    eph = !eph;
    app.staged.clear(conn.base, channel.id);
    ephChips = [];
    replyTo = null;
    input?.focus();
  }

  // Its key (lib/keys.ts) works wherever the keys are; when it is on, it can always be put off.
  $effect(() => {
    const key = () => {
      if (canEph || eph) toggleEph();
    };
    app.ephKey = key;
    return () => {
      if (app.ephKey === key) app.ephKey = null;
    };
  });

  // What was to go ephemerally is kept by nobody, like its text: it does not wait for its channel.
  $effect(() => {
    void channel.id;
    return () => {
      ephChips = [];
    };
  });

  function addEphFiles(list: Iterable<File>) {
    const max = conn.info?.limits?.eph_files ?? 0;
    const most = conn.info?.limits?.files_per_msg ?? 10;
    for (const file of list) {
      if (ephChips.length >= most) {
        conn.notice = tn('chat.filesMost', most);
        break;
      }
      if (file.size === 0) {
        conn.notice = t('chat.file.empty', { name: file.name });
        continue;
      }
      if (ephChips.reduce((a, c) => a + c.file.size, file.size) > max) {
        conn.notice = t('chat.eph.tooLarge', { size: formatBytes(max) });
        continue;
      }
      ephChips.push({ file, spoiler: false });
    }
  }

  function addFiles(list: Iterable<File>) {
    if (eph) return addEphFiles(list);
    const max = conn.info?.limits?.upload ?? 0;
    const most = conn.info?.limits?.files_per_msg ?? 10;
    // Where the files go, also once the person has moved on.
    const { base } = conn;
    const at = channel.id;
    for (const file of list) {
      if (chips.length >= most) {
        conn.notice = tn('chat.filesMost', most);
        break;
      }
      if (!app.staged.room(base, at)) {
        conn.notice = t('chat.filesElsewhere', { count: STAGED_CHANNELS });
        break;
      }
      if (file.size === 0) {
        conn.notice = t('chat.file.empty', { name: file.name });
        continue;
      }
      if (file.size > max) {
        conn.notice = t('chat.file.tooLarge', { name: file.name, size: formatBytes(max) });
        continue;
      }
      const chip: StagedFile = $state({ file, spoiler: false, sent: 0, of: file.size, stop: new AbortController() });
      app.staged.add(base, at, chip);
      // The spoiler flag is added when sending, so a toggle during the upload still counts.
      conn
        .upload(at, file, {
          spoiler: false,
          onProgress: (sent, of) => ((chip.sent = sent), (chip.of = of)),
          signal: chip.stop.signal,
        })
        .then((f) => {
          const here = app.staged.of(base, at);
          if (!here.includes(chip)) return;
          // One upload backs one attachment: the same bytes twice would fail the whole message.
          if (here.some((c) => c !== chip && c.done?.h === f.h)) {
            conn.notice = t('chat.file.duplicate');
            app.staged.remove(base, at, chip);
          } else chip.done = f;
        })
        .catch((e) => {
          if (!chip.stop.signal.aborted) chip.error = e instanceof Error ? e.message : t('chat.upload.failed');
        });
    }
  }

  function removeChip(chip: StagedFile) {
    app.staged.remove(conn.base, channel.id, chip);
  }

  /** In an encrypted channel files are not taken yet: said so, and the browser does not open them either. */
  function refuseFiles(e: Event, files: FileList | undefined): boolean {
    if (!encrypted || !files?.length) return false;
    e.preventDefault();
    conn.notice = t('encrypted.noFiles');
    return true;
  }

  function onPaste(e: ClipboardEvent) {
    if (refuseFiles(e, e.clipboardData?.files)) return;
    if (!canAttach || !e.clipboardData?.files.length) return;
    e.preventDefault();
    void attach(e.clipboardData.files);
  }

  /** Files to go with the message, an identity file among them held back: it holds a key. */
  async function attach(list: Iterable<File>) {
    const files = await app.withoutIdentities([...list]);
    if (files.length) addFiles(files);
  }

  function onDrop(e: DragEvent) {
    if (refuseFiles(e, e.dataTransfer?.files)) return;
    if (!canAttach || !e.dataTransfer?.files.length) return;
    e.preventDefault();
    void attach(e.dataTransfer.files);
  }

  function send() {
    const text = draft.trim();
    const done = chips.filter((c) => c.done);
    const attached = eph ? ephChips.length : done.length;
    if ((!text && !(attached && !editing)) || !conn.connected || waiting) return;
    const { content, at, all, here } = resolveMentions(text);
    if (content.length > maxContent) {
      conn.notice = t('chat.message.tooLong');
      return;
    }
    suggest = null;
    if (eph && !editing) {
      // Nobody is pinged: it is only for whoever is here anyway.
      const kept = { draft, ephChips, picks };
      const from = { conn, channel: channel.id };
      conn.sendEphemeral(channel.id, content, ephChips, ttl).catch((e) => {
        // Refused before it went anywhere: what was typed comes back, but only where it was
        // typed and as ephemeral still, never into an ordinary message.
        const still = conn === from.conn && channel.id === from.channel && eph;
        if (still && !draft && !ephChips.length) ({ draft, ephChips, picks } = kept);
        conn.notice = e instanceof Error ? e.message : t('chat.message.notSent');
      });
      ephChips = [];
      picks = [];
      draft = '';
      stick = true;
      return;
    }
    if (editing) {
      try {
        conn.editMessage(editing, content);
      } catch (e) {
        conn.notice = e instanceof Error ? e.message : t('chat.message.notSent');
        return;
      }
      cancelEdit();
      return;
    }
    // Writing something means being back in the present.
    if (log?.moreAfter) conn.present(channel.id);
    if (replyTo && replyPing && replyTo.author !== conn.me?.id) at.push(replyTo.author);
    const files = done.map((c) => ({ ...c.done!, ...(c.spoiler ? { sp: true as const } : {}) }));
    try {
      conn.sendMessage(channel.id, content, { re: replyTo?.id, at, all, here, files, ttl: conn.has('files_ttl') ? keep : 0 });
    } catch (e) {
      conn.notice = e instanceof Error ? e.message : t('chat.message.notSent');
      return;
    }
    app.staged.clear(conn.base, channel.id);
    // Asked for with each message: forgotten, it would take the next one's files away as well.
    keep = 0;
    replyTo = null;
    picks = [];
    draft = '';
    stick = true;
  }

  // The formats there are, as a line above the composer: each button shows what to type for it,
  // and types it around the selection when pressed.
  function mark(kind: Format) {
    const el = input;
    if (!el) return;
    const edit = format(el.value, el.selectionStart, el.selectionEnd, kind);
    el.focus();
    el.setSelectionRange(edit.from, edit.to);
    // As typing would: the change is one step of the field's own undo. Where the browser
    // will not, the text is set, and undo does not reach behind it.
    if (!document.execCommand(edit.insert ? 'insertText' : 'delete', false, edit.insert)) el.setRangeText(edit.insert);
    draft = el.value;
    el.setSelectionRange(edit.start, edit.end);
    suggest = null;
  }

  // With the line of formats open, a draft that has marks is shown above it as it will be read.
  const drafted = $derived.by(() => {
    if (app.settings.data.formatsFolded) return null;
    const { content } = resolveMentions(draft.trim());
    return formatted(content) ? content : null;
  });

  // A draft that starts with `/`: the commands the bots here offer that go on from it stand where
  // the formats do. A press writes one down; sending it stays a step of its own.
  const listed = $derived.by(() => {
    if (!draft.startsWith('/') || eph || editing) return [];
    return commandsFor(draft, items.filter((m) => conn.offers(m) && !conn.blocked.includes(m.author)).map((m) => commandsIn(m.meta)));
  });

  function write(command: string) {
    const el = input;
    if (!el) return;
    el.focus();
    el.setSelectionRange(0, el.value.length);
    // As typing would, so that it can be undone; see `mark`.
    if (!document.execCommand('insertText', false, command)) el.value = command;
    draft = el.value;
    suggest = null;
  }

  /** A press on a bot's button: exactly what is on it, said by us in the channel. The draft stays. */
  function say(command: string) {
    if (log?.moreAfter) conn.present(channel.id);
    try {
      conn.sendMessage(channel.id, command);
      stick = true;
    } catch (e) {
      conn.notice = e instanceof Error ? e.message : t('chat.message.notSent');
    }
  }

  function toggleFormats() {
    app.settings.data.formatsFolded = !app.settings.data.formatsFolded;
    app.settings.save();
  }

  function retry(m: UiMessage) {
    try {
      conn.retryMessage(channel.id, m.id);
    } catch (e) {
      conn.notice = e instanceof Error ? e.message : t('chat.message.notSent');
    }
  }

  function onKey(e: KeyboardEvent) {
    if (suggest && candidates.length > 0) {
      if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
        e.preventDefault();
        const step = e.key === 'ArrowDown' ? 1 : -1;
        suggestAt = (suggestAt + step + candidates.length) % candidates.length;
        return;
      }
      if ((e.key === 'Enter' || e.key === 'Tab') && !e.isComposing) {
        e.preventDefault();
        choose(candidates[suggestAt]);
        return;
      }
      if (e.key === 'Escape') {
        e.preventDefault();
        suggest = null;
        return;
      }
    }
    if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      send();
    } else if (e.key === 'Escape' && (editing || replyTo)) {
      e.preventDefault();
      cancelEdit();
      replyTo = null;
    } else if (e.key === 'ArrowUp' && !draft && !editing && conn.has('edit')) {
      // Up in an empty composer: correct what was just said.
      const mine = [...items].reverse().find((x) => x.author === conn.me?.id && !x.pending && !x.failed);
      if (mine) {
        e.preventDefault();
        startEdit(mine);
      }
    }
  }

  function confirmDelete(m: UiMessage) {
    const own = m.author === conn.me?.id;
    app.dialog = {
      kind: 'confirm',
      title: t('chat.delete.title'),
      body: own ? t('chat.delete.own') : t('chat.delete.other', { name: conn.memberName(m.author) }),
      action: t('common.delete'),
      danger: true,
      run: () => conn.deleteMessage(m),
    };
  }

  // A message's menu: a right click, the menu key or Shift+F10 on it, with what its toolbar does
  // and its text to copy. Over a selection, a link, a picture or a film the browser's own menu is
  // better (its Copy, Open link, Save image), and Shift with a right click always gives it.
  let msgMenu = $state<{ channel: string; id: string; row: HTMLElement; at: Point | null; anchor: HTMLElement } | null>(null);
  const menuFor = $derived(msgMenu?.channel === channel.id ? items.find((x) => x.id === msgMenu?.id) : undefined);
  /** A press that may open the menu, and whether its row had a selection then: on a Mac the press selects a word. */
  let press: { at: number; touch: boolean; selected: boolean } | null = null;

  const selectionIn = (row: Element) => {
    const sel = window.getSelection();
    return !!sel && !sel.isCollapsed && sel.rangeCount > 0 && sel.getRangeAt(0).intersectsNode(row);
  };

  function onPress(e: PointerEvent) {
    const touch = e.pointerType === 'touch';
    const row = (e.target as Element).closest('article.msg');
    press = row && (e.button === 2 || e.ctrlKey || touch) ? { at: e.timeStamp, touch, selected: selectionIn(row) } : null;
  }

  function onMenu(e: MouseEvent) {
    const target = e.target as Element;
    const row = target.closest<HTMLElement>('article.msg');
    if (!row || !ours(e)) return;
    if (target.closest('a, img, video, audio, input, textarea')) return;
    const pressed = press && e.timeStamp - press.at < 2000 ? press : null;
    press = null;
    // A long press of a finger selects text; the toolbar is always there for a finger.
    if (pressed?.touch) return;
    if (pressed ? pressed.selected : selectionIn(row)) return;
    const m = items.find((x) => x.id === row.dataset.id);
    if (!m || m.pending || m.failed || !(mayReply || mayReact || textIn(m) || canEdit(m) || conn.canDelete(m))) return;
    e.preventDefault();
    if (selectionIn(row)) window.getSelection()?.removeAllRanges();
    msgMenu = { channel: channel.id, id: m.id, row, at: pointOf(e), anchor: target instanceof HTMLElement ? target : row };
  }

  /** Selects every message that is loaded; copied, each has its name and time (`onCopy`). */
  function selectAll() {
    if (scroller) window.getSelection()?.selectAllChildren(scroller);
  }

  // What the menu holds, as the toolbar has it.
  const mayReply = $derived(canWrite && conn.has('reply'));
  const mayReact = $derived(canReact && conn.has('react'));
  // What was not opened cannot be corrected here.
  const canEdit = (m: UiMessage) => canWrite && conn.has('edit') && m.author === conn.me?.id && m.seal !== 'shut';
  /** The text of a message as copying the whole of it gives it, without name and time; none while it is folded away. */
  const textIn = (m: UiMessage) =>
    m.content && !(conn.blocked.includes(m.author) && !unfolded[m.id]) ? blocksText(parseMarkup(m.content), nameOf).trim() : '';

  // A timeout ends by itself; look again when it does.
  let now = $state(Date.now());
  const timedOutUntil = $derived((conn.timedOutUntil ?? 0) > now ? conn.timedOutUntil : null);
  $effect(() => {
    if (!timedOutUntil) return;
    const timer = setTimeout(() => (now = Date.now()), Math.min(timedOutUntil - Date.now() + 500, 2 ** 31 - 1));
    return () => clearTimeout(timer);
  });

  // Server notices fade on their own.
  $effect(() => {
    if (!conn.notice) return;
    const timer = setTimeout(() => (conn.notice = null), 5000);
    return () => clearTimeout(timer);
  });

  // The line a notice stood on goes back to the messages when it fades, and all of them move
  // down by it. Not under a pointer that rests on them: what it was about to press would be
  // gone from under it, and the toolbar of a message is only there while the pointer is on that
  // message. The line then stays, empty, until the pointer leaves the messages.
  $effect.pre(() => {
    if (conn.notice) {
      noticeRoom = 0;
      return;
    }
    // Before the page is drawn anew: the line is still there to be measured.
    const line = untrack(() => noticeLine);
    if (line?.isConnected && pointerOnMessages) noticeRoom = line.getBoundingClientRect().height;
  });
</script>

<!-- Made by this client from what happened in the channel itself: no message of anybody, and none of the server's. -->
{#snippet happenedHere(list: Line[])}
  {#each list as l (l)}
    <p class="happened" data-testid="happened" data-what={l.k}>{lineText(conn, l)}</p>
  {/each}
{/snippet}

<header>
  <button class="icon-btn nav-toggle" aria-label={t('chat.nav.open')} onclick={() => (app.drawer = 'nav')}>
    <Icon name="menu" />
  </button>
  <h1 class="truncate" data-testid="channel-title">
    {#if channel.kind === 'voice'}
      <span class="glyph voice-glyph"><Icon name="speaker" size={16} /></span>{conn.channelLabel(channel)}
    {:else}
      <span class="glyph" class:lock={encrypted}>{#if encrypted}<Icon name="lock" size={16} />{:else}{dm ? '@' : '#'}{/if}</span>{conn.channelLabel(channel)}
    {/if}
    {#if channel.topic}<span class="topic selectable" data-testid="topic">{channel.topic}</span>{/if}
  </h1>
  {#if dm && channel.peer}
    <!-- Their card has the key to compare. -->
    <button
      class="seal"
      class:on={sealed}
      data-testid="dm-seal"
      data-sealed={sealed}
      title={sealed ? t('chat.sealed.onWhy', { name: other }) : clearWhy}
      use:person={{ conn, id: channel.peer, hover: false }}
    >
      <Icon name={sealed ? 'lock' : 'lock-open'} size={16} />
      <span>{t(sealed ? 'chat.sealed.on' : 'chat.sealed.off')}</span>
    </button>
  {/if}
  {#if encrypted}
    <button
      class="seal on"
      data-testid="channel-seal"
      aria-haspopup="dialog"
      aria-label="{t('chat.sealed.on')}. {t('encrypted.readers')}"
      title={t('encrypted.readers')}
      onclick={() => (app.dialog = { kind: 'readers', conn, channel: channel.id })}
    >
      <Icon name="lock" size={16} />
      <span>{t('chat.sealed.on')}</span>
    </button>
  {/if}
  <Inbox />
  <!-- A guest plays at no table; a game that is on somewhere can still be left from here. -->
  {#if channel.kind !== 'voice' && (!encrypted || app.game || app.waitingAtTable) && (!conn.isGuest || app.game || app.waitingAtTable)}<GameMenu {conn} {channel} />{/if}
  {#if !dm}
    <button
      class="icon-btn members-toggle"
      aria-label={t('chat.members.toggle')}
      title={t('chat.members')}
      data-testid="toggle-members"
      onclick={() => app.toggleMembers()}
    >
      <Icon name="users" />
    </button>
  {/if}
</header>

{#if channel.kind === 'voice'}<VoiceStage {conn} {channel} />{/if}
<ScreenStage />
<!-- A game stands where a watched screen does: above the messages, the channel goes on below. -->
{#if app.game}
  {#key app.game}
    <GamePanel game={app.game} />
  {/key}
{/if}

<div
  class="messages scroll"
  bind:this={scroller}
  onscroll={onScroll}
  oncopy={onCopy}
  onpointerdown={onPress}
  oncontextmenu={onMenu}
  onpointerenter={() => (pointerOnMessages = true)}
  onpointerleave={() => {
    pointerOnMessages = false;
    noticeRoom = 0;
  }}
  role="log"
  aria-label={t('chat.log', { label })}
>
  <div class="inner">
    {#if encrypted && log?.loaded && !conn.older(channel.id)}
      <p class="edge" data-testid="encrypted-begin">
        <span>{t('encrypted.begin')}</span>
        {#if inBrowser}<span data-testid="encrypted-browser">{t('encrypted.beginBrowser')}</span>{/if}
        <span>{t('encrypted.trialWhy')}</span>
        {#if keeper && readers?.devices.every((d) => d.user === conn.me?.id)}
          <button class="btn" data-testid="encrypted-let-in" onclick={() => (app.dialog = { kind: 'readers', conn, channel: channel.id })}>{t('encrypted.letPeopleIn')}</button>
        {/if}
      </p>
    {:else if log?.loaded && !log.more}
      {#if dm}
        <p class="edge" data-testid="dm-notice">
          {#if sealed}
            <span>{t('chat.dm.sealed')}</span>
            {#if inBrowser}<span data-testid="dm-browser">{t('chat.dm.sealedBrowser')}</span>{/if}
          {:else}
            <span>{t('chat.dm.notice')} {clearWhy}</span>
          {/if}
        </p>
      {:else if conn.isGuest}
        <p class="edge" data-testid="guest-start">{t('chat.guest.start')}</p>
      {:else}
        <p class="edge">{t(channel.kind === 'voice' ? 'chat.startVoice' : 'chat.start', { name: channel.name })}</p>
      {/if}
    {:else if log?.loading}
      <p class="edge"><span class="breath" aria-label={t('chat.loading')}></span></p>
    {/if}

    {#each rows as { m, head, day, before, lines, closed } (m.id)}
      {@render happenedHere(lines)}
      {#each before as e (e.id)}
        <Ephemeral {conn} {e} now={clock} {nameOf} {sealed} />
      {/each}
      {#if day}
        <p class="day">{day}</p>
      {/if}
      {#if closed}
        <p class="happened" data-testid="closed-before">{tn('encrypted.before', closed)}</p>
      {:else}
      <article
        class="msg"
        class:head
        class:pending={m.pending}
        class:failed={!!m.failed}
        data-testid="message"
        data-id={m.id}
        class:marked={marked === m.id || editing?.id === m.id}
        class:ping={m.ping}
        class:reacted={!!m.reactions?.length && m.verified !== false && !m.failed}
        data-author={m.author}
        data-verified={m.verified === null ? 'pending' : String(m.verified)}
        data-reactions={m.reactions?.length ? (m.reactionsChecked ? 'checked' : 'unchecked') : undefined}
      >
        <div class="gutter">
          {#if head}
            <!-- The picture is a second way to the author's card, for the pointer; the name is the button. -->
            <span class="face" data-testid="author-face" use:person={{ conn, id: m.author, hover: false, quiet: true }}>
              <Avatar id={m.author} name={conn.memberName(m.author)} size={36} src={conn.avatarOf(m.author)} bot={conn.isBot(m.author)} />
            </span>
          {/if}
        </div>
        <div class="body">
          {#if head}
            <div class="meta">
              <span class="author truncate" data-testid="author" use:person={{ conn, id: m.author, hover: false }}>{conn.memberName(m.author)}</span>
              {#if conn.nameTag(m.author)}
                <span class="mono hint" data-testid="author-key" title={t('people.sameName')}>{conn.nameTag(m.author)}</span>
              {/if}
              {#if conn.isBot(m.author)}
                <span class="hint" data-testid="author-bot">{t('people.bot')}</span>
              {/if}
              <time datetime={new Date(m.at).toISOString()} title={formatFull(m.at)}>{formatTime(m.at)}</time>
            </div>
          {/if}
          {#if m.re}
            <button class="quote truncate" data-testid="reply-quote" onclick={() => conn.jump(channel.id, m.re!)}>
              <Icon name="reply" size={14} />
              {preview(m.re)}
            </button>
          {/if}
          {#if conn.blocked.includes(m.author) && !unfolded[m.id]}
            <button class="quote" data-testid="blocked-message" onclick={() => (unfolded[m.id] = true)}>
              {t('chat.blocked')}
            </button>
          {/if}
          <div
            class="text selectable"
            class:clamped={isLong(m.content) && !expanded[m.id]}
            title={head ? undefined : formatFull(m.at)}
            hidden={conn.blocked.includes(m.author) && !unfolded[m.id]}
          >
            {#if m.seal === 'shut'}
              <span class="shut" data-testid="sealed-shut" data-why={m.why} title={m.why ? undefined : t('chat.sealed.shutWhy')}><Icon name="lock" size={14} /> {shutText(m.why)}</span>
            {:else}
              <Rich content={m.content} {nameOf} me={conn.me?.id} {conn} />
            {/if}
            {#if sealed && !m.seal}
              <span class="edited hint" data-testid="in-the-clear" title={t('chat.sealed.clearWhy')}>{t('chat.sealed.clear')}</span>
            {/if}
            {#if m.edit}
              <span class="edited hint" title={t('chat.editedAt', { time: formatFull(m.edit.ts) })}>{t('chat.edited')}</span>
            {/if}
          </div>
          {#if isLong(m.content) && !(conn.blocked.includes(m.author) && !unfolded[m.id])}
            <button class="more" data-testid="show-more" onclick={() => (expanded[m.id] = !expanded[m.id])}>
              {expanded[m.id] ? t('chat.showLess') : t('chat.showMore')}
            </button>
          {/if}
          <Attachments {conn} message={m} />
          <GameInvite {conn} {m} />
          {#if m.meta && conn.offers(m) && !(conn.blocked.includes(m.author) && !unfolded[m.id])}
            <Commands {conn} {m} disabled={!canWrite} {say} />
          {/if}
          {#if m.reactions?.length}
            <div class="reactions">
              {#each m.reactions as r (r.e)}
                <button
                  class="chip rides"
                  class:unchecked={!m.reactionsChecked}
                  title={reactedBy(r)}
                  aria-pressed={r.me}
                  aria-label={tn('chat.reactionCount', r.n, { emoji: r.e })}
                  data-testid="reaction"
                  disabled={!canReact}
                  onclick={() => conn.react(m, r.e, !r.me)}
                >
                  <span>{r.e}</span>
                  <span class="n">{r.n}</span>
                </button>
              {/each}
              {#if canReact && conn.has('react')}
                <button class="chip rides add" aria-label={t('chat.reactionAdd')} data-testid="reaction-add" onclick={(e) => togglePicker(m, e.currentTarget)}>
                  <Icon name="smile" size={14} />
                </button>
              {/if}
            </div>
          {/if}
          {#if m.verified === false}
            <p class="flag" title={t('chat.signature.badTitle')}>
              <Icon name="warning" size={14} /> {t('chat.signature.bad')}
            </p>
          {/if}
          {#if !m.pending && !m.failed}
            <div class="tools toolbar rides" class:open={pickerFor?.id === m.id}>
              {#if canReact && conn.has('react')}
                <button class="icon-btn" aria-label={t('chat.reactionAdd')} data-testid="message-react" onclick={(e) => togglePicker(m, e.currentTarget)}>
                  <Icon name="smile" size={16} />
                </button>
              {/if}
              {#if canWrite && conn.has('reply')}
                <button class="icon-btn" aria-label={t('chat.reply')} data-testid="message-reply" onclick={() => startReply(m)}>
                  <Icon name="reply" size={16} />
                </button>
              {/if}
              {#if canEdit(m)}
                <button class="icon-btn" aria-label={t('chat.editMessage')} data-testid="message-edit" onclick={() => startEdit(m)}>
                  <Icon name="pencil" size={16} />
                </button>
              {/if}
              {#if conn.canDelete(m)}
                <button
                  class="icon-btn"
                  aria-label={t('chat.deleteMessage')}
                  data-testid="message-delete"
                  onclick={() => confirmDelete(m)}
                >
                  <Icon name="trash" size={16} />
                </button>
              {/if}
            </div>
          {/if}
          {#if m.waits}<p class="hint" role="status" data-testid="waits-for-key">{t('encrypted.sendWait')}</p>{/if}
          {#if m.failed}
            <p class="flag">
              <span>{m.failed}</span>
              <button class="link" onclick={() => retry(m)}>{t('chat.sendAgain')}</button>
              <button class="link" onclick={() => conn.discardMessage(channel.id, m.id)}>{t('chat.discard')}</button>
            </p>
          {/if}
        </div>
      </article>
      {/if}
    {/each}
    {@render happenedHere(shown.lines)}
    {#each shown.tail as e (e.id)}
      <Ephemeral {conn} {e} now={clock} {nameOf} {sealed} />
    {/each}
  </div>
</div>

{#if pickerFor}
  {@const target = pickerFor}
  <EmojiPicker
    opener={pickerOpener}
    onclose={() => (pickerFor = null)}
    onpick={(emoji) => {
      // Picking one that is already ours does nothing rather than removing it.
      if (!target.reactions?.some((r) => r.e === emoji && r.me)) conn.react(target, emoji, true);
      pickerFor = null;
    }}
  />
{/if}

{#if msgMenu && menuFor && !menuFor.pending && !menuFor.failed}
  {@const m = menuFor}
  {@const row = msgMenu.row}
  {@const text = textIn(m)}
  <ContextMenu
    at={msgMenu.at}
    anchor={msgMenu.anchor}
    label={t('chat.menu', { name: conn.memberName(m.author) })}
    testid="message-menu"
    onclose={() => (msgMenu = null)}
  >
    {#snippet children(pick)}
      {#if text}
        <button class="menu-item" role="menuitem" data-testid="mm-copy-text" onclick={() => pick(() => void copyText(text))}>{t('chat.copyText')}</button>
        <button class="menu-item" role="menuitem" data-testid="mm-select-all" onclick={() => pick(selectAll)}>{t('chat.selectAll')}</button>
        <hr />
      {/if}
      {#if mayReply}
        <button class="menu-item" role="menuitem" data-testid="mm-reply" onclick={() => pick(() => startReply(m))}>{t('chat.reply')}</button>
      {/if}
      {#if mayReact}
        <!-- The picker belongs to the toolbar's button, which shows while it is open. -->
        <button
          class="menu-item"
          role="menuitem"
          data-testid="mm-react"
          onclick={() => pick(() => togglePicker(m, row.querySelector<HTMLElement>('[data-testid="message-react"]') ?? row))}
        >
          {t('chat.reactionAdd')}
        </button>
      {/if}
      {#if canEdit(m)}
        <button class="menu-item" role="menuitem" data-testid="mm-edit" onclick={() => pick(() => startEdit(m))}>{t('chat.editMessage')}</button>
      {/if}
      {#if conn.canDelete(m)}
        <button class="menu-item danger" role="menuitem" data-testid="mm-delete" onclick={() => pick(() => confirmDelete(m))}>
          {t('chat.deleteMessage')}
        </button>
      {/if}
    {/snippet}
  </ContextMenu>
{/if}

<footer>
  {#if log?.moreAfter || away}
    <button class="present" data-testid="jump-present" onclick={toPresent}>
      <T k="chat.jumpPresent">{#snippet link(words: string)}<span class="link">{words}</span>{/snippet}</T>
    </button>
  {/if}
  {#if eph}
    <p class="mode eph-mode" data-testid="eph-mode">
      <Icon name="timer" size={14} />
      <span>{t(encrypted ? 'encrypted.eph' : sealed ? 'chat.eph.modeSealed' : dm ? 'chat.eph.modeDm' : 'chat.eph.mode')}</span>
      <label class="notify">
        {t('chat.eph.ttl')}
        <select class="select" bind:value={ttl} data-testid="eph-ttl">
          {#each TTLS as [seconds, key] (seconds)}
            <option value={seconds}>{t(key)}</option>
          {/each}
        </select>
      </label>
      <button class="link" onclick={toggleEph}>{t('common.cancel')}</button>
    </p>
  {:else if editing}
    <p class="mode">
      <span class="truncate">{t('chat.editing')}</span>
      <button class="link" onclick={cancelEdit}>{t('common.cancel')}</button>
    </p>
  {:else if replyTo}
    <p class="mode" data-testid="replying">
      <span class="truncate">{t('chat.replying', { name: conn.memberName(replyTo.author) })}</span>
      {#if conn.has('mention') && replyTo.author !== conn.me?.id}
        <label class="notify"><input type="checkbox" bind:checked={replyPing} /> {t('chat.notify')}</label>
      {/if}
      <button class="link" onclick={() => (replyTo = null)}>{t('common.cancel')}</button>
    </p>
  {/if}
  {#if conn.notice}
    <p class="notice" role="status" bind:this={noticeLine}>{conn.notice}</p>
  {:else if noticeRoom}
    <div style:height="{noticeRoom}px" data-testid="notice-room"></div>
  {/if}
  {#if timedOutUntil}
    <p class="notice" role="status" data-testid="timed-out">
      {t('chat.timedOut', { until: formatFull(timedOutUntil) })}
    </p>
  {/if}
  {#if suggest && candidates.length > 0}
    <ul class="suggest float" role="listbox" aria-label={t('chat.mention.label')} data-testid="mention-list">
      {#each candidates as c, i (c.id ?? c.label)}
        <li>
          <button
            role="option"
            aria-selected={i === suggestAt}
            class="menu-item"
            onpointerdown={(e) => e.preventDefault()}
            onclick={() => choose(c)}
          >
            <span class="truncate">@{c.label}</span>
            {#if c.id}
              <span class="hint mono">{c.id.slice(0, 6)}</span>
            {:else}
              <span class="hint">{c.group === 'all' ? t('chat.mention.all') : t('chat.mention.here')}</span>
            {/if}
          </button>
        </li>
      {/each}
    </ul>
  {/if}
  {#if stands?.text}
    <div class="stands" role="status" data-testid="encrypted-state" data-is={stands.is}>
      <p>{stands.text}</p>
      {#if stands.is === 'unproven'}
        <!-- To look is the strong one: the press made without thinking is then not the yes. -->
        <button class="btn primary" data-testid="strangers-look" onclick={() => (app.dialog = { kind: 'readers', conn, channel: channel.id })}>{t('encrypted.readers')}</button>
        <button class="btn" data-testid="strangers-fine" onclick={() => conn.acceptStrangers(channel.id, stands.strangers ?? [])}>{t('encrypted.strangersFine')}</button>
      {:else if stands.is === 'broken' && keeper && conn.enc.status(channel.id)?.is === 'broken'}
        <button class="btn" data-testid="repair-open" onclick={() => (app.dialog = { kind: 'readers', conn, channel: channel.id })}>{t('encrypted.repair')}</button>
      {:else if stands.is === 'off' && conn.deviceOut}
        <button class="btn" onclick={() => (app.dialog = { kind: 'settings', tab: 'profile' })}>{t('encrypted.own')}</button>
      {/if}
    </div>
  {/if}
  {#if !timedOutUntil && !conn.can(channel.id, 'send') && (!stands || stands.writes)}
    <p class="notice quiet" role="status" data-testid="read-only">{t('chat.readOnly')}</p>
  {/if}
  {#if conn.isGuest && !dm}
    <p class="notice quiet" data-testid="guest-note">{t('chat.guest.note')}</p>
  {/if}
  {#if eph && ephChips.length}
    <ul class="pending">
      {#each ephChips as c (c.file)}
        <li data-testid="chip" data-state="done">
          <span class="name truncate">{c.file.name}</span>
          <span class="hint">{formatBytes(c.file.size)}</span>
          <label class="hint"><input type="checkbox" bind:checked={c.spoiler} /> {t('chat.spoiler')}</label>
          <button
            class="icon-btn"
            aria-label={t('chat.file.remove', { name: c.file.name })}
            data-testid="chip-remove"
            onclick={() => (ephChips = ephChips.filter((x) => x !== c))}
          >
            <Icon name="x" size={14} />
          </button>
        </li>
      {/each}
    </ul>
  {/if}
  {#if chips.length && conn.has('files_ttl')}
    <p class="mode" data-testid="keep-line">
      <label class="notify">
        {t('chat.file.keep')}
        <select class="select" bind:value={keep} data-testid="files-keep">
          {#each KEEPS as [seconds, key] (seconds)}
            <option value={seconds}>{t(key)}</option>
          {/each}
        </select>
      </label>
    </p>
  {/if}
  {#if chips.length}
    <ul class="pending">
      {#each chips as c (c.stop)}
        <li data-testid="chip" data-state={c.error ? 'failed' : c.done ? 'done' : 'uploading'}>
          <span class="name truncate">{c.file.name}</span>
          {#if c.error}
            <span class="error-text">{c.error}</span>
          {:else if !c.done}
            <progress value={c.sent} max={c.of}></progress>
          {:else}
            <span class="hint">{formatBytes(c.file.size)}</span>
          {/if}
          <label class="hint"><input type="checkbox" data-testid="chip-spoiler" bind:checked={c.spoiler} /> {t('chat.spoiler')}</label>
          <button class="icon-btn" aria-label={t('chat.file.remove', { name: c.file.name })} data-testid="chip-remove" onclick={() => removeChip(c)}>
            <Icon name="x" size={14} />
          </button>
        </li>
      {/each}
    </ul>
  {/if}
  <div
    class="composer"
    class:eph
    hidden={!!timedOutUntil || !conn.can(channel.id, 'send') || (!!stands && !stands.writes)}
    role="presentation"
    ondragover={(e) => (canAttach || encrypted) && e.preventDefault()}
    ondrop={onDrop}
  >
    {#if listed.length}
      <div class="above">
        <div class="formats" role="toolbar" aria-label={t('chat.commands')} data-testid="command-line">
          {#each listed as c (c)}
            <!-- The pointer does not take the focus: the writing goes on. -->
            <button class="typed" data-testid="command-write" onpointerdown={(e) => e.preventDefault()} onclick={() => write(c)}><span class="mark">/</span>{c.slice(1)}</button>
          {/each}
        </div>
      </div>
    {:else if !app.settings.data.formatsFolded}
      <div class="above" id="formats">
        {#if drafted !== null}
          <div class="draft text scroll" role="status" aria-label={t('chat.formatPreview')} data-testid="format-preview">
            <Rich content={drafted} {nameOf} me={conn.me?.id} />
          </div>
        {/if}
        <div class="formats" role="toolbar" aria-label={t('chat.format')} data-testid="formats">
          {#each FORMATS as f (f.id)}
            <!-- The pointer does not take the focus: the selection in the composer stays. -->
            <button class="typed" data-testid="format-{f.id}" aria-label={t(`chat.format.${f.id}`)} onpointerdown={(e) => e.preventDefault()} onclick={() => mark(f.id)}>
              <span class="mark">{f.open}</span><span class="word" data-format={f.id}>{t(`chat.format.${f.id}`)}</span><span class="mark">{f.close}</span>
            </button>
          {/each}
        </div>
      </div>
    {/if}
    <div class="row">
      {#if canAttach}
        <button class="icon-btn" aria-label={t('chat.attach')} data-testid="attach" onclick={() => fileInput?.click()}>
          <Icon name="clip" />
        </button>
        <input
          bind:this={fileInput}
          type="file"
          multiple
          hidden
          data-testid="attach-file"
          onchange={(e) => {
            void attach([...(e.currentTarget.files ?? [])]);
            e.currentTarget.value = '';
          }}
        />
      {/if}
      {#if canEph}
        <button
          class="icon-btn"
          class:active={eph}
          aria-pressed={eph}
          aria-label={t('chat.eph.toggle')}
          title={t('chat.eph.toggle')}
          data-testid="eph-toggle"
          onclick={toggleEph}
        >
          <Icon name="timer" />
        </button>
      {/if}
      <button
        class="icon-btn"
        aria-expanded={!app.settings.data.formatsFolded}
        aria-controls="formats"
        aria-label={t('chat.format')}
        title={t('chat.format')}
        data-testid="formats-toggle"
        onclick={toggleFormats}
      >
        <Icon name="format" />
      </button>
      <textarea
        onpaste={onPaste}
        oninput={findSuggest}
        onclick={findSuggest}
        onkeyup={(e) => {
          if (e.key === 'ArrowLeft' || e.key === 'ArrowRight' || e.key === 'Home' || e.key === 'End') findSuggest();
        }}
        onblur={() => (suggest = null)}
        bind:this={input}
        bind:value={draft}
        data-testid="composer"
        rows="1"
        maxlength={maxContent}
        placeholder={t(eph ? 'chat.eph.placeholder' : 'chat.composer.placeholder', { label })}
        aria-label={t(eph ? 'chat.eph.placeholder' : 'chat.composer.placeholder', { label })}
        onkeydown={onKey}
      ></textarea>
      {#if draft.length > maxContent - 400}
        <span class="remaining hint">{maxContent - draft.length}</span>
      {/if}
      {#if draft.trim() || chips.some((c) => !c.error) || (eph && ephChips.length)}
        <button
          class="icon-btn send"
          aria-label={t('chat.send')}
          data-testid="send"
          disabled={waiting}
          title={waiting ? t('chat.waitingFiles') : undefined}
          onclick={send}
        >
          <Icon name="send" />
        </button>
      {/if}
    </div>
  </div>
</footer>

<style>
  header {
    height: 56px;
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--s2);
    padding: 0 var(--s4) 0 var(--s5);
  }

  h1 {
    flex: 1;
    font-size: var(--fs-m);
  }

  .glyph {
    color: var(--text-3);
    margin-right: var(--s1);
  }

  .voice-glyph {
    display: inline-grid;
    vertical-align: -2px;
  }

  .topic {
    margin-left: var(--s3);
    font-size: var(--fs-s);
    font-weight: var(--w);
    color: var(--text-3);
  }

  /* What holds for a conversation, said where it is named; a click opens the card of the other one. */
  .seal {
    display: flex;
    align-items: center;
    gap: var(--s1);
    flex: none;
    padding: var(--s1) var(--s2);
    border-radius: var(--radius-xs);
    font-size: var(--fs-s);
    color: var(--text-2);
  }

  .seal.on {
    color: var(--accent);
  }

  .seal:hover,
  .seal:global([aria-expanded='true']) {
    background: var(--fill-hover);
  }

  .shut {
    display: inline-flex;
    align-items: baseline;
    gap: var(--s1);
    color: var(--text-3);
  }

  .notice.quiet {
    color: var(--text-3);
  }

  .glyph.lock {
    display: inline-grid;
    vertical-align: -2px;
    color: var(--accent);
  }

  /* What happened in an encrypted channel: between the messages, and quieter than they are. */
  .happened {
    padding: var(--s2) var(--s5);
    font-size: var(--fs-s);
    color: var(--text-3);
    text-align: center;
  }

  /* How an encrypted channel stands, where it cannot be written in. */
  .stands {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s2);
    margin-bottom: var(--s2);
    padding: var(--s3) var(--s4);
    border-radius: var(--radius-s);
    background: var(--surface-side);
    color: var(--text-2);
  }

  .stands p {
    flex: 1 1 240px;
  }

  .nav-toggle {
    display: none;
    margin-left: calc(var(--s2) * -1);
  }

  /* The toolbar rides the top edge of its message, at the end of the line. */

  .composer[hidden] {
    display: none;
  }

  .tools {
    position: absolute;
    top: 0;
    right: var(--s5);
    z-index: 1;
    transform: translateY(-50%);
    opacity: 0;
    pointer-events: none;
  }

  .tools :global(.icon-btn) {
    display: flex;
    align-items: center;
    justify-content: center;
  }

  .msg:hover .tools,
  .tools:focus-within,
  .tools.open {
    opacity: 1;
    pointer-events: auto;
  }

  @media (hover: none) {
    .tools {
      position: static;
      opacity: 0.7;
      pointer-events: auto;
      transform: none;
      background: none;
      box-shadow: none;
    }

    /* The reactions hang half below their row; the toolbar comes after them. */
    .msg.reacted .tools {
      margin-top: calc(var(--h-chip) / 2 + var(--s1));
    }
  }

  /* The reactions of the row above hang where the toolbar would ride, when the
     row follows without a gap: it stays inside its own row there. */
  @media (hover: hover) {
    :global(.msg.reacted) + .msg:not(.head) .tools {
      transform: none;
    }
  }

  .msg.ping {
    background: var(--accent-soft);
    box-shadow: inset 3px 0 0 var(--accent);
  }

  footer {
    position: relative;
  }

  .suggest {
    position: absolute;
    left: var(--s5);
    right: var(--s5);
    bottom: 100%;
    z-index: var(--z-raised);
    margin: 0;
    padding: var(--s1);
    list-style: none;
  }

  .suggest button {
    display: flex;
    gap: var(--s2);
    width: 100%;
  }

  .suggest button[aria-selected='true'] {
    background: var(--fill-hover);
  }

  .suggest .hint {
    margin-left: auto;
    flex: none;
  }

  .notify {
    white-space: nowrap;
    display: flex;
    align-items: center;
    gap: var(--s1);
    flex: none;
  }

  .msg.marked {
    background: var(--accent-soft);
  }

  .quote {
    display: flex;
    align-items: center;
    gap: var(--s1);
    max-width: 100%;
    font-size: var(--fs-s);
    color: var(--text-3);
    text-align: left;
  }

  .quote:hover {
    color: var(--text-2);
  }

  .edited {
    font-size: var(--fs-s);
    /* A label, not part of what was written: it is not copied with the text. */
    -webkit-user-select: none;
    user-select: none;
  }

  .reactions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--s1);
    padding: 2px 0;
  }

  /* Reactions ride the bottom edge of their message, where the writing starts:
     the row ends at the middle of the chips and keeps the other half free below. */
  .msg.reacted {
    margin-bottom: calc(var(--h-chip) / 2);
    padding-bottom: 0;
  }

  .msg.reacted .reactions {
    position: relative;
    margin-top: var(--s1);
    margin-bottom: calc(var(--h-chip) / -2);
    padding: 0;
  }

  /* A count that is still the server's word: fainter, with a broken edge, until it is checked. */
  .chip.unchecked {
    outline-style: dashed;
    outline-color: var(--text-3);
  }

  .chip.unchecked .n {
    color: var(--text-3);
  }

  .chip.add {
    color: var(--text-3);
  }

  .chip.add:hover {
    color: var(--text);
  }

  .mode {
    display: flex;
    align-items: center;
    gap: var(--s2);
    width: 100%;
    padding: 0 var(--s3) var(--s2);
    font-size: var(--fs-s);
    color: var(--text-2);
  }

  .mode span {
    flex: 1;
  }

  /* A line of writing above the composer: what you are looking at, and the way
     back. The whole line can be clicked; the way back is what is underlined. */
  .present {
    display: block;
    width: 100%;
    padding: 0 var(--s3) var(--s2);
    font-size: var(--fs-s);
    color: var(--text-3);
    text-align: center;
  }

  .present:hover .link {
    color: var(--text);
  }

  .messages {
    flex: 1;
    min-height: 0;
    overflow-anchor: none;
  }

  .inner {
    min-height: 100%;
    display: flex;
    flex-direction: column;
    justify-content: flex-end;
    padding: var(--s4) 0 var(--s2);
  }

  .edge,
  .day {
    font-size: var(--fs-s);
    color: var(--text-3);
    text-align: center;
  }

  .edge {
    display: grid;
    place-items: center;
    gap: var(--s2);
    padding: var(--s5) var(--s5) var(--s4);
  }

  .day {
    padding: var(--s5) var(--s5) var(--s2);
  }

  /* Flex, here and for the buttons of `.tools`, where a grid would draw the same: Chromium keeps
     the track sizes of every grid, which came to 41 kB for the five in a row, and a channel holds
     up to two thousand rows (docs/design/desktop.md, section 14). */
  .msg {
    position: relative;
    display: flex;
    column-gap: var(--s4);
    padding: 2px var(--s5);
    transition: background var(--dur) var(--ease);
  }

  .msg.head {
    margin-top: var(--s4);
  }

  .msg:hover {
    background: var(--surface-side);
  }

  .msg.pending .text {
    opacity: 0.55;
  }

  .gutter {
    display: flex;
    flex: none;
    width: 36px;
    justify-content: center;
    padding-top: 2px;
  }

  .body {
    flex: 1;
    min-width: 0;
  }

  .meta {
    display: flex;
    align-items: baseline;
    gap: var(--s2);
  }

  .author {
    font-weight: var(--w-strong);
    cursor: pointer;
    border-radius: var(--radius-xs);
  }

  /* A person: their card opens on a click (lib/people.svelte.ts). */
  .author:hover,
  .author:global([aria-expanded='true']) {
    text-decoration: underline;
    text-decoration-thickness: 1px;
    text-underline-offset: 3px;
  }

  .face {
    display: grid;
    align-self: flex-start;
    border-radius: 50%;
    cursor: pointer;
  }

  .meta time {
    font-size: var(--fs-s);
    color: var(--text-3);
    flex: none;
  }

  .text {
    overflow-wrap: anywhere;
  }

  .text.clamped {
    max-height: 18em;
    overflow: hidden;
    /* style-check: a mask, not a colour */
    mask-image: linear-gradient(#000 80%, transparent);
  }

  .more {
    padding: 0;
    border: 0;
    background: none;
    color: var(--accent);
    font-size: var(--fs-s);
    cursor: pointer;
  }

  .flag {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s2);
    font-size: var(--fs-s);
    color: var(--danger);
  }

  .link {
    color: var(--text-2);
    text-decoration: underline;
    text-decoration-thickness: 1px;
    text-underline-offset: 3px;
  }

  .link:hover {
    color: var(--text);
  }

  footer {
    flex: none;
    padding: var(--s2) var(--s5) var(--s5);
  }

  .notice {
    font-size: var(--fs-s);
    color: var(--danger);
    padding: 0 var(--s3) var(--s2);
    animation: settle var(--dur) var(--ease);
  }

  .row {
    display: flex;
    align-items: flex-end;
    gap: var(--s2);
    padding: var(--s2) var(--s2) var(--s2) var(--s4);
  }

  /* Inside the composer, above the writing and a step apart from it in tone: the draft as it
     will be read, and the formats there are. */
  .above {
    padding: var(--s2) var(--s2) var(--s1);
    background: var(--fill-hover);
    animation: settle var(--dur) var(--ease);
  }

  /* What can be written, as it is written: a line of quiet buttons, each one its own example. */
  .formats {
    display: flex;
    flex-wrap: wrap;
    gap: var(--s1);
  }

  .draft {
    max-height: 9em;
    padding: 0 var(--s2) var(--s2);
  }

  /* On ground that is a step up already, a pressed-on button steps back down. */
  .formats .typed:hover {
    background: var(--fill);
  }

  .word[data-format='bold'] {
    font-weight: var(--w-strong);
  }

  .word[data-format='italic'] {
    font-style: italic;
  }

  .word[data-format='spoiler'] {
    padding: 0 3px;
    border-radius: var(--radius-xs);
    background: var(--fill);
  }

  .word:is([data-format='code'], [data-format='block']) {
    font-family: var(--mono);
  }

  .composer {
    overflow: hidden;
    border-radius: var(--radius);
    background: var(--fill);
    outline: 2px solid transparent;
    transition: outline-color var(--dur) var(--ease);
  }

  .composer:focus-within {
    outline-color: var(--accent-soft);
  }

  /* Writing that will not stay looks unlike writing that will. */
  .composer.eph {
    outline: 1px dashed var(--text-3);
  }

  .icon-btn.active {
    color: var(--accent);
  }

  .eph-mode .select {
    width: auto;
    min-height: var(--h-small);
    padding: 0 var(--s2);
    font-size: var(--fs-s);
  }

  textarea {
    flex: 1;
    min-width: 0;
    min-height: var(--h-icon);
    max-height: 200px;
    padding: 4px 0;
    border: 0;
    background: none;
    outline: none;
    resize: none;
    line-height: 24px;
  }

  textarea::placeholder {
    color: var(--text-3);
  }

  ul.pending {
    display: grid;
    gap: var(--s1);
    padding: 0 var(--s4) var(--s2);
    list-style: none;
  }

  ul.pending li {
    display: flex;
    align-items: center;
    gap: var(--s2);
    font-size: var(--fs-s);
  }

  .pending .name {
    flex: 0 1 220px;
  }

  .pending progress {
    flex: 1;
    max-width: 160px;
  }

  .remaining {
    line-height: var(--h-icon);
  }

  .send {
    color: var(--accent);
  }

  @media (max-width: 760px) {
    .nav-toggle {
      display: inline-grid;
    }

    header {
      padding-left: var(--s4);
    }

    .msg {
      padding-left: var(--s4);
      padding-right: var(--s4);
      column-gap: var(--s3);
    }

    footer {
      padding: var(--s2) var(--s3) var(--s3);
    }

    /* What holds for an ephemeral message has a line of its own, and how long under it. */
    .eph-mode {
      flex-wrap: wrap;
    }

    .eph-mode span {
      flex-basis: calc(100% - var(--h-icon));
    }
  }
</style>
