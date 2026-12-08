<script module lang="ts">
  import { loadJson, saveJson } from '../lib/util';

  // Which channels' kept panels are folded, as `server/channel`: the reader's, in this browser,
  // the newest last and at most this many.
  const FOLDED_KEY = 'schatter.kept.folded';
  const FOLDED_MAX = 200;
  let folded = $state<string[]>(
    (() => {
      const kept = loadJson<unknown>(FOLDED_KEY, []);
      return Array.isArray(kept) ? kept.filter((x): x is string => typeof x === 'string' && x.length <= 200).slice(-FOLDED_MAX) : [];
    })(),
  );

  function setFolded(key: string, on: boolean): void {
    folded = on ? [...folded.filter((k) => k !== key), key].slice(-FOLDED_MAX) : folded.filter((k) => k !== key);
    saveJson(FOLDED_KEY, folded);
  }
</script>

<script lang="ts">
  // The panels kept at the top of a channel's writing (docs/design/bots-proposal.md, section 14.2):
  // a tone apart, the bot's square and name, "bot" and "kept here", its text and its panel, in the
  // newest edit. What `conn.kept` holds was checked there (signed, a bot now, a panel that reads);
  // here it is read again, so that a mark that went since draws nothing. Folds to one line each.
  import type { Channel } from '../lib/protocol';
  import type { ServerConn } from '../lib/server.svelte';
  import { readPanel } from '../lib/panel';
  import { plainText } from '../lib/markup';
  import { t } from '../lib/i18n.svelte';
  import Avatar from './Avatar.svelte';
  import Icon from './Icon.svelte';
  import Panel from './Panel.svelte';
  import Rich from './Rich.svelte';

  let { conn, channel }: { conn: ServerConn; channel: Channel } = $props();

  const nameOf = (id: string) => conn.memberName(id);
  const items = $derived(
    (conn.kept[channel.id] ?? []).flatMap((m) => {
      const panel = conn.isBot(m.author) ? readPanel(m.meta) : null;
      return panel ? [{ m, panel }] : [];
    }),
  );
  const key = $derived(`${conn.info?.id ?? ''}/${channel.id}`);
  const isFolded = $derived(folded.includes(key));
</script>

{#if items.length}
  <section class="kept-all" aria-label={t('chat.kept.label')}>
    {#each items as { m, panel } (m.id)}
      <div class="kept" class:folded={isFolded} data-testid="kept" data-id={m.id}>
        <div class="gutter">
          <Avatar id={m.author} name={conn.memberName(m.author)} size={isFolded ? 18 : 36} src={conn.avatarOf(m.author)} bot />
        </div>
        <div class="body">
          <div class="meta">
            <span class="author truncate">{conn.memberName(m.author)}</span>
            <span class="kind">{t('people.bot')}</span>
            <span class="kind">{t('chat.kept.here')}</span>
            {#if isFolded}
              <span class="line truncate">{plainText(m.content, nameOf)}</span>
            {/if}
            <button
              class="icon-btn fold"
              aria-expanded={!isFolded}
              aria-label={isFolded ? t('chat.kept.unfold') : t('chat.kept.fold')}
              title={isFolded ? t('chat.kept.unfold') : t('chat.kept.fold')}
              data-testid="kept-fold"
              onclick={() => setFolded(key, !isFolded)}
            >
              <span class="turn" class:up={!isFolded}><Icon name="chevron" size={16} /></span>
            </button>
          </div>
          {#if !isFolded}
            <div class="text selectable"><Rich content={m.content} {nameOf} me={conn.me?.id} {conn} /></div>
            <Panel {panel} rides={false} />
          {/if}
        </div>
      </div>
    {/each}
  </section>
{/if}

<style>
  .kept-all {
    display: grid;
    gap: var(--s2);
    padding: var(--s2) var(--s5) 0;
  }

  /* A panel kept at the top of a channel: a tone apart, as wide as the writing. */
  .kept {
    display: flex;
    column-gap: var(--s4);
    min-width: 0;
    padding: var(--s3) var(--s4);
    border-radius: var(--radius);
    background: var(--surface-side);
  }

  .kept.folded {
    align-items: center;
    padding-block: var(--s2);
  }

  .gutter {
    flex: none;
    display: grid;
    align-self: flex-start;
  }

  .kept.folded .gutter {
    align-self: center;
  }

  .body {
    flex: 1;
    min-width: 0;
  }

  .meta {
    display: flex;
    align-items: center;
    gap: var(--s2);
    min-width: 0;
  }

  /* A bot's name stands a tone back from a person's, and says what it is. */
  .author {
    font-weight: var(--w-strong);
    color: var(--text-2);
  }

  .kind {
    flex: none;
    font-size: var(--fs-s);
    color: var(--text-3);
  }

  .line {
    flex: 1;
    min-width: 0;
    font-size: var(--fs-s);
    color: var(--text-2);
    unicode-bidi: isolate;
  }

  .fold {
    margin-left: auto;
    flex: none;
  }

  .turn {
    display: grid;
    transition: transform var(--dur) var(--ease);
  }

  .turn.up {
    transform: rotate(180deg);
  }

  @media (prefers-reduced-motion: reduce) {
    .turn {
      transition: none;
    }
  }

  .text {
    overflow-wrap: anywhere;
  }
</style>
