// A watched screen in a window of its own (native: `native/src/ui/apart.rs` does the same): taken
// out of the page with a button on its tile, as large or small as its watcher makes it, one window
// for each. Closing the window puts the screen back; ending the share, or ceasing to watch, closes it.
//
// The window is an empty page of ours that `window.open` gives, with the page's own styles in it,
// and the same tile drawn there. It has no call and loads nothing: it goes with the page.
import { mount, unmount } from 'svelte';
import ScreenTile from '../components/ScreenTile.svelte';
import type { ServerConn } from './server.svelte';

/** What the desktop app lets the page open by this name (`desktop/main.js`). */
const NAME = 'schatter-screen-';
/** As it opens, at most. */
const OPENS = { width: 960, height: 720 };

/** The size a window opens at for a picture `w` by `h`: its shape, within `OPENS`. */
export function opensAt(w: number, h: number): { width: number; height: number } {
  if (!(w > 0) || !(h > 0)) [w, h] = [16, 9];
  const part = Math.min(OPENS.width / w, OPENS.height / h);
  return { width: Math.max(200, Math.round(w * part)), height: Math.max(120, Math.round(h * part)) };
}

/** Whether a window is something to take a screen out into: not on a phone, where it is a tab. */
export const mayOpen = () => matchMedia('(hover: hover) and (pointer: fine)').matches;

/** The look of the page, for a page that has none: its styles, theme, language and size of text. */
function dress(from: Document, to: Document): void {
  for (const sheet of from.querySelectorAll('link[rel="stylesheet"], style')) {
    const copy = to.importNode(sheet, true);
    if (sheet instanceof HTMLLinkElement) (copy as HTMLLinkElement).href = sheet.href;
    to.head.append(copy);
  }
  redress(from, to);
}

function redress(from: Document, to: Document): void {
  for (const { name } of [...to.documentElement.attributes]) to.documentElement.removeAttribute(name);
  for (const { name, value } of from.documentElement.attributes) to.documentElement.setAttribute(name, value);
}

class Apart {
  /** The windows that are open, by whose screen is in them. */
  windows = $state.raw<Record<string, Window>>({});
  private ends = new Map<string, () => void>();
  private opened = 0;

  has(user: string): boolean {
    return user in this.windows;
  }

  /** Takes `user`'s screen out, on a press; false where the browser opens no window. */
  open(user: string, conn: ServerConn, size: { width: number; height: number }): boolean {
    const there = this.windows[user];
    if (there) {
      there.focus();
      return true;
    }
    // Another name each time: a name that is taken would be handed the window that has it.
    const name = `${NAME}${++this.opened}`;
    const win = window.open('', name, `popup,width=${size.width},height=${size.height}`);
    if (!win) return false;
    const doc = win.document;
    dress(document, doc);
    doc.title = `${conn.memberName(user)} – Schatter`;
    Object.assign(doc.body.style, { margin: '0', height: '100vh', overflow: 'hidden', background: 'var(--media)' });
    const tile = mount(ScreenTile, { target: doc.body, props: { user, conn, single: true, apart: true } });
    // The theme and the rest of the page's look change while it is open.
    const look = new MutationObserver(() => redress(document, doc));
    look.observe(document.documentElement, { attributes: true });
    const gone = () => this.end(user);
    win.addEventListener('pagehide', gone);
    window.addEventListener('pagehide', gone);
    this.ends.set(user, () => {
      win.removeEventListener('pagehide', gone);
      window.removeEventListener('pagehide', gone);
      look.disconnect();
      void unmount(tile);
      win.close();
    });
    this.windows = { ...this.windows, [user]: win };
    return true;
  }

  /** Puts `user`'s screen back into the page, if it is still watched; its window closes. */
  end(user: string): void {
    const end = this.ends.get(user);
    if (!end) return;
    this.ends.delete(user);
    const { [user]: _gone, ...rest } = this.windows;
    this.windows = rest;
    end();
  }

  /** Closes the windows of screens that are not among `watched` any more. */
  keep(watched: string[]): void {
    for (const user of Object.keys(this.windows)) if (!watched.includes(user)) this.end(user);
  }
}

export const apart = new Apart();
