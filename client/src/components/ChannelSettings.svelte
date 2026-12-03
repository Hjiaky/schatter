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
  import { limitOf } from '../lib/protocol';
  import type { ServerConn } from '../lib/server.svelte';
  import { t } from '../lib/i18n.svelte';
  import { cleanName, nameError } from '../lib/util';
  import Modal from './Modal.svelte';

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
  });
  $effect(() => {
    name = ch?.name ?? '';
    topic = ch?.topic ?? '';
  });

  const perms = $derived(
    PERMS.filter((p) => !ch || p.kinds.includes(ch.kind) || (ch.kind === 'voice' && conn.hasChat(ch) && p.kinds.includes('text'))),
  );

  function summary(p: (typeof PERMS)[number]): string {
    const list = lists[p.perm];
    if (list?.length) return list.map((s) => conn.subjectName(s)).join(', ');
    const fallback = channel ? conn.acl['']?.[p.perm] : undefined;
    if (fallback?.length)
      return t('dialogs.acl.serverDefault', { names: fallback.map((s) => conn.subjectName(s)).join(', ') });
    return p.everyone ? t('dialogs.acl.everyone') : t('dialogs.acl.modsAndUp');
  }

  function change(perm: Perm) {
    editing = perm;
    chosen = [...(lists[perm] ?? [])];
  }

  function toggle(subject: string) {
    chosen = chosen.includes(subject) ? chosen.filter((s) => s !== subject) : [...chosen, subject];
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

  const members = $derived(Object.values(conn.members).sort((a, b) => a.name.localeCompare(b.name)));
</script>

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

  <p class="label head">{t('dialogs.acl.heading')}</p>
  <p class="hint">
    {t('dialogs.acl.hint')}
  </p>
  {#each perms as p (p.perm)}
    <div class="perm">
      <div class="what">
        <span>{t(p.label)}</span>
        <span class="hint" data-testid="acl-{p.perm}">{summary(p)}</span>
      </div>
      <button class="btn" data-testid="acl-change-{p.perm}" onclick={() => change(p.perm)}>{t('dialogs.acl.change')}</button>
    </div>
    {#if editing === p.perm}
      <div class="picker" data-testid="acl-picker">
        <div class="choices scroll">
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
        <div class="row">
          <button class="btn quiet" onclick={() => (editing = null)}>{t('common.cancel')}</button>
          <button class="btn" data-testid="acl-default" onclick={() => save(null)}>{t('dialogs.acl.useDefault')}</button>
          <button class="btn primary" data-testid="acl-save" disabled={chosen.length === 0} onclick={() => save(chosen)}>
            {t('dialogs.acl.onlyThese')}
          </button>
        </div>
      </div>
    {/if}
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

  .choices {
    max-height: 220px;
    display: grid;
    gap: var(--s1);
  }
</style>
