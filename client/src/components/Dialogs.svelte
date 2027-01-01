<script lang="ts">
  import { untrack } from 'svelte';
  import { app } from '../lib/app.svelte';
  import { autofocus } from '../lib/actions';
  import { t, tn, type Key } from '../lib/i18n.svelte';
  import { limitOf, type ChannelKind, type NotifyLevel } from '../lib/protocol';
  import type { ServerConn } from '../lib/server.svelte';
  import { cleanName, copyText, nameError, preparePicture, settle } from '../lib/util';
  import Modal from './Modal.svelte';
  import ChannelSettings from './ChannelSettings.svelte';
  import Collection from './Collection.svelte';
  import GiftCases from './GiftCases.svelte';
  import GuestMode from './GuestMode.svelte';
  import IdentityExport from './IdentityExport.svelte';
  import IdentityUnlock from './IdentityUnlock.svelte';
  import Readers from './Readers.svelte';
  import SubjectPicker from './SubjectPicker.svelte';
  import VisibleTo from './VisibleTo.svelte';
  import FileBrowser from './FileBrowser.svelte';
  import Moderation from './Moderation.svelte';
  import MyInvites from './MyInvites.svelte';
  import NewDm from './NewDm.svelte';
  import SettingsDialog from './SettingsDialog.svelte';
  import { cssColour } from '../lib/colour';
  import { subjectsFor, visibleOf, type Visible } from '../lib/visibility';

  const dialog = $derived(app.dialog);
  const close = () => app.closeDialog();

  function confirmed() {
    if (dialog?.kind !== 'confirm') return;
    // Taken first: closed, there is no dialog to ask.
    const { run } = dialog;
    close();
    run();
  }

  // Shared form state, reset whenever a different dialog opens.
  let text = $state('');
  let error = $state<string | null>(null);
  let kind = $state<ChannelKind>('text');
  // Who sees a new channel, once chosen; until then it is what applies without a list.
  let visible = $state<Visible | null>(null);
  let named = $state<string[]>([]);
  /** The new channel is to be encrypted: chosen here, and never again. */
  let encrypt = $state(false);
  let making = $state(false);
  let copied = $state(false);
  let expires = $state(604800);
  let uses = $state(0);
  // Every link made is a door that stays open, a signed entry in the audit log and a row for
  // the moderators, so none is made by looking: `asked` says the button was pressed for the
  // options shown, `made` is the link made with them earlier, which is shown again as it is.
  let asked = $state(false);
  let made = $state<string | null>(null);
  // Moderation form.
  let duration = $state(3600);
  let purge = $state(0);
  let blockAddr = $state(false);

  $effect(() => {
    const d = app.dialog;
    untrack(() => {
      error = null;
      copied = false;
      text = d?.kind === 'server-settings' ? d.conn.name : '';
      if (d?.kind === 'create-channel') {
        kind = d.channelKind;
        visible = null;
        named = [];
        encrypt = false;
        making = false;
        if (d.conn.has('guests')) d.conn.loadAcl('');
      }
      if (d?.kind === 'invite') {
        // A link that never expires is a standing door; a week is the default.
        expires = 604800;
        uses = 0;
        asked = false;
        made = d.conn.madeInvite({ expiresIn: expires });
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

  // How long the name in `text` may be on the server the dialog is about: a channel's, the
  // server's own, a group's. The server says so; where it does not, the lengths it had before.
  const nameLimit = $derived(
    dialog?.kind === 'create-channel'
      ? limitOf(dialog.conn.info, 'channel_name')
      : dialog?.kind === 'server-settings'
        ? limitOf(dialog.conn.info, 'server_name')
        : dialog?.kind === 'groups'
          ? limitOf(dialog.conn.info, 'name')
          : 0,
  );
  // What the server would refuse in it is said while it can still be changed, and not sent.
  const nameProblem = $derived(nameLimit && text.trim() ? nameError(cleanName(text), nameLimit) : null);

  function createChannel(e: SubmitEvent) {
    e.preventDefault();
    if (dialog?.kind !== 'create-channel') return;
    const name = cleanName(text);
    if (!name || nameProblem || making) return;
    if (encrypting) {
      making = true;
      error = null;
      dialog.conn.createEncrypted(name).then(
        () => close(),
        (e: Error) => {
          making = false;
          error = e.message;
        },
      );
      return;
    }
    if (visible === 'custom' && !named.length) return;
    dialog.conn.createChannel(name, kind, visible ? subjectsFor(visible, named) : null);
    close();
  }

  const encrypting = $derived(encrypt && kind === 'text' && dialog?.kind === 'create-channel' && dialog.conn.canEncrypt);

  function renameServer(e: SubmitEvent) {
    e.preventDefault();
    if (dialog?.kind !== 'server-settings') return;
    const name = cleanName(text);
    if (!name || nameProblem) return;
    dialog.conn.renameServer(name);
    close();
  }

  /** Both ways are asked about first: on, it takes things away from guests; off, it shows them everything. */
  function switchGuests(conn: ServerConn, on: boolean) {
    if (on) app.dialog = { kind: 'guest-mode', conn };
    else
      app.dialog = {
        kind: 'confirm',
        title: t('dialogs.guests.offTitle'),
        body: t('dialogs.guests.offBody'),
        action: t('dialogs.guests.offAction'),
        danger: true,
        run: () => conn.setGuests(false),
      };
  }

  let iconInput = $state<HTMLInputElement>();

  async function chooseIcon(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = '';
    if (!file || dialog?.kind !== 'server-settings') return;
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

  // The roles that get a soundboard slot count, each with its name in the table.
  const SLOT_ROLES: { role: 'member' | 'mod' | 'admin'; label: Key }[] = [
    { role: 'member', label: 'dialogs.sound.members' },
    { role: 'mod', label: 'dialogs.sound.mods' },
    { role: 'admin', label: 'dialogs.sound.admins' },
  ];

  function createGroup(e: SubmitEvent) {
    e.preventDefault();
    if (dialog?.kind !== 'groups') return;
    const name = cleanName(text);
    if (!name || nameProblem) return;
    dialog.conn.createGroup(name, groupColor);
    text = '';
  }

  const inviteOptions = () => ({ expiresIn: expires || undefined, maxUses: uses || undefined });

  /** Other options: the link shown was for the ones before, and one for these waits for the button. */
  function optionsChanged() {
    if (dialog?.kind !== 'invite') return;
    copied = false;
    asked = false;
    made = dialog.conn.madeInvite(inviteOptions());
  }

  function createInvite() {
    if (dialog?.kind !== 'invite') return;
    asked = true;
    dialog.conn.createInvite(inviteOptions());
  }

  // A link asked for on a connection that then broke is not on its way anymore.
  $effect(() => {
    if (dialog?.kind === 'invite' && asked && !dialog.conn.lastInvite && !dialog.conn.connected) asked = false;
  });

  /** One of our links was ended: if it is the one shown, there is none for these options now. */
  function inviteEnded(code: string) {
    if (code !== (asked && dialog?.kind === 'invite' ? dialog.conn.lastInvite : made)) return;
    asked = false;
    made = null;
    copied = false;
  }

  async function copyInvite(link: string) {
    copied = await copyText(link);
  }
</script>

{#if dialog?.kind === 'settings'}
  <SettingsDialog onclose={close} open={dialog.tab} />
{:else if dialog?.kind === 'add-server'}
  <Modal title={t('dialogs.addServer.title')} onclose={close}>
    <form onsubmit={addServer}>
      <label class="field">
        <span class="label">{t('dialogs.addServer.label')}</span>
        <!-- i18n-check: an address, not words --><input
          placeholder="chat.example.org"
          class="input"
          data-testid="add-server-input"
          bind:value={text}
          autocomplete="off"
          autocapitalize="off"
          spellcheck="false"
          use:autofocus
        />
      </label>
      <p class="hint">{t('dialogs.addServer.sees')}</p>
      {#if error}<p class="error-text" role="alert">{error}</p>{/if}
      <div class="actions">
        <button class="btn primary" data-testid="add-server-submit" disabled={!text.trim()}>{t('common.add')}</button>
      </div>
    </form>
  </Modal>
{:else if dialog?.kind === 'invite'}
  {@const code = asked ? dialog.conn.lastInvite : made}
  {@const refused = asked ? dialog.conn.inviteError : null}
  {@const creating = asked && !code && !refused}
  {@const link = code ? dialog.conn.inviteLink(code) : ''}
  <Modal title={t('dialogs.invite.title')} onclose={close}>
    <div class="form">
      <div class="field">
        <span class="label">{t('dialogs.invite.lead', { name: dialog.conn.name })}</span>
        <div class="copy-row">
          <input
            class="input mono"
            data-testid="invite-link"
            readonly
            value={link}
            placeholder={creating ? t('dialogs.invite.creating') : t('dialogs.invite.noLink')}
            aria-label={t('dialogs.invite.linkLabel')}
            onfocus={(e) => e.currentTarget.select()}
          />
          <!-- One button, so that the focus stays where it is when the link arrives. -->
          <button
            class="btn primary"
            data-testid={code ? 'invite-copy' : 'invite-create'}
            disabled={!code && (creating || !dialog.conn.connected)}
            onclick={() => (code ? copyInvite(link) : createInvite())}
          >
            {code ? (copied ? t('common.copied') : t('common.copy')) : t('dialogs.invite.create')}
          </button>
        </div>
        {#if refused}
          <p class="error-text" role="alert" data-testid="invite-error">{refused}</p>
        {/if}
      </div>
      <div class="pair">
        <label class="field">
          <span class="label">{t('dialogs.invite.expiresLabel')}</span>
          <select class="select" data-testid="invite-expires" bind:value={expires} disabled={creating} onchange={optionsChanged}>
            <option value={3600}>{t('dialogs.invite.expiresHour')}</option>
            <option value={86400}>{t('dialogs.invite.expiresDay')}</option>
            <option value={604800}>{t('dialogs.invite.expiresWeek')}</option>
            <option value={0}>{t('dialogs.invite.expiresNever')}</option>
          </select>
        </label>
        <label class="field">
          <span class="label">{t('dialogs.invite.usesLabel')}</span>
          <select class="select" data-testid="invite-uses" bind:value={uses} disabled={creating} onchange={optionsChanged}>
            <option value={0}>{t('dialogs.invite.usesAny')}</option>
            <option value={1}>{t('dialogs.invite.usesOnce')}</option>
            <option value={10}>{t('dialogs.invite.usesTen')}</option>
          </select>
        </label>
      </div>
      {#if dialog.conn.has('mod')}<MyInvites conn={dialog.conn} onrevoke={inviteEnded} />{/if}
    </div>
  </Modal>
{:else if dialog?.kind === 'create-channel'}
  <Modal title={t('dialogs.newChannel.title')} onclose={close}>
    <form onsubmit={createChannel}>
      <div class="seg" role="radiogroup" aria-label={t('dialogs.newChannel.typeLabel')}>
        <button type="button" role="radio" aria-checked={kind === 'text'} onclick={() => (kind = 'text')}>
          {t('dialogs.newChannel.text')}
        </button>
        <button type="button" role="radio" aria-checked={kind === 'voice'} onclick={() => (kind = 'voice')}>
          {t('dialogs.newChannel.voice')}
        </button>
      </div>
      <label class="field">
        <span class="label">{t('common.name')}</span>
        <input
          class="input"
          data-testid="channel-name-input"
          bind:value={text}
          maxlength={nameLimit}
          autocomplete="off"
          use:autofocus
        />
      </label>
      {#if nameProblem}<p class="error-text" role="alert" data-testid="name-error">{nameProblem}</p>{/if}
      {#if kind === 'text' && dialog.conn.canEncrypt}
        {@const trouble = dialog.conn.enc.trouble}
        <div class="field" data-testid="encrypt">
          <label class="check">
            <input type="checkbox" data-testid="encrypt-switch" bind:checked={encrypt} disabled={!!trouble || !dialog.conn.enc.key} />
            <span>{t('encrypted.make')} <span class="hint">({t('encrypted.trial')})</span></span>
          </label>
          {#if trouble}
            <p class="hint" data-testid="encrypt-cannot">{t(trouble === 'lacks' ? 'encrypted.cannot' : trouble === 'storage' ? 'encrypted.cannotStore' : 'encrypted.cannotEnded')}</p>
          {:else if encrypting}
            <div class="told" data-testid="encrypt-told">
              <p>{t('encrypted.makeWhy')}</p>
              <p>{t('encrypted.makePrice')}</p>
              <p>{t('encrypted.makeNotYet')}</p>
              <p>{t('encrypted.trialWhy')}</p>
              <p>{t('encrypted.makeThen')}</p>
            </div>
          {/if}
        </div>
      {/if}
      {#if error}<p class="error-text" role="alert">{error}</p>{/if}
      {#if dialog.conn.has('guests') && !encrypting}
        {@const c = dialog.conn}
        <VisibleTo conn={c} value={visible ?? visibleOf(undefined, c.acl['']?.view, c.guestMode)} onchoose={(v) => (visible = v)} />
        {#if visible === 'custom'}<SubjectPicker conn={c} bind:chosen={named} />{/if}
      {/if}
      <div class="actions">
        <button
          class="btn primary"
          data-testid="channel-create-submit"
          disabled={!text.trim() || !!nameProblem || making || (!encrypting && visible === 'custom' && !named.length)}
        >
          {t('common.create')}
        </button>
      </div>
    </form>
  </Modal>
{:else if dialog?.kind === 'server-settings'}
  <Modal title={t('dialogs.serverSettings.title')} onclose={close}>
    {#if dialog.conn.has('avatar')}
      <div class="field">
        <span class="label">{t('dialogs.serverSettings.picture')}</span>
        <div class="icon-row">
          {#if dialog.conn.iconUrl}
            <img class="server-icon" src={dialog.conn.iconUrl} alt="" />
          {/if}
          <button type="button" class="btn" data-testid="icon-choose" onclick={() => iconInput?.click()}>
            {t('dialogs.serverSettings.choosePicture')}
          </button>
          {#if dialog.conn.iconUrl}
            <button type="button" class="btn quiet" data-testid="icon-remove" onclick={() => dialog.conn.setIcon(null)}>
              {t('common.remove')}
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
        <span class="label">{t('common.name')}</span>
        <input
          class="input"
          data-testid="server-name"
          bind:value={text}
          maxlength={nameLimit}
          autocomplete="off"
          use:autofocus
        />
      </label>
      {#if nameProblem}<p class="error-text" role="alert" data-testid="name-error">{nameProblem}</p>{/if}
      <div class="actions">
        <button class="btn primary" data-testid="server-name-save" disabled={!text.trim() || !!nameProblem || text.trim() === dialog.conn.name}>
          {t('common.save')}
        </button>
      </div>
    </form>
    {#if dialog.conn.canSwitchGuests}
      {@const c = dialog.conn}
      <div class="field">
        <label class="check">
          <input type="checkbox" data-testid="guests-switch" checked={c.guestMode} onchange={(e) => switchGuests(c, e.currentTarget.checked)} />
          <span>{t('dialogs.serverSettings.guests')}</span>
        </label>
        <p class="hint">{t('dialogs.serverSettings.guestsNote')}</p>
      </div>
    {/if}
    {#if dialog.conn.canSwitchTables}
      <div class="field">
        <label class="check">
          <input
            type="checkbox"
            data-testid="tables-switch"
            checked={dialog.conn.has('table')}
            onchange={(e) => {
              dialog.conn.setTables(e.currentTarget.checked);
              settle(e.currentTarget, () => dialog.conn.has('table'));
            }}
          />
          <span>{t('dialogs.serverSettings.tables')}</span>
        </label>
        <p class="hint">{t('dialogs.serverSettings.tablesNote')}</p>
      </div>
    {/if}
    {#if dialog.conn.canSwitchCases}
      {@const c = dialog.conn}
      <!-- Cases: on or off, whose members earn them, and giving some away. The owner's alone. -->
      <div class="field" data-testid="cases-settings">
        <label class="check">
          <input
            type="checkbox"
            data-testid="cases-switch"
            checked={c.casesOn}
            onchange={(e) => {
              c.setCases(e.currentTarget.checked);
              settle(e.currentTarget, () => c.casesOn);
            }}
          />
          <span>{t('dialogs.serverSettings.cases')}</span>
        </label>
        <p class="hint">{t('dialogs.serverSettings.casesNote')}</p>
      </div>
      <div class="field">
        <span class="label">{t('dialogs.serverSettings.casesGive')}</span>
        <GiftCases conn={c} />
      </div>
    {/if}
    {#if dialog.conn.has('sound')}
      {@const c = dialog.conn}
      <div class="field">
        <span class="label">{t('dialogs.sound.lead')}</span>
        <div class="slots">
          {#each SLOT_ROLES as { role, label } (role)}
            <label class="field">
              <span class="hint">{t(label)}</span>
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
        <p class="hint">{t('dialogs.sound.note')}</p>
      </div>
    {/if}
  </Modal>
{:else if dialog?.kind === 'guest-mode'}
  <GuestMode conn={dialog.conn} onclose={close} />
{:else if dialog?.kind === 'collection'}
  <Collection conn={dialog.conn} onclose={close} />
{:else if dialog?.kind === 'gift-cases'}
  <Modal title={t('dialogs.giftCases.title', { name: dialog.conn.memberName(dialog.user) })} onclose={close}>
    <GiftCases conn={dialog.conn} user={dialog.user} />
  </Modal>
{:else if dialog?.kind === 'readers'}
  <Readers conn={dialog.conn} channel={dialog.channel} onclose={close} />
{:else if dialog?.kind === 'channel-settings'}
  <ChannelSettings conn={dialog.conn} channel={dialog.channel} onclose={close} />
{:else if dialog?.kind === 'groups'}
  {@const c = dialog.conn}
  <Modal title={t('dialogs.groups.title')} onclose={close}>
    <div class="form">
      <p class="body">
        {t('dialogs.groups.lead')}
      </p>
      {#each c.groups as g (g.id)}
        <div class="copy-row">
          <span class="swatch" style:background={cssColour(g.color)}></span>
          <span class="truncate grow">{g.name}</span>
          <span class="hint">
            {tn('dialogs.groups.members', Object.values(c.members).filter((m) => m.groups?.includes(g.id)).length)}
          </span>
          <button class="btn danger" onclick={() => c.deleteGroup(g.id)}>{t('common.delete')}</button>
        </div>
      {:else}
        <p class="hint">{t('dialogs.groups.empty')}</p>
      {/each}
      <form class="copy-row" onsubmit={createGroup}>
        <input type="color" bind:value={groupColor} aria-label={t('dialogs.groups.colour')} />
        <input
          class="input"
          data-testid="group-name"
          bind:value={text}
          maxlength={nameLimit}
          placeholder={t('dialogs.groups.newPlaceholder')}
          aria-label={t('dialogs.groups.newLabel')}
        />
        <button class="btn primary" data-testid="group-create" disabled={!text.trim() || !!nameProblem}>
          {t('common.create')}
        </button>
      </form>
      {#if nameProblem}<p class="error-text" role="alert" data-testid="name-error">{nameProblem}</p>{/if}
      <div class="actions">
        <button class="btn" onclick={() => (app.dialog = { kind: 'channel-settings', conn: c, channel: '' })}>
          {t('dialogs.accessDefaults')}
        </button>
      </div>
    </div>
  </Modal>
{:else if dialog?.kind === 'notifications'}
  {@const c = dialog.conn}
  <Modal title={t('dialogs.notify.title')} onclose={close}>
    <div class="form">
      <p class="body">
        {t('dialogs.notify.lead', { name: c.name })}
      </p>
      <label class="field">
        <span class="label">{t('dialogs.notify.serverLabel')}</span>
        <select
          class="select"
          data-testid="notify-server"
          value={c.prefs.server ?? 'mentions'}
          onchange={(e) => {
            c.setNotify('server', e.currentTarget.value as NotifyLevel);
            settle(e.currentTarget, () => c.prefs.server ?? 'mentions');
          }}
        >
          <option value="all">{t('dialogs.notify.all')}</option>
          <option value="mentions">{t('dialogs.notify.mentions')}</option>
          <option value="none">{t('dialogs.notify.none')}</option>
        </select>
      </label>
      {#if c.has('dm')}
        <label class="check">
          <input
            type="checkbox"
            data-testid="dm-open"
            checked={c.dmOpen}
            onchange={(e) => {
              c.setDmOpen(e.currentTarget.checked);
              settle(e.currentTarget, () => c.dmOpen);
            }}
          />
          <span>{t('dialogs.notify.dmOpen')}</span>
        </label>
      {/if}
      {#each [...c.textChannels, ...c.voiceChannels.filter((v) => c.hasChat(v))] as ch (ch.id)}
        <label class="field">
          <span class="label">{ch.kind === 'voice' ? t('dialogs.notify.voiceChannel', { name: ch.name }) : `# ${ch.name}`}</span>
          <select
            class="select"
            value={c.prefs[ch.id] ?? ''}
            onchange={(e) => {
              c.setNotify(ch.id, (e.currentTarget.value || null) as NotifyLevel | null);
              settle(e.currentTarget, () => c.prefs[ch.id] ?? '');
            }}
          >
            <option value="">{t('dialogs.notify.sameAsServer')}</option>
            <option value="all">{t('dialogs.notify.all')}</option>
            <option value="mentions">{t('dialogs.notify.mentions')}</option>
            <option value="none">{t('dialogs.notify.none')}</option>
          </select>
        </label>
      {/each}
    </div>
  </Modal>
{:else if dialog?.kind === 'files'}
  <FileBrowser conn={dialog.conn} channel={dialog.channel} onclose={close} />
{:else if dialog?.kind === 'new-dm'}
  <NewDm onclose={close} />
{:else if dialog?.kind === 'moderation'}
  <Moderation conn={dialog.conn} onclose={close} />
{:else if dialog?.kind === 'moderate'}
  {@const who = dialog.conn.memberName(dialog.user)}
  {@const info = dialog.conn.memberInfo[dialog.user]}
  <Modal
    title={dialog.action === 'timeout'
      ? t('dialogs.moderate.titleTimeout', { name: who })
      : dialog.action === 'kick'
        ? t('dialogs.moderate.titleKick', { name: who })
        : t('dialogs.moderate.titleBan', { name: who })}
    onclose={close}
  >
    <form onsubmit={moderate}>
      <p class="body">
        {#if dialog.action === 'timeout'}
          {t('dialogs.moderate.timeoutLead')}
        {:else if dialog.action === 'kick'}
          {t('dialogs.moderate.kickLead')}
        {:else}
          {t('dialogs.moderate.banLead')}
        {/if}
      </p>
      {#if dialog.action === 'ban' && info?.invite}
        <p class="hint">
          {info.invited_by
            ? t('dialogs.moderate.viaInviteBy', { name: dialog.conn.memberName(info.invited_by) })
            : t('dialogs.moderate.viaInvite')}
        </p>
      {/if}
      {#if dialog.action !== 'kick'}
        <label class="field">
          <span class="label">{t('dialogs.moderate.forLabel')}</span>
          <select class="select" bind:value={duration}>
            {#if dialog.action === 'ban'}<option value={0}>{t('dialogs.moderate.untilLifted')}</option>{/if}
            {#if dialog.action === 'timeout'}<option value={600}>{t('dialogs.moderate.tenMinutes')}</option>{/if}
            <option value={3600}>{t('dialogs.moderate.hour')}</option>
            <option value={86400}>{t('dialogs.moderate.day')}</option>
            <option value={604800}>{t('dialogs.moderate.week')}</option>
            {#if dialog.action === 'timeout'}<option value={2419200}>{t('dialogs.moderate.fourWeeks')}</option>{/if}
          </select>
        </label>
      {/if}
      {#if dialog.action === 'ban'}
        <label class="field">
          <span class="label">{t('dialogs.moderate.purgeLabel')}</span>
          <select class="select" bind:value={purge}>
            <option value={0}>{t('dialogs.moderate.purgeNothing')}</option>
            <option value={3600}>{t('dialogs.moderate.purgeHour')}</option>
            <option value={86400}>{t('dialogs.moderate.purgeDay')}</option>
            <option value={604800}>{t('dialogs.moderate.purgeWeek')}</option>
            <option value={3153600000}>{t('dialogs.moderate.purgeAll')}</option>
          </select>
        </label>
        <label class="check">
          <input type="checkbox" bind:checked={blockAddr} />
          <span>{t('dialogs.moderate.blockAddr')}</span>
        </label>
      {/if}
      <label class="field">
        <span class="label">{t('dialogs.moderate.reasonLabel')}</span>
        <input
          class="input"
          data-testid="mod-reason"
          bind:value={text}
          maxlength={limitOf(dialog.conn.info, 'reason')}
          autocomplete="off"
          use:autofocus
        />
      </label>
      <div class="actions">
        <button type="button" class="btn quiet" onclick={close}>{t('common.cancel')}</button>
        <button class="btn danger" data-testid="mod-submit">
          {dialog.action === 'timeout'
            ? t('dialogs.moderate.actionTimeout')
            : dialog.action === 'kick'
              ? t('dialogs.moderate.actionKick')
              : t('dialogs.moderate.actionBan')}
        </button>
      </div>
    </form>
  </Modal>
{:else if dialog?.kind === 'identity-export'}
  {@const back = () => (app.dialog = dialog.back)}
  <Modal title={t('settings.identity.exportTitle', { name: app.identity.name || t('settings.identity.unnamed') })} onclose={back}>
    <IdentityExport identity={app.identity} onclose={back} />
  </Modal>
{:else if dialog?.kind === 'identity-unlock'}
  <Modal title={t('settings.identity.unlockTitle')} onclose={close}>
    <IdentityUnlock
      locked={dialog.locked}
      oncancel={close}
      onopen={(id) => {
        const { done } = dialog;
        close();
        done(id);
      }}
    />
  </Modal>
{:else if dialog?.kind === 'confirm'}
  <Modal title={dialog.title} onclose={dialog.told ? confirmed : close}>
    <div class="form">
      <p class="body">{dialog.body}</p>
      <div class="actions">
        {#if !dialog.told}<button class="btn quiet" onclick={close}>{t('common.cancel')}</button>{/if}
        {#if dialog.other}<button class="btn" onclick={dialog.other.run}>{dialog.other.label}</button>{/if}
        <button
          class="btn"
          class:danger={dialog.danger}
          class:primary={!dialog.danger}
          data-testid="confirm-action"
          use:autofocus
          onclick={confirmed}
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

  /* What an encrypted channel does and does not do, set off from the form. */
  .told {
    display: grid;
    gap: var(--s2);
    padding: var(--s3);
    border-radius: var(--radius-s);
    background: var(--fill);
    font-size: var(--fs-s);
    color: var(--text-2);
  }

  .body {
    color: var(--text-2);
  }

  .swatch {
    align-self: center;
  }

  .grow {
    flex: 1;
    align-self: center;
  }

  .copy-row .hint {
    align-self: center;
    flex: none;
  }

  .copy-row {
    display: flex;
    gap: var(--s2);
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
