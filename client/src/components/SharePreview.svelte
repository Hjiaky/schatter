<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n.svelte';
  import { MAX_SCREEN_TITLE } from '../lib/protocol';
  import type { ServerConn } from '../lib/server.svelte';
  import Icon from './Icon.svelte';
  import Modal from './Modal.svelte';
  import Viewers from './Viewers.svelte';

  /**
   * What we are sharing, as a still picture taken anew every half minute, and
   * live in a dialog on request. Both read our own capture: nothing more is sent.
   *
   * Under it, what the share is called for everyone who sees the channel. A window's title can
   * say more than was meant ("bank statement – Firefox"), and the server reads it like
   * everything that is not end-to-end encrypted: so it stands here for as long as the share
   * runs, to be changed or taken away.
   */
  let { stream, conn }: { stream: MediaStream; conn: ServerConn } = $props();

  const voice = app.voice;
  /** What stands in the field while it is being written in; null while it shows the title. */
  let draft = $state<string | null>(null);
  let field = $state<HTMLInputElement>();

  function commit() {
    if (draft === null) return;
    voice.setShareTitle(draft);
    draft = null;
  }

  /**
   * No more than a title holds, counted as the server counts: in characters, where `maxlength`
   * counts an emoji twice and the white space a pasted line begins with.
   */
  function onInput(e: Event & { currentTarget: HTMLInputElement }) {
    const el = e.currentTarget;
    // What an input method is still composing is left alone; `commit` cuts it.
    if (!(e instanceof InputEvent && e.isComposing) && [...el.value].length > MAX_SCREEN_TITLE) {
      const at = el.selectionStart;
      el.value = [...el.value.trimStart()].slice(0, MAX_SCREEN_TITLE).join('');
      el.setSelectionRange(at, at);
    }
    draft = el.value;
  }

  function onKey(e: KeyboardEvent) {
    if (e.key === 'Enter') {
      commit();
      field?.blur();
    } else if (e.key === 'Escape' && draft !== null) {
      // Back to what the others read; the key does nothing else here.
      e.stopPropagation();
      draft = null;
      field?.blur();
    }
  }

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
{#if voice.canTitle}
  <div class="named">
    <input
      class="input"
      type="text"
      bind:this={field}
      autocomplete="off"
      spellcheck="false"
      dir="auto"
      data-testid="share-title"
      aria-label={t('voice.title.label')}
      placeholder={t('voice.title.placeholder')}
      title={voice.shareTitle || t('voice.title.label')}
      value={draft ?? voice.shareTitle}
      oninput={onInput}
      onblur={commit}
      onkeydown={onKey}
    />
    {#if voice.shareTitle}
      <button
        type="button"
        class="icon-btn"
        data-testid="share-title-remove"
        aria-label={t('voice.title.remove')}
        title={t('voice.title.remove')}
        onmousedown={(e) => e.preventDefault() /* or the field loses the focus and sends its draft first */}
        onclick={() => {
          draft = null;
          voice.setShareTitle('');
        }}
      >
        <Icon name="x" size={16} />
      </button>
    {/if}
  </div>
  {#if voice.shareTitle}
    <p class="hint" data-testid="share-title-hint">{t('voice.title.hint')}</p>
  {/if}
{/if}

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

  .named {
    display: flex;
    align-items: center;
    gap: var(--s1);
  }

  .named .input {
    flex: 1;
    min-width: 0;
    min-height: var(--h-icon);
    padding: var(--s1) var(--s2);
    font-size: var(--fs-s);
    text-overflow: ellipsis;
  }

  .hint {
    margin: 0;
    padding: 0 var(--s2);
  }

  .live {
    display: block;
    width: 100%;
    max-height: 70dvh;
    border-radius: var(--radius-s);
    background: var(--media);
  }
</style>
