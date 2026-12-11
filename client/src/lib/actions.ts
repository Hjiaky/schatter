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
