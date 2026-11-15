/** Calls `handler` when a pointer press or Escape happens outside of `node`. */
export function dismissable(node: HTMLElement, handler: () => void) {
  let current = handler;
  const onDown = (e: PointerEvent) => {
    if (!node.contains(e.target as Node)) current();
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key === 'Escape') {
      e.stopPropagation();
      current();
    }
  };
  // Defer so the click that opened the popover does not close it again.
  const t = setTimeout(() => {
    document.addEventListener('pointerdown', onDown, true);
    document.addEventListener('keydown', onKey, true);
  }, 0);
  return {
    update(next: () => void) {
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
