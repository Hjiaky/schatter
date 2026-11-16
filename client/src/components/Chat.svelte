<script lang="ts">
  import { tick } from 'svelte';
  import { app } from '../lib/app.svelte';
  import { MAX_CONTENT_LEN, type Channel } from '../lib/protocol';
  import type { ServerConn, UiMessage } from '../lib/server.svelte';
  import { dayKey, formatDay, formatFull, formatTime, linkify } from '../lib/util';
  import Avatar from './Avatar.svelte';
  import Icon from './Icon.svelte';
  import ScreenStage from './ScreenStage.svelte';

  let { conn, channel }: { conn: ServerConn; channel: Channel } = $props();

  const GROUP_MS = 5 * 60 * 1000;

  interface Row {
    m: UiMessage;
    /** Starts a new author block (avatar + name). */
    head: boolean;
    /** Day label shown above, or null. */
    day: string | null;
  }

  const log = $derived(conn.logs[channel.id]);
  const items = $derived(log?.items ?? []);
  const rows = $derived.by(() => {
    const out: Row[] = [];
    let prev: UiMessage | undefined;
    for (const m of items) {
      const newDay = !prev || dayKey(prev.at) !== dayKey(m.at);
      const head = newDay || prev!.author !== m.author || m.at - prev!.at > GROUP_MS;
      out.push({ m, head, day: newDay ? formatDay(m.at) : null });
      prev = m;
    }
    return out;
  });

  let scroller = $state<HTMLDivElement>();
  let input = $state<HTMLTextAreaElement>();
  let draft = $state('');
  let drafts: Record<string, string> = {};

  // Plain (non-reactive) scroll bookkeeping.
  let stick = true;
  let lastChannel = '';
  let lastFirst: string | undefined;

  function onScroll() {
    const el = scroller;
    if (!el) return;
    stick = el.scrollHeight - el.scrollTop - el.clientHeight < 64;
    if (el.scrollTop < 160) conn.loadOlder(channel.id);
  }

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
    const wasStick = stick;
    lastChannel = id;
    lastFirst = first;
    void tick().then(() => {
      if (switched) {
        stick = true;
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

  // When the list itself changes size (a screen opens above it, the window
  // resizes), someone following the conversation stays at its end.
  $effect(() => {
    const el = scroller;
    if (!el || typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(() => {
      if (stick) el.scrollTop = el.scrollHeight;
    });
    ro.observe(el);
    return () => ro.disconnect();
  });

  // Remember unsent text per channel.
  $effect.pre(() => {
    const id = channel.id;
    draft = drafts[id] ?? '';
    return () => {
      drafts[id] = draft;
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

  function send() {
    const text = draft.trim();
    if (!text || !conn.connected) return;
    conn.sendMessage(channel.id, text.slice(0, MAX_CONTENT_LEN));
    draft = '';
    stick = true;
  }

  function onKey(e: KeyboardEvent) {
    if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      send();
    }
  }

  function confirmDelete(m: UiMessage) {
    const own = m.author === conn.me?.id;
    app.dialog = {
      kind: 'confirm',
      title: 'Delete this message?',
      body: own
        ? 'It is removed for everyone and cannot be brought back.'
        : `It is removed for everyone and cannot be brought back. The audit log records that you deleted a message by ${conn.memberName(m.author)}.`,
      action: 'Delete',
      danger: true,
      run: () => conn.deleteMessage(m),
    };
  }

  // A timeout ends by itself; look again when it does.
  let now = $state(Date.now());
  const timedOutUntil = $derived((conn.timedOutUntil ?? 0) > now ? conn.timedOutUntil : null);
  $effect(() => {
    if (!timedOutUntil) return;
    const t = setTimeout(() => (now = Date.now()), Math.min(timedOutUntil - Date.now() + 500, 2 ** 31 - 1));
    return () => clearTimeout(t);
  });

  // Server notices fade on their own.
  $effect(() => {
    if (!conn.notice) return;
    const t = setTimeout(() => (conn.notice = null), 5000);
    return () => clearTimeout(t);
  });
</script>

<header>
  <button class="icon-btn nav-toggle" aria-label="Open navigation" onclick={() => (app.drawer = 'nav')}>
    <Icon name="menu" />
  </button>
  <h1 class="truncate"><span class="glyph">#</span>{channel.name}</h1>
  <button
    class="icon-btn members-toggle"
    aria-label="Toggle member list"
    title="Members"
    data-testid="toggle-members"
    onclick={() => app.toggleMembers()}
  >
    <Icon name="users" />
  </button>
</header>

<ScreenStage />

<div class="messages scroll" bind:this={scroller} onscroll={onScroll} role="log" aria-label="Messages in {channel.name}">
  <div class="inner">
    {#if log?.loaded && !log.more}
      <p class="edge">This is where #{channel.name} begins.</p>
    {:else if log?.loading}
      <p class="edge"><span class="breath" aria-label="Loading"></span></p>
    {/if}

    {#each rows as { m, head, day } (m.id)}
      {#if day}
        <p class="day">{day}</p>
      {/if}
      <article
        class="msg"
        class:head
        class:pending={m.pending}
        class:failed={!!m.failed}
        data-testid="message"
        data-id={m.id}
        data-author={m.author}
        data-verified={m.verified === null ? 'pending' : String(m.verified)}
      >
        <div class="gutter">
          {#if head}
            <Avatar id={m.author} name={conn.memberName(m.author)} size={36} />
          {/if}
        </div>
        <div class="body">
          {#if head}
            <div class="meta">
              <span class="author truncate">{conn.memberName(m.author)}</span>
              <time datetime={new Date(m.at).toISOString()} title={formatFull(m.at)}>{formatTime(m.at)}</time>
            </div>
          {/if}
          <div class="text" title={head ? undefined : formatFull(m.at)}>
            {#each linkify(m.content) as part}{#if part.href}<a
                  href={part.href}
                  target="_blank"
                  rel="noopener noreferrer nofollow">{part.text}</a
                >{:else}{part.text}{/if}{/each}
          </div>
          {#if m.verified === false}
            <p class="flag" title="The signature of this message does not match its author. It may have been altered.">
              <Icon name="warning" size={14} /> Signature could not be verified
            </p>
          {/if}
          {#if conn.canDelete(m)}
            <button class="icon-btn del" aria-label="Delete message" data-testid="message-delete" onclick={() => confirmDelete(m)}>
              <Icon name="trash" size={16} />
            </button>
          {/if}
          {#if m.failed}
            <p class="flag">
              <span>{m.failed}</span>
              <button class="link" onclick={() => conn.retryMessage(channel.id, m.id)}>Send again</button>
              <button class="link" onclick={() => conn.discardMessage(channel.id, m.id)}>Discard</button>
            </p>
          {/if}
        </div>
      </article>
    {/each}
  </div>
</div>

<footer>
  {#if conn.notice}
    <p class="notice" role="status">{conn.notice}</p>
  {/if}
  {#if timedOutUntil}
    <p class="notice" role="status" data-testid="timed-out">
      You are timed out until {formatFull(timedOutUntil)}. You can read, but not write or join voice.
    </p>
  {/if}
  <div class="composer" hidden={!!timedOutUntil}>
    <textarea
      bind:this={input}
      bind:value={draft}
      data-testid="composer"
      rows="1"
      maxlength={MAX_CONTENT_LEN}
      placeholder="Message #{channel.name}"
      aria-label="Message #{channel.name}"
      onkeydown={onKey}
    ></textarea>
    {#if draft.length > MAX_CONTENT_LEN - 400}
      <span class="count hint">{MAX_CONTENT_LEN - draft.length}</span>
    {/if}
    {#if draft.trim()}
      <button class="icon-btn send" aria-label="Send" data-testid="send" onclick={send}>
        <Icon name="send" />
      </button>
    {/if}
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

  .nav-toggle {
    display: none;
    margin-left: calc(var(--s2) * -1);
  }

  .msg .body {
    position: relative;
  }

  .composer[hidden] {
    display: none;
  }

  .del {
    position: absolute;
    top: -4px;
    right: var(--s4);
    opacity: 0;
    background: var(--bg-2);
  }

  .msg:hover .del,
  .del:focus-visible {
    opacity: 1;
  }

  @media (hover: none) {
    .del {
      opacity: 0.6;
    }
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
    padding: var(--s5) var(--s5) var(--s4);
  }

  .day {
    padding: var(--s5) var(--s5) var(--s2);
  }

  .msg {
    display: grid;
    grid-template-columns: 36px minmax(0, 1fr);
    column-gap: var(--s4);
    padding: 2px var(--s5);
    transition: background 0.14s var(--ease);
  }

  .msg.head {
    margin-top: var(--s4);
  }

  .msg:hover {
    background: var(--bg-1);
  }

  .msg.pending .text {
    opacity: 0.55;
  }

  .gutter {
    display: flex;
    justify-content: center;
    padding-top: 2px;
  }

  .meta {
    display: flex;
    align-items: baseline;
    gap: var(--s2);
  }

  .author {
    font-weight: 500;
  }

  .meta time {
    font-size: var(--fs-s);
    color: var(--text-3);
    flex: none;
  }

  .text {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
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
    animation: settle 0.14s var(--ease);
  }

  .composer {
    display: flex;
    align-items: flex-end;
    gap: var(--s2);
    padding: var(--s2) var(--s2) var(--s2) var(--s4);
    border-radius: var(--radius);
    background: var(--bg-3);
    outline: 2px solid transparent;
    transition: outline-color 0.14s var(--ease);
  }

  .composer:focus-within {
    outline-color: var(--accent-soft);
  }

  textarea {
    flex: 1;
    min-width: 0;
    min-height: 32px;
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

  .count {
    line-height: 32px;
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
  }
</style>
