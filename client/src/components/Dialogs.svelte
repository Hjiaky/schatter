<script lang="ts">
  import { untrack } from 'svelte';
  import { app } from '../lib/app.svelte';
  import { autofocus } from '../lib/actions';
  import { MAX_CHANNEL_NAME_LEN, MAX_NAME_LEN, type ChannelKind, type NotifyLevel } from '../lib/protocol';
  import { cleanName, copyText, preparePicture } from '../lib/util';
  import Modal from './Modal.svelte';
  import ChannelSettings from './ChannelSettings.svelte';
  import FileBrowser from './FileBrowser.svelte';
  import Moderation from './Moderation.svelte';
  import SettingsDialog from './SettingsDialog.svelte';

  const dialog = $derived(app.dialog);
  const close = () => app.closeDialog();

  // Shared form state, reset whenever a different dialog opens.
  let text = $state('');
  let error = $state<string | null>(null);
  let kind = $state<ChannelKind>('text');
  let copied = $state(false);
  let expires = $state(604800);
  let uses = $state(0);
  // Moderation form.
  let duration = $state(3600);
  let purge = $state(0);
  let blockAddr = $state(false);

  $effect(() => {
    const d = app.dialog;
    untrack(() => {
      error = null;
      copied = false;
      text = d?.kind === 'rename-server' ? d.conn.name : '';
      if (d?.kind === 'create-channel') kind = d.channelKind;
      if (d?.kind === 'invite') {
        // A link that never expires is a standing door; a week is the default.
        expires = 604800;
        uses = 0;
        d.conn.createInvite({ expiresIn: expires });
      }
      if (d?.kind === 'moderate') {
        duration = d.action === 'ban' ? 0 : 3600;
        purge = 0;
        blockAddr = false;
        if (d.action === 'ban') d.conn.loadMemberInfo(d.user);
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

  let iconInput = $state<HTMLInputElement>();

  async function chooseIcon(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = '';
    if (!file || dialog?.kind !== 'rename-server') return;
    try {
      error = null;
      dialog.conn.setIcon(await preparePicture(file, ...dialog.conn.pictureLimits, 'keep'));
    } catch (err) {
      error = (err as Error).message;
    }
  }

  function moderate(e: SubmitEvent) {
    e.preventDefault();
    if (dialog?.kind !== 'moderate') return;
    const { conn, user, action } = dialog;
    const reason = text.trim() || undefined;
    const until = duration ? Date.now() + duration * 1000 : undefined;
    if (action === 'timeout') conn.timeout(user, until ?? null, reason);
    else if (action === 'kick') conn.kick(user, reason);
    else conn.ban(user, { until, reason, purge: purge || undefined, blockAddr });
    close();
  }

  let groupColor = $state('#5b8c5a');

  function createGroup(e: SubmitEvent) {
    e.preventDefault();
    if (dialog?.kind !== 'groups') return;
    const name = cleanName(text, MAX_NAME_LEN);
    if (!name) return;
    dialog.conn.createGroup(name, groupColor);
    text = '';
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
            <option value={3600}>In an hour</option>
            <option value={86400}>In a day</option>
            <option value={604800}>In a week</option>
            <option value={0}>Never</option>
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
  <Modal title="Server settings" onclose={close}>
    {#if dialog.conn.has('avatar')}
      <div class="field">
        <span class="label">Picture</span>
        <div class="icon-row">
          {#if dialog.conn.iconUrl}
            <img class="server-icon" src={dialog.conn.iconUrl} alt="" />
          {/if}
          <button type="button" class="btn" data-testid="icon-choose" onclick={() => iconInput?.click()}>
            Choose a picture
          </button>
          {#if dialog.conn.iconUrl}
            <button type="button" class="btn quiet" data-testid="icon-remove" onclick={() => dialog.conn.setIcon(null)}>
              Remove
            </button>
          {/if}
          <input
            bind:this={iconInput}
            type="file"
            accept="image/png,image/jpeg,image/gif"
            hidden
            data-testid="icon-file"
            onchange={chooseIcon}
          />
        </div>
        {#if error}<p class="error-text" role="alert">{error}</p>{/if}
      </div>
    {/if}
    <form onsubmit={renameServer}>
      <label class="field">
        <span class="label">Name</span>
        <input class="input" bind:value={text} maxlength={MAX_NAME_LEN} autocomplete="off" use:autofocus />
      </label>
      <div class="actions">
        <button class="btn primary" disabled={!text.trim()}>Save</button>
      </div>
    </form>
    {#if dialog.conn.has('sound')}
      {@const c = dialog.conn}
      <div class="field">
        <span class="label">Soundboard: sounds of their own per role</span>
        <div class="slots">
          {#each [['member', 'Members'], ['mod', 'Moderators'], ['admin', 'Admins']] as const as [role, label] (role)}
            <label class="field">
              <span class="hint">{label}</span>
              <input
                class="input"
                type="number"
                min="0"
                max="64"
                data-testid="sound-slots-{role}"
                value={c.soundboard.slots[role]}
                onchange={(e) =>
                  c.setSoundSlots({
                    ...c.soundboard.slots,
                    [role]: Math.min(64, Math.max(0, Math.round(Number(e.currentTarget.value)) || 0)),
                  })}
              />
            </label>
          {/each}
        </div>
        <p class="hint">The sounds stay in each member's browser; the owner has as many as an admin.</p>
      </div>
    {/if}
  </Modal>
{:else if dialog?.kind === 'channel-settings'}
  <ChannelSettings conn={dialog.conn} channel={dialog.channel} onclose={close} />
{:else if dialog?.kind === 'groups'}
  {@const c = dialog.conn}
  <Modal title="Groups" onclose={close}>
    <div class="form">
      <p class="body">
        A group is a named set of members. It gives nobody any power; it exists to be put on the access list of a
        channel. Add members to a group from the member list.
      </p>
      {#each c.groups as g (g.id)}
        <div class="copy-row">
          <span class="swatch" style:background={g.color ?? 'var(--text-3)'}></span>
          <span class="truncate grow">{g.name}</span>
          <span class="hint">{Object.values(c.members).filter((m) => m.groups?.includes(g.id)).length} members</span>
          <button class="btn danger" onclick={() => c.deleteGroup(g.id)}>Delete</button>
        </div>
      {:else}
        <p class="hint">No groups yet.</p>
      {/each}
      <form class="copy-row" onsubmit={createGroup}>
        <input type="color" bind:value={groupColor} aria-label="Colour" />
        <input
          class="input"
          data-testid="group-name"
          bind:value={text}
          maxlength={MAX_NAME_LEN}
          placeholder="New group"
          aria-label="Name of the new group"
        />
        <button class="btn primary" data-testid="group-create" disabled={!text.trim()}>Create</button>
      </form>
      <div class="actions">
        <button class="btn" onclick={() => (app.dialog = { kind: 'channel-settings', conn: c, channel: '' })}>
          Access defaults for all channels
        </button>
      </div>
    </div>
  </Modal>
{:else if dialog?.kind === 'notifications'}
  {@const c = dialog.conn}
  <Modal title="Notifications" onclose={close}>
    <div class="form">
      <p class="body">
        When to tell you about new messages on {c.name}. This follows your identity to your other devices. System
        notifications themselves are switched on per device, in the settings.
      </p>
      <label class="field">
        <span class="label">This server</span>
        <select
          class="select"
          data-testid="notify-server"
          value={c.prefs.server ?? 'mentions'}
          onchange={(e) => c.setNotify('server', e.currentTarget.value as NotifyLevel)}
        >
          <option value="all">Every message</option>
          <option value="mentions">Only when I am mentioned</option>
          <option value="none">Nothing</option>
        </select>
      </label>
      {#if c.has('dm')}
        <label class="check">
          <input
            type="checkbox"
            data-testid="dm-open"
            checked={c.dmOpen}
            onchange={(e) => c.setDmOpen(e.currentTarget.checked)}
          />
          <span>Members may start a direct message with me</span>
        </label>
      {/if}
      {#each c.textChannels as ch (ch.id)}
        <label class="field">
          <span class="label"># {ch.name}</span>
          <select
            class="select"
            value={c.prefs[ch.id] ?? ''}
            onchange={(e) => c.setNotify(ch.id, (e.currentTarget.value || null) as NotifyLevel | null)}
          >
            <option value="">Same as the server</option>
            <option value="all">Every message</option>
            <option value="mentions">Only when I am mentioned</option>
            <option value="none">Nothing</option>
          </select>
        </label>
      {/each}
    </div>
  </Modal>
{:else if dialog?.kind === 'files'}
  <FileBrowser conn={dialog.conn} channel={dialog.channel} onclose={close} />
{:else if dialog?.kind === 'moderation'}
  <Moderation conn={dialog.conn} onclose={close} />
{:else if dialog?.kind === 'moderate'}
  {@const who = dialog.conn.memberName(dialog.user)}
  {@const info = dialog.conn.memberInfo[dialog.user]}
  <Modal
    title={dialog.action === 'timeout' ? `Time out ${who}` : dialog.action === 'kick' ? `Kick ${who}` : `Ban ${who}`}
    onclose={close}
  >
    <form onsubmit={moderate}>
      <p class="body">
        {#if dialog.action === 'timeout'}
          They can still read, but not write, speak or share until it ends.
        {:else if dialog.action === 'kick'}
          They stop being a member and need an invite to come back.
        {:else}
          They are removed and cannot come back with this identity. A new identity needs a new invite, so check
          which invite let them in.
        {/if}
      </p>
      {#if dialog.action === 'ban' && info?.invite}
        <p class="hint">
          Joined through an invite{info.invited_by ? ` by ${dialog.conn.memberName(info.invited_by)}` : ''}. You can
          revoke it under Moderation → Invites.
        </p>
      {/if}
      {#if dialog.action !== 'kick'}
        <label class="field">
          <span class="label">For how long</span>
          <select class="select" bind:value={duration}>
            {#if dialog.action === 'ban'}<option value={0}>Until lifted</option>{/if}
            {#if dialog.action === 'timeout'}<option value={600}>10 minutes</option>{/if}
            <option value={3600}>1 hour</option>
            <option value={86400}>1 day</option>
            <option value={604800}>1 week</option>
            {#if dialog.action === 'timeout'}<option value={2419200}>4 weeks</option>{/if}
          </select>
        </label>
      {/if}
      {#if dialog.action === 'ban'}
        <label class="field">
          <span class="label">Delete their messages from</span>
          <select class="select" bind:value={purge}>
            <option value={0}>Nothing</option>
            <option value={3600}>The last hour</option>
            <option value={86400}>The last day</option>
            <option value={604800}>The last week</option>
            <option value={3153600000}>All time</option>
          </select>
        </label>
        <label class="check">
          <input type="checkbox" bind:checked={blockAddr} />
          <span>Also refuse their network address for 24 hours</span>
        </label>
      {/if}
      <label class="field">
        <span class="label">Reason (shown to them and kept in the audit log)</span>
        <input class="input" data-testid="mod-reason" bind:value={text} maxlength={200} autocomplete="off" use:autofocus />
      </label>
      <div class="actions">
        <button type="button" class="btn quiet" onclick={close}>Cancel</button>
        <button class="btn danger" data-testid="mod-submit">
          {dialog.action === 'timeout' ? 'Time out' : dialog.action === 'kick' ? 'Kick' : 'Ban'}
        </button>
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

  .swatch {
    width: 14px;
    height: 14px;
    flex: none;
    align-self: center;
    border-radius: 50%;
  }

  .grow {
    flex: 1;
    align-self: center;
  }

  .copy-row .hint {
    align-self: center;
    flex: none;
  }

  .check {
    display: flex;
    align-items: center;
    gap: var(--s2);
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
    background: var(--fill);
  }

  .seg button {
    height: 32px;
    border-radius: var(--radius-xs);
    text-align: center;
    color: var(--text-2);
    transition: background var(--dur) var(--ease);
  }

  .seg button[aria-checked='true'] {
    background: var(--surface);
    color: var(--text);
  }

  .icon-row {
    display: flex;
    align-items: center;
    gap: var(--s2);
  }

  .server-icon {
    max-width: 120px;
    max-height: 64px;
    border-radius: var(--radius-s);
  }

  .slots {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: var(--s3);
  }
</style>
