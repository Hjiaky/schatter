<script lang="ts">
  // What someone has of cases on one server, in one dialog: the cases and how they are earned,
  // opening one, the items, and their own card as the others see it.
  //
  // Opening is the server's: the button asks (`conn.openCase`), and only its answer, the item
  // that was in the case, starts the picture (CaseOpening.svelte). Until then the case stays
  // shut. A refusal is said here in the interface's words, and nothing runs.
  // docs/design/identity.md, section 9.3.
  import { onDestroy, untrack } from 'svelte';
  import { app } from '../lib/app.svelte';
  import { formatNumber, t, tn, type Key } from '../lib/i18n.svelte';
  import { cardLook, factsOf, lookOf } from '../lib/look';
  import { rankOf } from '../lib/protocol';
  import type { ServerConn } from '../lib/server.svelte';
  import { ODDS, TIERS, TIER_COLOUR, type Item, type Tier } from '../lib/skin';
  import { shortId } from '../lib/util';
  import CaseOpening from './CaseOpening.svelte';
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

  // The timer to the next case. The server counts (in 20-second looks) and says how far it got
  // only now and then; between, it runs here while we are in voice with someone else.
  // ponytail: an estimate on this clock, put right whenever the server says how far it is.
  const caseMs = $derived(minutes === null ? null : minutes * 60_000);
  const doneToday = $derived(daily !== null && conn.cases.today >= daily);
  const inCompany = $derived.by(() => {
    const id = conn.me?.id;
    const here = id ? conn.voice[id]?.channel : null;
    return !!here && Object.values(conn.voice).some((v) => v.user !== id && v.channel === here);
  });
  const counting = $derived(conn.casesOn && earning && inCompany && !doneToday && caseMs !== null);
  let counted = $state(0);
  $effect(() => {
    counted = conn.cases.ms;
  });
  $effect(() => {
    if (!counting || caseMs === null) return;
    const most = caseMs;
    const tick = setInterval(() => (counted = Math.min(most, counted + 1000)), 1000);
    return () => clearInterval(tick);
  });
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

  const shelf = $derived.by((): Shelved[] => {
    const all = conn.cases.items.map((item): Shelved => {
      // An item is what `cases.ts` let through; were it not, it is shown as the commonest.
      const look = lookOf(item) ?? { tier: 'grey', seed: item.id, heat: 0.5 };
      const facts = factsOf(look);
      return { id: item.id, look, tier: look.tier, finish: finishName(facts.finish), pattern: facts.pattern, heat: heatOf(look) };
    });
    // The server lists them oldest first.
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
  const tiersHeld = $derived(TIERS.filter((tier) => conn.cases.items.some((i) => TIERS[i.tier] === tier)));

  // An item that is gone, or filtered away, is not the chosen one; and a new choice starts at rest.
  $effect(() => {
    if (chosen && !picked) chosen = null;
  });
  $effect(() => {
    void chosen;
    discarding = false;
  });
  // On a narrow window the item picked stands above the shelf: picking one brings it into view.
  let pickedBox = $state<HTMLElement>();
  /** The choice was made here, not by a press: nothing scrolls for it. */
  let quiet = false;
  $effect(() => {
    if (!chosen || !pickedBox) return;
    if (!quiet) pickedBox.scrollIntoView({ block: 'nearest' });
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
  /** Why no case can be opened now, if none can. */
  const blocked = $derived<Key | null>(!conn.casesOn ? 'cases.refused.off' : held === 0 ? 'cases.refused.none' : full ? 'cases.refused.full' : null);

  function open() {
    if (busy || blocked) return;
    refusal = null;
    // The sound has to be asked for from the press; the picture waits for the answer.
    scene?.prime();
    // What the server says next is about this: its notice is emptied before it is asked.
    conn.notice = null;
    if (!conn.openCase()) {
      refusal = blocked ?? 'cases.refused.silent';
      return;
    }
    scene?.reset();
    wonId = null;
    asking = true;
    clearTimeout(patience);
    patience = setTimeout(() => {
      if (!asking) return;
      asking = false;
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
  // A refusal: the server's notice while it was being asked. Said in our words, by what is
  // known here of why (nothing to open, no room, switched off); the server's own are put away.
  $effect(() => {
    const said = conn.notice;
    if (!asking || said === null) return;
    untrack(() => {
      asking = false;
      clearTimeout(patience);
      refusal = blocked ?? 'cases.refused.other';
      conn.notice = null;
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
  onDestroy(() => clearTimeout(patience));

  // News of new cases is seen by whoever looks at this.
  $effect(() => {
    void conn.caseGain?.serial;
    app.sawCaseNews(conn);
  });

  // --- the card ---------------------------------------------------------------

  const me = $derived(conn.me);
  const myLook = $derived(me ? cardLook(me.id, conn.skinOf(me.id)) : null);
  const myPicture = $derived(me ? conn.cardOf(me.id) : undefined);
  const wearing = $derived(!!conn.cases.worn);
</script>

<Modal title={t('cases.title')} {onclose} huge>
  <div class="collection" data-testid="collection">
    <div class="main">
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

      <section class="shelf">
        <header>
          <h3 data-testid="items-count">
            {room !== null ? t('cases.items.titleOf', { count: conn.cases.items.length, max: room }) : t('cases.items.title', { count: conn.cases.items.length })}
          </h3>
          {#if conn.cases.items.length > 1}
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
        {#if conn.cases.items.length === 0}
          <p class="hint" data-testid="items-none">{t('cases.items.none')}</p>
        {:else}
          <p class="hint">{t('cases.items.hint')}</p>
          <ItemGrid items={shelf} bind:chosen worn={conn.cases.worn} />
        {/if}
      </section>
    </div>

    <div class="side">
      {#if picked}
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
            key={shortId(me.id)}
            fullKey={me.id}
            src={conn.avatarOf(me.id)}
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
          {#if wearing && !picked}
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

  .side {
    position: sticky;
    top: 0;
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
