<script lang="ts">
  import { untrack } from 'svelte';
  import { app } from '../lib/app.svelte';
  import { autofocus } from '../lib/actions';
  import { MAX_CHANNEL_NAME_LEN, MAX_NAME_LEN, type ChannelKind } from '../lib/protocol';
  import { cleanName, copyText } from '../lib/util';
  import Modal from './Modal.svelte';
  import SettingsDialog from './SettingsDialog.svelte';

  const dialog = $derived(app.dialog);
  const close = () => app.closeDialog();

  // Shared form state, reset whenever a different dialog opens.
  let text = $state('');
  let error = $state<string | null>(null);
  let kind = $state<ChannelKind>('text');
  let copied = $state(false);
  let expires = $state(0);
  let uses = $state(0);

  $effect(() => {
    const d = app.dialog;
    untrack(() => {
      error = null;
      copied = false;
      text = d?.kind === 'rename-server' ? d.conn.name : '';
      if (d?.kind === 'create-channel') kind = d.channelKind;
      if (d?.kind === 'invite') {
        expires = 0;
        uses = 0;
        d.conn.createInvite();
      }
    });
  });

  function addServer(e: SubmitEvent) {
    e.preventDefault();
    error = app.addServer(text);
    if (!error) close();
  }

  function createChannel(e: SubmitEvent) {
    e.preventDefault();
    if (dialog?.kind !== 'create-channel') return;
    const name = cleanName(text, MAX_CHANNEL_NAME_LEN);
    if (!name) return;
    dialog.conn.createChannel(name, kind);
    close();
  }

  function renameServer(e: SubmitEvent) {
    e.preventDefault();
    if (dialog?.kind !== 'rename-server') return;
    const name = cleanName(text, MAX_NAME_LEN);
    if (!name) return;
    dialog.conn.renameServer(name);
    close();
  }

  function regenerate() {
    if (dialog?.kind !== 'invite') return;
    copied = false;
    dialog.conn.createInvite({ expiresIn: expires || undefined, maxUses: uses || undefined });
  }

  async function copyInvite(link: string) {
    copied = await copyText(link);
  }
</script>

{#if dialog?.kind === 'settings'}
  <SettingsDialog onclose={close} />
{:else if dialog?.kind === 'add-server'}
  <Modal title="Add a server" onclose={close}>
    <form onsubmit={addServer}>
      <label class="field">
        <span class="label">Address or invite link</span>
        <input
          class="input"
          data-testid="add-server-input"
          bind:value={text}
          placeholder="chat.example.org"
          autocomplete="off"
          autocapitalize="off"
          spellcheck="false"
          use:autofocus
        />
      </label>
      {#if error}<p class="error-text" role="alert">{error}</p>{/if}
      <div class="actions">
        <button class="btn primary" data-testid="add-server-submit" disabled={!text.trim()}>Add</button>
      </div>
    </form>
  </Modal>
{:else if dialog?.kind === 'invite'}
  {@const code = dialog.conn.lastInvite}
  {@const link = code ? dialog.conn.inviteLink(code) : ''}
  <Modal title="Invite people" onclose={close}>
    <div class="form">
      <div class="field">
        <span class="label">Anyone with this link can join {dialog.conn.name}</span>
        <div class="copy-row">
          <input
            class="input mono"
            data-testid="invite-link"
            readonly
            value={link}
            placeholder="Creating a link"
            aria-label="Invite link"
            onfocus={(e) => e.currentTarget.select()}
          />
          <button class="btn primary" data-testid="invite-copy" disabled={!code} onclick={() => copyInvite(link)}>
            {copied ? 'Copied' : 'Copy'}
          </button>
        </div>
      </div>
      <div class="pair">
        <label class="field">
          <span class="label">Expires</span>
          <select class="select" bind:value={expires} onchange={regenerate}>
            <option value={0}>Never</option>
            <option value={3600}>In an hour</option>
            <option value={86400}>In a day</option>
            <option value={604800}>In a week</option>
          </select>
        </label>
        <label class="field">
          <span class="label">Can be used</span>
          <select class="select" bind:value={uses} onchange={regenerate}>
            <option value={0}>Any number of times</option>
            <option value={1}>Once</option>
            <option value={10}>Ten times</option>
          </select>
        </label>
      </div>
    </div>
  </Modal>
{:else if dialog?.kind === 'create-channel'}
  <Modal title="New channel" onclose={close}>
    <form onsubmit={createChannel}>
      <div class="seg" role="radiogroup" aria-label="Channel type">
        <button type="button" role="radio" aria-checked={kind === 'text'} onclick={() => (kind = 'text')}>Text</button>
        <button type="button" role="radio" aria-checked={kind === 'voice'} onclick={() => (kind = 'voice')}>
          Voice
        </button>
      </div>
      <label class="field">
        <span class="label">Name</span>
        <input
          class="input"
          data-testid="channel-name-input"
          bind:value={text}
          maxlength={MAX_CHANNEL_NAME_LEN}
          autocomplete="off"
          use:autofocus
        />
      </label>
      <div class="actions">
        <button class="btn primary" data-testid="channel-create-submit" disabled={!text.trim()}>Create</button>
      </div>
    </form>
  </Modal>
{:else if dialog?.kind === 'rename-server'}
  <Modal title="Rename server" onclose={close}>
    <form onsubmit={renameServer}>
      <label class="field">
        <span class="label">Name</span>
        <input class="input" bind:value={text} maxlength={MAX_NAME_LEN} autocomplete="off" use:autofocus />
      </label>
      <div class="actions">
        <button class="btn primary" disabled={!text.trim()}>Save</button>
      </div>
    </form>
  </Modal>
{:else if dialog?.kind === 'confirm'}
  <Modal title={dialog.title} onclose={close}>
    <div class="form">
      <p class="body">{dialog.body}</p>
      <div class="actions">
        <button class="btn quiet" onclick={close}>Cancel</button>
        <button
          class="btn"
          class:danger={dialog.danger}
          class:primary={!dialog.danger}
          data-testid="confirm-action"
          use:autofocus
          onclick={() => {
            const run = dialog.run;
            close();
            run();
          }}
        >
          {dialog.action}
        </button>
      </div>
    </div>
  </Modal>
{/if}

<style>
  form,
  .form {
    display: grid;
    gap: var(--s4);
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--s2);
    margin-top: var(--s2);
  }

  .body {
    color: var(--text-2);
  }

  .copy-row {
    display: flex;
    gap: var(--s2);
  }

  .pair {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: var(--s4);
  }

  .seg {
    display: grid;
    grid-template-columns: 1fr 1fr;
    padding: var(--s1);
    border-radius: var(--radius-s);
    background: var(--bg-3);
  }

  .seg button {
    height: 32px;
    border-radius: 6px;
    text-align: center;
    color: var(--text-2);
    transition: background 0.14s var(--ease);
  }

  .seg button[aria-checked='true'] {
    background: var(--bg-2);
    color: var(--text);
  }
</style>
