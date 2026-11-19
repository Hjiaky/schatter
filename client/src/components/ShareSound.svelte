<script lang="ts">
  import { app } from '../lib/app.svelte';
  import Term from './Term.svelte';

  // Which programs a share carries the sound of. Only where the desktop app can tell them apart
  // (Linux with PipeWire); everywhere else this shows nothing.
  const desktop = window.schatterDesktop;
  const voice = app.voice;
  let playing = $state<{ name: string; title: string }[] | null>(null);

  $effect(() => {
    const ask = desktop?.shareSources;
    if (!ask) return;
    let shown = true;
    const read = async () => {
      const list = await ask().catch(() => null);
      if (shown) playing = list;
    };
    void read();
    // Programs come and go while this is open.
    const timer = setInterval(read, 2000);
    return () => {
      shown = false;
      clearInterval(timer);
    };
  });

  const pick = $derived(app.settings.data.shareSound);
  // A program picked earlier stays in the list while it is quiet, so that it can be let go.
  const rows = $derived([
    ...(playing ?? []),
    ...(pick ?? []).filter((name) => !playing?.some((p) => p.name === name)).map((name) => ({ name, title: 'not playing now' })),
  ]);

  function toggle(name: string, on: boolean) {
    const rest = (pick ?? []).filter((n) => n !== name);
    voice.setShareSound(on ? [...rest, name] : rest);
  }
</script>

{#if playing}
  <div class="sound" data-testid="share-sound">
    <span class="label">
      <Term tip="Viewers hear these programs along with the picture. Your voice is sent as always and is not part of this.">With sound from</Term>
    </span>
    <label class="row">
      <input
        type="checkbox"
        data-testid="share-sound-all"
        checked={pick === null}
        onchange={(e) => voice.setShareSound(e.currentTarget.checked ? null : [])}
      />
      <span>Every program</span>
    </label>
    {#if pick !== null}
      {#each rows as row (row.name)}
        <label class="row">
          <input
            type="checkbox"
            data-testid="share-sound-{row.name}"
            checked={pick.includes(row.name)}
            onchange={(e) => toggle(row.name, e.currentTarget.checked)}
          />
          <span class="truncate">{row.name}{row.title ? ` · ${row.title}` : ''}</span>
        </label>
      {:else}
        <span class="hint">Nothing is playing right now. A program appears here once it makes a sound.</span>
      {/each}
    {/if}
  </div>
{/if}

<style>
  .sound {
    display: grid;
    gap: var(--s2);
    min-width: 0;
  }

  /* As the checkboxes of the settings. */
  .row {
    display: flex;
    align-items: center;
    gap: var(--s3);
    min-width: 0;
    min-height: var(--h-icon);
    color: var(--text-2);
    cursor: pointer;
  }

  .row input {
    flex: none;
    width: 16px;
    height: 16px;
    margin: 0;
    accent-color: var(--accent);
  }
</style>
