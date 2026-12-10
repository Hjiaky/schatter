<script lang="ts">
  // The entries of a server's menu: behind the chevron of its name above the channels, and a
  // right click on it in the rail, where it is the menu of that server without switching to it.
  // `pick` acts and puts the menu away.
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n.svelte';
  import type { ServerConn } from '../lib/server.svelte';
  import { copyText } from '../lib/util';

  let { conn, pick }: { conn: ServerConn; pick: (run: () => void) => void } = $props();

  const ready = $derived(conn.status === 'ready');

  function confirmLeave() {
    app.dialog = {
      kind: 'confirm',
      title: t('sidebar.confirm.leaveTitle', { name: conn.name }),
      body: t('sidebar.confirm.leaveBody'),
      action: t('sidebar.confirm.leave'),
      danger: true,
      run: () => conn.leave(),
    };
  }
</script>

{#if ready && conn.canInvite}
  <button class="menu-item" role="menuitem" data-testid="menu-invite" onclick={() => pick(() => (app.dialog = { kind: 'invite', conn }))}>
    {t('sidebar.menu.invite')}
  </button>
{/if}
{#if ready && conn.managedChannels.length}
  <button class="menu-item" role="menuitem" data-testid="open-files" onclick={() => pick(() => (app.dialog = { kind: 'files', conn }))}>
    {t('sidebar.menu.files')}
  </button>
{/if}
{#if ready && conn.canManage && conn.has('acl')}
  <button class="menu-item" role="menuitem" data-testid="menu-groups" onclick={() => pick(() => (app.dialog = { kind: 'groups', conn }))}>
    {t('sidebar.menu.groups')}
  </button>
{/if}
{#if ready && conn.has('read')}
  <button class="menu-item" role="menuitem" data-testid="menu-notifications" onclick={() => pick(() => (app.dialog = { kind: 'notifications', conn }))}>
    {t('sidebar.menu.notifications')}
  </button>
{/if}
{#if ready && conn.canModerate}
  <button class="menu-item" role="menuitem" data-testid="menu-moderation" onclick={() => pick(() => (app.dialog = { kind: 'moderation', conn }))}>
    {t('sidebar.menu.moderation')}
  </button>
{/if}
{#if ready && conn.canManage}
  <button
    class="menu-item"
    role="menuitem"
    data-testid="menu-new-text"
    onclick={() => pick(() => (app.dialog = { kind: 'create-channel', conn, channelKind: 'text' }))}
  >
    {t('sidebar.channel.newText')}
  </button>
  <button
    class="menu-item"
    role="menuitem"
    data-testid="menu-new-voice"
    onclick={() => pick(() => (app.dialog = { kind: 'create-channel', conn, channelKind: 'voice' }))}
  >
    {t('sidebar.channel.newVoice')}
  </button>
{/if}
{#if ready && conn.me?.role === 'owner'}
  <button class="menu-item" role="menuitem" data-testid="menu-rename" onclick={() => pick(() => (app.dialog = { kind: 'server-settings', conn }))}>
    {t('sidebar.menu.serverSettings')}
  </button>
{/if}
<button class="menu-item" role="menuitem" data-testid="menu-copy-address" onclick={() => pick(() => void copyText(conn.base))}>
  {t('sidebar.menu.copyAddress')}
</button>
{#if conn.canLeave}
  <button class="menu-item danger" role="menuitem" data-testid="menu-leave" onclick={() => pick(confirmLeave)}>
    {t('sidebar.menu.leaveServer')}
  </button>
{/if}
<button class="menu-item danger" role="menuitem" data-testid="menu-remove" onclick={() => pick(() => app.askRemove(conn))}>
  {t('sidebar.menu.removeFromList')}
</button>
