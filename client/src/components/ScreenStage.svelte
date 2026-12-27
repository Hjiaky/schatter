<script lang="ts">
  import { apart } from '../lib/apart.svelte';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n.svelte';
  import CameraTile from './CameraTile.svelte';
  import ScreenTile from './ScreenTile.svelte';

  // What a call has to look at, above whatever is being read: the screens one watches, large, and
  // under them everyone whose camera is on, small. With no screen there, the cameras that are
  // watched live take its place.
  const voice = app.voice;
  const camera = voice.camera;
  // Those in windows of their own are not here.
  const screens = $derived(Object.keys(voice.watching).filter((user) => !apart.has(user)));
  const cameras = $derived(camera.users);
  const large = $derived(screens.length ? [] : cameras.filter((user) => camera.watching[user]));
  // Beside a screen, the live ones come first among the small ones, after our own.
  const small = $derived.by(() => {
    const rest = cameras.filter((user) => !large.includes(user));
    const rank = (user: string) => (user === voice.conn?.me?.id ? 0 : camera.watching[user] ? 1 : 2);
    return [...rest].sort((a, b) => rank(a) - rank(b));
  });
  /** As square as the many come: 1, 2, 2 × 2, 3 × 2, 3 × 3. */
  const columns = $derived(Math.ceil(Math.sqrt(large.length)));
  const rows = $derived(Math.ceil(large.length / Math.max(1, columns)));

  let stage = $state<HTMLElement>();
  const fullAll = () => void stage?.requestFullscreen?.().catch(() => {});
</script>

{#if voice.conn && (screens.length > 0 || cameras.length > 0)}
  <section
    class="stage scroll"
    bind:this={stage}
    data-testid="screen-stage"
    aria-label={screens.length ? t('voice.stage.label') : t('voice.camera.label')}
  >
    {#if screens.length}
      <div class="screens" class:many={screens.length > 1}>
        {#each screens as user (user)}
          <ScreenTile {user} conn={voice.conn} single={screens.length === 1} onfullall={screens.length > 1 ? fullAll : undefined} />
        {/each}
      </div>
    {:else if large.length}
      <div class="cameras" class:two={large.length === 2} class:three={columns > 2} style:--columns={columns} style:--rows={rows} data-testid="cameras-large">
        {#each large as user (user)}
          <CameraTile {user} conn={voice.conn} big />
        {/each}
      </div>
    {/if}
    {#if small.length}
      <div class="strip scroll" data-testid="cameras-small">
        {#each small as user (user)}
          <CameraTile {user} conn={voice.conn} />
        {/each}
      </div>
    {/if}
  </section>
{/if}

<style>
  .stage {
    flex: none;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--s2);
    max-height: 72dvh;
    padding: 0 var(--s5) var(--s2);
    animation: settle var(--dur) var(--ease);
  }

  .screens {
    display: grid;
    gap: var(--s4);
    min-height: 0;
  }

  .screens.many {
    grid-template-columns: repeat(auto-fit, minmax(min(280px, 100%), 1fr));
  }

  /* However many there are, they take the height of one: what is written below stays in sight. */
  .cameras {
    --tile-max: calc(56dvh / var(--rows));
    display: grid;
    grid-template-columns: repeat(var(--columns), minmax(0, 1fr));
    gap: var(--s2);
  }

  .strip {
    display: flex;
    gap: var(--s2);
    overflow-x: auto;
    overflow-y: hidden;
  }

  .stage:fullscreen {
    max-height: none;
    padding: 0;
    gap: var(--s1);
    grid-template-rows: minmax(0, 1fr) auto;
    background: var(--media);
  }

  .stage:fullscreen .screens {
    gap: var(--s1);
    grid-auto-rows: minmax(0, 1fr);
  }

  @media (max-width: 760px) {
    .stage {
      padding: 0 var(--s4) var(--s2);
    }

    /* Two of them stand better one over the other on a phone held upright. */
    .cameras.two {
      --tile-max: 26dvh;
      grid-template-columns: minmax(0, 1fr);
    }

    /* Three beside each other would be thumbnails there. */
    .cameras.three {
      --tile-max: none;
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
  }
</style>
