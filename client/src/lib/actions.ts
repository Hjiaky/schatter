/** Calls `handler` when a pointer press or Escape happens outside of `node`, with what was pressed. */
export function dismissable(node: HTMLElement, handler: (e: Event) => void) {
  let current = handler;
  const onDown = (e: PointerEvent) => {
    if (!node.contains(e.target as Node)) current(e);
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key === 'Escape') {
      e.stopPropagation();
      current(e);
    }
  };
  // Defer so the click that opened the popover does not close it again.
  const t = setTimeout(() => {
    document.addEventListener('pointerdown', onDown, true);
    document.addEventListener('keydown', onKey, true);
  }, 0);
  return {
    update(next: (e: Event) => void) {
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
