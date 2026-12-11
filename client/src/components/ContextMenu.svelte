<script module lang="ts">
  export type Point = { x: number; y: number };

  /**
   * Where the pointer was, for a right click; a key (the menu key, Shift+F10) or a long press
   * gives none, and the menu stands under what it was opened on.
   */
  export function pointOf(e: MouseEvent): Point | null {
    // A Mac's Control with a click is its right click.
    const pointed = (e.button === 2 || e.ctrlKey) && (e.clientX !== 0 || e.clientY !== 0);
    return pointed ? { x: e.clientX, y: e.clientY } : null;
  }

  /**
   * Whether a `contextmenu` is for our menu: not with Shift and a right click, which always
   * gives the browser's own, and not where something inside (a person) opened its own already.
   */
  export function ours(e: MouseEvent): boolean {
    return !e.defaultPrevented && !(e.shiftKey && e.button === 2);
  }
</script>

<script lang="ts">
  // A menu opened by a right click, the menu key or Shift+F10 on something (a message, a
  // channel, a server), as the person's menu in PersonCard.svelte is: at the pointer and inside
  // the window, its first entry with the focus, the arrow keys walk it, and Escape puts it away
  // and gives the focus back to where it was. An entry acts through `pick`, which gives the
  // focus back first, so that a dialog it opens returns it there as well, and closes the menu.
  import { untrack, type Snippet } from 'svelte';
  import { app } from '../lib/app.svelte';
  import { people } from '../lib/people.svelte';

  let {
    at,
    anchor,
    label,
    testid,
    onclose,
    children,
  }: {
    at: Point | null;
    /** What it was opened on: it stands under it when there is no point. */
    anchor: HTMLElement;
    label: string;
    testid?: string;
    onclose: () => void;
    children: Snippet<[pick: (run: () => void) => void]>;
  } = $props();

  /** How far the menu stays from the sides of the window, and from what it was opened on. */
  const EDGE = 8;
  const fit = (to: number, size: number, room: number) => Math.max(EDGE, Math.min(to, room - size - EDGE));

  let box = $state<HTMLDivElement>();
  let spot = $state({ left: 0, top: 0 });
  // Taken before the menu takes the focus.
  const before = document.activeElement instanceof HTMLElement && document.activeElement !== document.body ? document.activeElement : null;

  // Below and to the right of the pointer where there is room, else above it or to its left,
  // as a menu of the system opens; never past the sides of the window.
  function place() {
    if (!box) return;
    const b = box.getBoundingClientRect();
    let left: number;
    let top: number;
    if (at) {
      left = at.x + b.width + EDGE > window.innerWidth ? at.x - b.width : at.x;
      top = at.y + b.height + EDGE > window.innerHeight ? at.y - b.height : at.y;
    } else if (anchor.isConnected) {
      const a = anchor.getBoundingClientRect();
      left = a.left;
      top = a.bottom + EDGE + b.height + EDGE > window.innerHeight && a.top - EDGE - b.height >= EDGE ? a.top - EDGE - b.height : a.bottom + EDGE;
    } else return;
    spot = { left: fit(left, b.width, window.innerWidth), top: fit(top, b.height, window.innerHeight) };
  }

  $effect(() => {
    void at;
    if (!box) return;
    place();
    const watch = new ResizeObserver(place);
    watch.observe(box);
    return () => watch.disconnect();
  });

  // One menu at a time: a person's card or menu does not stay under this one.
  $effect(() => untrack(() => people.close()));
  $effect(() => {
    if (box) untrack(() => entries()[0]?.focus({ preventScroll: true }));
  });
  // A dialog that opens takes the place of the menu.
  $effect(() => {
    if (app.dialog) untrack(onclose);
  });

  const entries = () => [...(box?.querySelectorAll<HTMLElement>('button:not(:disabled)') ?? [])];

  function back() {
    const to = before?.isConnected ? before : anchor;
    if (to.isConnected) to.focus({ preventScroll: true });
  }

  // It acts before it closes: what it acts on is still there to be read.
  function pick(run: () => void) {
    back();
    run();
    onclose();
  }

  function onDown(e: PointerEvent) {
    if (!box?.contains(e.target as Node)) onclose();
  }

  // Escape puts the menu away, and nothing behind it; so does Tab, as in a menu of the system.
  function onKey(e: KeyboardEvent) {
    if (e.key !== 'Escape' && !(e.key === 'Tab' && box?.contains(document.activeElement))) return;
    e.stopPropagation();
    e.preventDefault();
    back();
    onclose();
  }

  function onMenuKey(e: KeyboardEvent) {
    const step = { ArrowDown: 1, ArrowUp: -1, Home: 0, End: 0 }[e.key];
    if (step === undefined) return;
    const list = entries();
    if (!list.length) return;
    e.preventDefault();
    const now = list.indexOf(document.activeElement as HTMLElement);
    const next = e.key === 'Home' ? 0 : e.key === 'End' ? list.length - 1 : (now + step + list.length) % list.length;
    list[next].focus();
  }
</script>

<svelte:window
  onpointerdowncapture={onDown}
  onkeydowncapture={onKey}
  onscrollcapture={() => {
    if (!at) place();
  }}
  onresize={place}
/>

<div
  class="popover menu scroll"
  role="menu"
  tabindex="-1"
  aria-label={label}
  data-testid={testid}
  bind:this={box}
  style:left="{spot.left}px"
  style:top="{spot.top}px"
  onkeydown={onMenuKey}
  oncontextmenu={(e) => e.preventDefault()}
>
  {@render children(pick)}
</div>

<style>
  .menu {
    position: fixed;
    max-width: min(288px, calc(100vw - 2 * var(--s2)));
    max-height: calc(100dvh - 2 * var(--s2));
    padding: var(--s1);
  }

  .menu :global(.menu-item) {
    padding: 0 var(--s2);
  }
</style>
