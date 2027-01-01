type Dismiss = (e: Event) => void;

/** How a popover is put away, and the button that opened it where it has one. */
export type Dismissable = Dismiss | { close: Dismiss; opener?: Element | null };

/**
 * Calls the handler when a pointer press or Escape happens outside of `node`, with what was pressed.
 * A press on the opener is left to the opener: its click closes the popover, and closing it here
 * first would make that same click open it again.
 */
export function dismissable(node: HTMLElement, how: Dismissable) {
  let current = how;
  const close = (e: Event) => (typeof current === 'function' ? current : current.close)(e);
  const onDown = (e: PointerEvent) => {
    const target = e.target as Node;
    const opener = typeof current === 'function' ? null : current.opener;
    if (!node.contains(target) && !opener?.contains(target)) close(e);
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key === 'Escape') {
      e.stopPropagation();
      close(e);
    }
  };
  // Defer so the click that opened the popover does not close it again.
  const t = setTimeout(() => {
    document.addEventListener('pointerdown', onDown, true);
    document.addEventListener('keydown', onKey, true);
  }, 0);
  return {
    update(next: Dismissable) {
      current = next;
    },
    destroy() {
      clearTimeout(t);
      document.removeEventListener('pointerdown', onDown, true);
      document.removeEventListener('keydown', onKey, true);
    },
  };
}

/** How long a finger rests before it counts as held: later than the browsers that make a `contextmenu` of it. */
const HOLD_MS = 600;
/** How far it may move meanwhile, in pixels: past it, the list is being scrolled. */
const HOLD_SLOP = 10;

/**
 * Calls `run` when a finger or a pen is held on `node`, for the browsers that make no `contextmenu`
 * of that. Where one comes first, it stands and nothing is called. The click that follows when the
 * finger is lifted is swallowed, so that what was held is not pressed as well.
 */
export function held(node: HTMLElement, run: (node: HTMLElement) => void) {
  let current = run;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let from = { x: 0, y: 0 };
  let fired = false;
  const stop = () => clearTimeout(timer);
  const onDown = (e: PointerEvent) => {
    stop();
    fired = false;
    if (e.pointerType === 'mouse' || !e.isPrimary) return;
    from = { x: e.clientX, y: e.clientY };
    timer = setTimeout(() => {
      fired = true;
      current(node);
    }, HOLD_MS);
  };
  const onMove = (e: PointerEvent) => {
    if (Math.hypot(e.clientX - from.x, e.clientY - from.y) > HOLD_SLOP) stop();
  };
  const onClick = (e: MouseEvent) => {
    // A key press counts no click, and is never the end of a hold.
    if (!fired || e.detail === 0) return;
    fired = false;
    e.preventDefault();
    e.stopImmediatePropagation();
  };
  node.addEventListener('pointerdown', onDown);
  node.addEventListener('pointermove', onMove);
  for (const end of ['pointerup', 'pointercancel', 'contextmenu']) node.addEventListener(end, stop);
  node.addEventListener('click', onClick, true);
  // The node takes its listeners along when it goes; only the timer would outlive it.
  return {
    update(next: (node: HTMLElement) => void) {
      current = next;
    },
    destroy: stop,
  };
}

export function autofocus(node: HTMLElement) {
  queueMicrotask(() => {
    node.focus();
    if (node instanceof HTMLInputElement) node.select();
  });
}

/**
 * A name cut short shows whole while it is pointed at, as the native client shows it: a `.truncate`
 * that runs out of its box is given its text as a tooltip, and loses it again once it fits. One
 * listener for the whole window; a tooltip the page set itself is left alone.
 */
export function wholeWhenCut(e: PointerEvent): void {
  const el = (e.target as Element | null)?.closest?.('.truncate');
  if (!(el instanceof HTMLElement)) return;
  if (el.hasAttribute('title') && !el.hasAttribute('data-cut')) return;
  const cut = el.scrollWidth > el.clientWidth;
  const text = el.textContent?.trim() ?? '';
  if (cut && text) {
    el.title = text;
    el.setAttribute('data-cut', '');
  } else if (el.hasAttribute('data-cut')) {
    el.removeAttribute('title');
    el.removeAttribute('data-cut');
  }
}
