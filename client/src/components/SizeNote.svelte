<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n.svelte';
  import type { Picture } from '../lib/layers';

  /** Says over a picture that it is the small one although there is room for more, and why. */
  let { user, kind, name }: { user: string; kind: Picture; name: string } = $props();

  const why = $derived(app.voice.sizes.why[`${kind}:${user}`]);
</script>

{#if why}
  <span class="note" class:camera={kind === 'camera'} role="status" data-testid="{kind}-small-{user}" title={why === 'line' ? t('voice.size.lineTip') : t('voice.size.senderTip', { name })}>
    {why === 'line' ? t('voice.size.line') : t('voice.size.sender')}
  </span>
{/if}

<style>
  .note {
    position: absolute;
    top: var(--s2);
    left: var(--s2);
    z-index: var(--z-raised);
    max-width: calc(100% - 2 * var(--s2));
    padding: 2px var(--s2);
    border-radius: var(--radius-s);
    font-size: var(--fs-s);
    color: var(--on-media);
    background: var(--media-scrim);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  /* The other corner has the controls there. */
  .camera {
    right: var(--s2);
    left: auto;
  }
</style>
