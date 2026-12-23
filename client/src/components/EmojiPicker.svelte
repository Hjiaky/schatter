<script lang="ts">
  import { autofocus, dismissable } from '../lib/actions';
  import { loadJson, saveJson } from '../lib/util';
  import { t, type Key } from '../lib/i18n.svelte';

  // `opener` is the button that opened the picker: a press on it is left to that button.
  let {
    onpick,
    onclose,
    opener,
  }: { onpick: (emoji: string) => void; onclose: () => void; opener?: Element | null } = $props();

  type Group = { name: string; items: [string, string][] };
  const RECENT_KEY = 'schatter.emoji';
  const QUICK = ['👍', '❤️', '😂', '🎉', '😮', '😢', '🙏', '👀'];
  // The category names of the emoji data, in English, and the words for them.
  const CATEGORY: Record<string, Key> = {
    'Smileys & Emotion': 'chat.emoji.group.smileys',
    'People & Body': 'chat.emoji.group.people',
    'Animals & Nature': 'chat.emoji.group.animals',
    'Food & Drink': 'chat.emoji.group.food',
    'Travel & Places': 'chat.emoji.group.travel',
    Activities: 'chat.emoji.group.activities',
    Objects: 'chat.emoji.group.objects',
    Symbols: 'chat.emoji.group.symbols',
    Flags: 'chat.emoji.group.flags',
  };
  const category = (name: string) => (CATEGORY[name] ? t(CATEGORY[name]) : name);

  // The list is its own chunk, loaded when a picker is first opened.
  let groups = $state<Group[]>([]);
  void import('../data/emoji.json').then((m) => (groups = m.default as Group[]));

  let query = $state('');
  const recent = loadJson<string[]>(RECENT_KEY, []);
  const top = [...recent, ...QUICK.filter((e) => !recent.includes(e))].slice(0, 16);

  const found = $derived.by(() => {
    const words = query.toLowerCase().split(/\s+/).filter(Boolean);
    if (words.length === 0) return null;
    return groups
      .flatMap((g) => g.items)
      // The names have capitals ("Santa Claus", "flag: Germany"); the words do not.
      .filter(([, name]) => {
        const low = name.toLowerCase();
        return words.every((w) => low.includes(w));
      })
      .slice(0, 120);
  });

  // Beside the button it was opened with, as the native client opens it: above it with their
  // right edges in line, below it where there is no room above, never past the window. Where
  // that button is gone or out of sight, at the foot on the right as before.
  const GAP = 4;
  const EDGE = 8;
  let box = $state<HTMLDivElement>();
  let at = $state<{ left: number; top: number } | null>(null);
  function place() {
    if (!box) return;
    const a = opener?.isConnected ? opener.getBoundingClientRect() : null;
    const w = window.innerWidth;
    const h = window.innerHeight;
    if (!a || a.bottom <= 0 || a.top >= h || (a.width === 0 && a.height === 0)) {
      at = null;
      return;
    }
    const b = box.getBoundingClientRect();
    const fit = (v: number, size: number, room: number) => Math.max(EDGE, Math.min(v, room - size - EDGE));
    const top = a.top - GAP - b.height >= EDGE ? a.top - GAP - b.height : a.bottom + GAP;
    at = { left: fit(a.right - b.width, b.width, w), top: fit(top, b.height, h) };
  }
  $effect(() => {
    void opener;
    place();
    addEventListener('resize', place);
    addEventListener('scroll', place, true);
    return () => {
      removeEventListener('resize', place);
      removeEventListener('scroll', place, true);
    };
  });

  function pick(emoji: string) {
    saveJson(RECENT_KEY, [emoji, ...recent.filter((e) => e !== emoji)].slice(0, 16));
    onpick(emoji);
  }
</script>

{#snippet grid(items: [string, string][])}
  <div class="grid">
    {#each items as [emoji, name] (emoji)}
      <button title={name} aria-label={name} onclick={() => pick(emoji)}>{emoji}</button>
    {/each}
  </div>
{/snippet}

<div
  bind:this={box}
  class="picker float ground"
  class:anchored={at}
  style:left={at ? `${at.left}px` : null}
  style:top={at ? `${at.top}px` : null}
  role="dialog" aria-label={t('chat.emoji.choose')} data-testid="emoji-picker" use:dismissable={{ close: onclose, opener }}>
  <input
    class="input"
    type="search"
    placeholder={t('chat.emoji.search')}
    aria-label={t('chat.emoji.search')}
    data-testid="emoji-search"
    autocomplete="off"
    bind:value={query}
    use:autofocus
  />
  <div class="list scroll">
    {#if found}
      {@render grid(found)}
      {#if found.length === 0}<p class="hint">{t('chat.emoji.none')}</p>{/if}
    {:else}
      {@render grid(top.map((e) => [e, e]))}
      {#each groups as g (g.name)}
        <p class="label">{category(g.name)}</p>
        {@render grid(g.items)}
      {/each}
    {/if}
  </div>
</div>

<style>
  .picker {
    position: fixed;
    right: var(--s5);
    bottom: 96px;
    z-index: var(--z-float);
    width: min(352px, calc(100vw - 2 * var(--s3)));
    height: min(400px, 60vh);
    display: flex;
    flex-direction: column;
    gap: var(--s2);
    padding: var(--s3);
  }

  .picker.anchored {
    right: auto;
    bottom: auto;
  }

  .list {
    flex: 1;
    min-height: 0;
  }

  .label {
    padding: var(--s3) 0 var(--s1);
  }

  .grid {
    display: grid;
    grid-template-columns: repeat(8, 1fr);
  }

  .grid button {
    aspect-ratio: 1;
    border-radius: var(--radius-xs);
    font-size: var(--emoji);
    line-height: 1;
  }

  .grid button:hover,
  .grid button:focus-visible {
    background: var(--fill);
  }

  @media (max-width: 760px) {
    .picker {
      right: var(--s3);
    }
  }
</style>
