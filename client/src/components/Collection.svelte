<script lang="ts">
  // What someone has of cases on one server, in one dialog: the cases and how they are earned,
  // opening one, the items, and their own card as the others see it.
  //
  // Opening is the server's: the button asks (`conn.openCase`), and only its answer, the item
  // that was in the case, starts the picture (CaseOpening.svelte). Until then the case stays
  // shut. A refusal is said here in the interface's words, and nothing runs.
  //
  // Fusing ten items of a tier into one of the next is a mode of the same dialog: the crucible
  // (Crucible.svelte) takes the place of the case, and the shelf shows the tier that is fused,
  // to pick from. It is the server's too, and what it takes is gone for good, so nothing is
  // sent before all ten lie there and the button says so.
  // docs/design/identity.md, section 9.3.
  import { onDestroy, tick, untrack } from 'svelte';
  import { fade } from 'svelte/transition';
  import { app } from '../lib/app.svelte';
  import { calm } from '../lib/calm';
  import { fusable } from '../lib/cases';
  import { formatNumber, t, tn, type Key } from '../lib/i18n.svelte';
  import { cardLook, factsOf, lookOf } from '../lib/look';
  import { rankOf, type CaseItem } from '../lib/protocol';
  import type { ServerConn } from '../lib/server.svelte';
  import { ODDS, TIERS, TIER_COLOUR, type Item, type Tier } from '../lib/skin';
  import { fingerprint } from '../lib/util';
  import CaseOpening from './CaseOpening.svelte';
  import Crucible from './Crucible.svelte';
  import ItemGrid, { type Shelved } from './ItemGrid.svelte';
  import Modal from './Modal.svelte';
  import SkinBand from './SkinBand.svelte';
  import UserCard from './UserCard.svelte';

  let { conn, onclose }: { conn: ServerConn; onclose: () => void } = $props();

  const HEAT = { minimumFractionDigits: 3, maximumFractionDigits: 3 };
  /** How long the server is waited for before it is said that it has not answered. */
  const PATIENCE_MS = 10_000;

  const told = (v: unknown) => (typeof v === 'number' && Number.isInteger(v) && v > 0 ? v : null);
  const minutes = $derived(told(conn.info?.limits?.case_minutes));
  const daily = $derived(told(conn.info?.limits?.cases_daily));
  const room = $derived(told(conn.info?.limits?.items));

  const held = $derived(conn.cases.n);
  const full = $derived(room !== null && conn.cases.items.length >= room);
  // Members ("Mitglied") and above earn cases; guests do not.
  const earning = $derived(rankOf(conn.me?.role ?? 'member') >= rankOf('regular'));

  // The timer to the next case: the connection keeps it running (conn.caseMs), open or not.
  // ponytail: an estimate on this clock, put right whenever the server says how far it is.
  const caseMs = $derived(conn.caseStepMs);
  const doneToday = $derived(daily !== null && conn.cases.today >= daily);
  const counting = $derived(conn.casesCounting);
  const counted = $derived(conn.caseMs);
  const clock = (ms: number) => {
    const s = Math.max(0, Math.ceil(ms / 1000));
    return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
  };

  // --- words for a tier, a finish, an item ----------------------------------

  const tierName = (tier: Tier) => t(`cases.tier.${tier}`);
  /** A finish in the language in use; one this language has no word for yet goes by its id. */
  function finishName(finish: string): string {
    const key = `cases.finish.${finish}`;
    const said = t(key as Key);
    return said === key ? finish : said;
  }
  /** A tier's colour as a ring around a picture: data, as a group's colour is. */
  const ring = (tier: Tier) => `0 0 0 2px ${TIER_COLOUR[tier]}`;
  const heatOf = (look: Item) => formatNumber(look.heat, HEAT);

  // --- the shelf ------------------------------------------------------------

  let only = $state<Tier | ''>('');
  let order = $state<'new' | 'rare'>('new');
  let chosen = $state<string | null>(null);
  let discarding = $state(false);

  /** The ids held when a case was asked for: until its picture has been shown, nothing newer is. */
  let before = $state<Set<string> | null>(null);
  /** The shelf as it was when items were given to be fused, until what came of them is shown. */
  let frozen = $state.raw<CaseItem[] | null>(null);
  const items = $derived(frozen ?? (before ? conn.cases.items.filter((i) => before!.has(i.id)) : conn.cases.items));

  /** The 760 px below, where the two columns are one. */
  const oneColumn = () => matchMedia('(max-width: 760px)').matches;
  /** How high the right-hand column can be: what the dialog shows at once, without the space round it. */
  let sideHeight = $state(0);
  $effect(() => {
    const around = side?.closest('.collection')?.closest('.scroll');
    if (!around) return;
    const measure = () => {
      const { paddingTop, paddingBottom } = getComputedStyle(around);
      sideHeight = around.clientHeight - parseFloat(paddingTop) - parseFloat(paddingBottom);
    };
    const watch = new ResizeObserver(measure);
    watch.observe(around);
    return () => watch.disconnect();
  });

  /** An item as it is shown and spoken of. */
  function shelved(item: CaseItem): Shelved {
    // An item is what `cases.ts` let through; were it not, it is shown as the commonest.
    const look = lookOf(item) ?? { tier: 'grey', seed: item.id, heat: 0.5 };
    const facts = factsOf(look);
    return { id: item.id, look, tier: look.tier, finish: finishName(facts.finish), pattern: facts.pattern, heat: heatOf(look) };
  }

  const shelf = $derived.by((): Shelved[] => {
    // Picking what to give up: one tier, and the oldest first, as the server lists them.
    if (picking) return items.filter((i) => i.tier === meltRank).map(shelved);
    const all = items.map(shelved);
    all.reverse();
    const kept = only ? all.filter((i) => i.tier === only) : all;
    if (order === 'rare') {
      const rank = (i: Shelved) => TIERS.indexOf(i.tier);
      // A sort keeps the order of equals: within a tier the newest stay first.
      kept.sort((a, b) => rank(b) - rank(a) || b.look.heat - a.look.heat);
    }
    return kept;
  });
  const picked = $derived(chosen ? (shelf.find((i) => i.id === chosen) ?? null) : null);
  const tiersHeld = $derived(TIERS.filter((tier) => items.some((i) => TIERS[i.tier] === tier)));

  // An item that is gone, or filtered away, is not the chosen one; and a new choice starts at rest.
  $effect(() => {
    if (chosen && !picked) chosen = null;
  });
  $effect(() => {
    void chosen;
    discarding = false;
  });
  // On a narrow window the item picked stands above the shelf: picking one brings it into view.
  // Beside the shelf it stands at the top of a column that scrolls by itself, so that the shelf
  // stays where it is under the pointer.
  let pickedBox = $state<HTMLElement>();
  let side = $state<HTMLElement>();
  /** The choice was made here, not by a press: nothing scrolls for it. */
  let quiet = false;
  $effect(() => {
    if (!chosen || !pickedBox) return;
    if (!quiet && oneColumn()) pickedBox.scrollIntoView({ block: 'nearest' });
    else if (!oneColumn()) side?.scrollTo({ top: 0 });
    quiet = false;
  });
  // A filter for a tier of which nothing is left shows everything again.
  $effect(() => {
    if (only && !tiersHeld.includes(only)) only = '';
  });

  function discard() {
    if (!picked) return;
    conn.dropItem(picked.id);
    discarding = false;
  }

  // --- opening --------------------------------------------------------------

  let scene = $state<CaseOpening>();
  let phase = $state<'idle' | 'opening' | 'rolling' | 'reveal'>('idle');
  let won = $state<Item | null>(null);
  /** The id of what was in the case opened last, to put it on the card. */
  let wonId = $state<string | null>(null);
  /** The server has been asked and has not answered. */
  let asking = $state(false);
  let refusal = $state<Key | null>(null);
  let patience: ReturnType<typeof setTimeout> | undefined;

  const busy = $derived(asking || phase === 'opening' || phase === 'rolling');
  // The shelf shows what was in the case once the picture has: at the reveal, or when nothing came.
  // Not on `busy`: between the answer and the first frame of the opening nothing is busy.
  $effect(() => {
    if (phase === 'reveal' || (!asking && !wonId)) before = null;
  });
  /** Why no case can be opened now, if none can. */
  const blocked = $derived<Key | null>(!conn.casesOn ? 'cases.refused.off' : held === 0 ? 'cases.refused.none' : full ? 'cases.refused.full' : null);

  function open() {
    if (busy || blocked) return;
    refusal = null;
    // The sound has to be asked for from the press; the picture waits for the answer.
    scene?.prime();
    if (!conn.openCase()) {
      refusal = blocked ?? 'cases.refused.silent';
      return;
    }
    scene?.reset();
    wonId = null;
    before = new Set(conn.cases.items.map((i) => i.id));
    asking = true;
    clearTimeout(patience);
    patience = setTimeout(() => {
      if (!asking) return;
      asking = false;
      conn.caseGivenUp();
      refusal = 'cases.refused.silent';
    }, PATIENCE_MS);
  }

  // The answer: what was in the case. Only now does anything move.
  $effect(() => {
    const item = conn.caseOpened;
    if (!asking || !item) return;
    untrack(() => {
      asking = false;
      clearTimeout(patience);
      wonId = item.id;
      void scene?.run(lookOf(item) ?? { tier: 'grey', seed: item.id, heat: 0.5 });
    });
  });
  // A refusal: the server names the request it refuses, so nothing else it says is taken for
  // one. Said in our words, by the reason it gives.
  const REFUSED: Record<string, Key> = { no_case: 'cases.refused.none', full: 'cases.refused.full', cases_off: 'cases.refused.off', silent: 'cases.refused.silent' };
  $effect(() => {
    const code = conn.caseRefused;
    if (!asking || code === null) return;
    untrack(() => {
      asking = false;
      clearTimeout(patience);
      refusal = REFUSED[code] ?? 'cases.refused.other';
    });
  });
  // What was in it is the chosen one on the shelf, once it is shown and the shelf has it.
  let offered: string | null = null;
  $effect(() => {
    if (phase !== 'reveal' || !wonId || wonId === offered || !conn.cases.items.some((i) => i.id === wonId)) return;
    offered = wonId;
    only = '';
    quiet = true;
    chosen = wonId;
  });
  onDestroy(() => {
    clearTimeout(patience);
    // What was being filled in stops: there is no crucible any more.
    pour += 1;
  });

  // --- fusing ---------------------------------------------------------------

  /** How many make one here; 0 where the server fuses none, and then nothing is offered. */
  const takes = $derived(conn.fuseTakes);
  let fusing = $state(false);
  /** Why nothing can be fused, said when the button is pressed: too few, or cases are off. */
  let explain = $state(false);
  /** The tier that is fused, by its rank. */
  let meltRank = $state(0);
  /** A place in the crucible each: the id of the item in it, or none. */
  let slots = $state<(string | null)[]>([]);
  let crucible = $state<Crucible>();
  let melting = $state<'choose' | 'asking' | 'melting' | 'struck' | 'reveal'>('choose');
  let made = $state<Item | null>(null);
  let madeId = $state<string | null>(null);
  /** Goes up with every press: whatever was being filled in stops. */
  let pour = 0;
  let stage = $state<HTMLElement>();
  let stageHeight = $state(0);
  let again = $state('');
  /** In a low window there is no room for the crucible and the shelf at once: they go by together (the 640 px below). */
  let windowHeight = $state(0);
  const low = $derived(windowHeight <= 640);
  let grid = $state<HTMLElement>();
  let foot = $state<HTMLElement>();
  let startButton = $state<HTMLElement>();

  const picking = $derived(fusing && melting !== 'reveal');
  /** The tiers that can be fused, with how many of each there are to give up: none that is on the card. */
  const melts = $derived(TIERS.slice(0, -1).map((tier, rank) => ({ tier, rank, count: fusable(frozen ? { ...conn.cases, items: frozen } : conn.cases, rank).length })));
  const enough = $derived(takes > 0 && melts.some((m) => m.count >= takes));
  const taken = $derived(new Set(slots.filter((id) => id !== null)));
  const pieces = $derived.by(() => {
    const byId = new Map(items.map((i) => [i.id, i]));
    return slots.map((id) => {
      const item = id === null ? undefined : byId.get(id);
      return item ? shelved(item) : null;
    });
  });
  const inIt = $derived(pieces.filter((p) => p !== null).length);
  /** What came of it stands large in the crucible: it is marked on the shelf, and not shown a second time beside it. */
  const beside = $derived(picked && !(fusing && picked.id === madeId) ? picked : null);
  const saidOf = (p: Shelved) => t('cases.item.said', { tier: tierName(p.tier), finish: p.finish, pattern: p.pattern, heat: p.heat });

  // What a second device of ours fused, threw away or put on the card meanwhile is no longer to
  // be given up from here.
  $effect(() => {
    if (!fusing || melting !== 'choose' || frozen) return;
    const there = new Set(fusable(conn.cases, meltRank).map((i) => i.id));
    if (slots.some((id) => id !== null && !there.has(id))) slots = slots.map((id) => (id !== null && there.has(id) ? id : null));
  });

  /** "Fuse…": the tier `wanted`, where one was named. */
  function startFusing(wanted?: number) {
    explain = !conn.casesOn || !enough;
    if (explain) return;
    if (fusing && melting === 'reveal') changed = performance.now();
    // The tier the shelf was showing, where there are enough of it; else the commonest there are.
    const shown = melts.find((m) => m.tier === only && m.count >= takes);
    choose(wanted ?? (shown ?? melts.find((m) => m.count >= takes)!).rank);
    refusal = null;
    chosen = null;
    fusing = true;
    void tick().then(() => {
      stage?.closest('.scroll')?.scrollTo({ top: 0 });
      foot?.querySelector<HTMLElement>('[data-testid="fuse-fill"]')?.focus({ preventScroll: true });
    });
  }

  /** The tier `rank` is fused, from an empty crucible. */
  function choose(rank: number) {
    pour += 1;
    meltRank = rank;
    slots = Array.from({ length: takes }, () => null);
    crucible?.reset();
    melting = 'choose';
    made = null;
    madeId = null;
  }

  function stopFusing() {
    pour += 1;
    // What came of it is shown beside the shelf now; nothing scrolls for that.
    quiet = chosen !== null && chosen === madeId;
    const now = document.activeElement;
    const [mine, keys] = [!!now?.closest('.collection'), !!now?.matches(':focus-visible')];
    // Whoever was here goes on from the button that led in; by the keyboard it is brought into view.
    if (mine || now === document.body) void tick().then(() => startButton?.focus({ preventScroll: !keys }));
    fusing = false;
    refusal = null;
    slots = [];
  }

  /** Where the shelf shows an item; from below it, for one that is out of view. */
  function boxOf(id: string): DOMRect {
    const around = grid?.closest('.scroll')?.getBoundingClientRect();
    const band = grid?.querySelector(`[data-item="${CSS.escape(id)}"] .band`)?.getBoundingClientRect();
    if (band && (!around || (band.bottom > around.top && band.top < around.bottom))) return band;
    const mine = grid?.getBoundingClientRect() ?? new DOMRect();
    return new DOMRect(mine.left + mine.width / 2 - 70, around?.bottom ?? window.innerHeight, 140, 45);
  }

  function lay(id: string, from: DOMRect) {
    const place = slots.indexOf(null);
    const item = conn.cases.items.find((i) => i.id === id);
    if (place < 0 || !item) return;
    slots[place] = id;
    crucible?.prime();
    void crucible?.put(place, shelved(item).look, from);
  }

  function removeFrom(place: number) {
    pour += 1;
    const piece = pieces[place];
    if (melting !== 'choose' || !piece) return;
    crucible?.prime();
    crucible?.take(place, piece.look, boxOf(piece.id));
    slots[place] = null;
    // Taken out by the keyboard: the crucible went on to the next piece, if there is one.
    const gone = document.activeElement?.getAttribute('data-item') === piece.id && !!stage?.contains(document.activeElement);
    if (gone) void tick().then(() => foot?.querySelector<HTMLElement>('[data-testid="fuse-fill"]')?.focus({ preventScroll: true }));
  }

  function toggle(id: string, band: Element | null) {
    pour += 1;
    refusal = null;
    const place = slots.indexOf(id);
    if (place >= 0) removeFrom(place);
    else if (!slots.includes(null)) {
      // Said to a screen reader each time it is tried: the same words again would be silent.
      again = again === '' ? '\u00a0' : '';
      crucible?.nudge();
    } else lay(id, band?.getBoundingClientRect() ?? boxOf(id));
  }

  /** The oldest that are left, one after another, until every place has one. */
  async function fill() {
    const mine = ++pour;
    refusal = null;
    crucible?.prime();
    for (const item of fusable(conn.cases, meltRank)) {
      if (mine !== pour || !fusing || melting !== 'choose' || !slots.includes(null)) return;
      if (slots.includes(item.id) || item.id === conn.cases.worn) continue;
      lay(item.id, boxOf(item.id));
      await new Promise((done) => setTimeout(done, 65));
    }
  }

  /** Brings the crucible into view, where it goes by with the shelf: what happens now happens there. */
  function showCrucible(): void {
    const around = stage?.closest('.scroll');
    const bowl = stage?.querySelector('[data-testid="crucible"]')?.getBoundingClientRect();
    if (!around || !bowl) return;
    const view = around.getBoundingClientRect();
    if (bowl.top >= view.top && bowl.bottom <= view.bottom) return;
    around.scrollTo({ top: around.scrollTop + bowl.top + bowl.height / 2 - (view.top + view.height / 2), behavior: calm() ? 'auto' : 'smooth' });
  }

  function fuse() {
    const ids = slots.filter((id) => id !== null);
    if (melting !== 'choose' || ids.length !== takes) return;
    pour += 1;
    refusal = null;
    crucible?.prime();
    frozen = [...conn.cases.items];
    if (!conn.fuse(ids)) {
      frozen = null;
      refusal = conn.casesOn ? 'cases.fuse.refused.silent' : 'cases.refused.off';
      return;
    }
    showCrucible();
    crucible?.ask();
    clearTimeout(patience);
    patience = setTimeout(() => {
      if (melting !== 'asking') return;
      conn.fuseGivenUp();
      notFused('cases.fuse.refused.silent');
    }, PATIENCE_MS);
  }

  /** Nothing came of it: the pieces go back to their places, those that are still ours. */
  function notFused(why: Key) {
    clearTimeout(patience);
    refusal = why;
    frozen = null;
    crucible?.back();
  }

  $effect(() => {
    const item = conn.fused;
    if (melting !== 'asking' || !item) return;
    untrack(() => {
      clearTimeout(patience);
      madeId = item.id;
      void crucible?.run(lookOf(item) ?? { tier: 'grey', seed: item.id, heat: 0.5 });
    });
  });
  const NOT_FUSED: Record<string, Key> = { not_found: 'cases.fuse.refused.gone', worn: 'cases.fuse.refused.worn', cases_off: 'cases.refused.off', silent: 'cases.fuse.refused.silent' };
  $effect(() => {
    const code = conn.fuseRefused;
    if (melting !== 'asking' || code === null) return;
    untrack(() => notFused(NOT_FUSED[code] ?? 'cases.fuse.refused.other'));
  });
  /**
   * When the buttons under the crucible last became others: what came of it was there, or the next
   * is chosen after it. A press that was meant for one of those before, or the second of a double
   * click, is not one for what took its place.
   */
  let changed = -1000;
  const acts = (what: () => void) => () => void (performance.now() - changed > 300 && what());
  // It has been seen in the crucible: only now the shelf has it, as the one chosen, and no longer
  // what went into it. The shelf fades in; everything else stays where it is.
  $effect(() => {
    if (melting !== 'reveal') return;
    untrack(() => {
      changed = performance.now();
      if (!calm()) for (const el of stage?.closest('.collection')?.querySelectorAll('.shelf') ?? []) el.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 380, easing: 'ease-out' });
      // The crucible stood at the top of what scrolls; the shelf under it is another one now.
      if (!low) stage?.closest('.scroll')?.scrollTo({ top: 0 });
      frozen = null;
      slots = slots.map(() => null);
      only = '';
      chosen = conn.cases.items.some((i) => i.id === madeId) ? madeId : null;
    });
  });
  // The buttons change with what happens; whoever was on one of them stays among them.
  let onFoot = false;
  $effect.pre(() => {
    void [melting, fusing, inIt];
    onFoot = !!foot?.contains(document.activeElement);
  });
  $effect(() => {
    void [melting, fusing, inIt];
    // Those that were there may still be fading: they do not count.
    const row = foot?.querySelector(melting === 'reveal' ? '.foot.made' : '.foot:not(.made)');
    const now = document.activeElement;
    if (onFoot && (!row?.contains(now) || now?.matches(':disabled'))) row?.querySelector<HTMLElement>('button:not(:disabled)')?.focus({ preventScroll: true });
  });

  /** The buttons under the crucible change in their place: these go, and then those come. */
  const goes = () => ({ duration: calm() ? 0 : 110 });
  const comes = () => ({ duration: calm() ? 0 : 200, delay: calm() ? 0 : 120 });

  /** Escape, or a press beside the dialog: out of what is being picked first, and the collection stays. */
  const away = () => (fusing && melting === 'choose' ? stopFusing() : onclose());

  // News of new cases is seen by whoever looks at this.
  $effect(() => {
    void conn.caseGain?.serial;
    app.sawCaseNews(conn);
  });

  /** What it takes, and what there is. */
  function tooFew(): string {
    const list = melts.filter((m) => m.count > 0).map((m) => t('cases.fuse.pieces', { count: m.count, tier: tierName(m.tier) }));
    return t('cases.fuse.few', { n: takes, list: list.join(', ') || t('cases.fuse.fewNone') });
  }

  // --- the card ---------------------------------------------------------------

  const me = $derived(conn.me);
  const myLook = $derived(me ? cardLook(me.id, conn.skinOf(me.id)) : null);
  const myPicture = $derived(me ? conn.cardOf(me.id) : undefined);
  const wearing = $derived(!!conn.cases.worn);
</script>

<svelte:window bind:innerHeight={windowHeight} />

<Modal title={t('cases.title')} {onclose} onaway={away} vast>
  <div class="collection" class:fusing class:picking style:--stuck="{picking && !low ? stageHeight : 0}px" data-testid="collection">
    <div class="main">
      {#if fusing}
        {@render fusingStage()}
      {:else}
        <section class="stage" data-testid="case-stage" data-phase={asking ? 'asking' : phase} aria-busy={busy}>
          <CaseOpening bind:this={scene} bind:phase bind:won>
            {#snippet children(item: Item)}
              {@const facts = factsOf(item)}
              <p class="tier" data-testid="unbox-tier">
                <span class="swatch small" style:background={TIER_COLOUR[item.tier]}></span>
                {tierName(item.tier)}
              </p>
              <p class="hint selectable" data-testid="unbox-about">
                {t('cases.item.about', { finish: finishName(facts.finish), pattern: facts.pattern, heat: heatOf(item) })}
                {t('cases.odds.of', { n: facts.odds })}
              </p>
            {/snippet}
          </CaseOpening>

          <div class="foot">
            {#if conn.casesOn}
              <button class="btn primary" data-testid="case-open" disabled={busy || !!blocked} onclick={open}>
                {asking ? t('cases.asking') : phase === 'reveal' ? t('cases.openAnother') : t('cases.open')}
              </button>
            {/if}
            {#if phase === 'reveal' && wonId}
              {#if conn.cases.worn === wonId}
                <span class="hint" role="status" data-testid="case-worn">{t('cases.onCard')}</span>
              {:else if conn.cases.items.some((i) => i.id === wonId)}
                <button class="btn" data-testid="case-wear" onclick={() => wonId && conn.wearItem(wonId)}>{t('cases.wear')}</button>
              {/if}
            {/if}
            <span class="held" data-testid="cases-held" data-count={held}>{held === 0 ? t('cases.heldNone') : tn('cases.held', held)}</span>
          </div>
          <!-- What happened is said to a screen reader too: the picture is not. -->
          <p class="sr" role="status" aria-live="polite">
            {#if asking}{t('cases.asking')}{:else if phase === 'reveal' && won}{t('cases.wonSaid', { tier: tierName(won.tier), finish: finishName(factsOf(won).finish) })}{/if}
          </p>
          {#if refusal}
            <p class="error-text" role="alert" data-testid="case-refused">{t(refusal, { max: room ?? 0 })}</p>
          {:else if blocked === 'cases.refused.full'}
            <p class="hint" data-testid="case-full">{t('cases.refused.full', { max: room ?? 0 })}</p>
          {/if}

          {#if conn.casesOn}
            <div class="odds">
              <span class="label" id="odds-title">{t('cases.odds.title')}</span>
              <ul aria-labelledby="odds-title" data-testid="case-odds">
                {#each TIERS as tier (tier)}
                  <li>
                    <span class="swatch small" style:background={TIER_COLOUR[tier]}></span>
                    <span>{tierName(tier)}</span>
                    <span class="share">{ODDS[tier]}</span>
                  </li>
                {/each}
              </ul>
            </div>
          {/if}
        </section>
      {/if}

      <section class="shelf" bind:this={grid}>
        {#if !picking}
          <header>
            <h3 data-testid="items-count">
              {room !== null ? t('cases.items.titleOf', { count: items.length, max: room }) : t('cases.items.title', { count: items.length })}
            </h3>
            {#if items.length > 1}
              <div class="sift">
                <select class="select" data-testid="items-tier" aria-label={t('cases.items.show')} bind:value={only}>
                  <option value="">{t('cases.items.all')}</option>
                  {#each tiersHeld as tier (tier)}
                    <option value={tier}>{tierName(tier)}</option>
                  {/each}
                </select>
                <select class="select" data-testid="items-order" aria-label={t('cases.items.order')} bind:value={order}>
                  <option value="new">{t('cases.items.newest')}</option>
                  <option value="rare">{t('cases.items.rarest')}</option>
                </select>
              </div>
            {/if}
          </header>
        {/if}
        <div class="lead">
          <p class="hint" data-testid={items.length === 0 ? 'items-none' : undefined}>
            {t(items.length === 0 ? 'cases.items.none' : !picking ? 'cases.items.hint' : melting === 'choose' && inIt === takes ? 'cases.fuse.full' : 'cases.fuse.hint')}
          </p>
          {#if takes > 0 && !fusing}
            <button class="btn" data-testid="fuse-start" bind:this={startButton} disabled={busy} onclick={() => startFusing()}>{t('cases.fuse.start')}</button>
          {/if}
        </div>
        {#if explain && !fusing}
          <p class="why" role="status" data-testid="fuse-why">{conn.casesOn ? tooFew() : t('cases.refused.off')}</p>
        {/if}
        {#if items.length > 0}
          <ItemGrid items={shelf} bind:chosen worn={conn.cases.worn} picking={picking ? { taken, toggle, locked: melting !== 'choose', full: inIt === takes } : undefined} />
        {/if}
      </section>
    </div>

    <div class="side scroll" bind:this={side} style:--view="{sideHeight}px" data-testid="collection-side">
      {#if beside}
        {@const picked = beside}
        <section class="picked" bind:this={pickedBox} data-testid="item-picked" data-item={picked.id} aria-label={t('cases.picked.label')}>
          <div class="large" style:box-shadow={ring(picked.tier)}>
            {#key picked.id}
              <SkinBand seed={picked.look.seed} tier={picked.look.tier} heat={picked.look.heat} />
            {/key}
          </div>
          <div>
            <p class="tier">
              <span class="swatch small" style:background={TIER_COLOUR[picked.tier]}></span>
              {tierName(picked.tier)}
            </p>
            <p class="hint selectable">
              {t('cases.item.about', { finish: picked.finish, pattern: picked.pattern, heat: picked.heat })}
              {t('cases.odds.of', { n: ODDS[picked.tier] })}
            </p>
          </div>
          {#if discarding}
            <p role="alert">{t('cases.discard.ask')}</p>
            <div class="row">
              <button class="btn danger" data-testid="item-discard-confirm" onclick={discard}>{t('cases.discard.do')}</button>
              <button class="btn quiet" onclick={() => (discarding = false)}>{t('cases.discard.keep')}</button>
            </div>
          {:else}
            <div class="row">
              {#if conn.cases.worn === picked.id}
                <button class="btn" data-testid="item-take-off" onclick={() => conn.wearItem(null)}>{t('cases.takeOff')}</button>
              {:else}
                <button class="btn primary" data-testid="item-wear" onclick={() => conn.wearItem(picked.id)}>{t('cases.wear')}</button>
              {/if}
              <button class="btn quiet" data-testid="item-discard" onclick={() => (discarding = true)}>{t('cases.discard')}</button>
            </div>
          {/if}
        </section>
      {/if}

      {#if me && myLook}
        <section class="mine" data-testid="collection-card">
          <h3>{t('cases.card.title')}</h3>
          <UserCard
            id={me.id}
            name={conn.memberName(me.id)}
            key={fingerprint(me.id)}
            fullKey={me.id}
            src={conn.avatarOf(me.id)}
            bot={conn.isBot(me.id)}
            background={myPicture}
            seed={myLook.seed}
            tier={myLook.tier}
            heat={myLook.heat}
            groups={conn.groups.filter((g) => me.groups?.includes(g.id))}
            status={t('people.status.online')}
          />
          <p class="hint">
            {#if myPicture && wearing}
              {t('cases.card.covered')}
            {:else if myPicture}
              {t('cases.card.picture')}
            {:else if wearing}
              {t('cases.card.wearing')}
            {:else}
              {t('cases.card.plain')}
            {/if}
          </p>
          {#if wearing && !beside}
            <button class="btn" data-testid="card-take-off" onclick={() => conn.wearItem(null)}>{t('cases.takeOff')}</button>
          {/if}
        </section>
      {/if}

      <section class="how">
        <h3>{t('cases.how.title')}</h3>
        {#if !conn.casesOn}
          <p data-testid="cases-off">{t('cases.off')}</p>
        {:else}
          <p data-testid="cases-how">
            {#if minutes !== null && daily !== null}
              {tn('cases.earn', minutes, { daily })}
            {:else}
              {t('cases.earnPlain')}
            {/if}
            {#if daily !== null}{t('cases.today', { today: Math.min(conn.cases.today, daily), daily })}{/if}
          </p>
          <p data-testid="cases-who">
            {earning ? t('cases.group.in') : t('cases.group.out')}
          </p>
          {#if earning && caseMs !== null}
            <div class="timer" data-testid="cases-timer">
              {#if doneToday}
                <p>{t('cases.timer.done')}</p>
              {:else}
                <progress max={caseMs} value={counted}></progress>
                <p>
                  {t(counting ? 'cases.timer.running' : 'cases.timer.paused', { time: clock(caseMs - counted) })}
                </p>
              {/if}
            </div>
          {/if}
        {/if}
      </section>
    </div>
  </div>
</Modal>

{#snippet fusingStage()}
  {@const [from, to] = [TIERS[meltRank], TIERS[meltRank + 1]]}
  <section class="stage fuse" data-testid="fuse-stage" data-phase={melting} aria-busy={melting === 'asking' || melting === 'melting'} aria-label={t('cases.fuse.do')} bind:this={stage} bind:offsetHeight={stageHeight}>
    <Crucible bind:this={crucible} bind:phase={melting} bind:won={made} slots={pieces} {to} said={saidOf} onremove={removeFrom}>
      {#snippet children(item: Item)}
        {@const facts = factsOf(item)}
        <p class="tier" data-testid="fuse-tier">
          <span class="swatch small" style:background={TIER_COLOUR[item.tier]}></span>
          {tierName(item.tier)}
        </p>
        <p class="hint selectable">
          {t('cases.item.about', { finish: finishName(facts.finish), pattern: facts.pattern, heat: heatOf(item) })}
        </p>
        <p class="hint">{t('cases.fuse.made', { count: takes, tier: tierName(from) })}</p>
      {/snippet}
    </Crucible>
    <!-- It stays as it is when what came of it is there, so that nothing under the crucible moves; a tier is the way to the next. -->
    <div class="seg tiers" role="radiogroup" aria-label={t('cases.fuse.tiers')}>
      {#each melts as m (m.tier)}
        <button
          role="radio"
          aria-checked={m.rank === meltRank}
          aria-label={t('cases.fuse.tierSaid', { tier: tierName(m.tier), count: m.count })}
          data-testid="fuse-tier-{m.tier}"
          disabled={(melting !== 'choose' && melting !== 'reveal') || m.count < takes || (melting === 'reveal' && !conn.casesOn)}
          onclick={melting === 'reveal' ? acts(() => startFusing(m.rank)) : acts(() => m.rank !== meltRank && choose(m.rank))}
        >
          <span class="swatch small" style:background={TIER_COLOUR[m.tier]}></span>
          <span>{tierName(m.tier)}</span>
          <span class="many">{m.count}</span>
        </button>
      {/each}
    </div>
    <!-- Done, it says what is no more: it goes, and its place stays. -->
    <p class="recipe" class:past={melting === 'reveal'} data-testid="fuse-recipe">
      <span class="swatch small" style:background={TIER_COLOUR[from]}></span>
      <span>{t('cases.fuse.pieces', { count: takes, tier: tierName(from) })}</span>
      <span class="quiet">{t('cases.fuse.become')}</span>
      <span class="swatch small" style:background={TIER_COLOUR[to]}></span>
      <span>{t('cases.fuse.pieces', { count: 1, tier: tierName(to) })}</span>
      <span class="quiet">{t('cases.fuse.final')}</span>
    </p>
    <div class="feet" bind:this={foot}>
      {#if melting !== 'reveal'}
        <div class="foot" out:fade={goes()}>
          {#if melting === 'choose'}
            <button class="btn primary" data-testid="fuse-do" disabled={inIt < takes || !conn.casesOn} onclick={acts(fuse)}>{t('cases.fuse.do')}</button>
            <button class="btn" data-testid="fuse-fill" disabled={inIt === takes || melts[meltRank].count <= inIt} onclick={acts(() => void fill())}>{t('cases.fuse.fill')}</button>
            <button class="btn quiet" data-testid="fuse-cancel" onclick={acts(stopFusing)}>{t('common.cancel')}</button>
          {:else}
            <button class="btn" data-testid="fuse-skip" aria-disabled={melting === 'asking'} onclick={() => crucible?.skip()}>
              {t(melting === 'asking' ? 'cases.fuse.asking' : 'cases.fuse.skip')}
            </button>
          {/if}
        </div>
      {:else}
        <div class="foot made" in:fade={comes()}>
          {#if madeId && conn.cases.worn === madeId}
            <span class="hint" role="status" data-testid="fuse-worn">{t('cases.onCard')}</span>
          {:else if conn.cases.items.some((i) => i.id === madeId)}
            <button class="btn primary" data-testid="fuse-wear" onclick={acts(() => madeId && conn.wearItem(madeId))}>{t('cases.wear')}</button>
          {/if}
          {#if conn.casesOn && enough}
            <button class="btn" data-testid="fuse-more" onclick={acts(() => startFusing())}>{t('cases.fuse.more')}</button>
          {/if}
          <button class="btn quiet" data-testid="fuse-done" onclick={acts(stopFusing)}>{t('common.done')}</button>
        </div>
      {/if}
    </div>
    <p class="sr" role="status" aria-live="polite">
      {#if melting === 'choose'}{t('cases.fuse.countSaid', { count: inIt, n: takes })}{#if inIt === takes}. {t('cases.fuse.full')}{again}{/if}{:else if melting === 'reveal' && made}{t('cases.fuse.madeSaid', { tier: tierName(made.tier), finish: finishName(factsOf(made).finish) })}{:else}{t('cases.fuse.asking')}{/if}
    </p>
    {#if refusal}
      <p class="error-text" role="alert" data-testid="fuse-refused">{t(refusal, { max: room ?? 0 })}</p>
    {:else if melting === 'choose' && !conn.casesOn}
      <p class="error-text" data-testid="fuse-off">{t('cases.refused.off')}</p>
    {:else if melting === 'choose' && melts[meltRank].count < takes}
      <p class="hint" data-testid="fuse-few">{tooFew()}</p>
    {/if}
  </section>
{/snippet}

<style>
  .timer progress {
    width: 100%;
    accent-color: var(--accent);
  }

  /* Two columns: what one does on the left, what it comes to on the right. Under 760 px one
     column, in the order of use: the case, how one comes by them, the item picked, the shelf, the card. */
  .collection {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 300px;
    align-items: start;
    gap: var(--s5);
  }

  .main,
  .side {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--s5);
    min-width: 0;
  }

  /* It stays while the shelf goes by, and what of it finds no room scrolls in it. The space round
     it is for what lies over its edge: a ring, a shadow. */
  .side {
    position: sticky;
    top: 0;
    max-height: calc(var(--view) + 2 * var(--s1));
    margin: calc(-1 * var(--s1));
    padding: var(--s1);
  }

  section {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--s3);
    min-width: 0;
  }

  h3 {
    font-size: var(--fs-m);
    font-weight: var(--w-strong);
  }

  .tier {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: var(--s2);
    font-size: var(--fs-l);
  }

  .picked .tier {
    justify-content: flex-start;
  }

  .foot,
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s2) var(--s3);
  }

  /* While items are picked the crucible stays in view, and the shelf goes by under it. */
  .picking .stage {
    position: sticky;
    top: 0;
    z-index: 1;
    background: var(--surface);
  }

  .fuse {
    padding-bottom: var(--s2);
  }

  /* What goes by under it neither looks out over it, where the dialog has some space at its top,
     nor ends as if it were cut off. */
  .picking .fuse::before,
  .picking .fuse::after {
    content: '';
    position: absolute;
    left: -4px;
    right: -4px;
    z-index: -1;
    background: var(--surface);
  }

  .picking .fuse::before {
    top: calc(-1 * var(--s2));
    bottom: 0;
  }

  .picking .fuse::after {
    top: 100%;
    height: var(--s4);
    background: linear-gradient(var(--surface), transparent);
    pointer-events: none;
  }

  /* One goes by the keyboard through what is on the shelf: it stops short of the crucible. */
  .picking .shelf :global(button) {
    scroll-margin: calc(var(--stuck) + var(--s5)) 0 var(--s4);
  }

  /* Both rows of buttons in one place, while one goes and before the other comes. */
  .feet {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    align-items: start;
  }

  .feet > .foot {
    grid-area: 1 / 1;
  }

  .tiers button {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: center;
    gap: 0 var(--s1);
    padding: 0 var(--s1);
    font-size: var(--fs-s);
  }

  .tiers button:disabled {
    opacity: 0.55;
  }

  .many {
    color: var(--text-3);
    font-variant-numeric: tabular-nums;
  }

  .recipe {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0 var(--s2);
    font-size: var(--fs-s);
  }

  .recipe {
    transition:
      opacity var(--dur) var(--ease),
      visibility var(--dur);
  }

  .recipe.past {
    opacity: 0;
    visibility: hidden;
  }

  .recipe .quiet {
    color: var(--text-2);
  }

  .why {
    padding: var(--s3);
    border-radius: var(--radius-s);
    font-size: var(--fs-s);
    background: var(--surface-side);
  }

  .held {
    margin-left: auto;
    color: var(--text-2);
    font-variant-numeric: tabular-nums;
  }

  /* What a case may hold, where one is opened: one line, a tier's colour beside its name. */
  .odds,
  .odds ul {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s1) var(--s3);
    margin: 0;
    padding: 0;
    list-style: none;
    font-size: var(--fs-s);
    color: var(--text-2);
  }

  .odds li {
    display: flex;
    align-items: center;
    gap: var(--s1);
  }

  .share {
    color: var(--text);
    font-variant-numeric: tabular-nums;
  }

  .how p {
    font-size: var(--fs-s);
    color: var(--text-2);
  }

  .shelf header {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--s2) var(--s3);
  }

  .sift {
    display: flex;
    gap: var(--s2);
  }

  /* What the shelf is for, and the other thing one can do with it. */
  .lead {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--s2) var(--s3);
  }

  .lead .btn {
    min-height: var(--h-icon);
    padding-inline: var(--s3);
  }

  .sift .select {
    width: auto;
    min-height: var(--h-icon);
    padding-block: var(--s1);
  }

  .picked {
    padding: var(--s3);
    border-radius: var(--radius);
    background: var(--surface-side);
  }

  /* The picture as large as on a card, and moving: the one place on the shelf where it does. */
  .large {
    aspect-ratio: 300 / 96;
    overflow: hidden;
    border-radius: var(--radius-s);
  }

  .mine {
    justify-items: start;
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

  /* In a low window (a phone on its side) there is no room for both, and it goes by too. */
  @media (max-height: 640px) {
    .picking .stage {
      position: static;
    }

    .picking .fuse::before,
    .picking .fuse::after {
      content: none;
    }
  }

  @media (max-width: 760px) {
    .collection {
      grid-template-columns: minmax(0, 1fr);
    }

    .main,
    .side {
      display: contents;
    }

    .stage {
      order: 1;
    }

    .how {
      order: 2;
    }

    .fusing .how {
      display: none;
    }

    .picking .side :global(button) {
      scroll-margin-top: calc(var(--stuck) + var(--s5));
    }

    /* As low as it can be, so that there is room for the shelf under it. */
    .picking .foot .btn {
      flex: 1 1 auto;
      padding-inline: var(--s1);
    }

    .tiers .many {
      flex-basis: 100%;
    }

    .picked {
      order: 3;
    }

    .shelf {
      order: 4;
    }

    .mine {
      order: 5;
      justify-items: center;
    }
  }
</style>
