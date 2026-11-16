<script lang="ts">
  import { hueOf, initials } from '../lib/util';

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
    /** Their picture; without one, or if it does not load, the initials show. */
    src?: string;
  } = $props();

  let broken = $state<string>();

  // Keep to earth, moss and water tones (hue 20-200) so avatars sit in the palette.
  const hue = $derived(20 + Math.round(hueOf(id) / 2));
</script>

<span
  class="avatar"
  class:speaking
  class:dim
  style:--h={hue}
  style:width="{size}px"
  style:height="{size}px"
  style:font-size="{Math.max(10, Math.round(size * 0.38))}px"
  aria-hidden="true"
>
  {#if src && broken !== src}
    <img {src} alt="" loading="lazy" draggable="false" onerror={() => (broken = src)} />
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
    color: #f3efe6;
    font-weight: 500;
    user-select: none;
    outline: 2px solid transparent;
    outline-offset: 2px;
    transition:
      outline-color 0.14s var(--ease),
      opacity 0.14s var(--ease);
  }

  img {
    width: 100%;
    height: 100%;
    border-radius: 50%;
    object-fit: cover;
  }

  .avatar.speaking {
    outline-color: var(--accent);
  }

  .avatar.dim {
    opacity: 0.45;
  }
</style>
