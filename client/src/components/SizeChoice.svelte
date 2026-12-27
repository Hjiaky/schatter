<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n.svelte';
  import type { Choice, Picture } from '../lib/layers';
  import Icon from './Icon.svelte';

  /**
   * In which size a watched picture comes, where it comes in several. A list of the system's own:
   * it opens over whatever the tile is in, the full screen and a window of its own included.
   */
  let { user, kind, name }: { user: string; kind: Picture; name: string } = $props();

  const sizes = app.voice.sizes;
  const choice = $derived(sizes.choice(kind, user));
</script>

{#if sizes.several(kind, user)}
  <span class="icon-btn size" class:camera={kind === 'camera'} class:set={choice !== 'auto'} title={t('voice.size.tip')}>
    <Icon name="sliders" size={16} />
    <select
      data-testid="{kind}-size-{user}"
      aria-label={t('voice.size.label', { name })}
      value={choice}
      onchange={(e) => sizes.choose(kind, user, e.currentTarget.value as Choice)}
    >
      <option value="auto">{t('voice.size.auto')}</option>
      <option value="large">{t('voice.size.large')}</option>
      <option value="small">{t('voice.size.small')}</option>
    </select>
  </span>
{/if}

<style>
  .size,
  .size:hover {
    position: relative;
    color: var(--on-media);
  }

  /* As its neighbours: those of a camera lie on the picture itself. */
  .camera,
  .camera:hover {
    width: var(--h-small);
    height: var(--h-small);
    background: var(--media-scrim);
  }

  /* The button is what one sees, the list what one presses. */
  select {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    opacity: 0;
    cursor: pointer;
  }

  option {
    color: var(--text);
    background: var(--surface);
  }

  .size:focus-within {
    outline: 2px solid var(--on-media);
    outline-offset: -2px;
  }

  .set {
    background: var(--media-scrim);
    box-shadow: inset 0 0 0 1px var(--on-media);
  }
</style>
