<script lang="ts">
  import { dismissable } from '../lib/actions';
  import { app } from '../lib/app.svelte';
  import { dateFormat, t, tn, type Key } from '../lib/i18n.svelte';
  import type { InboxEntry, InboxKind } from '../lib/inbox';
  import { person } from '../lib/people.svelte';
  import Avatar from './Avatar.svelte';
  import Icon from './Icon.svelte';

  // The bell, and the notifications of every server behind it.
  let open = $state(false);
  let bell = $state<HTMLButtonElement>();

  const inbox = app.inbox;
  const unread = $derived(inbox.unread);

  const WHAT: Record<InboxKind, Key> = {
    mention: 'chat.inbox.mention',
    dm: 'chat.inbox.dm',
    poke: 'chat.inbox.poke',
    reaction: 'chat.inbox.reaction',
  };

  const connOf = (e: InboxEntry) => app.servers.find((s) => s.base === e.base);

  function where(e: InboxEntry): string {
    const conn = connOf(e);
    if (!conn) return '';
    if (e.kind === 'poke') return t('chat.inbox.onServer', { server: conn.name });
    const ch = conn.channel(e.channel);
    return ch?.kind === 'dm'
      ? t('core.notify.inDm', { server: conn.name })
      : t('core.notify.inChannel', { channel: ch?.name ?? '…', server: conn.name });
  }

  function when(at: number): string {
    const today = new Date().toDateString() === new Date(at).toDateString();
    return today
      ? dateFormat('time', { hour: '2-digit', minute: '2-digit' }).format(at)
      : dateFormat('day-time', { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' }).format(at);
  }

  function choose(e: InboxEntry) {
    open = false;
    app.openEntry(e);
  }
</script>

<span class="inbox">
  <button
    bind:this={bell}
    class="icon-btn bell"
    class:active={open}
    aria-label={unread > 0 ? `${t('chat.inbox.open')}: ${tn('chat.inbox.unread', unread)}` : t('chat.inbox.open')}
    aria-expanded={open}
    title={t('chat.inbox.open')}
    data-testid="inbox-bell"
    onclick={() => (open = !open)}
  >
    <Icon name="bell" />
    {#if unread > 0}
      <span class="count rides" data-testid="inbox-count">{unread > 99 ? '99+' : unread}</span>
    {/if}
  </button>

  {#if open}
    <div
      class="panel float ground"
      role="dialog"
      aria-label={t('chat.inbox.title')}
      data-testid="inbox"
      use:dismissable={{ close: () => (open = false), opener: bell }}
    >
      <div class="head">
        <h2>{t('chat.inbox.title')}</h2>
        <button class="btn quiet" data-testid="inbox-read-all" disabled={unread === 0} onclick={() => app.readAll()}>
          {t('chat.inbox.readAll')}
        </button>
        <button class="btn quiet" data-testid="inbox-clear" disabled={inbox.entries.length === 0} onclick={() => inbox.clear()}>
          {t('chat.inbox.clear')}
        </button>
      </div>
      {#if inbox.entries.length === 0}
        <p class="empty">{t('chat.inbox.empty')}</p>
      {:else}
        <ul class="scroll">
          {#each inbox.entries as e (e.key)}
            {@const conn = connOf(e)}
            {@const name = conn?.memberName(e.from) ?? `${e.from.slice(0, 8)}…`}
            <li>
              <button class="entry" class:unread={!e.read} data-testid="inbox-entry" data-kind={e.kind} use:person={conn ? { conn, id: e.from, click: false } : null} onclick={() => choose(e)}>
                <Avatar id={e.from} {name} size={32} src={conn?.pictureUrl(conn.members[e.from]?.avatar)} bot={conn?.isBot(e.from)} />
                <span class="words">
                  <span class="what truncate">{t(WHAT[e.kind], { name, emoji: e.emoji })}</span>
                  <span class="where truncate">{where(e)} · <time datetime={new Date(e.at).toISOString()}>{when(e.at)}</time></span>
                  {#if e.text}<span class="text">{e.text}</span>{/if}
                </span>
                {#if !e.read}<span class="dot" aria-label={t('chat.inbox.unreadMark')}></span>{/if}
              </button>
            </li>
          {/each}
        </ul>
      {/if}
    </div>
  {/if}
</span>

<style>
  .inbox {
    position: relative;
    flex: none;
  }

  .bell {
    position: relative;
  }

  .bell .count {
    position: absolute;
    top: calc(var(--s1) * -1);
    right: calc(var(--s1) * -1);
    pointer-events: none;
  }

  .panel {
    position: absolute;
    top: calc(100% + var(--s2));
    right: 0;
    z-index: var(--z-float);
    width: min(380px, calc(100vw - 2 * var(--s3)));
    max-height: min(520px, 70vh);
    display: flex;
    flex-direction: column;
    animation: settle var(--dur) var(--ease);
  }

  .head {
    display: flex;
    align-items: center;
    gap: var(--s1);
    padding: var(--s2) var(--s2) var(--s2) var(--s4);
  }

  h2 {
    flex: 1;
    margin: 0;
    font-size: var(--fs-m);
    font-weight: var(--w-strong);
  }

  .head .btn {
    min-height: var(--h-small);
    padding: 0 var(--s2);
    font-size: var(--fs-s);
  }

  .empty {
    margin: 0;
    padding: var(--s3) var(--s4) var(--s4);
    color: var(--text-3);
    font-size: var(--fs-s);
  }

  ul {
    margin: 0;
    padding: 0 var(--s2) var(--s2);
    list-style: none;
    overflow-y: auto;
  }

  .entry {
    width: 100%;
    display: flex;
    align-items: flex-start;
    gap: var(--s3);
    padding: var(--s2);
    border-radius: var(--radius-s);
    text-align: start;
    color: var(--text-2);
  }

  .entry:hover,
  .entry:focus-visible {
    background: var(--fill);
  }

  .entry.unread {
    color: var(--text);
  }

  .words {
    flex: 1;
    min-width: 0;
    display: grid;
    gap: 2px;
  }

  .what {
    font-weight: var(--w-strong);
  }

  .where {
    font-size: var(--fs-s);
    color: var(--text-3);
  }

  .text {
    font-size: var(--fs-s);
    overflow-wrap: anywhere;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }

  .entry .dot {
    margin-top: var(--s2);
  }

  @media (prefers-reduced-motion: reduce) {
    .panel {
      animation: none;
    }
  }
</style>
