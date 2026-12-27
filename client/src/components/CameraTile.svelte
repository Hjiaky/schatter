<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n.svelte';
  import type { ServerConn } from '../lib/server.svelte';
  import { measured } from '../lib/sizes.svelte';
  import Avatar from './Avatar.svelte';
  import CameraPicture from './CameraPicture.svelte';
  import Icon from './Icon.svelte';
  import SizeChoice from './SizeChoice.svelte';
  import SizeNote from './SizeNote.svelte';
  import Viewers from './Viewers.svelte';

  /**
   * One camera of the call: a still until it is pressed, then live until it is pressed again. Our
   * own is a mirror, with what turns it off beside it.
   */
  let { user, conn, big = false }: { user: string; conn: ServerConn; big?: boolean } = $props();

  const voice = app.voice;
  const camera = voice.camera;
  const self = $derived(user === conn.me?.id);
  const live = $derived(!!camera.watching[user]);
  const stream = $derived(camera.streams[user]);
  const still = $derived(camera.stills[user]);
  const name = $derived(conn.memberName(user));
  const speaking = $derived(!!voice.speaking[user]);

  let tile = $state<HTMLElement>();
  let full = $state(false);
  /** The first picture has come: until then the still stays. */
  let moving = $state(false);

  const play = (el: HTMLVideoElement, first: MediaStream) => {
    const show = (next: MediaStream) => {
      moving = false;
      el.srcObject = next;
      // Loaded is not painted yet: a tile that moves on the page would be black for a moment.
      if (typeof el.requestVideoFrameCallback === 'function') el.requestVideoFrameCallback(() => (moving = true));
      else el.addEventListener('playing', () => (moving = true), { once: true });
      void el.play().catch(() => {});
    };
    show(first);
    return { update: show, destroy: () => ((el.srcObject = null), (moving = false)) };
  };

  function toggleFull() {
    if (document.fullscreenElement) void document.exitFullscreen().catch(() => {});
    else void tile?.requestFullscreen?.().catch(() => {});
  }
  $effect(() => {
    const changed = () => (full = document.fullscreenElement === tile);
    document.addEventListener('fullscreenchange', changed);
    return () => document.removeEventListener('fullscreenchange', changed);
  });

  /** On a phone the picture has another side to turn to. */
  const turns = $derived(self && camera.two && matchMedia('(pointer: coarse)').matches);
</script>

{#snippet label()}
  <span class="name">
    <span class="truncate">{self ? t('voice.camera.you') : name}</span>
    {#if live}
      <span class="live" data-testid="camera-live-{user}">{t('voice.camera.live')}</span>
    {:else}
      <Icon name="camera" size={14} />
    {/if}
  </span>
{/snippet}

<figure class="tile" class:big class:full class:speaking bind:this={tile} data-testid="camera-tile-{user}" data-live={live ? 'true' : 'false'}>
  {#if self}
    <div class="picture">
      {#if camera.own}<CameraPicture stream={camera.own} />{/if}
      {@render label()}
    </div>
  {:else}
    <button
      type="button"
      class="picture"
      data-testid="camera-watch-{user}"
      aria-pressed={live}
      aria-label={live ? t('voice.camera.stop', { name }) : t('voice.camera.watch', { name })}
      title={live ? t('voice.camera.stopTip') : t('voice.camera.watchTip')}
      onclick={() => camera.watch(user, !live)}
    >
      {#if still && !moving}
        <img src={still} alt="" data-testid="camera-still-{user}" />
      {:else if !moving}
        <Avatar id={user} {name} size={big ? 66 : 40} src={conn.avatarOf(user)} bot={conn.isBot(user)} />
      {/if}
      {#if live && stream}
        <!-- svelte-ignore a11y_media_has_caption -->
        <video class:moving muted autoplay playsinline use:play={stream} use:measured={{ sizes: voice.sizes, kind: 'camera', user }}></video>
      {/if}
      {#if live && !moving}
        <span class="breath wait" aria-label={t('voice.camera.waiting')}></span>
      {/if}
      {@render label()}
    </button>
  {/if}
  <!-- Who watches is for the one who is watched; on the tiles of the others it would hide their faces. -->
  {#if self}<Viewers {user} {conn} camera />{/if}
  {#if self || live}
    <span class="controls">
      {#if turns}
        <button class="icon-btn" data-testid="camera-turn" aria-label={t('voice.camera.turn')} title={t('voice.camera.turn')} onclick={() => void camera.flip()}>
          <Icon name="turn" size={16} />
        </button>
      {/if}
      {#if self}
        <button class="icon-btn" data-testid="camera-tile-off" aria-label={t('voice.camera.off')} title={t('voice.camera.off')} onclick={() => camera.stop()}>
          <Icon name="x" size={16} />
        </button>
      {:else if big}
        <button
          class="icon-btn"
          data-testid="camera-full-{user}"
          aria-label={full ? t('voice.tile.leaveFull') : t('voice.tile.fullScreen')}
          title={full ? t('voice.tile.leaveFull') : t('voice.tile.fullScreen')}
          onclick={toggleFull}
        >
          <Icon name="expand" size={16} />
        </button>
        <SizeChoice {user} kind="camera" {name} />
      {/if}
    </span>
    {#if live && big}<SizeNote {user} kind="camera" {name} />{/if}
  {/if}
</figure>

<style>
  .tile {
    position: relative;
    flex: none;
    width: 160px;
    margin: 0;
    aspect-ratio: 16 / 9;
    border-radius: var(--radius-s);
    background: var(--media);
    overflow: hidden;
  }

  .tile.big {
    width: auto;
    min-width: 0;
    height: 100%;
    max-height: var(--tile-max);
    justify-self: stretch;
    border-radius: var(--radius);
  }

  /* Who speaks is ringed, as a face is. Over the picture: it fills the tile to its edge. */
  .tile::after {
    content: '';
    position: absolute;
    inset: 0;
    border-radius: inherit;
    box-shadow: inset 0 0 0 2px transparent;
    transition: box-shadow var(--dur) var(--ease);
    pointer-events: none;
  }

  .tile.speaking::after {
    box-shadow: inset 0 0 0 2px var(--live);
  }

  .picture {
    position: relative;
    width: 100%;
    height: 100%;
    display: grid;
    place-items: center;
    overflow: hidden;
    border-radius: inherit;
  }

  img,
  video {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: contain;
  }

  /* Under the still until its first picture is there. */
  video {
    opacity: 0;
  }

  video.moving {
    opacity: 1;
  }

  .wait {
    position: absolute;
  }

  .name {
    position: absolute;
    inset: auto 0 0;
    display: flex;
    align-items: center;
    gap: var(--s1);
    padding: var(--s3) var(--s2) var(--s1);
    font-size: var(--fs-s);
    text-align: left;
    color: var(--on-media);
    background: linear-gradient(transparent, var(--media-scrim));
  }

  .live {
    flex: none;
    margin-left: auto;
    padding: 0 var(--s1);
    border-radius: var(--radius-xs);
    background: var(--danger);
    color: var(--on-danger);
  }

  .name :global(svg) {
    margin-left: auto;
    flex: none;
  }

  /* Over the picture while the pointer is on it; on a touch screen always. */
  .controls {
    position: absolute;
    top: var(--s1);
    left: var(--s1);
    display: flex;
    gap: var(--s1);
    opacity: 0;
    transition: opacity var(--dur) var(--ease);
  }

  .controls .icon-btn {
    width: var(--h-small);
    height: var(--h-small);
    color: var(--on-media);
    background: var(--media-scrim);
  }

  .tile:hover .controls,
  .tile:focus-within .controls {
    opacity: 1;
  }

  @media (hover: none) {
    .controls {
      opacity: 1;
    }
  }

  .tile.full {
    width: 100%;
    height: 100%;
    max-height: none;
    border-radius: 0;
  }

  @media (max-width: 760px) {
    .tile:not(.big) {
      width: 128px;
    }
  }
</style>
