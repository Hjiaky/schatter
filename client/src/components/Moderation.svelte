<script lang="ts">
  import type { ServerConn } from '../lib/server.svelte';
  import { t, tn } from '../lib/i18n.svelte';
  import { formatFull } from '../lib/util';
  import Modal from './Modal.svelte';

  let { conn, onclose }: { conn: ServerConn; onclose: () => void } = $props();

  type Tab = 'bans' | 'invites' | 'audit';
  type Ban = ServerConn['bans'][number];
  type Invite = ServerConn['invites'][number];
  let tab = $state<Tab>('bans');

  $effect(() => {
    if (tab === 'bans') conn.loadBans();
    else if (tab === 'invites') conn.loadInvites();
    else conn.loadAudit();
  });

  /** "until <date>", or "until lifted" for a ban that does not end. */
  const banEnd = (at?: number | null) => (at ? t('dialogs.bans.until', { date: formatFull(at) }) : t('dialogs.bans.untilLifted'));

  /** One line about a ban: who made it, until when, and why. */
  function banLine(b: Ban): string {
    const name = conn.memberName(b.by);
    const end = banEnd(b.until);
    return b.reason ? t('dialogs.bans.byReason', { name, end, reason: b.reason }) : t('dialogs.bans.by', { name, end });
  }

  /** One line about an invite: who made it, how often it was used, when it ends. */
  function inviteLine(i: Invite): string {
    const uses = i.max_uses
      ? tn('dialogs.modInvites.usedOf', i.uses, { max: i.max_uses })
      : tn('dialogs.modInvites.used', i.uses);
    const expiry = i.expires_at
      ? i.expires_at < Date.now()
        ? t('dialogs.modInvites.expired')
        : t('dialogs.modInvites.expires', { date: formatFull(i.expires_at) })
      : t('dialogs.modInvites.never');
    return t('dialogs.modInvites.line', { name: conn.memberName(i.created_by), uses, expiry });
  }

  /** One line saying what an audit log entry did. */
  function describe(act: string): string {
    let a: Record<string, unknown>;
    try {
      a = JSON.parse(act);
    } catch {
      return act;
    }
    const who = typeof a.user === 'string' ? conn.memberName(a.user) : '';
    // A reason, when there is one, goes after the sentence.
    const reason = typeof a.reason === 'string' ? a.reason : null;
    switch (a.k) {
      case 'leave':
        return t('dialogs.audit.leave');
      case 'role':
        return t('dialogs.audit.role', { name: who, role: String(a.role) });
      case 'timeout':
        if (!a.until) return t('dialogs.audit.timeoutEnded', { name: who });
        return reason === null
          ? t('dialogs.audit.timeout', { name: who, date: formatFull(Number(a.until)) })
          : t('dialogs.audit.timeoutReason', { name: who, date: formatFull(Number(a.until)), reason });
      case 'kick':
        return reason === null
          ? t('dialogs.audit.kick', { name: who })
          : t('dialogs.audit.kickReason', { name: who, reason });
      case 'ban':
        if (a.purge)
          return reason === null
            ? t('dialogs.audit.banPurge', { name: who })
            : t('dialogs.audit.banPurgeReason', { name: who, reason });
        return reason === null ? t('dialogs.audit.ban', { name: who }) : t('dialogs.audit.banReason', { name: who, reason });
      case 'unban':
        return t('dialogs.audit.unban', { name: who });
      case 'voice_mute':
        return a.on ? t('dialogs.audit.voiceMuted', { name: who }) : t('dialogs.audit.voiceUnmuted', { name: who });
      case 'voice_kick':
        return t('dialogs.audit.voiceKick', { name: who });
      case 'invite_create':
        return t('dialogs.audit.inviteCreate');
      case 'invite_revoke':
        return t('dialogs.audit.inviteRevoke');
      case 'channel_create':
        if (a.kind === 'text') return t('dialogs.audit.channelText', { name: String(a.name) });
        if (a.kind === 'voice') return t('dialogs.audit.channelVoice', { name: String(a.name) });
        return t('dialogs.audit.channelOther', { kind: String(a.kind), name: String(a.name) });
      case 'channel_delete':
        return t('dialogs.audit.channelDelete');
      case 'server_update':
        return a.name
          ? t('dialogs.audit.renameServer', { server: String(a.name) })
          : t('dialogs.audit.invitesBy', { who: String(a.invites_by) });
      case 'file_move':
        return t('dialogs.audit.fileMove', {
          from: String(a.from),
          to: `${a.folder === '/' ? '' : a.folder}/${a.name}`,
        });
      case 'file_delete':
        return t('dialogs.audit.fileDelete', { name: String(a.name) });
      case 'message_delete':
        return typeof a.author === 'string'
          ? t('dialogs.audit.messageDelete', { name: conn.memberName(a.author) })
          : t('dialogs.audit.messageDeleteSomeone');
      default:
        return String(a.k ?? act);
    }
  }
</script>

<Modal title={t('dialogs.moderation.title')} {onclose} wide>
  <div class="seg" role="tablist">
    <button role="tab" aria-selected={tab === 'bans'} onclick={() => (tab = 'bans')}>{t('dialogs.moderation.tabBans')}</button>
    <button role="tab" aria-selected={tab === 'invites'} data-testid="mod-tab-invites" onclick={() => (tab = 'invites')}>
      {t('dialogs.moderation.tabInvites')}
    </button>
    <button role="tab" aria-selected={tab === 'audit'} data-testid="mod-tab-audit" onclick={() => (tab = 'audit')}>
      {t('dialogs.moderation.tabAudit')}
    </button>
  </div>

  <div class="list scroll">
    {#if tab === 'bans'}
      {#each conn.bans as b (b.user)}
        <div class="item">
          <div class="what">
            <span class="truncate">{b.name ?? `${b.user.slice(0, 8)}…`}</span>
            <span class="hint">{banLine(b)}</span>
          </div>
          <button class="btn" onclick={() => conn.unban(b.user)}>{t('dialogs.bans.lift')}</button>
        </div>
      {:else}
        <p class="hint empty">{t('dialogs.bans.empty')}</p>
      {/each}
      <p class="hint note">
        {t('dialogs.bans.note')}
      </p>
    {:else if tab === 'invites'}
      {#if conn.me?.role === 'owner'}
        <label class="check">
          <input
            type="checkbox"
            checked={!!conn.info?.member_invites}
            onchange={(e) => conn.setMemberInvites(e.currentTarget.checked)}
          />
          <span>{t('dialogs.modInvites.memberInvites')}</span>
        </label>
      {/if}
      {#each conn.invites as i (i.code)}
        <div class="item">
          <div class="what">
            <span class="mono truncate">{i.code}</span>
            <span class="hint">{inviteLine(i)}</span>
          </div>
          <button class="btn danger" data-testid="invite-revoke" onclick={() => conn.revokeInvite(i.code)}>
            {t('dialogs.modInvites.revoke')}
          </button>
        </div>
      {:else}
        <p class="hint empty">{t('dialogs.modInvites.empty')}</p>
      {/each}
    {:else}
      {#each conn.audit.entries as e (e.seq)}
        <div class="item" data-testid="audit-entry">
          <div class="what">
            <span><b>{conn.memberName(e.actor)}</b> {describe(e.act)}</span>
            <span class="hint">
              {formatFull(e.at)} ·
              {e.verified === true
                ? t('dialogs.audit.signed')
                : e.verified === false
                  ? t('dialogs.audit.badSignature')
                  : t('dialogs.audit.unsigned')}
            </span>
          </div>
        </div>
      {:else}
        <p class="hint empty">{t('dialogs.audit.empty')}</p>
      {/each}
      {#if conn.audit.more}
        <button class="btn quiet" onclick={() => conn.loadAudit(true)}>{t('dialogs.audit.older')}</button>
      {/if}
    {/if}
  </div>
</Modal>

<style>
  .seg {
    margin-bottom: var(--s4);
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
