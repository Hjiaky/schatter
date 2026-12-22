<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n.svelte';
  import { isolated } from '../lib/protocol';
  import type { ServerConn } from '../lib/server.svelte';
  import { MAX_VOLUME } from '../lib/settings.svelte';
  import Icon from './Icon.svelte';
  import Viewers from './Viewers.svelte';

  let {
    user,
    conn,
    single,
    onfullall,
  }: {
    user: string;
    conn: ServerConn;
    single: boolean;
    /** Put every watched screen on the full screen together; absent when there is only one. */
    onfullall?: () => void;
  } = $props();

  const voice = app.voice;
  const stream = $derived(voice.screens[user]);
  const hasAudio = $derived(!!voice.screenHasAudio[user]);
  const percent = $derived(Math.round(app.settings.screenVolumeOf(user) * 100));
  const name = $derived(conn.memberName(user));
  /** What they say the screen shows: text of theirs, never markup. */
  const title = $derived(conn.voice[user]?.title);
  const caption = $derived(title ? t('voice.title.showing', { name, title: isolated(title) }) : name);

  let tile = $state<HTMLElement>();
  let video = $state<HTMLVideoElement>();
  let muted = $state(false);
  let full = $state(false);

  // The element plays whatever stream belongs to this tile.
  $effect(() => {
    const el = video;
    const next = stream ?? null;
    if (!el || el.srcObject === next) return;
    el.srcObject = next;
    if (next) void el.play().catch(() => {});
  });

  // How loud it plays is the call's business: past 100 % the sound does not come from the element.
  $effect(() => {
    if (video) voice.playScreen(user, video, muted);
  });

  // The controls lie over the picture, so they go away when the pointer rests.
  let active = $state(false);
  let idle: ReturnType<typeof setTimeout> | undefined;
  function wake() {
    active = true;
    clearTimeout(idle);
    idle = setTimeout(() => (active = false), 2500);
  }
  $effect(() => () => clearTimeout(idle));

  function toggleFull() {
    if (document.fullscreenElement) void document.exitFullscreen().catch(() => {});
    else void tile?.requestFullscreen?.().catch(() => {});
  }
</script>

<!-- Full when this tile is on the full screen, or the stage around it is. -->
<svelte:document
  onfullscreenchange={() => (full = !!tile && !!document.fullscreenElement?.contains(tile))}
/>

<figure
  class="tile"
  class:single
  class:full
  class:active
  bind:this={tile}
  data-testid="screen-tile-{user}"
  onpointermove={wake}
  onpointerdown={wake}
  onpointerleave={() => (active = false)}
>
  <!-- svelte-ignore a11y_media_has_caption -->
  <video bind:this={video} autoplay playsinline ondblclick={toggleFull}></video>
  {#if !stream}
    <span class="breath wait" aria-label={t('voice.tile.waiting')}></span>
  {/if}
  <Viewers {user} {conn} />
  <figcaption>
    <span class="truncate" data-testid="screen-caption-{user}" title={title ? caption : undefined}>{caption}</span>
    <span class="controls">
      {#if hasAudio}
        <span class="percent" aria-hidden="true">{t('voice.tile.percent', { percent })}</span>
        <input
          class="vol"
          type="range"
          min="0"
          max={MAX_VOLUME * 100}
          step="5"
          data-testid="screen-volume-{user}"
          aria-label={t('voice.tile.volume', { name, percent })}
          title={t('voice.tile.volume', { name, percent })}
          value={percent}
          oninput={(e) => {
            muted = false;
            voice.setScreenVolume(user, Number(e.currentTarget.value) / 100);
          }}
        />
        <button
          class="icon-btn"
          data-testid="screen-mute-{user}"
          aria-pressed={muted}
          aria-label={muted ? t('voice.tile.unmuteLabel', { name }) : t('voice.tile.muteLabel', { name })}
          title={muted ? t('voice.tile.unmute') : t('voice.tile.mute')}
          onclick={() => (muted = !muted)}
        >
          <Icon name={muted || voice.deafened ? 'speaker-off' : 'speaker'} size={16} />
        </button>
      {/if}
      {#if onfullall && !full}
        <button
          class="icon-btn"
          data-testid="screen-full-all"
          aria-label={t('voice.tile.allFull')}
          title={t('voice.tile.allFull')}
          onclick={onfullall}
        >
          <Icon name="tiles" size={16} />
        </button>
      {/if}
      <button
        class="icon-btn"
        data-testid="screen-full-{user}"
        aria-label={full ? t('voice.tile.leaveFull') : t('voice.tile.fullScreen')}
        title={full ? t('voice.tile.leaveFull') : t('voice.tile.fullScreen')}
        onclick={toggleFull}
      >
        <Icon name="expand" size={16} />
      </button>
      <button
        class="icon-btn"
        data-testid="screen-close-{user}"
        aria-label={t('voice.tile.stopWatchingLabel', { name })}
        title={t('voice.tile.stopWatching')}
        onclick={() => voice.watch(user, false)}
      >
        <Icon name="x" size={16} />
      </button>
    </span>
  </figcaption>
</figure>

<style>
  .tile {
    position: relative;
    margin: 0;
    min-width: 0;
    min-height: 120px;
    display: grid;
    place-items: center;
    border-radius: var(--radius);
    background: var(--surface-rail);
    overflow: hidden;
  }

  video {
    display: block;
    width: 100%;
    max-height: 36dvh;
    object-fit: contain;
  }

  /* One screen takes the width, but never crowds the conversation out. */
  .single video {
    max-height: 60dvh;
  }

  .wait {
    position: absolute;
  }

  /* Name and controls lie over the bottom of the picture while the pointer moves. */
  figcaption {
    position: absolute;
    inset: auto 0 0 0;
    display: flex;
    align-items: center;
    gap: var(--s2);
    min-height: var(--h-control);
    padding: var(--s4) var(--s3) var(--s1);
    font-size: var(--fs-s);
    color: var(--on-media);
    background: linear-gradient(transparent, var(--media-scrim));
    opacity: 0;
    transition: opacity var(--dur) var(--ease);
    container-type: inline-size;
  }

  .tile.active figcaption,
  .tile:focus-within figcaption {
    opacity: 1;
  }

  figcaption :global(.icon-btn) {
    color: var(--on-media);
  }

  .controls {
    margin-left: auto;
    display: flex;
    align-items: center;
    gap: var(--s1);
  }

  .vol {
    width: 88px;
    accent-color: var(--on-media);
  }

  /* How loud in a number, where the tile is wide enough to keep the name beside it. The slider
     says it too, to the pointer that rests on it. */
  .percent {
    display: none;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }

  @container (min-width: 440px) {
    .percent {
      display: block;
    }
  }

  /* On the full screen (alone, or with the others) the picture fills its place.
     Laid over the tile: a height in percent of a row sized by its content is no
     limit, and the picture would grow past the bottom of the screen. */
  .tile.full {
    height: 100%;
    min-height: 0;
    border-radius: 0;
    background: var(--media);
  }

  .tile.full video {
    position: absolute;
    inset: 0;
    height: 100%;
    max-height: none;
  }

  .tile.full:not(.active) {
    cursor: none;
  }
</style>
