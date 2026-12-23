<script lang="ts">
  // Guest mode is about to be switched on: what it means, and the two things that go with it.
  // Without the first, everyone who never became a member loses what they see; without the
  // second, a guest sees nothing at all.
  import { untrack } from 'svelte';
  import { limitOf } from '../lib/protocol';
  import type { ServerConn } from '../lib/server.svelte';
  import { t, tn } from '../lib/i18n.svelte';
  import { cleanName, nameError } from '../lib/util';
  import Modal from './Modal.svelte';

  let { conn, onclose }: { conn: ServerConn; onclose: () => void } = $props();

  const guests = $derived(Object.values(conn.members).filter((m) => m.role === 'member' && !m.gone).length);
  let promote = $state(true);
  let lobby = $state(untrack(() => !conn.channels.some((c) => c.guests)));
  let name = $state(t('dialogs.guests.lobbyName'));

  const problem = $derived(lobby && name.trim() ? nameError(cleanName(name), limitOf(conn.info, 'channel_name')) : null);

  function submit(e: SubmitEvent) {
    e.preventDefault();
    const called = cleanName(name);
    if (lobby && (!called || problem)) return;
    conn.setGuests(true, { promote: promote && guests > 0, lobby: lobby ? called : undefined });
    onclose();
  }
</script>

<Modal title={t('dialogs.guests.title')} {onclose}>
  <form onsubmit={submit} data-testid="guest-mode">
    <p class="body">{t('dialogs.guests.lead')}</p>
    {#if guests > 0}
      <div class="field">
        <label class="check">
          <input type="checkbox" data-testid="guests-promote" bind:checked={promote} />
          <span>{tn('dialogs.guests.promote', guests)}</span>
        </label>
        <p class="hint">{t('dialogs.guests.promoteNote')}</p>
      </div>
    {/if}
    <div class="field">
      <label class="check">
        <input type="checkbox" data-testid="guests-lobby" bind:checked={lobby} />
        <span>{t('dialogs.guests.lobby')}</span>
      </label>
      <p class="hint">{t('dialogs.guests.lobbyNote')}</p>
      {#if lobby}
        <input
          class="input"
          data-testid="guests-lobby-name"
          bind:value={name}
          maxlength={limitOf(conn.info, 'channel_name')}
          aria-label={t('dialogs.guests.lobbyLabel')}
          autocomplete="off"
        />
      {/if}
    </div>
    {#if problem}<p class="error-text" role="alert" data-testid="name-error">{problem}</p>{/if}
    <div class="actions">
      <button type="button" class="btn quiet" onclick={onclose}>{t('common.cancel')}</button>
      <button class="btn primary" data-testid="guests-confirm" disabled={!conn.connected || (lobby && (!name.trim() || !!problem))}>
        {t('dialogs.guests.confirm')}
      </button>
    </div>
  </form>
</Modal>

<style>
  form {
    display: grid;
    gap: var(--s4);
  }

  .body {
    color: var(--text-2);
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--s2);
  }
</style>
