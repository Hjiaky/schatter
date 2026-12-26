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
  const isGuest = (m: Member) => hasRegular && rankOf(m.role) < rankOf('regular');
  const online = $derived(sorted.filter((m) => m.online && !isGuest(m)));
  const offline = $derived(sorted.filter((m) => !m.online && !isGuest(m)));
  // Online guests first, then the rest by name (sorted already is).
  const guests = $derived(sorted.filter(isGuest).sort((a, b) => Number(b.online) - Number(a.online)));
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
              <!-- The start of the key stands under the name, not beside it: there it left of the name a letter. -->
              <span class="who">
                <span class="truncate" data-testid="member-name">{m.name}</span>
                {#if conn.nameTag(m.id)}
                  <span class="mono hint truncate" data-testid="name-key" title={t('people.sameName')}>{conn.nameTag(m.id)}</span>
                {/if}
              </span>
              {#each conn.groups.filter((g) => m.groups?.includes(g.id)) as g (g.id)}
                <span class="swatch small" title={g.name} style:background={cssColour(g.color)}></span>
              {/each}
              {#if m.bot}
                <span class="role">{t('people.bot')}</span>
              {/if}
              {#if timedOut(m)}
                <span class="role">{t('people.timedOut')}</span>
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

  .who {
    display: grid;
    min-width: 0;
    line-height: 1.25;
    text-align: left;
  }

  .role {
    margin-left: auto;
    font-size: var(--fs-s);
    color: var(--text-3);
  }
</style>
