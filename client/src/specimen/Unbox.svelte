<script lang="ts">
  // On the specimen page only: the opening of a case (components/CaseOpening.svelte) with a
  // result made up here. In the app the server has thrown the dice before anything moves
  // (components/Collection.svelte); here the browser throws them, to look at the picture.
  import CaseOpening from '../components/CaseOpening.svelte';
  import { ODDS, TIERS, TIER_COLOUR, roll, skinOf, type Item, type Tier } from '../lib/skin';

  let phase = $state<'idle' | 'opening' | 'rolling' | 'reveal'>('idle');
  let forced = $state<Tier | ''>('');
  let scene = $state<CaseOpening>();
  const busy = $derived(phase === 'opening' || phase === 'rolling');

  const about = (item: Item) => {
    const skin = skinOf(item.seed, item.tier, item.heat);
    return `${skin.finish}, pattern ${skin.seed}, heat ${item.heat.toFixed(3)}`;
  };

  function open() {
    if (busy) return;
    scene?.prime();
    void scene?.run(roll(Math.random, forced || undefined));
  }
</script>

<div class="unbox float ground">
  <CaseOpening bind:this={scene} bind:phase>
    {#snippet children(won: Item)}
      <p class="tier" data-testid="unbox-tier">
        <span class="swatch small" style:background={TIER_COLOUR[won.tier]}></span>
        {won.tier[0].toUpperCase() + won.tier.slice(1)}
      </p>
      <p class="hint selectable">{about(won)}. {ODDS[won.tier]} in 100 cases hold one of this tier.</p>
    {/snippet}
  </CaseOpening>
  <div class="foot">
    <button class="btn primary" data-testid="unbox-open" disabled={busy} onclick={open}>
      {phase === 'reveal' ? 'Open another case' : 'Open a case'}
    </button>
    <label class="hint force">
      Made up here: next is
      <select class="select" data-testid="unbox-force" bind:value={forced}>
        <option value="">by the odds</option>
        {#each TIERS as t (t)}<option value={t}>{t}</option>{/each}
      </select>
    </label>
  </div>
</div>

<style>
  .unbox {
    width: 100%;
    display: grid;
    gap: var(--s4);
    padding: var(--s4);
  }

  .tier {
    display: flex;
    align-items: center;
    gap: var(--s2);
    font-size: var(--fs-l);
  }

  .foot {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s3);
  }

  .force {
    display: flex;
    align-items: center;
    gap: var(--s2);
    margin-left: auto;
  }

  .force .select {
    width: auto;
  }
</style>
