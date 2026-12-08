<script lang="ts">
  import { t, type Key } from '../lib/i18n.svelte';
  import { person } from '../lib/people.svelte';
  import { rankOf, type Member, type Role } from '../lib/protocol';
  import type { ServerConn } from '../lib/server.svelte';
  import Avatar from './Avatar.svelte';
  import { cssColour } from '../lib/colour';

  // Who is on the server. Each of them opens their card (PersonCard.svelte): on resting the
  // pointer, on a click, and their menu on a right click.
  let { conn }: { conn: ServerConn } = $props();

  const ROLE_LABEL: Record<Role, Key> = {
    owner: 'people.role.owner',
    admin: 'people.role.admin',
    mod: 'people.role.mod',
    regular: 'people.role.regular',
    member: 'people.role.member',
  };

  const sorted = $derived(
    Object.values(conn.members).sort(
      (a, b) => rankOf(b.role) - rankOf(a.role) || a.name.localeCompare(b.name) || a.id.localeCompare(b.id),
    ),
  );
  // Members ("Mitglied") and above are listed; guests sit folded at the bottom.
  // Only where the server has that role: on one without it everybody would be a guest.
  // Asked once for the list, not once for each row: the answer looks at every member.
  const hasRegular = $derived(conn.hasRegular);
  // Bots are listed apart from people, last of all: connected ones first.
  const people = $derived(sorted.filter((m) => !m.bot));
  const bots = $derived(sorted.filter((m) => m.bot).sort((a, b) => Number(b.online) - Number(a.online)));
  const isGuest = (m: Member) => hasRegular && rankOf(m.role) < rankOf('regular');
  const online = $derived(people.filter((m) => m.online && !isGuest(m)));
  const offline = $derived(people.filter((m) => !m.online && !isGuest(m)));
  // Online guests first, then the rest by name (sorted already is).
  const guests = $derived(people.filter(isGuest).sort((a, b) => Number(b.online) - Number(a.online)));
  const BOTS_KEY = 'schatter.botsOpen';
  let botsOpen = $state(readBotsOpen());
  function readBotsOpen(): boolean {
    try {
      return localStorage.getItem(BOTS_KEY) !== '0';
    } catch {
      return true;
    }
  }
  function toggleBots() {
    botsOpen = !botsOpen;
    try {
      localStorage.setItem(BOTS_KEY, botsOpen ? '1' : '0');
    } catch {
      // Not kept; it is only a convenience.
    }
  }
  const GUESTS_KEY = 'schatter.guestsOpen';
  let guestsOpen = $state(readOpen());
  function readOpen(): boolean {
    try {
      return localStorage.getItem(GUESTS_KEY) === '1';
    } catch {
      return false;
    }
  }
  function toggleGuests() {
    guestsOpen = !guestsOpen;
    try {
      localStorage.setItem(GUESTS_KEY, guestsOpen ? '1' : '0');
    } catch {
      // Not kept; it is only a convenience.
    }
  }

  const timedOut = (m: Member) => (m.muted_until ?? 0) > Date.now();
</script>

{#snippet group(title: string, list: Member[])}
  {#if list.length > 0}
    <section aria-label={title}>
      <p class="label head">{title}</p>
      {@render rows(list)}
    </section>
  {/if}
{/snippet}

{#snippet rows(list: Member[])}
      <ul>
        {#each list as m (m.id)}
          <li>
            <button
              class="member"
              class:away={!m.online}
              data-testid="member-{m.id}"
              use:person={{ conn, id: m.id }}
            >
              <Avatar id={m.id} name={m.name} size={28} dim={!m.online} src={conn.pictureUrl(m.avatar)} bot={m.bot} />
              <span class="truncate">{m.name}</span>
              {#if conn.nameTag(m.id)}
                <span class="mono hint" data-testid="name-key" title={t('people.sameName')}>{conn.nameTag(m.id)}</span>
              {/if}
              {#each conn.groups.filter((g) => m.groups?.includes(g.id)) as g (g.id)}
                <span class="swatch small" title={g.name} style:background={cssColour(g.color)}></span>
              {/each}
              {#if timedOut(m)}
                <span class="role">{t('people.timedOut')}</span>
              {:else if m.bot && !m.online}
                <span class="role">{t('people.botAway')}</span>
              {:else if rankOf(m.role) > rankOf('regular')}
                <span class="role">{t(ROLE_LABEL[m.role])}</span>
              {/if}
            </button>
          </li>
        {/each}
      </ul>
{/snippet}

<div class="members scroll">
  {@render group(t('people.group.online'), online)}
  {@render group(t('people.group.offline'), offline)}
  {#if guests.length > 0}
    <section class="guests" aria-label={t('people.group.guests')}>
      <button class="label head fold" data-testid="members-guests" aria-expanded={guestsOpen} onclick={toggleGuests}>
        <span class="chev" class:open={guestsOpen} aria-hidden="true">›</span>
        {t('people.group.guests')} — {guests.length}
      </button>
      {#if guestsOpen}
        {@render rows(guests)}
      {/if}
    </section>
  {/if}
  {#if bots.length > 0}
    <section class="bots" class:last={guests.length === 0} aria-label={t('people.group.bots')}>
      <button class="label head fold" data-testid="members-bots" aria-expanded={botsOpen} onclick={toggleBots}>
        <span class="chev" class:open={botsOpen} aria-hidden="true">›</span>
        {t('people.group.bots')} — {bots.length}
      </button>
      {#if botsOpen}
        {@render rows(bots)}
      {/if}
    </section>
  {/if}
</div>

<style>
  .members {
    height: 100%;
    padding: var(--s3) var(--s2) var(--s4);
    display: flex;
    flex-direction: column;
    gap: var(--s4);
  }

  .head {
    height: var(--h-icon);
    display: flex;
    align-items: center;
    padding-left: var(--s2);
  }

  .guests {
    margin-top: auto;
  }

  /* Bots stand last, under the guests; alone, they take the guests' place at the bottom. */
  .bots.last {
    margin-top: auto;
  }

  .fold {
    width: 100%;
    gap: var(--s2);
    border-radius: var(--radius-s);
    color: var(--text-3);
  }

  .fold:hover {
    color: var(--text);
  }

  .chev {
    display: inline-block;
    transition: transform var(--dur) var(--ease);
  }

  .chev.open {
    transform: rotate(90deg);
  }

  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }

  li {
    position: relative;
  }

  .member {
    display: flex;
    align-items: center;
    gap: var(--s3);
    width: 100%;
    height: var(--h-control);
    padding: 0 var(--s2);
    border-radius: var(--radius-s);
    color: var(--text-2);
    transition: background var(--dur) var(--ease);
  }

  .member:hover,
  .member:global([aria-expanded='true']) {
    background: var(--fill);
    color: var(--text);
  }

  .member.away {
    color: var(--text-3);
  }

  .role {
    margin-left: auto;
    font-size: var(--fs-s);
    color: var(--text-3);
  }
</style>
