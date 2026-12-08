<script lang="ts">
  // The one card and the one menu of a person, for the whole app: opened through
  // `use:person` (lib/people.svelte.ts) from wherever someone is shown, and standing next to
  // that place, inside the window. The card holds what one does often; the menu, a right
  // click or the card's last button away, holds the rest.
  // docs/design/identity.md, section 9.2.
  import { untrack } from 'svelte';
  import { app } from '../lib/app.svelte';
  import { formatNumber, t, tn, type Key } from '../lib/i18n.svelte';
  import { cardLook } from '../lib/look';
  import { people } from '../lib/people.svelte';
  import { MAX_POKE_LEN, rankOf, type Role } from '../lib/protocol';
  import { MAX_VOLUME } from '../lib/settings.svelte';
  import { ONE_DECIMAL, copyText, formatBytes, formatDate, formatDayShort, formatSpan, settle, shortId } from '../lib/util';
  import Icon from './Icon.svelte';
  import UserCard from './UserCard.svelte';

  const ROLE_LABEL: Record<Role, Key> = {
    owner: 'people.role.owner',
    admin: 'people.role.admin',
    mod: 'people.role.mod',
    regular: 'people.role.regular',
    member: 'people.role.member',
  };
  const voice = app.voice;

  const card = $derived(people.card);
  const menu = $derived(people.menu);

  let cardBox = $state<HTMLDivElement>();
  let menuBox = $state<HTMLDivElement>();
  let moreButton = $state<HTMLButtonElement>();
  let bridge = $state<HTMLSpanElement>();
  let cardAt = $state({ left: 0, top: 0 });
  /**
   * What lies between the card and its person: the edge of the card that faces them, how far
   * off they are, where along that edge they are and for how long, and where the arrow
   * stands, if there is one.
   */
  let reach = $state<{ side: 'left' | 'right' | 'top' | 'bottom'; room: number; from: number; span: number; arrow: number | null } | null>(null);
  let menuAt = $state({ left: 0, top: 0 });

  /** The line of the poke being written, while its field is open. */
  let pokeText = $state<string | null>(null);
  let copied = $state(false);
  /** The menu shows how they are connected. */
  let details = $state(false);
  let now = $state(Date.now());

  // --- the card -----------------------------------------------------------

  const member = $derived(card?.conn.members[card.id]);
  const self = $derived(!!card && card.id === card.conn.me?.id);
  const inVoice = $derived(card ? card.conn.voice[card.id] : undefined);
  /** We are in the call they are in: their volume is ours to set, and we know when they speak. */
  const together = $derived(!!card && !!inVoice?.channel && voice.isIn(card.conn, inVoice.channel) && voice.status !== 'failed');
  const speaking = $derived(together && !!card && !!voice.speaking[card.id]);

  // What the card says of when they were last active is asked for once, for a card that was
  // asked for; one that only passes by costs the server nothing. What is known from an
  // earlier look is old, and is not shown.
  let asked = $state.raw<{ anchor: HTMLElement; id: string; before: unknown } | null>(null);
  $effect(() => {
    const c = card;
    if (!c?.pinned || !c.conn.has('presence') || !untrack(() => c.conn.members[c.id]?.online)) {
      asked = null;
      return;
    }
    if (untrack(() => asked?.anchor === c.anchor && asked.id === c.id)) return;
    // The answer takes the place of what was known; until it does, nothing is of now.
    asked = { anchor: c.anchor, id: c.id, before: untrack(() => c.conn.presence[c.id]) };
    now = Date.now();
    c.conn.loadPresence(c.id);
  });
  const fresh = $derived(!!card && !!asked && asked.id === card.id && card.conn.presence[card.id] !== asked.before);

  // Of a bot, the card says who added it and what it reads. What it reads is asked for once,
  // for a card that was asked for, like the presence above.
  let readsOpen = $state(false);
  let readsAsked = $state.raw<{ anchor: HTMLElement; id: string } | null>(null);
  $effect(() => {
    const c = card;
    readsOpen = false;
    if (!c?.pinned || !c.conn.has('bot_invite') || !untrack(() => c.conn.members[c.id]?.bot)) return;
    if (untrack(() => readsAsked?.anchor === c.anchor && readsAsked.id === c.id)) return;
    readsAsked = { anchor: c.anchor, id: c.id };
    c.conn.loadBotReads(c.id);
    const by = untrack(() => c.conn.members[c.id]?.bot_by);
    if (by) c.conn.knowName(by);
  });

  const status = $derived.by((): { text: string; live: boolean } => {
    if (!card) return { text: '', live: false };
    const { conn, id } = card;
    if (inVoice?.channel) {
      const channel = conn.channel(inVoice.channel)?.name;
      if (!channel) return { text: t('people.status.voice'), live: true };
      if (inVoice.screen) return { text: t('people.status.sharing', { channel }), live: true };
      if (speaking) return { text: t('people.status.speaking', { channel }), live: true };
      return { text: t('people.status.inVoice', { channel }), live: true };
    }
    if (!member) return { text: t('people.status.gone'), live: false };
    if (!member.online) return { text: t('people.status.notConnected'), live: false };
    const p = fresh ? conn.presence[id] : undefined;
    const idle = p?.active_at ? now - p.active_at : 0;
    return { text: idle >= 60_000 ? t('people.status.idle', { time: formatSpan(idle) }) : t('people.status.online'), live: false };
  });

  // --- the menu -----------------------------------------------------------

  const about = $derived(menu?.conn.members[menu.id]);
  const aboutSelf = $derived(!!menu && menu.id === menu.conn.me?.id);
  const timedOut = $derived((about?.muted_until ?? 0) > now);

  // While the menu shows how someone is connected, that is asked for anew every few seconds,
  // and the clock the durations are counted from ticks.
  // ponytail: asked, not told. A request every four seconds for as long as the details stay
  // open, whether or not anything changed; one menu is open at a time, so that is what one
  // window costs the server. The way up is for the server to send `presence` again to
  // whoever asked, when it changes, and for this to ask once.
  $effect(() => {
    const m = menu;
    if (!m || !details || !m.conn.has('presence')) return;
    const ask = () => {
      now = Date.now();
      m.conn.loadPresence(m.id);
    };
    ask();
    const timer = setInterval(ask, 4000);
    return () => clearInterval(timer);
  });
  const percent = (share: number | undefined) => (share === undefined ? '–' : `${formatNumber(share * 100, ONE_DECIMAL)} %`);

  // A new card or a new menu starts as it is at rest.
  $effect(() => {
    void card?.anchor;
    void card?.id;
    pokeText = null;
  });
  $effect(() => {
    void menu;
    copied = false;
    details = false;
    now = Date.now();
  });

  // Nothing stays open over a dialog, or once its server is gone or no longer answers.
  $effect(() => {
    const conn = menu?.conn ?? card?.conn;
    if (!conn) return;
    if (app.dialog || conn.status !== 'ready' || !app.servers.includes(conn)) people.close();
  });

  // --- where they stand -----------------------------------------------------

  /** How far a card or a menu stays from the sides of the window, and a menu from what it was opened on. */
  const EDGE = 8;
  /** How far the card stands from its person: the arrow that points at them is in between. */
  const GAP = 12;
  /** How far the arrow reaches out of the card (`.arrow` below is drawn to this). */
  const ARROW = 8;
  const fit = (at: number, size: number, room: number) => Math.max(EDGE, Math.min(at, room - size - EDGE));

  // Beside its person where there is room, to the right first; else under them, or above.
  // Fixed to the window and never past its sides, and it follows its person when the page
  // scrolls or the window changes. An arrow on the edge that faces them points at their
  // middle, also where the window has pushed the card along; it keeps off the round corners,
  // and is left out where the card could not get clear of its person. What is between the
  // two, as far as the person goes along that edge, is the card's for the pointer: on its
  // way over, it has not left.
  function placeCard() {
    if (!card || !cardBox) return;
    if (!card.anchor.isConnected) return;
    const a = card.anchor.getBoundingClientRect();
    const b = cardBox.getBoundingClientRect();
    const w = window.innerWidth;
    const h = window.innerHeight;
    let left = a.left;
    let top = a.top;
    let side: NonNullable<typeof reach>['side'];
    if (a.right + GAP + b.width + EDGE <= w) {
      left = a.right + GAP;
      side = 'left';
    } else if (a.left - GAP - b.width - EDGE >= 0) {
      left = a.left - GAP - b.width;
      side = 'right';
    } else if (a.bottom + GAP + b.height + EDGE > h && a.top - GAP - b.height >= EDGE) {
      top = a.top - GAP - b.height;
      side = 'bottom';
    } else {
      top = a.bottom + GAP;
      side = 'top';
    }
    left = fit(left, b.width, w);
    top = fit(top, b.height, h);
    cardAt = { left, top };

    const room = { left: left - a.right, right: a.left - left - b.width, top: top - a.bottom, bottom: a.top - top - b.height }[side];
    const beside = side === 'left' || side === 'right';
    const length = beside ? b.height : b.width;
    const start = beside ? a.top - top : a.left - left;
    const size = beside ? a.height : a.width;
    const from = Math.max(0, start);
    const span = Math.min(length, start + size) - from;
    if (room <= 0 || span <= 0) {
      reach = null;
      return;
    }
    const middle = start + size / 2;
    const corner = (parseFloat(getComputedStyle(cardBox).borderTopLeftRadius) || 0) + ARROW;
    const pointed = room >= ARROW && middle >= 0 && middle <= length && length >= 2 * corner;
    reach = { side, room, from, span, arrow: pointed ? Math.max(corner, Math.min(middle, length - corner)) : null };
  }

  function placeMenu() {
    if (!menu || !menuBox) return;
    const b = menuBox.getBoundingClientRect();
    let left: number;
    let top: number;
    if (menu.at) {
      left = menu.at.x;
      top = menu.at.y;
    } else if (menu.anchor.isConnected) {
      const a = menu.anchor.getBoundingClientRect();
      left = a.left;
      top = a.bottom + EDGE + b.height + EDGE > window.innerHeight && a.top - EDGE - b.height >= EDGE ? a.top - EDGE - b.height : a.bottom + EDGE;
    } else return;
    menuAt = { left: fit(left, b.width, window.innerWidth), top: fit(top, b.height, window.innerHeight) };
  }

  // A card grows and shrinks (a field for a poke, a slider); a menu too (the details).
  $effect(() => {
    void card;
    if (!cardBox) return;
    placeCard();
    const watch = new ResizeObserver(placeCard);
    watch.observe(cardBox);
    return () => watch.disconnect();
  });
  $effect(() => {
    void menu;
    if (!menuBox) return;
    placeMenu();
    const watch = new ResizeObserver(placeMenu);
    watch.observe(menuBox);
    return () => watch.disconnect();
  });

  // --- focus, and putting them away ----------------------------------------

  // A card that was asked for takes the focus, so that the keyboard is in it; a menu's first
  // entry does. Both give it back to where they were opened.
  $effect(() => {
    if (card?.pinned && cardBox && !cardBox.contains(document.activeElement) && !menu) cardBox.focus({ preventScroll: true });
  });
  $effect(() => {
    if (menu && menuBox) entries()[0]?.focus({ preventScroll: true });
  });
  const entries = () => [...(menuBox?.querySelectorAll<HTMLElement>('button:not(:disabled), input:not(:disabled)') ?? [])];

  function back(to: HTMLElement | null | undefined) {
    if (to?.isConnected) to.focus({ preventScroll: true });
  }

  function onDown(e: PointerEvent) {
    const target = e.target as Node;
    const inMenu = !!menuBox?.contains(target);
    // What is between a card and its person is not the card: a press there is a press elsewhere.
    const inCard = !!cardBox?.contains(target) && target !== bridge;
    // A press on the button of a popover is left to the button: its click closes it.
    if (menu && !inMenu && !(menu.fromCard && moreButton?.contains(target))) people.closeMenu();
    if (!card || inMenu) return;
    if (inCard) people.pin();
    else if (!card.anchor.contains(target)) people.close();
  }

  // Escape puts the menu away first, then the card, and nothing behind them.
  function onKey(e: KeyboardEvent) {
    if (e.key !== 'Escape' || (!menu && !card)) return;
    e.stopPropagation();
    e.preventDefault();
    if (menu) {
      const to = menu.fromCard ? moreButton : menu.anchor;
      people.closeMenu();
      back(to);
      return;
    }
    const to = card?.pinned || cardBox?.contains(document.activeElement) ? card?.anchor : null;
    people.close();
    back(to);
  }

  // The arrow keys walk a menu, as they do anywhere.
  function onMenuKey(e: KeyboardEvent) {
    const step = { ArrowDown: 1, ArrowUp: -1, Home: 0, End: 0 }[e.key];
    if (step === undefined) return;
    const list = entries();
    if (!list.length) return;
    e.preventDefault();
    const at = list.indexOf(document.activeElement as HTMLElement);
    const next = e.key === 'Home' ? 0 : e.key === 'End' ? list.length - 1 : (at + step + list.length) % list.length;
    list[next].focus();
  }

  // --- what they do ---------------------------------------------------------

  /** Acts, then closes everything: what is acted on is still there to be read while it does. */
  function act(run: () => void) {
    run();
    people.close();
  }

  function message() {
    if (!card) return;
    const { conn, id } = card;
    act(() => {
      if (app.active !== conn) app.selectServer(conn.base);
      conn.openDm(id);
      app.drawer = 'none';
    });
  }

  function poke() {
    if (!card) return;
    const { conn, id } = card;
    const text = pokeText ?? '';
    act(() => conn.poke(id, text));
  }

  function toggleMore() {
    if (!card || !moreButton) return;
    if (menu?.fromCard) people.closeMenu();
    else people.openMenu(card, moreButton, null, true);
  }

  function showCard() {
    if (!menu) return;
    const { conn, id, anchor } = menu;
    people.toggle({ conn, id }, anchor);
  }

  async function copyId(id: string) {
    copied = await copyText(id);
  }

  function setRole(role: Role) {
    if (!menu) return;
    const { conn, id } = menu;
    act(() => conn.setRole(id, role));
  }

  function moderate(action: 'timeout' | 'kick' | 'ban') {
    if (!menu) return;
    const { conn, id } = menu;
    act(() => (app.dialog = { kind: 'moderate', conn, user: id, action }));
  }
</script>

<svelte:window
  onpointerdowncapture={onDown}
  onkeydowncapture={onKey}
  onscrollcapture={() => {
    placeCard();
    if (!menu?.at) placeMenu();
  }}
  onresize={() => {
    placeCard();
    placeMenu();
  }}
/>

{#if card}
  {@const conn = card.conn}
  {@const id = card.id}
  {@const name = conn.memberName(id)}
  {@const look = cardLook(id, conn.skinOf(id))}
  <div
    class="card"
    role="dialog"
    aria-label={t('people.card.label', { name })}
    tabindex="-1"
    data-testid="person-card"
    data-user={id}
    bind:this={cardBox}
    style:left="{cardAt.left}px"
    style:top="{cardAt.top}px"
    onpointerenter={() => people.stay()}
    onpointerleave={(e) => e.pointerType === 'mouse' && people.leave()}
    onfocusin={() => people.pin()}
  >
    <UserCard
      {id}
      name={self ? t('people.nameYou', { name }) : name}
      key={shortId(id)}
      fullKey={id}
      src={conn.avatarOf(id)}
      background={conn.cardOf(id)}
      seed={look.seed}
      tier={look.tier}
      heat={look.heat}
      role={member && (member.muted_until ?? 0) > now ? t('people.timedOut') : member?.bot ? t('people.bot') : member && member.role !== 'member' && member.role !== 'regular' ? t(ROLE_LABEL[member.role]) : undefined}
      bot={member?.bot}
      groups={conn.groups.filter((g) => member?.groups?.includes(g.id))}
      status={status.text}
      live={status.live}
      {speaking}
      away={!!member && !member.online}
    >
      {#snippet actions()}
        {#if self}
          <button class="btn" data-testid="card-profile" title={t('people.editProfile')} onclick={() => act(() => (app.dialog = { kind: 'settings', tab: 'profile' }))}>
            <span class="truncate">{t('people.editProfile')}</span>
          </button>
          {#if conn.has('cases_switch')}
            <button class="btn" data-testid="card-collection" title={t('people.collection')} onclick={() => act(() => app.openCollection(conn))}>
              <span class="truncate">{t('people.collection')}</span>
              {#if conn.casesOn && conn.cases.n > 0}
                <span class="count" aria-label={tn('cases.waiting', conn.cases.n)}>{conn.cases.n}</span>
              {/if}
            </button>
          {/if}
        {:else}
          {#if member && conn.has('dm')}
            <button class="btn primary" data-testid="member-message" title={t('people.message')} onclick={message}>
              <span class="truncate">{t('people.message')}</span>
            </button>
          {/if}
          {#if member?.online && conn.has('poke')}
            <button
              class="btn"
              data-testid="member-poke"
              title={t('people.poke')}
              aria-expanded={pokeText !== null}
              onclick={() => (pokeText = pokeText === null ? '' : null)}
            >
              <span class="truncate">{t('people.poke')}</span>
            </button>
          {/if}
        {/if}
        <button
          class="icon-btn more"
          data-testid="member-menu"
          aria-label={t('people.more', { name })}
          title={t('people.more', { name })}
          aria-haspopup="menu"
          aria-expanded={!!menu?.fromCard}
          bind:this={moreButton}
          onclick={toggleMore}
        >
          <Icon name="more" />
        </button>
      {/snippet}
      {#snippet extra()}
        {#if member?.bot && conn.has('bot_invite')}
          {@const reads = conn.botReads[id]}
          {@const named = (reads ?? []).map((c) => conn.channel(c)).filter((c) => !!c && c.kind !== 'dm')}
          <!-- What a bot is to the people who share the server with it, one line each in a well. -->
          <div class="facts" data-testid="bot-facts">
            <dl>
              {#if member.bot_by}
                <div>
                  <dt>{t('people.botAddedBy')}</dt>
                  <dd class="cut" data-testid="bot-added-by">
                    {member.bot_at
                      ? t('people.botAddedByValue', { name: conn.memberName(member.bot_by), date: formatDayShort(member.bot_at) })
                      : conn.memberName(member.bot_by)}
                  </dd>
                </div>
              {/if}
              {#if reads}
                <div>
                  <dt>{t('people.botReads')}</dt>
                  <dd>
                    {#if named.length}
                      <button class="link" data-testid="bot-reads" aria-expanded={readsOpen} onclick={() => (readsOpen = !readsOpen)}>
                        {tn('people.botReadsValue', named.length)}
                      </button>
                    {:else}
                      <span data-testid="bot-reads">{t('people.botReadsNone')}</span>
                    {/if}
                  </dd>
                </div>
              {/if}
            </dl>
            {#if readsOpen && named.length}
              <ul class="reads" aria-label={t('people.botReadsList', { name })} data-testid="bot-reads-list">
                {#each named as c (c!.id)}
                  <li class="truncate">{c!.kind === 'voice' ? c!.name : `# ${c!.name}`}</li>
                {/each}
              </ul>
            {/if}
          </div>
        {/if}
        {#if pokeText !== null && !self}
          <form
            class="poke"
            onsubmit={(e) => {
              e.preventDefault();
              poke();
            }}
          >
            <!-- svelte-ignore a11y_autofocus -->
            <input
              class="input"
              data-testid="poke-text"
              maxlength={MAX_POKE_LEN}
              placeholder={t('people.poke.placeholder')}
              aria-label={t('people.poke.placeholder')}
              autofocus
              bind:value={pokeText}
            />
            <button class="btn primary" data-testid="poke-send">{t('people.poke.send')}</button>
          </form>
        {/if}
        {#if together && !self}
          <label class="field" data-testid="voice-volume">
            <span class="label">
              {t('sidebar.volume.label', { name, percent: Math.round(app.settings.volumeOf(id) * 100) })}
            </span>
            <input
              type="range"
              min="0"
              max={MAX_VOLUME * 100}
              step="5"
              value={Math.round(app.settings.volumeOf(id) * 100)}
              oninput={(e) => voice.setUserVolume(id, Number(e.currentTarget.value) / 100)}
            />
          </label>
        {/if}
      {/snippet}
    </UserCard>
    {#if reach}
      {#if !card.pinned}
        <span class="bridge" aria-hidden="true" data-side={reach.side} style:--room="{reach.room}px" style:--from="{reach.from}px" style:--span="{reach.span}px" bind:this={bridge}></span>
      {/if}
      {#if reach.arrow !== null}
        <span class="arrow" aria-hidden="true" data-testid="card-arrow" data-side={reach.side} style:--at="{reach.arrow}px"></span>
      {/if}
    {/if}
  </div>
{/if}

<!-- The name of a fact: in few letters where the whole would not fit one line, and whole on
     hover and to a screen reader. -->
{#snippet term(full: string, short: string)}
  {#if short === full}
    <dt>{full}</dt>
  {:else}
    <dt title={full}><span aria-hidden="true">{short}</span><span class="sr">{full}</span></dt>
  {/if}
{/snippet}

<!-- What goes up from them and what comes down to them, in one line. An arrow is a picture: the
     word is said, and shown on hover. -->
{#snippet both(up: string, down: string)}
  <dd class="both">
    <span class="way" title={t('people.sending')}>
      <span class="arrow" aria-hidden="true">↑</span><span class="sr">{t('people.sending')}</span>
      {up}
    </span>
    <span class="way" title={t('people.receiving')}>
      <span class="arrow" aria-hidden="true">↓</span><span class="sr">{t('people.receiving')}</span>
      {down}
    </span>
  </dd>
{/snippet}

{#if menu}
  {@const conn = menu.conn}
  {@const id = menu.id}
  {@const myRank = conn.me ? rankOf(conn.me.role) : 0}
  {@const isOwner = conn.me?.role === 'owner'}
  <div
    class="popover menu scroll"
    role="menu"
    tabindex="-1"
    aria-label={t('people.more', { name: conn.memberName(id) })}
    data-testid="person-menu"
    data-user={id}
    bind:this={menuBox}
    style:left="{menuAt.left}px"
    style:top="{menuAt.top}px"
    onkeydown={onMenuKey}
  >
    {#if !menu.fromCard && !card}
      <button class="menu-item" role="menuitem" data-testid="member-card" onclick={showCard}>{t('people.showCard')}</button>
    {/if}
    <button class="menu-item" role="menuitem" data-testid="member-copy-id" onclick={() => copyId(id)}>
      {copied ? t('common.copied') : t('people.copyIdentity')}
    </button>
    {#if about && conn.has('presence')}
      <button class="menu-item" role="menuitem" data-testid="presence-details" aria-expanded={details} onclick={() => (details = !details)}>
        {t('people.connection')}
        <span class="turn"><Icon name="chevron" size={14} /></span>
      </button>
      {#if details && conn.presence[id]}
        {@const p = conn.presence[id]}
        {@const idle = now - (p.active_at ?? now)}
        <!-- One well for all of them, a tone under the menu: they belong to the entry above, and
             end where the well ends. Every fact is one line: a name too long for it is said in
             fewer letters, and in full to whoever rests on it or hears it. -->
        <div class="facts" data-testid="presence">
          {#if p.voice}
            <p class="label">{t('people.facts.connection')}</p>
          {/if}
          <dl>
            {#if p.online_since}
              <div>
                <dt>{t('people.connectedFor')}</dt>
                <dd data-testid="presence-online">{formatSpan(now - p.online_since)}</dd>
              </div>
              <div>
                <dt>{t('people.idleFor')}</dt>
                <dd>{idle < 60_000 ? t('people.activeNow') : formatSpan(idle)}</dd>
              </div>
            {:else}
              <div>
                <dt>{t('people.connected')}</dt>
                <dd>{t('people.notConnected')}</dd>
              </div>
            {/if}
            <div>
              <dt>{t('people.memberSince')}</dt>
              <dd><time datetime={new Date(p.joined_at).toISOString()} title={formatDate(p.joined_at)}>{formatDayShort(p.joined_at)}</time></dd>
            </div>
            {#if p.online_since}
              <div>
                <dt>{t('people.devices')}</dt>
                <dd>{p.devices}</dd>
              </div>
            {/if}
          </dl>
          {#if p.voice}
            <p class="label">{t('people.facts.voice')}</p>
            <dl>
              <div>
                {@render term(t('people.inVoiceFor'), t('people.inVoiceFor.short'))}
                <dd>{formatSpan(now - p.voice.since)}</dd>
              </div>
              <div>
                <dt>{t('people.ping')}</dt>
                <dd>{p.voice.rtt === undefined ? '–' : `${Math.round(p.voice.rtt)} ms`}</dd>
              </div>
              <div>
                {@render term(t('people.loss'), t('people.loss.short'))}
                {@render both(percent(p.voice.loss_up), percent(p.voice.loss_down))}
              </div>
              <div>
                {@render term(t('people.rate'), t('people.rate.short'))}
                {@render both(`${formatBytes(p.voice.rate_up)}/s`, `${formatBytes(p.voice.rate_down)}/s`)}
              </div>
              <div>
                {@render term(t('people.total'), t('people.total.short'))}
                {@render both(formatBytes(p.voice.bytes_up), formatBytes(p.voice.bytes_down))}
              </div>
            </dl>
          {/if}
        </div>
      {/if}
    {/if}
    {#if about}
      {#if conn.has('dm') && !aboutSelf}
        {@const blocked = conn.blocked.includes(id)}
        <button class="menu-item" role="menuitem" data-testid="member-block" onclick={() => act(() => conn.block(id, !blocked))}>
          {blocked ? t('people.unblock') : t('people.block')}
        </button>
      {/if}
      {#if conn.has('bot') && conn.canManage && !aboutSelf && rankOf(about.role) < myRank && (about.bot || about.role === 'member')}
        <button class="menu-item" role="menuitem" data-testid={about.bot ? 'remove-bot' : 'make-bot'} onclick={() => act(() => conn.setBot(id, !about.bot))}>
          {about.bot ? t('people.removeBot') : t('people.makeBot')}
        </button>
      {/if}
      {#if about.bot}
        <!-- A bot holds no role: nothing here offers one. -->
      {:else if isOwner && !aboutSelf && about.role !== 'admin'}
        <button class="menu-item" role="menuitem" data-testid="make-admin" onclick={() => setRole('admin')}>
          {t('people.makeAdmin')}
        </button>
      {:else if isOwner && !aboutSelf && about.role === 'admin'}
        <button class="menu-item" role="menuitem" data-testid="remove-admin" onclick={() => setRole(conn.hasRegular ? 'regular' : 'member')}>
          {t('people.removeAdmin')}
        </button>
      {/if}
      {#if !about.bot && conn.hasRegular && !aboutSelf && myRank >= rankOf('mod') && rankOf(about.role) < myRank && rankOf(about.role) <= rankOf('regular')}
        {#if about.role === 'member'}
          <button class="menu-item" role="menuitem" data-testid="make-regular" onclick={() => setRole('regular')}>
            {t('people.makeRegular')}
          </button>
        {:else}
          <button class="menu-item" role="menuitem" data-testid="remove-regular" onclick={() => setRole('member')}>
            {t('people.removeRegular')}
          </button>
        {/if}
      {/if}
      {#if !about.bot && conn.has('mod') && conn.canManage && !aboutSelf && rankOf(about.role) < myRank}
        {#if about.role === 'member' || about.role === 'regular'}
          <button class="menu-item" role="menuitem" data-testid="make-mod" onclick={() => setRole('mod')}>
            {t('people.makeMod')}
          </button>
        {:else if about.role === 'mod'}
          <button class="menu-item" role="menuitem" data-testid="remove-mod" onclick={() => setRole(conn.hasRegular ? 'regular' : 'member')}>
            {t('people.removeMod')}
          </button>
        {/if}
      {/if}
      {#if conn.canManage && conn.groups.length > 0}
        <p class="label groups-head">{t('people.groups')}</p>
        {#each conn.groups as g (g.id)}
          <label class="menu-item check">
            <input
              type="checkbox"
              data-testid="member-group-{g.name}"
              checked={about.groups?.includes(g.id)}
              onchange={(e) => {
                conn.setGroupMember(g.id, id, e.currentTarget.checked);
                settle(e.currentTarget, () => conn.members[id]?.groups?.includes(g.id) ?? false);
              }}
            />
            <span class="truncate">{g.name}</span>
          </label>
        {/each}
      {/if}
      {#if conn.canSwitchCases && conn.casesOn}
        <button class="menu-item" role="menuitem" data-testid="member-gift" onclick={() => act(() => (app.dialog = { kind: 'gift-cases', conn, user: id }))}>
          {t('people.giveCases')}
        </button>
      {/if}
      {#if conn.outranks(id)}
        {@const theirs = conn.voice[id]}
        {#if theirs}
          <button class="menu-item" role="menuitem" data-testid="mod-voice-mute" onclick={() => act(() => conn.voiceMute(id, !theirs.gagged))}>
            {theirs.gagged ? t('people.voiceUnmute') : t('people.voiceMute')}
          </button>
          <button class="menu-item" role="menuitem" data-testid="mod-voice-kick" onclick={() => act(() => conn.voiceKick(id))}>
            {t('people.voiceKick')}
          </button>
        {/if}
        {#if timedOut}
          <button class="menu-item" role="menuitem" data-testid="mod-end-timeout" onclick={() => act(() => conn.timeout(id, null))}>
            {t('people.endTimeout')}
          </button>
        {:else}
          <button class="menu-item" role="menuitem" data-testid="mod-timeout" onclick={() => moderate('timeout')}>
            {t('people.timeOut')}
          </button>
        {/if}
        <button class="menu-item danger" role="menuitem" data-testid="mod-kick" onclick={() => moderate('kick')}>
          {t('people.kick')}
        </button>
        <button class="menu-item danger" role="menuitem" data-testid="mod-ban" onclick={() => moderate('ban')}>
          {t('people.ban')}
        </button>
      {/if}
    {/if}
  </div>
{/if}

<style>
  .card {
    position: fixed;
    z-index: var(--z-float);
    border-radius: var(--radius);
    animation: settle var(--dur) var(--ease);
  }

  .card:focus {
    outline: none;
  }

  /* Points at whoever the card is of: the half of a square on its corner that is outside the
     card, 8px out (ARROW), in the card's own surface and ring. It starts at the card's edge,
     so it covers the ring there and lies on nothing of the card. Only drawn: the pointer
     goes through it. */
  .arrow {
    position: absolute;
    width: 11.3px;
    height: 11.3px;
    margin: -5.65px;
    background: var(--surface);
    box-shadow: 0 0 0 1px var(--ring);
    clip-path: polygon(-2px -2px, -2px calc(100% + 2px), calc(100% + 2px) calc(100% + 2px));
    pointer-events: none;
  }

  /* The way from a person to a card that only passes by: nothing to see, and the pointer on
     it is on the card, so the card does not go while the pointer is on its way over. As long
     as the person along the card's edge, and no longer: nothing else is covered. */
  .bridge {
    position: absolute;
  }

  .bridge[data-side='left'],
  .bridge[data-side='right'] {
    top: var(--from);
    width: var(--room);
    height: var(--span);
  }

  .bridge[data-side='top'],
  .bridge[data-side='bottom'] {
    left: var(--from);
    width: var(--span);
    height: var(--room);
  }

  .bridge[data-side='left'] {
    right: 100%;
  }

  .bridge[data-side='right'] {
    left: 100%;
  }

  .bridge[data-side='top'] {
    bottom: 100%;
  }

  .bridge[data-side='bottom'] {
    top: 100%;
  }

  .arrow[data-side='left'] {
    left: 0;
    top: var(--at);
    transform: rotate(45deg);
  }

  .arrow[data-side='top'] {
    left: var(--at);
    top: 0;
    transform: rotate(135deg);
  }

  .arrow[data-side='right'] {
    left: 100%;
    top: var(--at);
    transform: rotate(225deg);
  }

  .arrow[data-side='bottom'] {
    left: var(--at);
    top: 100%;
    transform: rotate(315deg);
  }

  .more {
    margin-left: auto;
  }

  .poke {
    display: flex;
    gap: var(--s2);
  }

  .poke .input {
    min-width: 0;
    flex: 1;
  }

  .field input {
    width: 100%;
    /* A slider comes with a margin of its own, which would push it into the padding. */
    margin-inline: 0;
    accent-color: var(--accent);
  }

  .menu {
    position: fixed;
    max-width: min(288px, calc(100vw - 2 * var(--s2)));
    max-height: calc(100dvh - 2 * var(--s2));
  }

  .groups-head {
    padding: var(--s2) var(--s3) 0;
  }

  /* The entry that opens the facts shows which way it stands. */
  .turn {
    display: flex;
    margin-left: auto;
    color: var(--text-3);
    transition: transform var(--dur) var(--ease);
  }

  [aria-expanded='false'] > .turn {
    transform: rotate(-90deg);
  }

  /* A well: the darkest surface, a tone under the menu in every theme; in the light ones the
     step is small, and the hairline holds the edge. It is as wide as a menu gets (288px less
     the menu's own edge), so that the menu keeps its width while the numbers in it change. */
  .facts {
    width: 272px;
    max-width: 100%;
    margin: 2px 0 var(--s1);
    padding: var(--s2) var(--s3);
    border-radius: var(--radius-s);
    background: var(--surface-rail);
    box-shadow: inset 0 0 0 1px var(--ring);
    font-size: var(--fs-s);
    color: var(--text-2);
  }

  /* On a card the well is as wide as the card; a long name is cut, not the line broken. */
  [data-testid='bot-facts'] {
    width: auto;
    margin: 0;
  }

  .facts dd.cut {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .facts .link {
    padding: 0;
    border: 0;
    background: none;
    color: var(--text);
    font: inherit;
    cursor: pointer;
    text-decoration: underline;
    text-decoration-color: var(--text-3);
    text-underline-offset: 2px;
  }

  .reads {
    display: grid;
    gap: 2px;
    margin: var(--s2) 0 0;
    padding: 0;
    list-style: none;
    color: var(--text);
  }

  .facts .label {
    margin: 0 0 var(--s1);
  }

  .facts dl + .label {
    margin-top: var(--s3);
  }

  /* A fact is one line, each for itself: its value keeps its width, and a name that still does
     not fit beside it is cut short. */
  .facts dl {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--s1);
    margin: 0;
  }

  .facts dl > div {
    display: flex;
    justify-content: space-between;
    gap: var(--s3);
  }

  .facts dt {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .facts dd {
    flex: none;
    margin: 0;
    text-align: right;
    white-space: nowrap;
    color: var(--text);
    font-variant-numeric: tabular-nums;
  }

  .both {
    display: flex;
    gap: var(--s2);
  }

  /* Wide enough for most of what stands there, so that the three lines read as columns. */
  .way {
    min-width: 5em;
  }

  .arrow {
    color: var(--text-3);
  }

  /* Said, not shown. */
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
</style>
