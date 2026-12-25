<script lang="ts">
  import { apart } from '../lib/apart.svelte';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n.svelte';
  import ScreenTile from './ScreenTile.svelte';

  const voice = app.voice;
  // Those in windows of their own are not here.
  const users = $derived(Object.keys(voice.watching).filter((user) => !apart.has(user)));

  let stage = $state<HTMLElement>();
  const fullAll = () => void stage?.requestFullscreen?.().catch(() => {});
</script>

{#if voice.conn && users.length > 0}
  <section
    class="stage scroll"
    class:many={users.length > 1}
    bind:this={stage}
    data-testid="screen-stage"
    aria-label={t('voice.stage.label')}
  >
    {#each users as user (user)}
      <ScreenTile
        {user}
        conn={voice.conn}
        single={users.length === 1}
        onfullall={users.length > 1 ? fullAll : undefined}
      />
    {/each}
  </section>
{/if}

<style>
  .stage {
    flex: none;
    display: grid;
    gap: var(--s4);
    max-height: 72dvh;
    padding: 0 var(--s5) var(--s2);
    animation: settle var(--dur) var(--ease);
  }

  .stage.many {
    grid-template-columns: repeat(auto-fit, minmax(min(280px, 100%), 1fr));
  }

  .stage:fullscreen {
    max-height: none;
    padding: 0;
    gap: var(--s1);
    grid-auto-rows: minmax(0, 1fr);
    background: var(--media);
  }

  @media (max-width: 760px) {
    .stage {
      padding: 0 var(--s4) var(--s2);
    }
  }
</style>
