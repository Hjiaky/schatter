<script lang="ts">
  import type { Snippet } from 'svelte';
  import { t } from '../lib/i18n.svelte';
  import Icon from './Icon.svelte';

  let {
    title,
    onclose,
    onaway = onclose,
    wide = false,
    large = false,
    huge = false,
    vast = false,
    children,
  }: { title: string; onclose: () => void; /** Escape, or a press beside it, where that is to do something else first. */ onaway?: () => void; wide?: boolean; large?: boolean; huge?: boolean; /** As large as the window has room for, within reason. */ vast?: boolean; children: Snippet } = $props();

  let panel = $state<HTMLDivElement>();

  function onKey(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.preventDefault();
      onaway();
      return;
    }
    if (e.key !== 'Tab' || !panel) return;
    // Keep keyboard focus inside the dialog.
    const focusable = panel.querySelectorAll<HTMLElement>(
      'button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), a[href], [tabindex]:not([tabindex="-1"])',
    );
    if (focusable.length === 0) return;
    const first = focusable[0];
    const last = focusable[focusable.length - 1];
    const active = document.activeElement;
    if (e.shiftKey && (active === first || !panel.contains(active))) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && (active === last || !panel.contains(active))) {
      e.preventDefault();
      first.focus();
    }
  }

  $effect(() => {
    const previous = document.activeElement as HTMLElement | null;
    if (panel && !panel.contains(document.activeElement)) panel.focus();
    return () => previous?.focus?.();
  });
</script>

<svelte:window onkeydown={onKey} />

<div class="backdrop" role="presentation" onpointerdown={(e) => e.target === e.currentTarget && onaway()}>
  <div class="panel" class:wide class:large class:huge class:vast role="dialog" aria-modal="true" aria-label={title} tabindex="-1" bind:this={panel}>
    <header>
      <h2>{title}</h2>
      <button class="icon-btn" aria-label={t('common.close')} onclick={onclose}><Icon name="x" /></button>
    </header>
    <div class="content scroll">
      {@render children()}
    </div>
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: var(--z-dialog);
    display: grid;
    /* A definite track, so a tall dialog scrolls inside instead of overflowing. */
    grid-template: minmax(0, 1fr) / minmax(0, 1fr);
    place-items: center;
    padding: var(--s4);
    background: var(--veil);
    animation: fade var(--dur) var(--ease);
  }

  .panel {
    width: min(416px, 100%);
    max-height: min(720px, 100%);
    display: flex;
    flex-direction: column;
    border-radius: var(--radius-l);
    background: var(--surface);
    box-shadow:
      0 0 0 1px var(--ring),
      var(--shadow);
    outline: none;
    animation: settle var(--dur) var(--ease);
  }

  .panel.wide {
    width: min(520px, 100%);
  }

  .panel.large {
    width: min(720px, 100%);
  }

  .panel.huge {
    width: min(920px, 100%);
  }

  .panel.vast {
    width: min(1240px, 100%);
    max-height: min(960px, 100%);
  }

  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--s3);
    padding: var(--s5) var(--s4) var(--s2) var(--s5);
  }

  h2 {
    font-size: var(--fs-l);
    line-height: 1.3;
  }

  .content {
    padding: var(--s2) var(--s5) var(--s5);
    display: grid;
    gap: var(--s4);
  }

  @keyframes fade {
    from {
      opacity: 0;
    }
  }
</style>
