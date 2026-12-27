// What comes or goes in the middle of a page makes its room, or gives it up, while it fades: what
// is under it glides instead of jumping (Collection.svelte). For `in:` and `out:`; the space
// round it has to be its own margin, since a gap of the grid it stands in would not shrink.
import { calm } from './calm';

export function unfold(node: HTMLElement, { duration = 300, when = true }: { duration?: number; when?: boolean } = {}) {
  const s = getComputedStyle(node);
  const [height, top, bottom] = [node.getBoundingClientRect().height, parseFloat(s.marginTop) || 0, parseFloat(s.marginBottom) || 0];
  return {
    // Its rows keep their height: what is in it is covered and uncovered, not squeezed.
    duration: when && !calm() ? duration : 0,
    easing: (t: number) => 1 - Math.pow(1 - t, 3),
    css: (t: number) => `overflow: hidden; box-sizing: border-box; min-height: 0; grid-auto-rows: max-content; height: ${t * height}px; margin-top: ${t * top}px; margin-bottom: ${t * bottom}px; opacity: ${t}`,
  };
}
