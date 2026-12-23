<script lang="ts">
  // Who an access list names: roles, groups and people, each with a box to tick.
  import type { ServerConn } from '../lib/server.svelte';
  import { t } from '../lib/i18n.svelte';

  let { conn, chosen = $bindable() }: { conn: ServerConn; chosen: string[] } = $props();

  function toggle(subject: string) {
    chosen = chosen.includes(subject) ? chosen.filter((s) => s !== subject) : [...chosen, subject];
  }

  const members = $derived(Object.values(conn.members).sort((a, b) => a.name.localeCompare(b.name)));
</script>

<div class="choices scroll">
  {#if conn.has('guests')}
    <label class="check">
      <input
        type="checkbox"
        data-testid="acl-members"
        checked={chosen.includes('r:regular')}
        onchange={() => toggle('r:regular')}
      />
      <span>{t('dialogs.acl.membersAndUp')}</span>
    </label>
  {/if}
  <label class="check">
    <input type="checkbox" checked={chosen.includes('r:mod')} onchange={() => toggle('r:mod')} />
    <span>{t('dialogs.acl.modsAndUp')}</span>
  </label>
  {#each conn.groups as g (g.id)}
    <label class="check">
      <input
        type="checkbox"
        data-testid="acl-group-{g.name}"
        checked={chosen.includes(`g:${g.id}`)}
        onchange={() => toggle(`g:${g.id}`)}
      />
      <span>{t('dialogs.acl.group', { name: g.name })}</span>
    </label>
  {/each}
  {#each members as m (m.id)}
    <label class="check">
      <input type="checkbox" checked={chosen.includes(`u:${m.id}`)} onchange={() => toggle(`u:${m.id}`)} />
      <span>{m.name}</span>
    </label>
  {/each}
</div>

<style>
  .choices {
    max-height: 220px;
    display: grid;
    gap: var(--s1);
  }
</style>
