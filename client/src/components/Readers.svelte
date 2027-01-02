<script lang="ts">
  // Who can read an encrypted channel: its people with their devices, as the channel itself has
  // them, and not as the server says. Keepers let people in and take them out here, name other
  // keepers, and begin a broken channel anew. docs/design/channel-encryption.md, sections 4.2, 4.5, 4.7.
  import { autofocus } from '../lib/actions';
  import { t, tn } from '../lib/i18n.svelte';
  import type { Device } from '../lib/mls/desk';
  import { kindName } from '../lib/mls/words';
  import { rankOf } from '../lib/protocol';
  import type { ServerConn } from '../lib/server.svelte';
  import { copyText, shortId } from '../lib/util';
  import Avatar from './Avatar.svelte';
  import Modal from './Modal.svelte';

  let { conn, channel, onclose }: { conn: ServerConn; channel: string; onclose: () => void } = $props();

  /** What one encrypted channel has room for: MAX_PEOPLE and MAX_DEVICES in mls/src/rules.rs. */
  const MOST = { people: 100, devices: 200 };

  const me = $derived(conn.me?.id ?? '');
  const held = $derived(conn.enc.held[channel]);
  const broken = $derived(held?.status.is === 'broken' ? held.status.why : null);
  const readers = $derived(held?.readers ?? null);
  const people = $derived.by(() => {
    const by = new Map<string, Device[]>();
    for (const d of readers?.devices ?? []) by.set(d.user, [...(by.get(d.user) ?? []), d]);
    const keeps = (id: string) => Number(readers?.keepers.includes(id) ?? false);
    return [...by].map(([id, devices]) => ({ id, devices })).sort((a, b) => keeps(b.id) - keeps(a.id) || conn.memberName(a.id).localeCompare(conn.memberName(b.id)));
  });
  const keeper = $derived(!!readers?.keepers.includes(me));
  const inside = $derived(new Set(people.map((p) => p.id)));
  /** On the server's list and not in the channel: nobody of the devices it could be read with is in. */
  const waiting = $derived(conn.listed(channel).filter((id) => !inside.has(id)));
  /** Something went wrong that only beginning anew mends. */
  const repairs = $derived(keeper && ((broken !== null && broken !== 'full') || (conn.enc.lines[channel] ?? []).some((l) => l.k === 'bad')));
  const has = (kind: string) => !!readers?.devices.some((d) => d.kind === kind);

  // The server's list is for those who keep the channel, and for admins.
  const asks = $derived(keeper || conn.canManage);
  $effect(() => {
    if (asks) conn.loadAcl(channel);
  });

  let query = $state('');
  const others = $derived.by(() => {
    const q = query.trim().toLowerCase();
    return Object.values(conn.members)
      .filter((m) => !m.gone && !inside.has(m.id) && !waiting.includes(m.id) && !(conn.guestMode && rankOf(m.role) < rankOf('regular')) && (!q || m.name.toLowerCase().includes(q)))
      .sort((a, b) => Number(b.online) - Number(a.online) || a.name.localeCompare(b.name));
  });
  const full = $derived(people.length >= MOST.people || (readers?.devices.length ?? 0) >= MOST.devices);

  const ASK = {
    in: { why: 'encrypted.letInWhy', go: 'encrypted.letIn' },
    out: { why: 'encrypted.takeOutWhy', go: 'encrypted.takeOut' },
    leave: { why: 'encrypted.leaveWhy', go: 'encrypted.leave' },
  } as const;
  function go(what: keyof typeof ASK, id: string) {
    if (what === 'leave') void run(() => conn.leaveChannel(channel).then(onclose));
    else void run(() => (what === 'in' ? conn.letIn(channel, [id]) : conn.takeOut(channel, [id])));
  }
  /** What was pressed and is asked about, with whom. */
  let asked = $state<{ what: keyof typeof ASK; user: string } | null>(null);
  let working = $state(false);
  let error = $state<string | null>(null);
  let copied = $state(false);
  let without = $state<string[]>([]);

  async function run(what: () => Promise<void>) {
    error = null;
    working = true;
    try {
      await what();
      asked = null;
    } catch (e) {
      error = (e as Error).message;
    } finally {
      working = false;
    }
  }

  const kinds = (devices: Device[]) => devices.map((d) => kindName(d.kind)).sort().join(', ');
  const setKeeper = (id: string, on: boolean) =>
    run(() => conn.nameKeepers(channel, on ? [...(readers?.keepers ?? []), id] : (readers?.keepers ?? []).filter((k) => k !== id)));
</script>

{#snippet face(id: string)}
  <Avatar {id} name={conn.memberName(id)} size={32} src={conn.avatarOf(id)} bot={conn.isBot(id)} />
{/snippet}

{#snippet question(id: string, what: keyof typeof ASK)}
  {#if asked?.user === id && asked.what === what}
    <div class="ask" role="alertdialog" aria-labelledby="ask-{id}">
      <p id="ask-{id}">{t(ASK[what].why, { name: conn.memberName(id) })}</p>
      <div class="line">
        <button class="btn quiet" onclick={() => (asked = null)}>{t('common.cancel')}</button>
        <button
          class="btn"
          class:primary={what === 'in'}
          class:danger={what !== 'in'}
          use:autofocus
          disabled={working}
          data-testid="readers-{what}-go"
          onclick={() => go(what, id)}
        >
          {t(ASK[what].go)}
        </button>
      </div>
    </div>
  {/if}
{/snippet}

<Modal title={t('encrypted.readers')} {onclose} wide>
  {#if error}<p class="error-text" role="alert" data-testid="readers-error">{error}</p>{/if}
  {#if readers}
    <p class="hint">{t('encrypted.readersWhy')}</p>
    {#if readers.keepers.length === 0}
      <p class="hint" data-testid="keeper-none">{t('encrypted.keeperNone')}</p>
    {:else}
      <p class="hint">{t('encrypted.keeperWhy')}</p>
      {#if keeper && readers.keepers.length === 1}<p class="hint" data-testid="keeper-alone">{t('encrypted.keeperAlone')}</p>{/if}
    {/if}

    <ul data-testid="readers">
      {#each people as p (p.id)}
        {@const keeps = readers.keepers.includes(p.id)}
        <li data-testid="reader-{p.id}">
          <div class="who">
            {@render face(p.id)}
            <span class="words reader">
              <span class="name">
                <span class="truncate">{conn.memberName(p.id)}</span>
                <span class="mono hint" title={p.id}>{shortId(p.id)}</span>
                {#if keeps}<span class="hint" data-testid="is-keeper">{t('encrypted.keeper')}</span>{/if}
              </span>
              <span class="hint" data-testid="reader-devices">{tn('encrypted.devices', p.devices.length)}: {kinds(p.devices)}</span>
            </span>
            {#if keeper || p.id === me}
              <span class="does">
                {#if keeper && !(keeps && readers.keepers.length === 1)}
                  <button class="btn quiet" disabled={working} data-testid="keeper-toggle" aria-label="{t(keeps ? 'encrypted.keeperTake' : 'encrypted.keeperMake')}: {conn.memberName(p.id)}" onclick={() => setKeeper(p.id, !keeps)}>
                    {t(keeps ? 'encrypted.keeperTake' : 'encrypted.keeperMake')}
                  </button>
                {/if}
                {#if p.id !== me}
                  <button class="btn quiet" disabled={working} data-testid="take-out" aria-label="{t('encrypted.takeOut')}: {conn.memberName(p.id)}" onclick={() => (asked = { what: 'out', user: p.id })}>
                    {t('encrypted.takeOut')}
                  </button>
                {:else if people.length > 1}
                  <button class="btn quiet" disabled={working} data-testid="leave" onclick={() => (asked = { what: 'leave', user: me })}>{t('encrypted.leave')}</button>
                {/if}
              </span>
            {/if}
          </div>
          {@render question(p.id, 'out')}
          {@render question(p.id, 'leave')}
        </li>
      {/each}
    </ul>
    {#if has('web')}<p class="hint" data-testid="browser-why">{t('encrypted.browserWhy')}</p>{/if}
    {#if has('bot') || people.some((p) => conn.isBot(p.id))}<p class="hint">{t('encrypted.botWhy')}</p>{/if}

    <section aria-labelledby="readers-code">
      <h3 id="readers-code">{t('encrypted.code')}</h3>
      <div class="line">
        <span class="mono selectable" data-testid="readers-code">{readers.code}</span>
        <button class="btn quiet" onclick={async () => (copied = await copyText(readers!.code))}>{t(copied ? 'common.copied' : 'common.copy')}</button>
      </div>
      <p class="hint">{t('encrypted.codeWhy')}</p>
    </section>
  {:else}
    <p class="hint" data-testid="readers-closed">{t(conn.canManage ? 'encrypted.closedAdmin' : 'encrypted.closed')}</p>
  {/if}

  {#if waiting.length && (keeper || (conn.canManage && !readers))}
    <section aria-labelledby="readers-waiting">
      {#if readers}
        <h3 id="readers-waiting">{t('encrypted.listed')}</h3>
        <p class="hint">{t('encrypted.listedWhy')}</p>
      {:else}
        <h3 id="readers-waiting">{t('encrypted.listedAdmin')}</h3>
      {/if}
      <ul data-testid="readers-waiting">
        {#each waiting as id (id)}
          <li>
            <div class="who">
              {@render face(id)}
              <span class="words truncate">{conn.memberName(id)}</span>
              <span class="does">
                {#if keeper}
                  <button class="btn quiet" disabled={working} data-testid="let-in-{id}" aria-label="{t('encrypted.letIn')}: {conn.memberName(id)}" onclick={() => (asked = { what: 'in', user: id })}>{t('encrypted.letIn')}</button>
                {/if}
                <button class="btn quiet" disabled={working} data-testid="take-off-{id}" aria-label="{t('encrypted.takeOut')}: {conn.memberName(id)}" onclick={() => (asked = { what: 'out', user: id })}>{t('encrypted.takeOut')}</button>
              </span>
            </div>
            {@render question(id, 'in')}
            {@render question(id, 'out')}
          </li>
        {/each}
      </ul>
    </section>
  {/if}

  {#if keeper && held?.status.is === 'open'}
    <section aria-labelledby="readers-in">
      <h3 id="readers-in">{t('encrypted.letInWho')}</h3>
      {#if full}
        <p class="hint">{t('encrypted.full', MOST)}</p>
      {:else}
        <input class="input" data-testid="let-in-search" maxlength="64" placeholder={t('sidebar.dm.search')} aria-label={t('encrypted.letInWho')} bind:value={query} />
        <ul class="others scroll">
          {#each others.slice(0, 50) as m (m.id)}
            <li>
              <div class="who">
                {@render face(m.id)}
                <span class="words truncate">{m.name}</span>
                <button class="btn quiet" disabled={working} data-testid="let-in-{m.id}" aria-label="{t('encrypted.letIn')}: {m.name}" onclick={() => (asked = { what: 'in', user: m.id })}>{t('encrypted.letIn')}</button>
              </div>
              {@render question(m.id, 'in')}
            </li>
          {:else}
            <li class="hint">{t('sidebar.dm.nobody')}</li>
          {/each}
        </ul>
      {/if}
    </section>
  {/if}

  {#if repairs}
    <section aria-labelledby="readers-repair" data-testid="repair">
      <h3 id="readers-repair">{t('encrypted.repair')}</h3>
      <p class="hint">{t('encrypted.repairWhy')}</p>
      {#each people.filter((p) => p.id !== me) as p (p.id)}
        <label class="check">
          <input type="checkbox" data-testid="repair-without-{p.id}" bind:group={without} value={p.id} />
          <span>{t('encrypted.repairWithout', { name: conn.memberName(p.id) })}</span>
        </label>
      {/each}
      <div class="line">
        <button class="btn primary" disabled={working} data-testid="repair-go" onclick={() => run(() => conn.repair(channel, $state.snapshot(without)))}>{t('encrypted.repair')}</button>
      </div>
    </section>
  {/if}
</Modal>

<style>
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: var(--s2);
  }

  .others {
    /* Room for the ring around what has the focus. */
    padding: var(--s1);
    max-height: 264px;
  }

  section {
    display: grid;
    gap: var(--s2);
  }

  h3 {
    font-size: var(--fs-m);
    font-weight: var(--w-strong);
  }

  .who {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s1) var(--s3);
  }

  .words {
    flex: 1 1 150px;
    min-width: 0;
    display: grid;
  }

  /* A name, its key and "Manager" in one line: a button beside them goes below before the name is cut. */
  .reader {
    flex-basis: 240px;
  }

  .name {
    display: flex;
    align-items: baseline;
    gap: var(--s2);
    min-width: 0;
  }

  .does {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: var(--s1);
  }

  .ask {
    display: grid;
    gap: var(--s2);
    margin-top: var(--s2);
    padding: var(--s3);
    border-radius: var(--radius-s);
    background: var(--fill);
  }

  .line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s2);
  }

  .ask .line {
    justify-content: flex-end;
  }
</style>
