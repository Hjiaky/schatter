// One clock for every progress bar on the page (docs/design/bots-proposal.md, section 14.1).
//
// A bar that counts on from `since` reads `ticker.now`, which moves once a second, and only while
// at least one such bar is on screen and the tab is visible. A bar that stands, one at its end,
// one scrolled out of sight or one in a hidden tab costs nothing: no timer runs for it. Whatever a
// server puts in a panel, there is one interval at most, ticking once a second.

class Ticker {
  /** Now, in unix ms, as of the last tick. */
  now = $state(Date.now());

  /** Bars that move and are on screen. */
  private shown = new Set<Element>();
  /** Bars that move, on screen or not. */
  private moving = new Set<Element>();
  private observer: IntersectionObserver | null = null;
  private timer: ReturnType<typeof setInterval> | null = null;
  private listening = false;

  /**
   * Now, for a bar to draw: the last tick while the timer runs, the real time otherwise. `now` is
   * read either way, so a bar is drawn again at each tick; without the timer it would be the time
   * of the last tick, which may be long past on a page that has been open a while.
   */
  get current(): number {
    const tick = this.now;
    return this.timer ? tick : Date.now();
  }

  /** Whether the one timer runs; for tests, on `<html data-progress-ticking>`. */
  get running(): boolean {
    return this.timer !== null;
  }

  /** A bar that moves (`on`) or no longer does. */
  watch(node: Element, on: boolean): void {
    if (typeof window === 'undefined') return;
    if (on === this.moving.has(node)) return;
    if (on) {
      this.moving.add(node);
      this.observe().observe(node);
    } else {
      this.moving.delete(node);
      this.shown.delete(node);
      this.observer?.unobserve(node);
    }
    this.settle();
  }

  private observe(): IntersectionObserver {
    if (!this.listening) {
      this.listening = true;
      document.addEventListener('visibilitychange', () => this.settle());
    }
    this.observer ??= new IntersectionObserver((entries) => {
      for (const e of entries) {
        if (e.isIntersecting && this.moving.has(e.target)) this.shown.add(e.target);
        else this.shown.delete(e.target);
      }
      this.settle();
    });
    return this.observer;
  }

  /** Runs the timer if, and only if, a moving bar is in sight in a visible tab. */
  private settle(): void {
    const want = this.shown.size > 0 && document.visibilityState === 'visible';
    if (want && !this.timer) {
      this.now = Date.now();
      this.timer = setInterval(() => (this.now = Date.now()), 1000);
    } else if (!want && this.timer) {
      clearInterval(this.timer);
      this.timer = null;
    }
    document.documentElement.dataset.progressTicking = this.timer ? '1' : '0';
  }
}

export const ticker = new Ticker();

/** `use:ticking={moving}` on a progress bar: the ticker runs for it while it moves and is seen. */
export function ticking(node: Element, moving: boolean) {
  ticker.watch(node, moving);
  return {
    update(next: boolean) {
      ticker.watch(node, next);
    },
    destroy() {
      ticker.watch(node, false);
    },
  };
}
