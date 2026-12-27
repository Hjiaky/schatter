<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n.svelte';
  import type { Picture } from '../lib/layers';

  /** Says over a picture that it is not in the size that was wished for, and why. */
  let { user, kind, name }: { user: string; kind: Picture; name: string } = $props();

  const why = $derived(app.voice.sizes.why[`${kind}:${user}`]);
  const words = $derived(why === 'line' ? t('voice.size.line') : why === 'large' ? t('voice.size.only') : t('voice.size.sender'));
  const tip = $derived(why === 'line' ? t('voice.size.lineTip') : t(why === 'large' ? 'voice.size.onlyTip' : 'voice.size.senderTip', { name }));
</script>

{#if why}
  <span class="note" class:camera={kind === 'camera'} role="status" data-testid="{kind}-small-{user}" title={tip}>
    {words}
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
