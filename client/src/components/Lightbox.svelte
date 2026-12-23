<script lang="ts" module>
  /** A picture the viewer can show. */
  export interface Picture {
    /** The same for the same picture while the viewer is open. */
    key: string;
    name: string;
    size: number;
    /** The size the sender gave, for the stand-in while the picture loads; it may be wrong. */
    w?: number;
    h?: number;
    /** A small version shown while the picture loads. */
    preview?: () => Promise<string> | string;
    /** The picture's address; `release` lets go of it once it is no longer shown. */
    load: () => Promise<string>;
    release?: (url: string) => void;
    /** Where the download points; the file is saved as `name`. Absent where what `load` gave is saved: the picture as it was checked. */
    download?: string;
    /** The file on its own page, for opening in the browser; absent for what only this page holds. */
    external?: string;
  }
</script>

<script lang="ts">
  import { untrack } from 'svelte';
  import { formatBytes } from '../lib/util';
  import { t } from '../lib/i18n.svelte';
  import { STEP, clampView, fitView, panBy, toggleAt, wheelFactor, zoomBy, zoomedIn, type View } from '../lib/zoom';
  import Icon from './Icon.svelte';

  let { pictures, start = 0, onclose }: { pictures: Picture[]; start?: number; onclose: () => void } = $props();

  // svelte-ignore state_referenced_locally
  let index = $state(start);
  const at = $derived(Math.max(0, Math.min(index, pictures.length - 1)));
  const pic = $derived(pictures[at]);
  const key = $derived(pic?.key);

  let dialog = $state<HTMLDivElement>();
  let stage = $state<HTMLDivElement>();
  let sw = $state(0);
  let sh = $state(0);

  let previewUrl = $state<string | null>(null);
  let fullUrl = $state<string | null>(null);
  let failed = $state<string | null>(null);
  /** The size the picture is laid out at: the real one once it has loaded. */
  let natural = $state<{ w: number; h: number } | null>(null);
  let view = $state<View>({ scale: 1, x: 0, y: 0 });
  /** Moved or zoomed by hand: a new stage size keeps the view instead of fitting again. */
  let touched = false;
  /** The next change of view is eased; a drag, a pinch and the wheel follow the hand instead. */
  let glide = $state(false);
  let moving = $state(false);

  const box = $derived(natural && sw > 0 && sh > 0 ? { ...natural, sw, sh } : null);
  const zoomed = $derived(!!box && zoomedIn(view, box));
  const shown = $derived(fullUrl ?? previewUrl);
  const transform = $derived(`translate(${view.x}px, ${view.y}px) scale(${view.scale})`);

  // A picture of its own each time the key changes; the one before is let go of.
  $effect(() => {
    const k = key;
    if (k === undefined) return;
    const p = untrack(() => pic);
    let live = true;
    let got: string | null = null;
    untrack(() => {
      previewUrl = null;
      fullUrl = null;
      failed = null;
      touched = false;
      glide = false;
      natural = p.w && p.h ? { w: p.w, h: p.h } : null;
    });
    Promise.resolve(p.preview?.()).then(
      (u) => live && u && (previewUrl = u),
      () => {},
    );
    p.load().then(
      (u) => {
        if (live) fullUrl = got = u;
        else p.release?.(u);
      },
      (e: unknown) => live && (failed = e instanceof Error ? e.message : String(e)),
    );
    return () => {
      live = false;
      if (got) p.release?.(got);
    };
  });

  // A new stage size or picture size: fitted again, or kept in bounds where it was moved by hand.
  $effect(() => {
    const b = box;
    if (b) untrack(() => (view = touched ? clampView(view, b) : fitView(b)));
  });

  function loaded(e: Event) {
    const img = e.currentTarget as HTMLImageElement;
    const full = img.src === fullUrl;
    // The stand-in keeps the size the sender gave, so that the picture does not jump when it arrives.
    if (!full && natural) return;
    const w = img.naturalWidth;
    const h = img.naturalHeight;
    if (!(w > 0 && h > 0) || (natural?.w === w && natural?.h === h)) return;
    // What was zoomed by hand stays as large on screen.
    if (touched && natural) view = { ...view, scale: (view.scale * natural.w) / w };
    natural = { w, h };
  }

  function show(next: View, smooth: boolean) {
    glide = smooth;
    view = next;
    touched = !!box && zoomedIn(next, box);
  }

  const zoomStep = (f: number) => box && show(zoomBy(view, f, sw / 2, sh / 2, box), true);
  const fit = () => box && show(fitView(box), true);

  function step(d: number) {
    const next = at + d;
    if (next >= 0 && next < pictures.length) index = next;
  }

  // --- the hand: one pointer moves a zoomed picture, two pinch, a tap twice toggles the zoom.

  const pointers = new Map<number, { x: number; y: number }>();
  let travelled = 0;
  let pressedPicture = false;
  let pinch: { d: number; x: number; y: number } | null = null;
  let lastTap: { x: number; y: number; t: number } | null = null;
  let closing: ReturnType<typeof setTimeout> | undefined;

  const local = (e: PointerEvent | WheelEvent) => {
    const r = stage!.getBoundingClientRect();
    return { x: e.clientX - r.left, y: e.clientY - r.top };
  };
  const measure = () => {
    const [a, b] = [...pointers.values()];
    return { d: Math.hypot(a.x - b.x, a.y - b.y), x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 };
  };

  function down(e: PointerEvent) {
    if (e.button !== 0 || pointers.size >= 2) return;
    stage!.setPointerCapture(e.pointerId);
    pointers.set(e.pointerId, local(e));
    if (pointers.size === 1) {
      travelled = 0;
      pressedPicture = e.target !== stage;
    } else pinch = measure();
    moving = zoomed || pointers.size === 2;
  }

  function move(e: PointerEvent) {
    const was = pointers.get(e.pointerId);
    if (!was || !box) return;
    const now = local(e);
    pointers.set(e.pointerId, now);
    travelled += Math.hypot(now.x - was.x, now.y - was.y);
    if (pinch && pointers.size === 2) {
      const m = measure();
      const v = pinch.d > 0 ? zoomBy(view, m.d / pinch.d, m.x, m.y, box) : view;
      show(panBy(v, m.x - pinch.x, m.y - pinch.y, box), false);
      pinch = m;
    } else if (pointers.size === 1 && zoomed) {
      show(panBy(view, now.x - was.x, now.y - was.y, box), false);
    }
  }

  function up(e: PointerEvent) {
    const where = pointers.get(e.pointerId);
    if (!where || !pointers.delete(e.pointerId)) return;
    pinch = null;
    if (pointers.size > 0) return;
    moving = false;
    if (e.type === 'pointercancel' || travelled > 8) return;
    // A tap.
    if (lastTap && e.timeStamp - lastTap.t < 350 && Math.hypot(where.x - lastTap.x, where.y - lastTap.y) < 32) {
      lastTap = null;
      clearTimeout(closing);
      if (box) show(toggleAt(view, where.x, where.y, box), true);
      return;
    }
    lastTap = { ...where, t: e.timeStamp };
    // A tap beside the picture closes, unless a second one follows to zoom.
    if (!pressedPicture) closing = setTimeout(onclose, 300);
  }

  $effect(() => {
    const el = stage;
    if (!el) return;
    // Not passive, so that the page is not zoomed or scrolled instead.
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      if (!box) return;
      const p = local(e);
      show(zoomBy(view, wheelFactor(e.deltaY, e.deltaMode, e.ctrlKey), p.x, p.y, box), false);
    };
    el.addEventListener('wheel', onWheel, { passive: false });
    return () => el.removeEventListener('wheel', onWheel);
  });

  // --- the keyboard, and focus kept inside while open and given back after.

  function onKey(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      onclose();
      return;
    }
    if (e.key === 'Tab' && dialog) {
      const focusable = dialog.querySelectorAll<HTMLElement>('button:not(:disabled), a[href]');
      if (focusable.length === 0) return;
      const first = focusable[0];
      const last = focusable[focusable.length - 1];
      const active = document.activeElement;
      if (e.shiftKey && (active === first || !dialog.contains(active))) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && (active === last || !dialog.contains(active))) {
        e.preventDefault();
        first.focus();
      }
      return;
    }
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    const keys: Record<string, () => unknown> = {
      ArrowLeft: () => step(-1),
      ArrowRight: () => step(1),
      '+': () => zoomStep(STEP),
      '=': () => zoomStep(STEP),
      '-': () => zoomStep(1 / STEP),
      _: () => zoomStep(1 / STEP),
      '0': fit,
    };
    const run = keys[e.key];
    if (!run) return;
    e.preventDefault();
    run();
  }

  $effect(() => {
    const previous = document.activeElement as HTMLElement | null;
    dialog?.focus();
    return () => {
      clearTimeout(closing);
      previous?.focus?.();
    };
  });
</script>

<svelte:window onkeydown={onKey} />

{#if pic}
  <div class="lightbox" role="dialog" aria-modal="true" aria-label={pic.name} tabindex="-1" data-testid="viewer" bind:this={dialog}>
    <header>
      <div class="about">
        <span class="name truncate">{pic.name}</span>
        <span class="facts">
          {formatBytes(pic.size)}
          {#if pictures.length > 1}
            · <span data-testid="viewer-position">{t('chat.viewer.position', { index: at + 1, count: pictures.length })}</span>
          {/if}
        </span>
      </div>
      <div class="tools">
        <button class="icon-btn" data-testid="viewer-out" aria-label={t('chat.viewer.zoomOut')} title={t('chat.viewer.zoomOut')} disabled={!zoomed} onclick={() => zoomStep(1 / STEP)}>
          <Icon name="minus" />
        </button>
        <button class="scale" data-testid="viewer-scale" title={t('chat.viewer.fit')} onclick={fit}>
          {t('chat.viewer.scale', { percent: Math.round(view.scale * 100) })}
        </button>
        <button class="icon-btn" data-testid="viewer-in" aria-label={t('chat.viewer.zoomIn')} title={t('chat.viewer.zoomIn')} onclick={() => zoomStep(STEP)}>
          <Icon name="plus" />
        </button>
        <a class="icon-btn" data-testid="viewer-download" aria-label={t('chat.file.download', { name: pic.name })} title={t('chat.file.download', { name: pic.name })} href={pic.download ?? fullUrl ?? undefined} download={pic.name} target={pic.download && pic.external ? '_blank' : undefined} rel="noopener">
          <Icon name="download" />
        </a>
        {#if pic.external}
          <!-- In the desktop app the address goes to another program, the system's browser, with
               the member's file key in it: the tooltip says so, as the native client's does. -->
          <a class="icon-btn" data-testid="viewer-external" aria-label={t('chat.file.openOriginal')} title={window.schatterDesktop ? t('chat.file.openOriginalKey') : t('chat.file.openOriginal')} href={pic.external} target="_blank" rel="noopener">
            <Icon name="external" />
          </a>
        {/if}
        <button class="icon-btn" data-testid="viewer-close" aria-label={t('common.close')} title={t('common.close')} onclick={onclose}>
          <Icon name="x" />
        </button>
      </div>
    </header>

    <div
      class="stage"
      class:movable={zoomed}
      class:moving
      role="presentation"
      bind:this={stage}
      bind:clientWidth={sw}
      bind:clientHeight={sh}
      onpointerdown={down}
      onpointermove={move}
      onpointerup={up}
      onpointercancel={up}
    >
      {#if shown && natural}
        <img
          class="picture"
          class:glide
          src={shown}
          alt={pic.name}
          draggable="false"
          data-state={fullUrl ? 'ready' : 'loading'}
          style:width="{natural.w}px"
          style:height="{natural.h}px"
          style:transform={transform}
          onload={loaded}
        />
      {:else if shown}
        <!-- Not yet measured: laid out out of sight until its size is known. -->
        <img class="measure" src={shown} alt="" draggable="false" onload={loaded} />
      {/if}
      {#if failed}
        <p class="status" role="alert">{failed}</p>
      {:else if !fullUrl}
        <p class="status">{t('chat.loading')}</p>
      {/if}
      {#if pictures.length > 1}
        <button class="turn back" data-testid="viewer-previous" aria-label={t('chat.viewer.previous')} title={t('chat.viewer.previous')} disabled={at === 0} onpointerdown={(e) => e.stopPropagation()} onclick={() => step(-1)}>
          <Icon name="left" size={22} />
        </button>
        <button class="turn on" data-testid="viewer-next" aria-label={t('chat.viewer.next')} title={t('chat.viewer.next')} disabled={at === pictures.length - 1} onpointerdown={(e) => e.stopPropagation()} onclick={() => step(1)}>
          <Icon name="right" size={22} />
        </button>
      {/if}
    </div>
  </div>
{/if}

<style>
  .lightbox {
    position: fixed;
    inset: 0;
    z-index: var(--z-dialog);
    display: grid;
    grid-template-rows: auto minmax(0, 1fr);
    color: var(--on-media);
    background: color-mix(in srgb, var(--media) 92%, transparent);
    outline: none;
    animation: appear var(--dur) var(--ease);
  }

  header {
    display: flex;
    align-items: center;
    gap: var(--s3);
    padding: var(--s2) var(--s2) var(--s2) var(--s4);
  }

  .about {
    flex: 1;
    min-width: 0;
    display: grid;
  }

  .name {
    font-weight: var(--w-strong);
  }

  .facts {
    font-size: var(--fs-s);
    color: color-mix(in srgb, var(--on-media) 72%, transparent);
  }

  .tools {
    display: flex;
    align-items: center;
    gap: var(--s1);
    flex: none;
  }

  .lightbox .icon-btn,
  .scale {
    color: var(--on-media);
  }

  .lightbox .icon-btn:hover:not(:disabled),
  .scale:hover {
    background: color-mix(in srgb, var(--on-media) 14%, transparent);
    color: var(--on-media);
  }

  .lightbox .icon-btn:disabled {
    opacity: 0.4;
  }

  .scale {
    min-width: 4.5em;
    height: var(--h-icon);
    padding: 0 var(--s2);
    border: 0;
    border-radius: var(--radius-s);
    background: none;
    font-size: var(--fs-s);
    font-variant-numeric: tabular-nums;
    cursor: pointer;
  }

  .stage {
    position: relative;
    overflow: hidden;
    touch-action: none;
    user-select: none;
  }

  .stage.movable {
    cursor: grab;
  }

  .stage.moving {
    cursor: grabbing;
  }

  .picture {
    position: absolute;
    top: 0;
    left: 0;
    max-width: none;
    transform-origin: 0 0;
    will-change: transform;
    -webkit-user-drag: none;
  }

  .picture.glide {
    transition: transform var(--dur) var(--ease);
  }

  .measure {
    position: absolute;
    visibility: hidden;
    max-width: none;
  }

  .status {
    position: absolute;
    inset-inline: 0;
    bottom: var(--s4);
    text-align: center;
    font-size: var(--fs-s);
    pointer-events: none;
  }

  .turn {
    position: absolute;
    top: 50%;
    display: grid;
    place-items: center;
    width: var(--h-control);
    height: var(--h-control);
    margin-top: calc(var(--h-control) / -2);
    border: 0;
    border-radius: 50%;
    color: var(--on-media);
    background: var(--media-scrim);
    cursor: pointer;
    transition: opacity var(--dur) var(--ease);
  }

  .turn:disabled {
    opacity: 0;
    pointer-events: none;
  }

  .turn.back {
    left: var(--s3);
  }

  .turn.on {
    right: var(--s3);
  }

  @media (max-width: 640px) {
    header {
      gap: var(--s2);
      padding-left: var(--s3);
    }

    .scale {
      min-width: 0;
    }

    .turn.back {
      left: var(--s2);
    }

    .turn.on {
      right: var(--s2);
    }
  }

  @keyframes appear {
    from {
      opacity: 0;
    }
  }
</style>
