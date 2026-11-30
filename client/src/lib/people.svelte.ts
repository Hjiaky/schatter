// A person, wherever one is shown, opens the same card and the same menu
// (components/PersonCard.svelte, one for the whole app). Here is which card and which menu are
// open, and the action that makes an element a person: `use:person={{ conn, id }}`.
// docs/design/identity.md, section 9.2.

import type { ServerConn } from './server.svelte';

export interface Who {
  conn: ServerConn;
  /** Their identity key. */
  id: string;
  /** Resting the pointer on them opens the card. Not where people pass by all the time: the author of a message. */
  hover?: boolean;
  /**
   * A click opens the card and keeps it. Not where a click already means something else (a
   * conversation in the list, an entry of the inbox): there the card opens on hover, and the
   * menu, which is a right click or the menu key away, has the card as its first entry.
   */
  click?: boolean;
  /**
   * A second way to the same person next to another (the picture beside the name of a
   * message's author): for the pointer only, and nothing a keyboard or a screen reader meets twice.
   */
  quiet?: boolean;
}

export interface OpenCard {
  conn: ServerConn;
  id: string;
  anchor: HTMLElement;
  /** Opened by a click or a key and kept until it is dismissed; otherwise it goes when the pointer does. */
  pinned: boolean;
}

export interface OpenMenu {
  conn: ServerConn;
  id: string;
  /** What it was opened on, and where focus goes back to. */
  anchor: HTMLElement;
  /** Where the pointer was, for a right click; without it the menu stands under its anchor. */
  at: { x: number; y: number } | null;
  /** Opened from the card's own button: the card stays behind it. */
  fromCard: boolean;
}

/** How long the pointer rests on someone before their card opens. */
const REST_MS = 400;
/** How long the pointer may be on its way from a person to their card. */
const LEAVE_MS = 240;

class People {
  card = $state.raw<OpenCard | null>(null);
  menu = $state.raw<OpenMenu | null>(null);
  private opening: ReturnType<typeof setTimeout> | undefined;
  private closing: ReturnType<typeof setTimeout> | undefined;

  /** The pointer rests on someone. */
  rest(who: Who, anchor: HTMLElement): void {
    if (this.card?.anchor === anchor) {
      clearTimeout(this.closing);
      return;
    }
    // A card that was asked for stays; a menu is not opened under by passing over someone.
    if (this.card?.pinned || this.menu) return;
    clearTimeout(this.opening);
    this.opening = setTimeout(() => {
      if (!anchor.isConnected || this.card?.pinned || this.menu) return;
      clearTimeout(this.closing);
      this.card = { conn: who.conn, id: who.id, anchor, pinned: false };
    }, REST_MS);
  }

  /** The pointer left a person, or their card. */
  leave(): void {
    clearTimeout(this.opening);
    clearTimeout(this.closing);
    if (!this.card || this.card.pinned) return;
    this.closing = setTimeout(() => {
      if (this.card && !this.card.pinned) this.card = null;
    }, LEAVE_MS);
  }

  /** The pointer reached the card. */
  stay(): void {
    clearTimeout(this.closing);
  }

  /** A click or a key on someone: their card, kept; on whoever's card is kept already, it closes. */
  toggle(who: Who, anchor: HTMLElement): void {
    clearTimeout(this.opening);
    clearTimeout(this.closing);
    this.menu = null;
    if (this.card?.pinned && this.card.anchor === anchor) {
      this.card = null;
      return;
    }
    this.card = { conn: who.conn, id: who.id, anchor, pinned: true };
  }

  /** Something was done in a card that only passed by: it stays now. */
  pin(): void {
    clearTimeout(this.closing);
    if (this.card && !this.card.pinned) this.card = { ...this.card, pinned: true };
  }

  openMenu(who: { conn: ServerConn; id: string }, anchor: HTMLElement, at: OpenMenu['at'], fromCard = false): void {
    clearTimeout(this.opening);
    clearTimeout(this.closing);
    if (fromCard) this.pin();
    // A card that only passed by, or somebody else's, does not stay under the menu.
    else if (this.card && (!this.card.pinned || this.card.id !== who.id || this.card.conn !== who.conn)) this.card = null;
    this.menu = { conn: who.conn, id: who.id, anchor, at, fromCard };
  }

  closeMenu(): void {
    this.menu = null;
  }

  close(): void {
    clearTimeout(this.opening);
    clearTimeout(this.closing);
    this.menu = null;
    this.card = null;
  }
}

export const people = new People();

/**
 * Makes an element a person. A button stays a button; anything else becomes one for the
 * keyboard and for a screen reader. With `null` it is an element like any other.
 */
export function person(node: HTMLElement, who: Who | null) {
  let current = who;
  const native = node instanceof HTMLButtonElement || node instanceof HTMLAnchorElement;
  const clicks = () => !!current && current.click !== false;

  function dress() {
    const spoken = !!current && !current.quiet;
    if (spoken) node.setAttribute('aria-haspopup', clicks() ? 'dialog' : 'menu');
    else node.removeAttribute('aria-haspopup');
    if (native) return;
    if (spoken) {
      node.setAttribute('role', 'button');
      node.tabIndex = 0;
    } else {
      node.removeAttribute('role');
      node.removeAttribute('tabindex');
    }
  }

  const onEnter = (e: PointerEvent) => {
    if (current && current.hover !== false && e.pointerType === 'mouse') people.rest(current, node);
  };
  const onLeave = (e: PointerEvent) => {
    if (current && e.pointerType === 'mouse') people.leave();
  };
  const onClick = () => {
    if (current && clicks()) people.toggle(current, node);
  };
  const onKey = (e: KeyboardEvent) => {
    if (native || !current || current.quiet || !clicks() || e.target !== node) return;
    if (e.key !== 'Enter' && e.key !== ' ') return;
    e.preventDefault();
    people.toggle(current, node);
  };
  // A right click, the menu key, and a long press where the browser makes one of it.
  const onMenu = (e: MouseEvent) => {
    if (!current) return;
    e.preventDefault();
    const pointed = e.button === 2 && (e.clientX !== 0 || e.clientY !== 0);
    people.openMenu(current, node, pointed ? { x: e.clientX, y: e.clientY } : null);
  };

  node.addEventListener('pointerenter', onEnter);
  node.addEventListener('pointerleave', onLeave);
  node.addEventListener('click', onClick);
  node.addEventListener('keydown', onKey);
  node.addEventListener('contextmenu', onMenu);
  dress();

  // Says whether their card or their menu is open, as a button of a popover does.
  $effect(() => {
    const open = people.card?.anchor === node || (people.menu?.anchor === node && !people.menu.fromCard);
    if (current && !current.quiet) node.setAttribute('aria-expanded', String(open));
    else node.removeAttribute('aria-expanded');
  });

  return {
    update(next: Who | null) {
      current = next;
      dress();
    },
    destroy() {
      // A card that only passed by goes with whoever it was opened on.
      if (people.card?.anchor === node && !people.card.pinned) people.close();
      node.removeEventListener('pointerenter', onEnter);
      node.removeEventListener('pointerleave', onLeave);
      node.removeEventListener('click', onClick);
      node.removeEventListener('keydown', onKey);
      node.removeEventListener('contextmenu', onMenu);
    },
  };
}
