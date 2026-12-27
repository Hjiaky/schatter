<script lang="ts">
  import { apart as windows, mayOpen, opensAt } from '../lib/apart.svelte';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n.svelte';
  import { isolated } from '../lib/protocol';
  import type { ServerConn } from '../lib/server.svelte';
  import { MAX_VOLUME } from '../lib/settings.svelte';
  import { measured } from '../lib/sizes.svelte';
  import Icon from './Icon.svelte';
  import SizeChoice from './SizeChoice.svelte';
  import SizeNote from './SizeNote.svelte';
  import Viewers from './Viewers.svelte';

  let {
    user,
    conn,
    single,
    onfullall,
    apart = false,
  }: {
    user: string;
    conn: ServerConn;
    single: boolean;
    /** Put every watched screen on the full screen together; absent when there is only one. */
    onfullall?: () => void;
    /** It has a window to itself, whose document is not the page's. */
    apart?: boolean;
  } = $props();

  const voice = app.voice;
  const stream = $derived(voice.screens[user]);
  const hasAudio = $derived(!!voice.screenHasAudio[user]);
  const percent = $derived(Math.round(app.settings.screenVolumeOf(user) * 100));
  /** The call's, not the tile's: a screen that moves into a window of its own gets another tile. */
  const muted = $derived(!!voice.screenMuted[user]);
  const name = $derived(conn.memberName(user));
  /** What they say the screen shows: text of theirs, never markup. */
  const title = $derived(conn.voice[user]?.title);
  const caption = $derived(title ? t('voice.title.showing', { name, title: isolated(title) }) : name);

  let tile = $state<HTMLElement>();
  let video = $state<HTMLVideoElement>();
  let full = $state(false);

  // The element plays whatever stream belongs to this tile.
  $effect(() => {
    const el = video;
    const next = stream ?? null;
    if (!el || el.srcObject === next) return;
    el.srcObject = next;
    if (next) void el.play().catch(() => {});
  });

  // A browser lets a new window play no sound before it was pressed in, and stops a picture with
  // sound there. So in a window of its own the picture is silent, and the page plays the sound.
  let sound = $state.raw<HTMLAudioElement>();
  $effect(() => {
    if (!apart || !stream) return;
    const el = new Audio();
    el.srcObject = stream;
    void el.play().catch(() => {});
    sound = el;
    return () => {
      el.pause();
      el.srcObject = null;
    };
  });

  // How loud it plays is the call's business: past 100 % the sound does not come from the element.
  $effect(() => {
    const el = apart ? sound : video;
    if (el) voice.playScreen(user, el, muted);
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
    const doc = tile?.ownerDocument;
    if (doc?.fullscreenElement) void doc.exitFullscreen().catch(() => {});
    else void tile?.requestFullscreen?.().catch(() => {});
  }

  // Full when this tile is on the full screen, or the stage around it is; in whatever window it is.
  $effect(() => {
    const el = tile;
    const doc = el?.ownerDocument;
    if (!el || !doc) return;
    const changed = () => (full = !!doc.fullscreenElement?.contains(el));
    doc.addEventListener('fullscreenchange', changed);
    return () => doc.removeEventListener('fullscreenchange', changed);
  });

  function takeOut() {
    if (document.fullscreenElement) void document.exitFullscreen().catch(() => {});
    if (!windows.open(user, conn, opensAt(video?.videoWidth ?? 0, video?.videoHeight ?? 0)))
      conn.notice = t('voice.tile.apartRefused');
  }
</script>

<figure
  class="tile"
  class:single
  class:full
  class:active
  class:apart
  bind:this={tile}
  data-testid="screen-tile-{user}"
  onpointermove={wake}
  onpointerdown={wake}
  onpointerleave={() => (active = false)}
>
  <!-- svelte-ignore a11y_media_has_caption -->
  <video bind:this={video} autoplay playsinline muted={apart} ondblclick={toggleFull} use:measured={{ sizes: voice.sizes, kind: 'screen', user }}></video>
  {#if !stream}
    <span class="breath wait" aria-label={t('voice.tile.waiting')}></span>
  {/if}
  <Viewers {user} {conn} />
  <SizeNote {user} kind="screen" {name} />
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
            voice.screenMuted[user] = false;
            voice.setScreenVolume(user, Number(e.currentTarget.value) / 100);
          }}
        />
        <button
          class="icon-btn"
          data-testid="screen-mute-{user}"
          aria-pressed={muted}
          aria-label={muted ? t('voice.tile.unmuteLabel', { name }) : t('voice.tile.muteLabel', { name })}
          title={muted ? t('voice.tile.unmute') : t('voice.tile.mute')}
          onclick={() => (voice.screenMuted[user] = !muted)}
        >
          <Icon name={muted || voice.deafened ? 'speaker-off' : 'speaker'} size={16} />
        </button>
      {/if}
      <SizeChoice {user} kind="screen" {name} />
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
      {#if apart || mayOpen()}
        <button
          class="icon-btn"
          data-testid={apart ? `screen-back-${user}` : `screen-apart-${user}`}
          aria-label={apart ? t('voice.tile.back') : t('voice.tile.apart')}
          title={apart ? t('voice.tile.back') : t('voice.tile.apart')}
          onclick={() => (apart ? windows.end(user) : takeOut())}
        >
          <Icon name={apart ? 'popin' : 'popout'} size={16} />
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
  .tile.apart {
    height: 100vh;
  }

  .tile.full,
  .tile.apart {
    min-height: 0;
    border-radius: 0;
    background: var(--media);
  }

  .tile.full {
    height: 100%;
  }

  .tile.full video,
  .tile.apart video {
    position: absolute;
    inset: 0;
    height: 100%;
    max-height: none;
  }

  .tile.full:not(.active) {
    cursor: none;
  }
</style>
