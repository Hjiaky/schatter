<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { autofocus } from '../lib/actions';
  import { t } from '../lib/i18n.svelte';
  import type { Member } from '../lib/protocol';
  import type { ServerConn } from '../lib/server.svelte';
  import Avatar from './Avatar.svelte';
  import Modal from './Modal.svelte';

  let { onclose }: { onclose: () => void } = $props();

  let query = $state('');

  /** Whom one can write to, per server: everyone there but oneself, online first, then by name. */
  const groups = $derived.by(() => {
    const q = query.trim().toLowerCase();
    const out: { conn: ServerConn; members: Member[] }[] = [];
    for (const conn of app.servers) {
      if (conn.status !== 'ready' || !conn.has('dm')) continue;
      const members = Object.values(conn.members)
        .filter((m) => !m.gone && m.id !== conn.me?.id && conn.canReach(m.id) && (!q || m.name.toLowerCase().includes(q)))
        .sort((a, b) => Number(b.online) - Number(a.online) || a.name.localeCompare(b.name));
      if (members.length) out.push({ conn, members });
    }
    return out;
  });
  const several = $derived(app.servers.filter((s) => s.status === 'ready' && s.has('dm')).length > 1);

  function open(conn: ServerConn, user: string) {
    app.selectServer(conn.base);
    conn.openDm(user);
    app.drawer = 'none';
    onclose();
  }

  function submit(e: SubmitEvent) {
    e.preventDefault();
    // Enter takes the first of what is left.
    const first = groups[0];
    if (first) open(first.conn, first.members[0].id);
  }
</script>

<Modal title={t('sidebar.dm.new')} {onclose}>
  <form onsubmit={submit}>
    <input
      class="input"
      data-testid="dm-new-search"
      maxlength="64"
      placeholder={t('sidebar.dm.search')}
      aria-label={t('sidebar.dm.search')}
      bind:value={query}
      use:autofocus
    />
  </form>
  <div class="list">
    {#each groups as g (g.conn.base)}
      {#if several}
        <div class="label server truncate">{g.conn.name}</div>
      {/if}
      {#each g.members as m (m.id)}
        <button class="menu-item" data-testid="dm-new-{m.id}" onclick={() => open(g.conn, m.id)}>
          <Avatar id={m.id} name={m.name} size={24} dim={!m.online} src={g.conn.pictureUrl(m.avatar)} bot={m.bot} />
          <span class="truncate" class:away={!m.online}>{m.name}</span>
        </button>
      {/each}
    {:else}
      <p class="hint" data-testid="dm-new-none">{t('sidebar.dm.nobody')}</p>
    {/each}
  </div>
</Modal>

<style>
  .list {
    display: grid;
    margin-top: var(--s3);
  }

  .server {
    padding: var(--s3) var(--s3) var(--s1);
  }

  .away {
    color: var(--text-3);
  }

  .hint {
    padding: var(--s2) var(--s3);
  }
</style>
