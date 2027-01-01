<script lang="ts">
  // A person's card: who they are, what they are doing, and what one does most with them.
  // What it says and does is its caller's (PersonCard.svelte, the one card of the app). Behind the top is a picture of their choosing, or
  // the one their key works out to (lib/skin.ts). The picture carries no writing, so no picture
  // can make the card unreadable.
  import { onDestroy, type Snippet } from 'svelte';
  import type { Tier } from '../lib/skin';
  import SkinBand from './SkinBand.svelte';
  import Avatar from './Avatar.svelte';
  import { cssColour } from '../lib/colour';
  import { t } from '../lib/i18n.svelte';
  import { copyText } from '../lib/util';
  import Icon from './Icon.svelte';

  let {
    id,
    name,
    key,
    fullKey,
    src,
    bot = false,
    background,
    tier,
    heat,
    seed,
    role,
    groups = [],
    status,
    live = false,
    speaking = false,
    away = false,
    contact,
    savedAs,
    actions,
    extra,
  }: {
    id: string;
    name: string;
    /** Their identity key, shortened. */
    key: string;
    /** The whole key, for whoever rests on the short one, and to be copied. */
    fullKey?: string;
    /** Their picture. */
    src?: string;
    /** A program and not a person. */
    bot?: boolean;
    /** The picture they chose for their card; without one, the one their key works out to. */
    background?: string;
    /** The picture out of a case that they wear: its seed, tier and heat. Without one, their key's. */
    seed?: string;
    tier?: Tier;
    heat?: number;
    role?: string;
    groups?: { name: string; color: string | null }[];
    /** What they are doing, in a line. */
    status: string;
    /** That line is about now: in a call, speaking, sharing. */
    live?: boolean;
    speaking?: boolean;
    away?: boolean;
    /** Whether whoever looks saved them as a contact; undefined where nobody can (one's own card). */
    contact?: boolean;
    /** The name they were saved with, where it is another now. */
    savedAs?: string;
    actions?: Snippet;
    extra?: Snippet;
  } = $props();

  // The whole key is copied from beside the short one, and the button says so for a moment.
  let copied = $state(false);
  let said: ReturnType<typeof setTimeout> | undefined;
  async function copy() {
    if (!fullKey || !(await copyText(fullKey))) return;
    copied = true;
    clearTimeout(said);
    said = setTimeout(() => (copied = false), 1600);
  }
  $effect(() => {
    void fullKey;
    copied = false;
  });
  onDestroy(() => clearTimeout(said));

  const picture = $derived(background ? `url(${JSON.stringify(background)})` : undefined);
</script>

<article class="float ground card" aria-label={name}>
  <div class="band" style:background-image={picture}>
    {#if !background}<SkinBand seed={seed ?? id} {tier} {heat} />{/if}
  </div>
  <header>
    <span class="disc rides">
      <Avatar {id} {name} size={64} {src} {bot} {speaking} dim={away} />
    </span>
    <div class="who">
      <!-- The check has a place at the card's edge that is kept free without one too: no name
           reaches it, so what stands there is the app's word and not the name's. -->
      <div class="name" class:marked={contact !== undefined}>
        <h3 class="truncate selectable">{name}</h3>
        {#if contact}
          <span class="contact" role="img" data-testid="card-contact" aria-label={t('people.contact')} title={t('people.contact')}>
            <Icon name="check" size={12} />
          </span>
        {/if}
      </div>
      {#if savedAs}<p class="hint truncate" data-testid="card-saved-as" title={t('people.contactAs', { name: savedAs })}>{t('people.contactAs', { name: savedAs })}</p>{/if}
      <p class="hint key">
        <span class="short">
          <span class="mono" title={fullKey} data-testid="card-key">{key}</span>
          {#if fullKey}
            <!-- Not on the way of Tab, which starts at what one does with them: the menu has the same. -->
            <button class="copy" tabindex="-1" class:copied data-testid="card-key-copy" aria-label={t(copied ? 'common.copied' : 'people.copyIdentity')} title={t(copied ? 'common.copied' : 'people.copyIdentity')} onclick={copy}>
              <Icon name={copied ? 'check' : 'copy'} size={14} />
            </button>
          {/if}
        </span>
        {#if bot}<span data-testid="card-bot">{t('people.bot')}</span>{/if}
        {#if role}<span>{role}</span>{/if}
        {#each groups as g (g.name)}
          <span class="swatch small" title={g.name} style:background={cssColour(g.color)}></span>
        {/each}
      </p>
    </div>
  </header>
  <p class="status" class:live data-testid="card-status">{status}</p>
  {#if actions}
    <div class="actions">{@render actions()}</div>
  {/if}
  {#if extra}{@render extra()}{/if}
</article>

<style>
  .card {
    width: min(300px, calc(100vw - 2 * var(--s2)));
    display: grid;
    /* One column, as wide as the card and no wider: a row of buttons too long for it gives
       way, and nothing after it runs out under the padding. */
    grid-template-columns: minmax(0, 1fr);
    gap: var(--s3);
    padding: var(--s4);
    overflow: hidden;
  }

  /* The picture runs to the card's edges, and the disc rides its lower edge (L6). */
  .band {
    height: 96px;
    margin: calc(-1 * var(--s4)) calc(-1 * var(--s4)) 0;
    background-color: var(--surface-rail);
    background-size: cover;
    background-position: center;
  }

  /* Half of the disc is on the picture; the name starts under it, never on it. */
  header {
    /* Over the picture, which is a layer of its own. */
    position: relative;
    display: flex;
    align-items: flex-start;
    gap: var(--s3);
    min-width: 0;
    margin-top: calc(-1 * var(--s3) - 32px);
  }

  .who {
    flex: 1;
    min-width: 0;
    display: grid;
    gap: 2px;
    margin-top: calc(32px + var(--s1));
  }

  .disc {
    flex: none;
    display: grid;
    border-radius: 50%;
    background: var(--surface);
  }

  h3 {
    margin: 0;
    font-size: var(--fs-l);
    font-weight: var(--w-strong);
    line-height: 1.3;
  }

  .name.marked {
    display: grid;
    grid-template-columns: minmax(0, 1fr) var(--h-count);
    align-items: center;
    gap: var(--s2);
  }

  .contact {
    display: grid;
    place-items: center;
    height: var(--h-count);
    border-radius: 50%;
    color: var(--on-accent);
    background: var(--accent);
  }

  /* What does not fit beside the key goes under it; the key itself stays in one line. */
  .key {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0 var(--s2);
  }

  .short {
    display: flex;
    align-items: center;
    gap: var(--s1);
    white-space: nowrap;
  }

  /* Quiet until it is pointed at: the key is what is read here. */
  .copy {
    display: grid;
    place-items: center;
    flex: none;
    width: 24px;
    height: 24px;
    margin-block: -2px;
    border-radius: var(--radius-s);
    color: var(--text-3);
    transition:
      color var(--dur) var(--ease),
      background var(--dur) var(--ease);
  }

  .copy:hover {
    color: var(--text);
    background: var(--fill);
  }

  .copy.copied {
    color: var(--accent);
  }

  .mono {
    font-family: var(--mono);
  }

  .status {
    color: var(--text-2);
  }

  .status.live {
    color: var(--live);
  }

  .actions {
    display: flex;
    gap: var(--s2);
  }

  /* The buttons share the row evenly and give way before the card does; a word too long for
     its share is cut by whoever wraps it in .truncate (PersonCard.svelte). */
  .actions :global(.btn) {
    flex: 1 1 0;
    min-width: 0;
    padding: 0 var(--s2);
  }

  .actions :global(.icon-btn) {
    width: var(--h-control);
    height: var(--h-control);
  }
</style>
