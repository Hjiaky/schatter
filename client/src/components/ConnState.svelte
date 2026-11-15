<script lang="ts">
  import { app } from '../lib/app.svelte';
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
  <button class="icon-btn nav-toggle" aria-label="Open navigation" onclick={() => (app.drawer = 'nav')}>
    <Icon name="menu" />
  </button>
</header>

<ScreenStage />

<div class="state">
  {#if !conn}
    <p>Add a server to begin.</p>
    <button class="btn primary" onclick={() => (app.dialog = { kind: 'add-server' })}>Add a server</button>
  {:else if conn.status === 'needs_invite'}
    <form onsubmit={submitInvite}>
      <p>{conn.error ?? 'This server is invite-only.'}</p>
      <input
        class="input"
        data-testid="invite-input"
        bind:value={invite}
        placeholder="Invite link or code"
        aria-label="Invite link or code"
        autocomplete="off"
        spellcheck="false"
      />
      <button class="btn primary" data-testid="invite-submit" disabled={!invite.trim()}>Join</button>
    </form>
  {:else if conn.status === 'error'}
    <p>{conn.error}</p>
    {#if conn.errorCode === 'identity_changed'}
      <button class="btn danger" onclick={() => conn.trustNewIdentity()}>Trust the new identity</button>
    {:else}
      <button class="btn" onclick={() => conn.reconnect()}>Try again</button>
    {/if}
  {:else if conn.status === 'offline'}
    <p>{conn.name} is out of reach. Trying again quietly.</p>
    <button class="btn" onclick={() => conn.reconnect()}>Try now</button>
  {:else if conn.status === 'ready'}
    <p>No text channels here yet.</p>
  {:else}
    <span class="breath" aria-hidden="true"></span>
    <p>Connecting to {conn.name}</p>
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
