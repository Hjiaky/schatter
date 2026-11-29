<script lang="ts" module>
  import { SvelteSet } from 'svelte/reactivity';
  // Spoilers a reader has uncovered; kept until the page is reloaded.
  const revealed = new SvelteSet<string>();
</script>

<script lang="ts">
  import type { ServerConn, ShownFile, UiMessage } from '../lib/server.svelte';
  import { formatBytes } from '../lib/util';
  import { t } from '../lib/i18n.svelte';
  import Icon from './Icon.svelte';
  import Lightbox, { type Picture } from './Lightbox.svelte';

  let { conn, message }: { conn: ServerConn; message: UiMessage } = $props();

  const files = $derived(conn.filesOf(message));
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
          download: conn.fileUrl(f.h, f.name),
          external: conn.fileUrl(f.h, f.name),
        }),
      ),
  );
  const start = $derived(pictures.findIndex((p) => p.key === viewing));
  // `w` and `ht` are the original's size: the box in the chat is at most 400 by 300.
  const boxWidth = (f: ShownFile) => (f.w && f.ht ? Math.round(f.w * Math.min(1, 400 / f.w, 300 / f.ht)) : undefined);
</script>

{#if files.length}
  <div class="files">
    {#each files as f (f.h)}
      {#if f.gone}
        <p class="hint" data-testid="file-gone">{t('chat.file.removed')}</p>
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
          {:else if f.m.startsWith('video/')}
            <!-- svelte-ignore a11y_media_has_caption -->
            <video controls preload="none" src={conn.fileUrl(f.h, f.name)}></video>
          {:else if f.m.startsWith('audio/')}
            <audio controls preload="none" src={conn.fileUrl(f.h, f.name)}></audio>
          {:else}
            <div class="tile" data-testid="file-tile">
              <Icon name="file" size={24} />
              <span class="name truncate">{f.name}</span>
              <span class="hint">{formatBytes(f.s)}</span>
              <a
                class="icon-btn"
                data-testid="file-download"
                aria-label={t('chat.file.download', { name: f.name })}
                href={conn.fileUrl(f.h, f.name)}
                download={f.name}
                target="_blank"
                rel="noopener"
              >
                <Icon name="download" />
              </a>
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
