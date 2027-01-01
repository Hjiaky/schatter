<script module lang="ts">
  import type { Perm } from '../lib/protocol';
  import type { Key } from '../lib/i18n.svelte';

  /**
   * Everything a list can be kept for: what it is called, the kinds of channel it applies to,
   * and whether everyone may where no list says otherwise (else moderators and up). The audit
   * log names a changed list by the same words. Where a voice channel is written in (feature
   * `voice_text`), what applies to a text channel applies to it as well.
   */
  export const PERMS: { perm: Perm; label: Key; kinds: string[]; everyone: boolean }[] = [
    { perm: 'view', label: 'dialogs.perm.view', kinds: ['text', 'voice'], everyone: true },
    { perm: 'send', label: 'dialogs.perm.send', kinds: ['text'], everyone: true },
    { perm: 'react', label: 'dialogs.perm.react', kinds: ['text'], everyone: true },
    { perm: 'mention_everyone', label: 'dialogs.perm.mentionEveryone', kinds: ['text'], everyone: false },
    { perm: 'manage_messages', label: 'dialogs.perm.manageMessages', kinds: ['text'], everyone: false },
    { perm: 'attach', label: 'dialogs.perm.attach', kinds: ['text'], everyone: true },
    { perm: 'speak', label: 'dialogs.perm.speak', kinds: ['voice'], everyone: true },
    { perm: 'share', label: 'dialogs.perm.share', kinds: ['voice'], everyone: true },
  ];
</script>

<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { isEncrypted } from '../lib/mls/exit';
  import { limitOf } from '../lib/protocol';
  import type { ServerConn } from '../lib/server.svelte';
  import { t } from '../lib/i18n.svelte';
  import { cleanName, nameError, settle } from '../lib/util';
  import { subjectsFor, visibleOf, type Visible } from '../lib/visibility';
  import Modal from './Modal.svelte';
  import SubjectPicker from './SubjectPicker.svelte';
  import VisibleTo from './VisibleTo.svelte';

  // Settings of one channel, or with `channel = ''` the access defaults
  // for all channels.
  let { conn, channel, onclose }: { conn: ServerConn; channel: string; onclose: () => void } = $props();

  const ch = $derived(conn.channel(channel));
  const lists = $derived(conn.acl[channel] ?? {});

  let name = $state('');
  let topic = $state('');
  let editing = $state<Perm | null>(null);
  let chosen = $state<string[]>([]);

  $effect(() => {
    conn.loadAcl(channel);
    // What applies where a channel has no list of its own.
    if (channel && conn.has('guests')) conn.loadAcl('');
  });
  $effect(() => {
    name = ch?.name ?? '';
    topic = ch?.topic ?? '';
  });

  // Where the server knows guest mode, who sees a channel is one choice above the lists.
  const simple = $derived(!!ch && conn.has('guests') && !isEncrypted(channel));
  const visible = $derived(visibleOf(lists.view, conn.acl['']?.view, conn.guestMode));

  function choose(v: Visible, control: HTMLSelectElement) {
    if (v === 'custom') {
      change('view');
      return;
    }
    if (editing === 'view') editing = null;
    conn.setAcl(channel, 'view', subjectsFor(v, []));
    settle(control, () => visible);
  }

  /** Who reads an encrypted channel is decided in it, by its keepers, and not by a list here; files are not taken there. */
  const encrypted = $derived(isEncrypted(channel));
  const perms = $derived(
    PERMS.filter((p) => !encrypted || !['view', 'attach', 'mention_everyone'].includes(p.perm)).filter((p) => !(simple && p.perm === 'view')).filter((p) => !ch || p.kinds.includes(ch.kind) || (ch.kind === 'voice' && conn.hasChat(ch) && p.kinds.includes('text'))),
  );

  function summary(p: (typeof PERMS)[number]): string {
    const list = lists[p.perm];
    if (list?.length) return list.map((s) => conn.subjectName(s)).join(', ');
    const fallback = channel ? conn.acl['']?.[p.perm] : undefined;
    if (fallback?.length)
      return t('dialogs.acl.serverDefault', { names: fallback.map((s) => conn.subjectName(s)).join(', ') });
    // In guest mode the default leaves guests out of these, whatever a list says of the last two.
    if (conn.guestMode && ['view', 'attach', 'share'].includes(p.perm)) return t('dialogs.acl.membersAndUp');
    return p.everyone ? t('dialogs.acl.everyone') : t('dialogs.acl.modsAndUp');
  }

  function change(perm: Perm) {
    editing = perm;
    chosen = [...(lists[perm] ?? [])];
  }

  function save(subjects: string[] | null) {
    if (editing) conn.setAcl(channel, editing, subjects?.length ? subjects : null);
    editing = null;
  }

  // What the server would refuse in a new name is said here and not sent. A name left as it
  // is, or emptied, is not changed and so not judged.
  const nameProblem = $derived.by(() => {
    const next = cleanName(name);
    return ch && next && next !== ch.name ? nameError(next, limitOf(conn.info, 'channel_name')) : null;
  });

  function saveDetails(e: SubmitEvent) {
    e.preventDefault();
    if (!ch || nameProblem) return;
    const next = cleanName(name);
    const change: { name?: string; topic?: string } = {};
    if (next && next !== ch.name) change.name = next;
    if (topic.trim() !== (ch.topic ?? '')) change.topic = topic.trim();
    if (Object.keys(change).length > 0) conn.updateChannel(ch.id, change);
  }
</script>

{#snippet picker()}
  <div class="picker" data-testid="acl-picker">
    <SubjectPicker {conn} bind:chosen />
    <div class="row">
      <button class="btn quiet" onclick={() => (editing = null)}>{t('common.cancel')}</button>
      <button class="btn" data-testid="acl-default" onclick={() => save(null)}>{t('dialogs.acl.useDefault')}</button>
      <button class="btn primary" data-testid="acl-save" disabled={chosen.length === 0} onclick={() => save(chosen)}>
        {t('dialogs.acl.onlyThese')}
      </button>
    </div>
  </div>
{/snippet}

<Modal title={ch ? t('dialogs.channel.title', { name: ch.name }) : t('dialogs.accessDefaults')} {onclose} wide>
  {#if ch}
    <form class="details" onsubmit={saveDetails}>
      <label class="field">
        <span class="label">{t('common.name')}</span>
        <input
          class="input"
          data-testid="channel-rename"
          bind:value={name}
          maxlength={limitOf(conn.info, 'channel_name')}
        />
      </label>
      {#if nameProblem}<p class="error-text" role="alert" data-testid="name-error">{nameProblem}</p>{/if}
      <label class="field">
        <span class="label">{t('dialogs.channel.topic')}</span>
        <input class="input" data-testid="channel-topic" bind:value={topic} maxlength={limitOf(conn.info, 'topic')} />
      </label>
      <div class="row">
        <button type="button" class="btn quiet" onclick={() => conn.moveChannel(ch.id, -1)}>
          {t('dialogs.channel.moveUp')}
        </button>
        <button type="button" class="btn quiet" onclick={() => conn.moveChannel(ch.id, 1)}>
          {t('dialogs.channel.moveDown')}
        </button>
        <button class="btn primary" data-testid="channel-save" disabled={!!nameProblem}>{t('common.save')}</button>
      </div>
    </form>
  {/if}

  {#if simple}
    <VisibleTo {conn} value={editing === 'view' ? 'custom' : visible} disabled={!conn.acl[channel]} onchoose={choose} />
    {#if visible === 'custom' && editing !== 'view'}
      <div class="perm">
        <span class="hint what" data-testid="acl-view">{(lists.view ?? []).map((s) => conn.subjectName(s)).join(', ')}</span>
        <button class="btn" data-testid="acl-change-view" onclick={() => change('view')}>{t('dialogs.acl.change')}</button>
      </div>
    {/if}
    {#if editing === 'view'}{@render picker()}{/if}
  {/if}

  {#if encrypted}
    <div class="perm">
      <div class="what">
        <span>{t('encrypted.readers')}</span>
        <span class="hint">{t('encrypted.keeperWhy')}</span>
      </div>
      <button class="btn" data-testid="settings-readers" onclick={() => (app.dialog = { kind: 'readers', conn, channel })}>{t('dialogs.acl.change')}</button>
    </div>
  {/if}

  <p class="label head">{t('dialogs.acl.heading')}</p>
  <p class="hint">
    {t('dialogs.acl.hint')}
    {#if conn.guestMode}{t('dialogs.acl.guestsHint')}{/if}
  </p>
  {#each perms as p (p.perm)}
    <div class="perm">
      <div class="what">
        <span>{t(p.label)}</span>
        <span class="hint" data-testid="acl-{p.perm}">{summary(p)}</span>
      </div>
      <button class="btn" data-testid="acl-change-{p.perm}" onclick={() => change(p.perm)}>{t('dialogs.acl.change')}</button>
    </div>
    {#if editing === p.perm}{@render picker()}{/if}
  {/each}
</Modal>

<style>
  .details {
    display: grid;
    gap: var(--s3);
    margin-bottom: var(--s5);
  }

  .row {
    display: flex;
    justify-content: flex-end;
    gap: var(--s2);
  }

  .head {
    margin-top: var(--s5);
    margin-bottom: var(--s1);
  }

  .perm {
    display: flex;
    align-items: center;
    gap: var(--s3);
    padding: var(--s2) 0;
  }

  .what {
    flex: 1;
    min-width: 0;
    display: grid;
  }

  .picker {
    display: grid;
    gap: var(--s2);
    padding: var(--s3);
    margin-bottom: var(--s2);
    border-radius: var(--radius-s);
    background: var(--fill);
  }
</style>
