<script lang="ts">
  import type { Snippet } from 'svelte';
  import { parts, type Key, type Params } from '../lib/i18n.svelte';

  // A translated sentence with markup inside it. The text names the places:
  //   'Read <link>the rules</link> before you write.'
  // and the caller says what stands there, as a snippet of the same name that gets the words:
  //   <T k="chat.rules">{#snippet link(words)}<a href="/rules">{words}</a>{/snippet}</T>
  // So a translator can move the link within the sentence, and no text is ever read as HTML.
  // A tag nobody gave a snippet for is shown as its plain words.
  let { k, params, ...snippets }: { k: Key; params?: Params } & Record<string, unknown> = $props();

  const pieces = $derived(parts(k, params));
  const snippet = (tag: string) => snippets[tag] as Snippet<[string]> | undefined;
</script>

{#each pieces as piece, i (i)}{@const draw = piece.tag ? snippet(piece.tag) : undefined}{#if draw}{@render draw(piece.text)}{:else}{piece.text}{/if}{/each}
