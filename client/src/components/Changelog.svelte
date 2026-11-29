<script lang="ts">
  // The patch notes, newest first, under Settings → About. The file is the one at the top of
  // the repository, bundled when the client is built; it is shown as text with the inline marks
  // of messages, never as HTML. The version running is marked and open; the others are folded.
  import notesText from '../../../CHANGELOG.md?raw';
  import { parseChangelog, releaseIndex } from '../lib/changelog';
  import { parseInline, type Inline } from '../lib/markup';
  import { t } from '../lib/i18n.svelte';

  /** The desktop app's version, which the notes count by; none in the browser. */
  let { desktopVersion }: { desktopVersion?: string } = $props();

  const releases = parseChangelog(notesText);
  // In the browser the page is the build these notes came with: everything in them, the
  // newest entry included. In the app, the app's own version.
  const current = $derived(desktopVersion ? releaseIndex(releases, desktopVersion) : releases.length ? 0 : -1);
</script>

{#snippet inline(nodes: Inline[])}{#each nodes as n, i (i)}{#if n.t === 'text'}{n.text}{:else if n.t === 'code'}<code
        >{n.text}</code
      >{:else if n.t === 'link'}<a href={n.href} target="_blank" rel="noopener noreferrer">{n.text}</a
      >{:else if n.t === 'b'}<strong>{@render inline(n.c)}</strong>{:else if n.t === 'i'}<em
        >{@render inline(n.c)}</em
      >{:else if n.t === 'spoiler'}{@render inline(n.c)}{/if}{/each}{/snippet}

{#if releases.length}
  <div class="releases" data-testid="changelog">
    {#each releases as r, i (i)}
      <details class="release" class:current={i === current} open={i === current} data-testid="changelog-{r.version}">
        <summary>
          <span class="version">{r.unreleased ? t('settings.about.unreleased') : r.version}</span>
          {#if r.date}<span class="date">{r.date}</span>{/if}
          {#if i === current}<span class="badge" data-testid="changelog-current">{t('settings.about.current')}</span>{/if}
        </summary>
        <div class="body">
          {#each r.groups as g, j (j)}
            {#if g.title}<h4>{@render inline(parseInline(g.title))}</h4>{/if}
            {#each g.notes as note, k (k)}<p>{@render inline(parseInline(note))}</p>{/each}
            {#if g.items.length}
              <ul>
                {#each g.items as item, k (k)}<li>{@render inline(parseInline(item))}</li>{/each}
              </ul>
            {/if}
          {/each}
        </div>
      </details>
    {/each}
  </div>
{/if}

<style>
  .releases {
    display: grid;
    gap: var(--s2);
  }

  .release {
    border-radius: var(--radius-s);
    background: var(--fill);
  }

  /* Marked like a message that names you. */
  .release.current {
    background: var(--accent-soft);
    box-shadow: inset 3px 0 0 var(--accent);
  }

  summary {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    gap: var(--s2);
    padding: var(--s2) var(--s3);
    cursor: pointer;
    color: var(--text);
  }

  .version {
    font-weight: var(--w-strong);
  }

  .date {
    font-size: var(--fs-s);
    color: var(--text-2);
  }

  .badge {
    padding: 0 var(--s2);
    border-radius: var(--radius-full);
    font-size: var(--fs-s);
    background: var(--accent);
    color: var(--on-accent);
  }

  .body {
    display: grid;
    gap: var(--s2);
    padding: 0 var(--s3) var(--s3);
    font-size: var(--fs-s);
    color: var(--text-2);
    overflow-wrap: anywhere;
  }

  h4 {
    margin-top: var(--s1);
    font-size: var(--fs-s);
    font-weight: var(--w-strong);
    color: var(--text);
  }

  p,
  ul {
    margin: 0;
  }

  ul {
    display: grid;
    gap: var(--s1);
    padding-left: var(--s4);
  }

  code {
    font-family: var(--mono);
  }
</style>
