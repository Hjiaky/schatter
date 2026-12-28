<script lang="ts" module>
  import { SvelteSet } from 'svelte/reactivity';
  // Spoilers a reader has uncovered; kept until the page is reloaded.
  const revealed = new SvelteSet<string>();
</script>

<script lang="ts">
  import type { ServerConn, ShownFile, UiMessage } from '../lib/server.svelte';
  import { app } from '../lib/app.svelte';
  import { speakers } from '../lib/devices';
  import { CHECKED_MAX, playedType } from '../lib/files';
  import { formatBytes, formatFull } from '../lib/util';
  import { t } from '../lib/i18n.svelte';
  import Icon from './Icon.svelte';
  import Lightbox, { type Picture } from './Lightbox.svelte';

  let { conn, message }: { conn: ServerConn; message: UiMessage } = $props();

  const files = $derived(conn.filesOf(message));
  /** When those that are still there go by themselves: at the same time for all of a message. */
  const ends = $derived(files.find((f) => !f.gone)?.ends);
  /** The key of the picture open in the viewer. */
  let viewing = $state<string | null>(null);

  const isPicture = (f: ShownFile) => !!f.t && f.m.startsWith('image/');
  const key = (f: ShownFile) => `${message.id}:${f.h}`;

  // The pictures of this message the viewer steps through: a covered spoiler only once revealed.
  // The original is fetched for each opening and let go of when it is no longer shown: it may be 25 MB.
  const pictures = $derived(
    files
      .filter((f) => isPicture(f) && !f.gone && !(f.sp && !revealed.has(key(f))))
      .map(
        (f): Picture => ({
          key: f.h,
          name: f.name,
          size: f.s,
          w: f.w,
          h: f.ht,
          preview: () => conn.checkedUrl(f.t!, f.name),
          load: () => conn.checkedOriginal(f.h, f.name),
          release: (url) => URL.revokeObjectURL(url),
          // Saved from what was checked for showing; one too large for that fails to show, and is had from the server.
          download: f.s > CHECKED_MAX ? conn.fileUrl(f.h, f.name) : undefined,
          external: conn.fileUrl(f.h, f.name),
        }),
      ),
  );
  const start = $derived(pictures.findIndex((p) => p.key === viewing));
  // `w` and `ht` are the original's size: the box in the chat is at most 400 by 300.

  // Sound, film and downloads come from the server's address, where it can send anything. Up to
  // `CHECKED_MAX` they are fetched whole first and held against the hash their sender signed,
  // like pictures; larger ones are not played here, and their download says it is not checked.
  // Opening the link by another way than a click (a new tab, "save link as") still asks the server.
  const checkable = (f: ShownFile) => f.s <= CHECKED_MAX;
  const playable = (f: ShownFile) => checkable(f) && kindOf(f) !== null;
  /** What it is played as: its signed type, or by its name where that says nothing. */
  const kindOf = (f: ShownFile) => playedType(f.m, f.name);
  /** What was asked of each file by hash: being checked, played from a checked address, or refused. */
  let asked = $state<Record<string, { busy?: boolean; url?: string; error?: string; unplayable?: boolean }>>({});
  // What is played is held until the message is no longer shown: up to `CHECKED_MAX` each.
  const played: string[] = [];
  $effect(() => () => played.forEach((url) => URL.revokeObjectURL(url)));

  /** A checked address of the file, or null while one is being fetched or when it is not what was signed. */
  async function checked(f: ShownFile, fetchIt: () => Promise<string>): Promise<string | null> {
    const before = asked[f.h];
    if (before?.busy) return null;
    asked[f.h] = { url: before?.url, busy: true };
    try {
      const url = await fetchIt();
      asked[f.h] = { url: before?.url };
      return url;
    } catch (e) {
      asked[f.h] = { url: before?.url, error: e instanceof Error ? e.message : String(e) };
      return null;
    }
  }

  async function play(f: ShownFile) {
    const url = await checked(f, () => conn.checkedMedia(f.h, f.name, kindOf(f) ?? f.m));
    if (!url) return;
    played.push(url);
    asked[f.h] = { url };
  }

  // What the browser cannot play (a format it lacks, a damaged file) says so where the player
  // was, as the native client does, and leaves the download; playing it again would not help.
  function unplayable(f: ShownFile, e: Event) {
    const error = (e.currentTarget as HTMLMediaElement).error;
    if (!error || error.code === error.MEDIA_ERR_ABORTED) return;
    asked[f.h] = { error: t('chat.file.cannotPlay'), unplayable: true };
  }

  async function save(e: MouseEvent, f: ShownFile) {
    if (!checkable(f)) return;
    e.preventDefault();
    const url = await checked(f, () => conn.checkedOriginal(f.h, f.name));
    if (!url) return;
    const a = document.createElement('a');
    a.href = url;
    a.download = f.name;
    a.click();
    // Let go of once the browser has had time to start saving it.
    setTimeout(() => URL.revokeObjectURL(url), 60_000);
  }

  const boxWidth = (f: ShownFile) => (f.w && f.ht ? Math.round(f.w * Math.min(1, 400 / f.w, 300 / f.ht)) : undefined);
</script>

{#if files.length}
  <div class="files">
    {#each files as f (f.h)}
      {#if f.gone}
        <!-- Gone after its time, or taken away before. -->
        <p class="hint" data-testid="file-gone">{t(f.ends && f.ends <= Date.now() ? 'chat.file.expired' : 'chat.file.removed')}</p>
      {:else}
        {@const covered = f.sp && !revealed.has(key(f))}
        <div class="item">
          <!-- Covered content is out of reach of the keyboard and of screen readers until revealed. -->
          <div class="content" inert={covered}>
          {#if isPicture(f)}
            <button
              class="picture"
              data-testid="file-image"
              style:aspect-ratio={f.w ? `${f.w} / ${f.ht}` : undefined}
              style:width={boxWidth(f) ? `${boxWidth(f)}px` : undefined}
              aria-label={t('chat.file.open', { name: f.name })}
              onclick={() => (viewing = f.h)}
            >
              {#await conn.checkedUrl(f.t!, f.name)}
                <span class="hint">{t('chat.loading')}</span>
              {:then url}
                <img src={url} alt={f.name} />
              {:catch e}
                <span class="error-text">{e.message}</span>
              {/await}
            </button>
          {:else}
            {@const state = asked[f.h]}
            <div class="file">
              {#if state?.url && kindOf(f)?.startsWith('video/')}
                <!-- svelte-ignore a11y_media_has_caption -->
                <video controls autoplay src={state.url} use:speakers={app.settings.data.outputDevice} data-testid="file-video" onerror={(e) => unplayable(f, e)}></video>
              {:else if state?.url}
                <audio controls autoplay src={state.url} use:speakers={app.settings.data.outputDevice} data-testid="file-audio" onerror={(e) => unplayable(f, e)}></audio>
              {/if}
              <div class="tile" data-testid="file-tile">
                <Icon name="file" size={24} />
                <span class="about">
                  <span class="name truncate">{f.name}</span>
                  {#if f.filed}<span class="hint truncate" data-testid="file-filed">{t('chat.file.filedAs', { name: f.filed })}</span>{/if}
                </span>
                <span class="hint">{formatBytes(f.s)}</span>
                {#if state?.busy}
                  <span class="hint" data-testid="file-checking">{t('chat.file.checking')}</span>
                {:else if !checkable(f)}
                  <span class="hint" data-testid="file-unchecked" title={t('chat.file.uncheckedWhy')}>{t('chat.file.unchecked')}</span>
                {/if}
                {#if playable(f) && !state?.url && !state?.unplayable}
                  <button class="icon-btn" data-testid="file-play" aria-label={t('chat.file.play', { name: f.name })} disabled={state?.busy} onclick={() => play(f)}>
                    <Icon name="play" />
                  </button>
                {/if}
                <!-- The address stays for a file too large to check; a click on any other saves what was checked. -->
                <a
                  class="icon-btn"
                  data-testid="file-download"
                  aria-label={t('chat.file.download', { name: f.name })}
                  href={conn.fileUrl(f.h, f.name)}
                  download={f.name}
                  target="_blank"
                  rel="noopener"
                  onclick={(e) => save(e, f)}
                >
                  <Icon name="download" />
                </a>
              </div>
              {#if state?.error}<span class="error-text" data-testid="file-error">{state.error}</span>{/if}
            </div>
          {/if}
          </div>
          {#if covered}
            <button class="cover" data-testid="file-spoiler" onclick={() => revealed.add(key(f))}>{t('chat.spoiler.reveal')}</button>
          {/if}
        </div>
      {/if}
    {/each}
  </div>
  {#if ends}
    <p class="hint until" data-testid="files-until"><Icon name="timer" size={14} /> {t('chat.file.until', { date: formatFull(ends) })}</p>
  {/if}
{/if}

{#if viewing !== null && start >= 0}
  <Lightbox {pictures} {start} onclose={() => (viewing = null)} />
{/if}

<style>
  .files {
    display: flex;
    flex-wrap: wrap;
    gap: var(--s2);
    margin-top: var(--s1);
  }

  .until {
    display: flex;
    align-items: center;
    gap: var(--s1);
    margin-top: var(--s1);
  }

  .item {
    position: relative;
    max-width: 100%;
    overflow: hidden;
    border-radius: var(--radius-s);
  }

  .content {
    display: contents;
  }

  .picture {
    display: block;
    max-width: 100%;
    padding: 0;
    border: 0;
    max-height: 300px;
    background: var(--fill);
    cursor: zoom-in;
  }

  .picture img {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: cover;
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
  }

  .file {
    display: flex;
    flex-direction: column;
    gap: var(--s1);
    max-width: 100%;
  }

  .about {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .name {
    min-width: 0;
  }

  .cover {
    position: absolute;
    inset: 0;
    border: 0;
    color: var(--text);
    font-size: var(--fs-s);
    background: color-mix(in srgb, var(--fill) 60%, transparent);
    backdrop-filter: blur(16px);
    cursor: pointer;
  }
</style>
