<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { TALKING, faceOf, hueOf, initials } from '../lib/util';

  let {
    id,
    name,
    size = 36,
    speaking = false,
    dim = false,
    src,
  }: {
    id: string;
    name: string;
    size?: number;
    speaking?: boolean;
    dim?: boolean;
    /** Their picture; without one, or if it does not load, a face shows, or the initials where faces are switched off. */
    src?: string;
  } = $props();

  let broken = $state<string>();

  // Without a picture a small face stands for the person, and its mouth
  // moves while they speak. It follows that they speak, not what they say.
  const face = $derived(app.settings.data.faces && !(src && broken !== src));
  let frame = $state(-1);
  $effect(() => {
    if (!speaking || !face || app.settings.data.lessMotion) return;
    frame = 0;
    const timer = setInterval(() => (frame = (frame + 1) % TALKING.length), 130);
    return () => {
      clearInterval(timer);
      frame = -1;
    };
  });

  // Keep to earth, moss and water tones (hue 20-200) so avatars sit in the palette.
  const hue = $derived(20 + Math.round(hueOf(id) / 2));
</script>

<span
  class="avatar"
  class:speaking
  class:dim
  class:face
  data-face={face ? faceOf(id, frame < 0 ? '_' : TALKING[frame]) : undefined}
  style:--h={hue}
  style:width="{size}px"
  style:height="{size}px"
  style:font-size="{Math.max(10, Math.round(size * 0.38))}px"
  aria-hidden="true"
>
  {#if src && broken !== src}
    <img {src} alt="" loading="lazy" draggable="false" onerror={() => (broken = src)} />
  {:else if face}
    {faceOf(id, frame < 0 ? '_' : TALKING[frame])}
  {:else}
    {initials(name)}
  {/if}
</span>

<style>
  .avatar {
    display: inline-grid;
    place-items: center;
    flex: none;
    border-radius: 50%;
    background: hsl(var(--h) 16% 42%);
    color: var(--on-media);
    font-weight: var(--w-strong);
    user-select: none;
    outline: 2px solid transparent;
    outline-offset: 2px;
    transition:
      outline-color var(--dur) var(--ease),
      opacity var(--dur) var(--ease);
  }

  img {
    width: 100%;
    height: 100%;
    border-radius: 50%;
    object-fit: cover;
  }

  /* Three signs side by side need a little less room each than two letters. */
  .avatar.face {
    font-size: 0.9em;
    letter-spacing: -0.04em;
    white-space: nowrap;
  }

  .avatar.speaking {
    outline-color: var(--accent);
  }

  .avatar.dim {
    opacity: 0.45;
  }
</style>
