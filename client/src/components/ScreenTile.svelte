<script lang="ts">
  import { app } from '../lib/app.svelte';
  import type { ServerConn } from '../lib/server.svelte';
  import Icon from './Icon.svelte';

  let { user, conn, single }: { user: string; conn: ServerConn; single: boolean } = $props();

  const voice = app.voice;
  const stream = $derived(voice.screens[user]);
  const hasAudio = $derived(!!voice.screenHasAudio[user]);
  const volume = $derived(app.settings.screenVolumeOf(user));
  const name = $derived(conn.memberName(user));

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

  // Deafening silences shared sound as well as voices.
  $effect(() => {
    if (!video) return;
    video.muted = muted || voice.deafened;
    video.volume = volume;
  });

  function toggleFull() {
    if (document.fullscreenElement) void document.exitFullscreen().catch(() => {});
    else void tile?.requestFullscreen?.().catch(() => {});
  }
</script>

<svelte:document onfullscreenchange={() => (full = document.fullscreenElement === tile)} />

<figure class="tile" class:single class:full bind:this={tile} data-testid="screen-tile-{user}">
  <div class="frame">
    <!-- svelte-ignore a11y_media_has_caption -->
    <video bind:this={video} autoplay playsinline ondblclick={toggleFull}></video>
    {#if !stream}
      <span class="breath wait" aria-label="Waiting for the screen"></span>
    {/if}
  </div>
  <figcaption>
    <span class="truncate">{name}</span>
    <span class="controls">
      {#if hasAudio}
        <input
          class="vol"
          type="range"
          min="0"
          max="100"
          step="1"
          aria-label="Volume of the screen of {name}"
          value={Math.round(volume * 100)}
          oninput={(e) => {
            muted = false;
            voice.setScreenVolume(user, Number(e.currentTarget.value) / 100);
          }}
        />
        <button
          class="icon-btn"
          data-testid="screen-mute-{user}"
          aria-pressed={muted}
          aria-label={muted ? `Unmute the screen of ${name}` : `Mute the screen of ${name}`}
          title={muted ? 'Unmute' : 'Mute'}
          onclick={() => (muted = !muted)}
        >
          <Icon name={muted || voice.deafened ? 'speaker-off' : 'speaker'} size={16} />
        </button>
      {/if}
      <button
        class="icon-btn"
        data-testid="screen-full-{user}"
        aria-label={full ? 'Leave full screen' : 'Full screen'}
        title={full ? 'Leave full screen' : 'Full screen'}
        onclick={toggleFull}
      >
        <Icon name="expand" size={16} />
      </button>
      <button
        class="icon-btn"
        data-testid="screen-close-{user}"
        aria-label="Stop watching the screen of {name}"
        title="Stop watching"
        onclick={() => voice.watch(user, false)}
      >
        <Icon name="x" size={16} />
      </button>
    </span>
  </figcaption>
</figure>

<style>
  .tile {
    margin: 0;
    min-width: 0;
    display: grid;
    gap: var(--s1);
  }

  .frame {
    position: relative;
    display: grid;
    place-items: center;
    min-height: 120px;
    border-radius: var(--radius);
    background: var(--bg-0);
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

  figcaption {
    display: flex;
    align-items: center;
    gap: var(--s2);
    min-height: 32px;
    font-size: var(--fs-s);
    color: var(--text-2);
  }

  .controls {
    margin-left: auto;
    display: flex;
    align-items: center;
    gap: var(--s1);
    opacity: 0;
    transition: opacity 0.14s var(--ease);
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

  .vol {
    width: 88px;
    accent-color: var(--accent);
  }

  .tile:fullscreen {
    grid-template-rows: minmax(0, 1fr) auto;
    padding: var(--s2) var(--s4);
    background: var(--bg-0);
  }

  .tile:fullscreen .frame {
    border-radius: 0;
    min-height: 0;
  }

  /* Laid over the frame: `height: 100%` of a grid row sized by its content
     is no limit, and the picture then grew past the bottom of the screen. */
  .tile:fullscreen video {
    position: absolute;
    inset: 0;
    height: 100%;
    max-height: none;
  }
</style>
