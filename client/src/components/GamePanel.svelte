<script lang="ts">
  // The game being played, drawn from its newest picture on a canvas, where a
  // watched screen stands (ScreenStage): above the messages, as wide as the
  // channel and no taller than a stage, its view scaled to fit. Pointer, wheel and keys go
  // to the game in its own units while the panel has the focus.
  import { onMount } from 'svelte';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n.svelte';
  import { paint, REACH } from '../lib/game/shapes';
  import { INPUT, KEY } from '../lib/game/runtime';
  import type { GameSession } from '../lib/game/session.svelte';

  let { game }: { game: GameSession } = $props();

  let panel: HTMLElement;
  let box: HTMLDivElement;
  let canvas: HTMLCanvasElement;
  /** The width there is for the table, and the window's height. */
  let room = $state(0);
  let innerHeight = $state(0);
  let area = { ox: 0, oy: 0, scale: 0 };
  /** Pixels of smooth scrolling not yet a step of the wheel. */
  let wheelRest = 0;

  const view = $derived(game.picture?.view ?? [3600, 2160]);
  // A stage takes at most 72% of the window; the header and the line of
  // status take some of it, the table the rest.
  const width = $derived(
    Math.max(0, Math.min(room, Math.round(((innerHeight * 0.72 - 96) * view[0]) / Math.max(1, view[1])))),
  );
  const height = $derived(Math.round((width * view[1]) / Math.max(1, view[0])));

  onMount(() => {
    const observer = new ResizeObserver(() => (room = box.clientWidth));
    observer.observe(box);
    room = box.clientWidth;
    panel.focus();
    // The game draws a picture for every time the screen is drawn, as far
    // on as the screen is: balls then move evenly, at any rate of the
    // screen. (While the page is not shown the game keeps its own time.)
    let asked = requestAnimationFrame(function ask(now) {
      game.frame(now);
      asked = requestAnimationFrame(ask);
    });
    return () => {
      cancelAnimationFrame(asked);
      observer.disconnect();
    };
  });

  $effect(() => {
    const picture = game.picture;
    const ctx = canvas?.getContext('2d');
    if (!picture || !ctx || width === 0 || height === 0) return;
    const dpr = window.devicePixelRatio || 1;
    // Setting a canvas's size empties it and makes it anew: only when it changes.
    const [w, h] = [Math.round(width * dpr), Math.round(height * dpr)];
    if (canvas.width !== w) canvas.width = w;
    if (canvas.height !== h) canvas.height = h;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    area = paint(ctx, picture.shapes, picture.view, width, height);
  });

  /** A point of the canvas in the game's units. */
  function inGame(e: PointerEvent | WheelEvent): [number, number] | null {
    if (area.scale <= 0) return null;
    const r = canvas.getBoundingClientRect();
    const clamp = (v: number) => Math.max(-REACH, Math.min(REACH, Math.trunc(v)));
    return [clamp((e.clientX - r.left - area.ox) / area.scale), clamp((e.clientY - r.top - area.oy) / area.scale)];
  }

  function pointer(kind: number, e: PointerEvent): void {
    const at = inGame(e);
    if (at) game.input(kind, at[0], at[1], 0);
  }

  function wheel(e: WheelEvent): void {
    e.preventDefault();
    // Away from the person is up. A notch is one step; smooth scrolling one
    // for every 40 pixels.
    let steps = 0;
    if (e.deltaMode === WheelEvent.DOM_DELTA_PIXEL) {
      wheelRest -= e.deltaY;
      steps = Math.trunc(wheelRest / 40);
      wheelRest -= steps * 40;
    } else if (e.deltaY !== 0) {
      steps = -Math.sign(e.deltaY);
    }
    if (steps !== 0) game.input(INPUT.WHEEL, 0, 0, Math.max(-10, Math.min(10, steps)));
  }

  const KEYS: Record<string, number> = {
    ArrowLeft: KEY.LEFT,
    ArrowRight: KEY.RIGHT,
    ArrowUp: KEY.UP,
    ArrowDown: KEY.DOWN,
    ' ': KEY.SPACE,
    Enter: KEY.ENTER,
    Escape: KEY.ESCAPE,
  };

  const code = (e: KeyboardEvent) =>
    KEYS[e.key] ?? (/^[A-Za-z0-9]$/.test(e.key) ? e.key.toLowerCase().charCodeAt(0) : undefined);
  /** The keys that are down, as the game was told. */
  const down = new Set<number>();

  function key(e: KeyboardEvent): void {
    if (e.ctrlKey || e.altKey || e.metaKey) return;
    const c = code(e);
    if (c === undefined) return;
    e.preventDefault();
    e.stopPropagation();
    down.add(c);
    game.input(INPUT.KEY, 0, 0, c);
  }

  // A game that goes by how long a key is held (walking) is told when it is let go of.
  function keyUp(e: KeyboardEvent): void {
    const c = code(e);
    if (c === undefined || !down.delete(c)) return;
    e.preventDefault();
    game.input(INPUT.KEY_UP, 0, 0, c);
  }

  // Keys let go of elsewhere are never heard of here: they are let go of when the focus leaves.
  function released(e: FocusEvent): void {
    if (e.relatedTarget instanceof Node && panel.contains(e.relatedTarget)) return;
    for (const c of down) game.input(INPUT.KEY_UP, 0, 0, c);
    down.clear();
  }

  const names = (base: string, seats: string[], seat: number | null) => {
    const conn = app.servers.find((s) => s.base === base);
    return seats
      .filter((_, at) => at !== seat)
      .map((user) => (conn ? conn.memberName(user) : user.slice(0, 8)))
      .join(', ');
  };

  const id = $derived(game.where.game);

  const title = $derived.by(() => {
    const where = game.where;
    const name = t(`games.name.${where.game}`);
    if (where.k === 'hot-seat') return t('games.hotSeat', { game: name, n: where.players });
    const others = names(where.base, where.seats, where.seat);
    return where.seat === null ? t('games.watching', { game: name, names: others }) : t('games.with', { game: name, names: others });
  });

  const status = $derived.by(() => {
    if (game.status !== null) return game.status;
    const p = game.picture;
    if (!p) return t('games.starting');
    const keys = t(`games.keys.${id}`);
    if (game.where.k === 'hot-seat') {
      return p.yourTurn ? t(`games.seatTurn.${id}`, { n: (p.seat ?? 0) + 1, keys }) : t(`games.moving.${id}`);
    }
    return p.yourTurn ? t(`games.yourTurn.${id}`, { keys }) : t('games.waiting');
  });
</script>

<svelte:window bind:innerHeight />

<!-- A game takes its own keys while it has the focus: an application to assistive technology. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<section
  class="game"
  bind:this={panel}
  role="application"
  tabindex="0"
  aria-label={title}
  data-testid="game-panel"
  data-settled={game.settled ?? ''}
  data-turn={game.picture?.yourTurn ? (game.picture.seat ?? -1) : ''}
  data-over={game.over}
  data-game={id}
  onkeydown={key}
  onkeyup={keyUp}
  onfocusout={released}
>
  <header>
    <span class="title">{title}</span>
    <button class="btn quiet" class:off={!app.gameSound} data-testid="game-sound" onclick={() => app.toggleGameSound()}>
      {app.gameSound ? t('games.soundOn') : t('games.soundOff')}
    </button>
    <button class="btn" data-testid="game-panel-close" onclick={() => app.closeGame()}>{t('common.close')}</button>
  </header>
  <div class="table" bind:this={box}>
    <canvas
      bind:this={canvas}
      style:width="{width}px"
      style:height="{height}px"
      aria-label={t(`games.table.${id}`)}
      onpointermove={(e) => pointer(INPUT.MOVE, e)}
      onpointerdown={(e) => {
        panel.focus();
        canvas.setPointerCapture(e.pointerId);
        pointer(INPUT.DOWN, e);
      }}
      onpointerup={(e) => pointer(INPUT.UP, e)}
      onwheel={wheel}
    ></canvas>
  </div>
  <p class="status" class:over={game.over} role="status" data-testid="game-status">{status}</p>
</section>

<style>
  /* As a screen tile on the stage: the stage's margins, a tile's corner and ground. */
  .game {
    flex: none;
    display: flex;
    flex-direction: column;
    gap: var(--s2);
    margin: 0 var(--s5) var(--s2);
    padding: var(--s3);
    border-radius: var(--radius);
    background: var(--surface-rail);
    outline: none;
    animation: settle var(--dur) var(--ease);
  }

  .game:focus-visible {
    box-shadow: 0 0 0 2px var(--accent-soft);
  }

  @media (max-width: 760px) {
    .game {
      margin: 0 var(--s4) var(--s2);
    }
  }
  header {
    display: flex;
    align-items: center;
    gap: var(--s2);
  }
  .title {
    flex: 1;
    min-width: 0;
    color: var(--text-2);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .off {
    color: var(--text-3);
  }
  .table {
    width: 100%;
    display: flex;
    justify-content: center;
  }
  canvas {
    display: block;
    cursor: crosshair;
    touch-action: none;
  }
  .status {
    margin: 0;
    font-size: var(--fs-s);
  }
  .status.over {
    color: var(--accent);
  }
</style>
