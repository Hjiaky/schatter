<script lang="ts">
  // The owner gives a member cases: to whom, how many, and the button. Whether they may is the
  // server's to say; this only asks, and shows what the server answered where it refused.
  // Used in the server settings (with a list of members) and from a person's menu (for them).
  import { t, tn } from '../lib/i18n.svelte';
  import type { ServerConn } from '../lib/server.svelte';

  let {
    conn,
    user,
  }: {
    conn: ServerConn;
    /** The member the cases are for; without one, a list to choose from. */
    user?: string;
  } = $props();

  /** Cases one action gives at most, as the server says; ten where it says nothing. */
  const most = $derived.by(() => {
    const told: unknown = conn.info?.limits?.case_gift;
    return typeof told === 'number' && Number.isInteger(told) && told > 0 ? told : 10;
  });
  const people = $derived(
    Object.values(conn.members)
      .map((m) => ({ id: m.id, name: conn.memberName(m.id) }))
      .sort((a, b) => a.name.localeCompare(b.name)),
  );

  let picked = $state('');
  let count = $state(1);
  let given = $state<{ name: string; n: number } | null>(null);

  const to = $derived(user ?? picked);
  const n = $derived(Math.round(Number(count)));
  const sound = $derived(Number.isInteger(n) && n >= 1 && n <= most);
  // What the server says next is about this: its notice is emptied before it is asked.
  const refused = $derived(given ? conn.notice : null);

  function give(e: SubmitEvent) {
    e.preventDefault();
    if (!to || !sound || !conn.members[to]) return;
    conn.notice = null;
    given = conn.giftCases(to, n) ? { name: conn.memberName(to), n } : null;
  }
</script>

<form class="gift" onsubmit={give}>
  <div class="row">
    {#if user === undefined}
      <label class="field who">
        <span class="label">{t('cases.gift.to')}</span>
        <select class="select" data-testid="gift-member" bind:value={picked}>
          <option value="">{t('cases.gift.choose')}</option>
          {#each people as p (p.id)}
            <option value={p.id}>{p.name}</option>
          {/each}
        </select>
      </label>
    {/if}
    <label class="field n">
      <span class="label">{t('cases.gift.count', { most })}</span>
      <input class="input" type="number" min="1" max={most} step="1" inputmode="numeric" data-testid="gift-count" bind:value={count} />
    </label>
    <button class="btn primary" data-testid="gift-give" disabled={!to || !sound || !conn.casesOn}>
      {sound ? tn('cases.gift.give', n) : t('cases.gift.giveNone')}
    </button>
  </div>
  {#if !conn.casesOn}
    <p class="hint">{t('cases.gift.off')}</p>
  {:else if refused}
    <p class="error-text" role="alert" data-testid="gift-refused">{refused}</p>
  {:else if given}
    <p class="hint" role="status" data-testid="gift-given">{tn('cases.gift.given', given.n, { name: given.name })}</p>
  {:else}
    <p class="hint">{t('cases.gift.note')}</p>
  {/if}
</form>

<style>
  .gift {
    display: grid;
    gap: var(--s2);
  }

  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-end;
    gap: var(--s2);
  }

  .who {
    flex: 1 1 160px;
    min-width: 0;
  }

  .n {
    flex: 0 1 112px;
  }
</style>
