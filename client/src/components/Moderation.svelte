<script lang="ts">
  import type { ServerConn } from '../lib/server.svelte';
  import { formatFull } from '../lib/util';
  import Modal from './Modal.svelte';

  let { conn, onclose }: { conn: ServerConn; onclose: () => void } = $props();

  type Tab = 'bans' | 'invites' | 'audit';
  let tab = $state<Tab>('bans');

  $effect(() => {
    if (tab === 'bans') conn.loadBans();
    else if (tab === 'invites') conn.loadInvites();
    else conn.loadAudit();
  });

  /** One line saying what an audit log entry did. */
  function describe(act: string): string {
    let a: Record<string, unknown>;
    try {
      a = JSON.parse(act);
    } catch {
      return act;
    }
    const who = typeof a.user === 'string' ? conn.memberName(a.user) : '';
    const why = typeof a.reason === 'string' ? ` — ${a.reason}` : '';
    switch (a.k) {
      case 'leave':
        return 'left the server';
      case 'role':
        return `made ${who} ${a.role}`;
      case 'timeout':
        return a.until ? `timed out ${who} until ${formatFull(Number(a.until))}${why}` : `ended the timeout of ${who}`;
      case 'kick':
        return `kicked ${who}${why}`;
      case 'ban':
        return `banned ${who}${a.purge ? ' and deleted their recent messages' : ''}${why}`;
      case 'unban':
        return `lifted the ban on ${who}`;
      case 'voice_mute':
        return a.on ? `muted ${who} in voice` : `let ${who} speak again`;
      case 'voice_kick':
        return `disconnected ${who} from voice`;
      case 'invite_create':
        return 'created an invite';
      case 'invite_revoke':
        return 'revoked an invite';
      case 'channel_create':
        return `created the ${a.kind} channel ${a.name}`;
      case 'channel_delete':
        return 'deleted a channel';
      case 'server_update':
        return a.name ? `renamed the server to ${a.name}` : `changed who may invite to ${a.invites_by}`;
      case 'file_move':
        return `moved file ${a.from} to ${a.folder === '/' ? '' : a.folder}/${a.name}`;
      case 'file_delete':
        return `deleted file ${a.name}`;
      case 'message_delete':
        return `deleted a message by ${typeof a.author === 'string' ? conn.memberName(a.author) : 'someone'}`;
      default:
        return String(a.k ?? act);
    }
  }
</script>

<Modal title="Moderation" {onclose} wide>
  <div class="seg" role="tablist">
    <button role="tab" aria-selected={tab === 'bans'} onclick={() => (tab = 'bans')}>Bans</button>
    <button role="tab" aria-selected={tab === 'invites'} data-testid="mod-tab-invites" onclick={() => (tab = 'invites')}>
      Invites
    </button>
    <button role="tab" aria-selected={tab === 'audit'} data-testid="mod-tab-audit" onclick={() => (tab = 'audit')}>
      Audit log
    </button>
  </div>

  <div class="list scroll">
    {#if tab === 'bans'}
      {#each conn.bans as b (b.user)}
        <div class="item">
          <div class="what">
            <span class="truncate">{b.name ?? `${b.user.slice(0, 8)}…`}</span>
            <span class="hint">
              by {conn.memberName(b.by)}, {b.until ? `until ${formatFull(b.until)}` : 'until lifted'}{b.reason
                ? ` — ${b.reason}`
                : ''}
            </span>
          </div>
          <button class="btn" onclick={() => conn.unban(b.user)}>Lift</button>
        </div>
      {:else}
        <p class="hint empty">Nobody is banned.</p>
      {/each}
      <p class="hint note">
        A ban holds an identity, and identities are free: what keeps someone out is that they need a new invite.
      </p>
    {:else if tab === 'invites'}
      {#if conn.me?.role === 'owner'}
        <label class="check">
          <input
            type="checkbox"
            checked={!!conn.info?.member_invites}
            onchange={(e) => conn.setMemberInvites(e.currentTarget.checked)}
          />
          <span>Every member may create invites</span>
        </label>
      {/if}
      {#each conn.invites as i (i.code)}
        <div class="item">
          <div class="what">
            <span class="mono truncate">{i.code}</span>
            <span class="hint">
              by {conn.memberName(i.created_by)}, used {i.uses}{i.max_uses ? ` of ${i.max_uses}` : ''} times, {i.expires_at
                ? i.expires_at < Date.now()
                  ? 'expired'
                  : `expires ${formatFull(i.expires_at)}`
                : 'never expires'}
            </span>
          </div>
          <button class="btn danger" data-testid="invite-revoke" onclick={() => conn.revokeInvite(i.code)}>Revoke</button>
        </div>
      {:else}
        <p class="hint empty">No invites.</p>
      {/each}
    {:else}
      {#each conn.audit.entries as e (e.seq)}
        <div class="item" data-testid="audit-entry">
          <div class="what">
            <span><b>{conn.memberName(e.actor)}</b> {describe(e.act)}</span>
            <span class="hint">
              {formatFull(e.at)} ·
              {e.verified === true ? 'signed' : e.verified === false ? 'signature does not match' : 'not signed'}
            </span>
          </div>
        </div>
      {:else}
        <p class="hint empty">Nothing has been logged yet.</p>
      {/each}
      {#if conn.audit.more}
        <button class="btn quiet" onclick={() => conn.loadAudit(true)}>Older entries</button>
      {/if}
    {/if}
  </div>
</Modal>

<style>
  .seg {
    display: grid;
    grid-template-columns: 1fr 1fr 1fr;
    padding: var(--s1);
    border-radius: var(--radius-s);
    background: var(--fill);
    margin-bottom: var(--s4);
  }

  .seg button {
    height: 32px;
    border-radius: var(--radius-xs);
    text-align: center;
    color: var(--text-2);
  }

  .seg button[aria-selected='true'] {
    background: var(--surface);
    color: var(--text);
  }

  .list {
    display: grid;
    gap: var(--s2);
    max-height: min(60vh, 520px);
    align-content: start;
  }

  .item {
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

  .empty,
  .note {
    padding: var(--s3) 0;
  }

  .check {
    display: flex;
    align-items: center;
    gap: var(--s2);
    color: var(--text-2);
    padding-bottom: var(--s2);
  }
</style>
