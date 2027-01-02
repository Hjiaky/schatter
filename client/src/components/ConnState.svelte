<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n.svelte';
  import type { ServerConn } from '../lib/server.svelte';
  import { extractInviteCode } from '../lib/util';
  import Icon from './Icon.svelte';
  import ScreenStage from './ScreenStage.svelte';

  let { conn }: { conn: ServerConn | null } = $props();

  let invite = $state('');

  function submitInvite(e: SubmitEvent) {
    e.preventDefault();
    const code = extractInviteCode(invite);
    if (!code || !conn) return;
    invite = '';
    conn.submitInvite(code);
  }
</script>

<header>
  <button class="icon-btn nav-toggle" aria-label={t('sidebar.nav.open')} onclick={() => (app.drawer = 'nav')}>
    <Icon name="menu" />
  </button>
</header>

<ScreenStage />

<div class="state">
  {#if !conn}
    <p>{t('sidebar.conn.addToBegin')}</p>
    <button class="btn primary" onclick={() => (app.dialog = { kind: 'add-server' })}>{t('sidebar.addServer')}</button>
  {:else if conn.status === 'needs_invite'}
    <form onsubmit={submitInvite}>
      <p>{conn.error ?? t('sidebar.conn.inviteOnly')}</p>
      <input
        class="input"
        data-testid="invite-input"
        bind:value={invite}
        placeholder={t('sidebar.conn.inviteField')}
        aria-label={t('sidebar.conn.inviteField')}
        autocomplete="off"
        spellcheck="false"
      />
      <button class="btn primary" data-testid="invite-submit" disabled={!invite.trim()}>{t('sidebar.conn.join')}</button>
    </form>
  {:else if conn.status === 'error'}
    <p data-testid="conn-error">{conn.error}</p>
    {#if conn.errorCode === 'new_server'}
      <p class="id">{t('core.conn.newServerId', { id: conn.newId })}</p>
      <button class="btn primary" data-testid="conn-take-key" onclick={() => conn.takeKey()}>{t('sidebar.conn.takeKey')}</button>
    {:else if conn.errorCode === 'not_vouched'}
      <button class="btn danger" data-testid="conn-drop-key" onclick={() => conn.dropKey()}>{t('sidebar.conn.dropKey')}</button>
      <button class="btn" data-testid="conn-retry" onclick={() => conn.reconnect()}>{t('sidebar.conn.tryAgain')}</button>
    {:else if conn.errorCode === 'identity_changed'}
      <button class="btn danger" onclick={() => conn.trustNewIdentity()}>{t('sidebar.conn.trustIdentity')}</button>
    {:else}
      <button class="btn" data-testid="conn-retry" onclick={() => conn.reconnect()}>{t('sidebar.conn.tryAgain')}</button>
    {/if}
  {:else if conn.status === 'offline'}
    <p>{t('sidebar.conn.offline', { name: conn.name, tries: conn.failures + 1, limit: conn.retryLimit })}</p>
    <button class="btn" data-testid="conn-retry" onclick={() => conn.reconnect()}>{t('sidebar.conn.tryNow')}</button>
  {:else if conn.status === 'ready'}
    {#if conn.isGuest}
      <p data-testid="guest-wait">{t('sidebar.conn.guestWait')}</p>
    {:else}
      <p>{t('sidebar.conn.noChannels')}</p>
    {/if}
  {:else}
    <span class="breath" aria-hidden="true"></span>
    <p>{t('sidebar.conn.connecting', { name: conn.name })}</p>
  {/if}
  <!-- Whatever came of the address, the way to take it off the list is right here. -->
  {#if conn && conn.status !== 'ready'}
    <button class="btn quiet" data-testid="conn-remove" onclick={() => app.askRemove(conn)}>
      {t('sidebar.menu.removeFromList')}
    </button>
  {/if}
</div>

<style>
  header {
    height: 56px;
    display: flex;
    align-items: center;
    padding: 0 var(--s4);
    flex: none;
  }

  .nav-toggle {
    display: none;
  }

  .state {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: var(--s4);
    padding: var(--s5) var(--s5) 104px;
    text-align: center;
    color: var(--text-2);
  }

  p {
    max-width: 44ch;
  }

  .id {
    overflow-wrap: anywhere;
    user-select: text;
    color: var(--text);
  }

  form {
    width: min(320px, 100%);
    display: grid;
    gap: var(--s4);
  }

  @media (max-width: 760px) {
    .nav-toggle {
      display: inline-grid;
    }
  }
</style>
