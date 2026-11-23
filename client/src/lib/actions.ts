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
