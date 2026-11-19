<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n.svelte';
  import type { ServerConn } from '../lib/server.svelte';
  import Modal from './Modal.svelte';
  import Viewers from './Viewers.svelte';

  /**
   * What we are sharing, as a still picture taken anew every half minute, and
   * live in a dialog on request. Both read our own capture: nothing more is sent.
   */
  let { stream, conn }: { stream: MediaStream; conn: ServerConn } = $props();

  const REFRESH_MS = 30_000;
  const WIDTH = 480;

  let canvas = $state<HTMLCanvasElement>();
  let large = $state(false);
  let video = $state<HTMLVideoElement>();

  /** Plays the capture just long enough to copy one frame of it. */
  async function snap(to: HTMLCanvasElement, from: MediaStream) {
    const el = document.createElement('video');
    el.muted = true;
    el.srcObject = from;
    try {
      await el.play();
      if (!el.videoWidth) return;
      to.width = WIDTH;
      to.height = Math.round((WIDTH * el.videoHeight) / el.videoWidth);
      to.getContext('2d')?.drawImage(el, 0, 0, to.width, to.height);
    } catch {
      /* the share ended meanwhile */
    } finally {
      el.srcObject = null;
    }
  }

  $effect(() => {
    const to = canvas;
    const from = stream;
    if (!to) return;
    void snap(to, from);
    const timer = setInterval(() => void snap(to, from), REFRESH_MS);
    return () => clearInterval(timer);
  });

  $effect(() => {
    if (!video) return;
    video.srcObject = stream;
    void video.play().catch(() => {});
  });
</script>

<div class="preview">
  <button
    type="button"
    class="open"
    data-testid="share-preview"
    aria-label={t('voice.preview.openLabel')}
    title={t('voice.preview.open')}
    onclick={() => (large = true)}
  >
    <canvas bind:this={canvas} width="16" height="9"></canvas>
  </button>
  {#if conn.me}
    <Viewers user={conn.me.id} {conn} />
  {/if}
</div>

{#if large}
  <Modal title={t('voice.preview.title')} huge onclose={() => (large = false)}>
    <!-- svelte-ignore a11y_media_has_caption -->
    <video class="live" bind:this={video} muted autoplay playsinline data-testid="share-preview-live"></video>
  </Modal>
{/if}

<style>
  .preview {
    position: relative;
  }

  .open {
    display: block;
    width: 100%;
    border-radius: var(--radius-s);
    overflow: hidden;
    background: var(--media);
  }

  canvas {
    display: block;
    width: 100%;
    max-height: 140px;
    object-fit: contain;
  }

  .live {
    display: block;
    width: 100%;
    max-height: 70dvh;
    border-radius: var(--radius-s);
    background: var(--media);
  }
</style>
