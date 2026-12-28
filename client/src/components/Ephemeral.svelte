<script lang="ts">
  import { SvelteSet } from 'svelte/reactivity';
  import type { EphFile, EphItem, ServerConn } from '../lib/server.svelte';
  import { app } from '../lib/app.svelte';
  import { speakers } from '../lib/devices';
  import { playedType } from '../lib/files';
  import { formatBytes } from '../lib/util';
  import { t, tn } from '../lib/i18n.svelte';
  import { person } from '../lib/people.svelte';
  import Avatar from './Avatar.svelte';
  import Icon from './Icon.svelte';
  import Lightbox, { type Picture } from './Lightbox.svelte';
  import Rich from './Rich.svelte';

  let { conn, e, now, nameOf, sealed = false }: { conn: ServerConn; e: EphItem; now: number; nameOf: (id: string) => string; sealed?: boolean } = $props();

  const revealed = new SvelteSet<number>();
  // Sound and film play from what was checked as it came, held in this tab; with the message
  // their players go, and so does what they play.
  const playing = new SvelteSet<number>();
  /** What the browser could not play: said so, and not offered again. */
  const unplayable = new SvelteSet<number>();
  const kindOf = (f: EphFile) => playedType(f.m, f.n);
  function failed(i: number, ev: Event) {
    const error = (ev.currentTarget as HTMLMediaElement).error;
    if (!error || error.code === error.MEDIA_ERR_ABORTED) return;
    playing.delete(i);
    unplayable.add(i);
  }
  const two = (n: number) => String(n).padStart(2, '0');
  const left = $derived.by(() => {
    const s = Math.max(0, Math.ceil((e.until - now) / 1000));
    const h = Math.floor(s / 3600);
    const m = Math.floor((s % 3600) / 60);
    return h ? `${h}:${two(m)}:${two(s % 60)}` : `${m}:${two(s % 60)}`;
  });
  const total = $derived(e.files.reduce((a, f) => a + f.s, 0));
  const sent = $derived(e.files.reduce((a, f) => a + f.got, 0));

  // The pictures that have arrived, for the viewer. Their addresses belong to this message, not to the viewer.
  const pictures = $derived(
    e.files.flatMap((f, i): Picture[] =>
      f.url && f.m.startsWith('image/') && !(f.sp && !revealed.has(i))
        ? [{ key: String(i), name: f.n, size: f.s, load: () => Promise.resolve(f.url!), download: f.url }]
        : [],
    ),
  );
  let viewing = $state<string | null>(null);
  const start = $derived(pictures.findIndex((p) => p.key === viewing));
</script>

<article class="eph" class:mine={e.mine} data-testid="eph" data-id={e.id} data-author={e.author}>
  <div class="gutter">
    <span class="face" use:person={{ conn, id: e.author, hover: false, quiet: true }}>
      <Avatar id={e.author} name={conn.memberName(e.author)} size={36} src={conn.avatarOf(e.author)} bot={conn.isBot(e.author)} />
    </span>
  </div>
  <div class="body">
    <div class="meta">
      <span class="author truncate" use:person={{ conn, id: e.author, hover: false }}>{conn.memberName(e.author)}</span>
      {#if conn.nameTag(e.author)}
        <span class="mono hint" title={t('people.sameName')}>{conn.nameTag(e.author)}</span>
      {/if}
      {#if conn.isBot(e.author)}
        <span class="hint">{t('people.bot')}</span>
      {/if}
      <span class="tag" title={t('chat.eph.explain')}>
        <Icon name="timer" size={14} />
        <span>{t('chat.eph.label')}</span>
        <time data-testid="eph-left" aria-label={t('chat.eph.left', { time: left })}>{left}</time>
      </span>
      {#if sealed && !e.seal}
        <span class="hint" data-testid="in-the-clear" title={t('chat.sealed.clearWhy')}>{t('chat.sealed.clear')}</span>
      {/if}
      {#if e.mine && e.sending}
        <button class="link" data-testid="eph-stop" onclick={() => conn.cancelEphemeral(e.id)}>{t('chat.eph.stop')}</button>
      {/if}
      <button class="icon-btn" aria-label={t('chat.eph.dismiss')} title={t('chat.eph.dismiss')} data-testid="eph-dismiss" onclick={() => conn.dismissEphemeral(e.id)}>
        <Icon name="x" size={14} />
      </button>
    </div>
    {#if e.seal === 'shut'}
      <p class="hint" data-testid="sealed-shut" title={t('chat.sealed.shutWhy')}>{t('chat.sealed.shut')}</p>
    {:else if e.content}
      <div class="text selectable" data-testid="eph-text"><Rich content={e.content} {nameOf} me={conn.me?.id} {conn} /></div>
    {/if}
    {#if e.files.length}
      <div class="files">
        {#each e.files as f, i (i)}
          {@const covered = f.sp && !revealed.has(i) && !!f.url}
          <div class="item" data-testid="eph-file" data-state={f.url ? 'done' : f.error ? 'failed' : 'arriving'}>
            <div class="content" inert={covered}>
              {#if f.url && f.m.startsWith('image/')}
                <button class="picture" data-testid="eph-image" aria-label={t('chat.file.open', { name: f.n })} onclick={() => (viewing = String(i))}>
                  <img src={f.url} alt={f.n} />
                </button>
              {:else if f.url && playing.has(i) && kindOf(f)?.startsWith('video/')}
                <!-- svelte-ignore a11y_media_has_caption -->
                <video controls autoplay src={f.url} use:speakers={app.settings.data.outputDevice} data-testid="eph-video" onerror={(ev) => failed(i, ev)}></video>
              {:else if f.url && playing.has(i)}
                <audio controls autoplay src={f.url} use:speakers={app.settings.data.outputDevice} data-testid="eph-audio" onerror={(ev) => failed(i, ev)}></audio>
              {/if}
              <div class="tile">
                <Icon name="file" size={24} />
                <span class="name truncate">{f.n}</span>
                {#if f.error}
                  <span class="error-text">{f.error}</span>
                {:else if !f.url || (e.mine && e.sending)}
                  <progress value={f.got} max={f.s}></progress>
                {:else}
                  <span class="hint">{formatBytes(f.s)}</span>
                {/if}
                {#if f.url && kindOf(f) && !playing.has(i) && !unplayable.has(i)}
                  <button class="icon-btn" data-testid="eph-play" aria-label={t('chat.file.play', { name: f.n })} onclick={() => playing.add(i)}>
                    <Icon name="play" />
                  </button>
                {/if}
                {#if f.url}
                  <a class="icon-btn" data-testid="eph-download" aria-label={t('chat.file.download', { name: f.n })} href={f.url} download={f.n}>
                    <Icon name="download" />
                  </a>
                {/if}
              </div>
              {#if unplayable.has(i)}<span class="error-text" data-testid="eph-unplayable">{t('chat.file.cannotPlay')}</span>{/if}
            </div>
            {#if covered}
              <button class="cover" onclick={() => revealed.add(i)}>{t('chat.spoiler.reveal')}</button>
            {/if}
          </div>
        {/each}
      </div>
    {/if}
    {#if e.failed}
      <p class="flag" data-testid="eph-failed"><Icon name="warning" size={14} /> {e.failed}</p>
    {:else if e.mine}
      <p class="status" data-testid="eph-status">
        {#if e.to === undefined}
          {t('chat.eph.sending')}
        {:else if e.sending}
          {tn('chat.eph.sendingFiles', e.to, { done: formatBytes(sent), size: formatBytes(total) })}
        {:else if e.to === 0}
          {t('chat.eph.reachedNobody')}
        {:else}
          {tn('chat.eph.reached', e.to)}
        {/if}
      </p>
    {/if}
  </div>
</article>

{#if viewing !== null && start >= 0}
  <Lightbox {pictures} {start} onclose={() => (viewing = null)} />
{/if}

<style>
  .eph {
    position: relative;
    display: grid;
    grid-template-columns: 36px minmax(0, 1fr);
    column-gap: var(--s4);
    margin-top: var(--s4);
    padding: var(--s1) var(--s5);
    background: var(--surface-side);
    box-shadow: inset 3px 0 0 var(--text-3);
  }

  .gutter {
    display: flex;
    justify-content: center;
    padding-top: 2px;
  }

  .meta {
    display: flex;
    align-items: center;
    gap: var(--s2);
    min-height: var(--h-icon);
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

  .tag {
    display: inline-flex;
    align-items: center;
    gap: var(--s1);
    font-size: var(--fs-s);
    color: var(--text-3);
    flex: none;
  }

  .tag time {
    font-variant-numeric: tabular-nums;
  }

  .meta .link {
    font-size: var(--fs-s);
  }

  .meta .icon-btn {
    margin-left: auto;
  }

  .link {
    color: var(--text-2);
    text-decoration: underline;
    text-decoration-thickness: 1px;
    text-underline-offset: 3px;
  }

  .text {
    overflow-wrap: anywhere;
  }

  .files {
    display: flex;
    flex-wrap: wrap;
    gap: var(--s2);
    margin-top: var(--s1);
  }

  .item {
    position: relative;
    display: grid;
    gap: var(--s1);
    max-width: 100%;
    overflow: hidden;
    border-radius: var(--radius-s);
  }

  .content {
    display: contents;
  }

  .picture {
    display: block;
    max-width: min(100%, 400px);
    padding: 0;
    border: 0;
    background: none;
    cursor: zoom-in;
  }

  .picture img {
    display: block;
    max-width: 100%;
    max-height: 300px;
    border-radius: var(--radius-s);
  }

  video {
    max-width: min(100%, 420px);
  }

  .tile {
    display: flex;
    align-items: center;
    gap: var(--s2);
    padding: var(--s2) var(--s3);
    background: var(--surface);
    border-radius: var(--radius-s);
    max-width: 360px;
    font-size: var(--fs-s);
  }

  .tile progress {
    width: 100px;
  }

  .name {
    min-width: 0;
  }

  .cover {
    position: absolute;
    inset: 0;
    border: 0;
    color: var(--text);
    background: var(--surface);
    font-size: var(--fs-s);
    cursor: pointer;
  }

  .status {
    font-size: var(--fs-s);
    color: var(--text-3);
  }

  .flag {
    display: flex;
    align-items: center;
    gap: var(--s2);
    font-size: var(--fs-s);
    color: var(--danger);
  }

  @media (max-width: 760px) {
    .eph {
      padding-left: var(--s4);
      padding-right: var(--s4);
      column-gap: var(--s3);
    }
  }
</style>
