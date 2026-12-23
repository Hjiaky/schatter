<script lang="ts">
  import { linkLabel, parseMarkup, type Inline } from '../lib/markup';
  import { copyText } from '../lib/util';
  import { t } from '../lib/i18n.svelte';
  import { person } from '../lib/people.svelte';
  import type { ServerConn } from '../lib/server.svelte';

  // Shows message text with its formatting. Everything is rendered as
  // elements and text nodes, so nothing in a message can become markup.
  // With `conn`, whoever is mentioned opens their card on a click (lib/people.svelte.ts).
  // A link is drawn left to right and apart from the text around it (`dir="ltr"` isolates it),
  // so a direction control before it cannot draw one address as another; its host is shown as
  // the browser goes to it (linkLabel).
  let { content, nameOf, me, conn }: { content: string; nameOf?: (id: string) => string; me?: string; conn?: ServerConn } = $props();

  const blocks = $derived(parseMarkup(content));
  let shown = $state<Record<string, boolean>>({});
  let copied = $state(-1);

  async function copy(text: string, i: number) {
    if (await copyText(text)) copied = i;
  }
</script>

{#snippet inline(nodes: Inline[], path: string)}{#each nodes as n, i}{#if n.t === 'text'}{n.text}{:else if n.t === 'link'}<a
        href={n.href}
        title={n.href}
        dir="ltr"
        target="_blank"
        rel="noopener noreferrer nofollow">{linkLabel(n.text)}</a
      >{:else if n.t === 'code'}<code>{n.text}</code>{:else if n.t === 'mention'}<span
        class="at"
        class:me={n.id === me}
        class:person={!!conn}
        use:person={conn ? { conn, id: n.id, hover: false } : null}>@{nameOf ? nameOf(n.id) : n.id.slice(0, 8)}</span
      >{:else if n.t === 'b'}<strong
        >{@render inline(n.c, `${path}.${i}`)}</strong
      >{:else if n.t === 'i'}<em>{@render inline(n.c, `${path}.${i}`)}</em>{:else}<span
        class="spoiler"
        class:shown={shown[`${path}.${i}`]}
        role="button"
        tabindex="0"
        aria-label={shown[`${path}.${i}`] ? undefined : t('chat.spoiler.press')}
        onclick={() => (shown[`${path}.${i}`] = true)}
        onkeydown={(e) => {
          if (e.key === 'Enter' || e.key === ' ') shown[`${path}.${i}`] = true;
        }}><span aria-hidden={!shown[`${path}.${i}`]}>{@render inline(n.c, `${path}.${i}`)}</span></span
      >{/if}{/each}{/snippet}

{#each blocks as b, i}
  {#if b.t === 'pre'}
    <div class="pre">
      <pre><code>{b.text}</code></pre>
      <button class="copy" onclick={() => copy(b.text, i)}>{copied === i ? t('common.copied') : t('common.copy')}</button>
    </div>
  {:else if b.t === 'quote'}
    <blockquote>{@render inline(b.c, String(i))}</blockquote>
  {:else}
    <div class="p">{@render inline(b.c, String(i))}</div>
  {/if}
{/each}

<style>
  .p,
  blockquote {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  blockquote {
    margin: 2px 0;
    padding-left: var(--s3);
    border-left: 3px solid var(--fill);
    color: var(--text-2);
  }

  code {
    font-family: var(--mono, ui-monospace, monospace);
    font-size: 0.92em;
    padding: 1px 4px;
    border-radius: var(--radius-xs);
    background: var(--fill);
  }

  .pre {
    position: relative;
    margin: var(--s1) 0;
  }

  pre {
    margin: 0;
    padding: var(--s3);
    border-radius: var(--radius-s);
    background: var(--fill);
    overflow-x: auto;
  }

  pre code {
    padding: 0;
    background: none;
    white-space: pre;
  }

  .copy {
    -webkit-user-select: none;
    user-select: none;
    position: absolute;
    top: var(--s1);
    right: var(--s1);
    padding: 2px var(--s2);
    border-radius: var(--radius-xs);
    font-size: var(--fs-s);
    color: var(--text-2);
    background: var(--surface);
    opacity: 0;
  }

  .pre:hover .copy,
  .copy:focus-visible {
    opacity: 1;
  }

  .at {
    /* A name that turns the writing direction around keeps that to itself. */
    unicode-bidi: isolate;
    padding: 0 3px;
    border-radius: var(--radius-xs);
    background: var(--fill);
    font-weight: var(--w-strong);
  }

  .at.person {
    cursor: pointer;
  }

  .at.me {
    background: var(--accent-soft);
  }

  .spoiler {
    border-radius: var(--radius-xs);
    background: var(--text-3);
    cursor: pointer;
  }

  .spoiler > span {
    visibility: hidden;
  }

  .spoiler.shown {
    background: var(--fill);
    cursor: auto;
  }

  .spoiler.shown > span {
    visibility: visible;
  }
</style>
