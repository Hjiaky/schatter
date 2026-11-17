<script lang="ts">
  import { MAX_CHANNEL_NAME_LEN, type Perm } from '../lib/protocol';
  import type { ServerConn } from '../lib/server.svelte';
  import { cleanName } from '../lib/util';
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

  const PERMS: { perm: Perm; label: string; kinds: string[]; everyone: boolean }[] = [
    { perm: 'view', label: 'See the channel', kinds: ['text', 'voice'], everyone: true },
    { perm: 'send', label: 'Write messages', kinds: ['text'], everyone: true },
    { perm: 'react', label: 'React', kinds: ['text'], everyone: true },
    { perm: 'mention_everyone', label: 'Ping @everyone', kinds: ['text'], everyone: false },
    { perm: 'manage_messages', label: "Delete others' messages", kinds: ['text'], everyone: false },
    { perm: 'attach', label: 'Attach files', kinds: ['text'], everyone: true },
    { perm: 'speak', label: 'Speak', kinds: ['voice'], everyone: true },
    { perm: 'share', label: 'Share a screen', kinds: ['voice'], everyone: true },
  ];
  const perms = $derived(PERMS.filter((p) => !ch || p.kinds.includes(ch.kind)));

  function summary(p: (typeof PERMS)[number]): string {
    const list = lists[p.perm];
    if (list?.length) return list.map((s) => conn.subjectName(s)).join(', ');
    const fallback = channel ? conn.acl['']?.[p.perm] : undefined;
    if (fallback?.length) return `Server default: ${fallback.map((s) => conn.subjectName(s)).join(', ')}`;
    return p.everyone ? 'Everyone' : 'Moderators and up';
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

  function saveDetails(e: SubmitEvent) {
    e.preventDefault();
    if (!ch) return;
    const next = cleanName(name, MAX_CHANNEL_NAME_LEN);
    const change: { name?: string; topic?: string } = {};
    if (next && next !== ch.name) change.name = next;
    if (topic.trim() !== (ch.topic ?? '')) change.topic = topic.trim();
    if (Object.keys(change).length > 0) conn.updateChannel(ch.id, change);
  }

  const members = $derived(Object.values(conn.members).sort((a, b) => a.name.localeCompare(b.name)));
</script>

<Modal title={ch ? `Channel: ${ch.name}` : 'Access defaults for all channels'} {onclose} wide>
  {#if ch}
    <form class="details" onsubmit={saveDetails}>
      <label class="field">
        <span class="label">Name</span>
        <input class="input" data-testid="channel-rename" bind:value={name} maxlength={MAX_CHANNEL_NAME_LEN} />
      </label>
      <label class="field">
        <span class="label">Topic</span>
        <input class="input" data-testid="channel-topic" bind:value={topic} maxlength={200} />
      </label>
      <div class="row">
        <button type="button" class="btn quiet" onclick={() => conn.moveChannel(ch.id, -1)}>Move up</button>
        <button type="button" class="btn quiet" onclick={() => conn.moveChannel(ch.id, 1)}>Move down</button>
        <button class="btn primary" data-testid="channel-save">Save</button>
      </div>
    </form>
  {/if}

  <p class="label head">Who may</p>
  <p class="hint">
    A list names exactly who may; without one the default applies. Owner and admins always may. To keep a single
    person out, moderate them: lists only ever allow.
  </p>
  {#each perms as p (p.perm)}
    <div class="perm">
      <div class="what">
        <span>{p.label}</span>
        <span class="hint" data-testid="acl-{p.perm}">{summary(p)}</span>
      </div>
      <button class="btn" data-testid="acl-change-{p.perm}" onclick={() => change(p.perm)}>Change</button>
    </div>
    {#if editing === p.perm}
      <div class="picker" data-testid="acl-picker">
        <div class="choices scroll">
          <label class="check">
            <input type="checkbox" checked={chosen.includes('r:mod')} onchange={() => toggle('r:mod')} />
            <span>Moderators and up</span>
          </label>
          {#each conn.groups as g (g.id)}
            <label class="check">
              <input
                type="checkbox"
                data-testid="acl-group-{g.name}"
                checked={chosen.includes(`g:${g.id}`)}
                onchange={() => toggle(`g:${g.id}`)}
              />
              <span>Group: {g.name}</span>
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
          <button class="btn quiet" onclick={() => (editing = null)}>Cancel</button>
          <button class="btn" onclick={() => save(null)}>Use the default</button>
          <button class="btn primary" data-testid="acl-save" disabled={chosen.length === 0} onclick={() => save(chosen)}>
            Only these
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
    background: var(--bg-3);
  }

  .choices {
    max-height: 220px;
    display: grid;
    gap: var(--s1);
  }

  .check {
    display: flex;
    align-items: center;
    gap: var(--s2);
  }
</style>
