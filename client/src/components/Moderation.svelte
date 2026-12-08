<script lang="ts">
  import type { Action, Role } from '../lib/protocol';
  import type { ServerConn } from '../lib/server.svelte';
  import { t, tn, type Key } from '../lib/i18n.svelte';
  import { formatFull } from '../lib/util';
  import { PERMS } from './ChannelSettings.svelte';
  import Modal from './Modal.svelte';

  let { conn, onclose }: { conn: ServerConn; onclose: () => void } = $props();

  type Tab = 'bans' | 'invites' | 'audit';
  type Ban = ServerConn['bans'][number];
  type Invite = ServerConn['invites'][number];
  const TABS: { id: Tab; label: Key }[] = [
    { id: 'bans', label: 'dialogs.moderation.tabBans' },
    { id: 'invites', label: 'dialogs.moderation.tabInvites' },
    { id: 'audit', label: 'dialogs.moderation.tabAudit' },
  ];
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
    return t(i.bot ? 'dialogs.modInvites.lineBot' : 'dialogs.modInvites.line', { name: conn.memberName(i.created_by), uses, expiry });
  }

  /** What the log can hold: everything an `act` frame can state, and a moderator's deletion of a message. */
  type Logged = Action['k'] | 'message_delete' | 'bot_join';

  const ROLE_GIVEN: Record<Role, Key> = {
    owner: 'dialogs.audit.roleOwner',
    admin: 'dialogs.audit.roleAdmin',
    mod: 'dialogs.audit.roleMod',
    regular: 'dialogs.audit.roleRegular',
    member: 'dialogs.audit.roleMember',
  };

  /**
   * One line saying what an audit log entry did. Entries come from every client there is and
   * from servers newer than this page, so nothing in one is taken for granted: what is not
   * understood is said to be that, in words, and never shown as it came.
   */
  function describe(act: string): string {
    let a: Record<string, unknown> | null = null;
    try {
      const parsed: unknown = JSON.parse(act);
      if (parsed && typeof parsed === 'object') a = parsed as Record<string, unknown>;
    } catch {
      /* not JSON: nothing this page knows */
    }
    if (!a) return t('dialogs.audit.unknown');
    const given = (v: unknown) => v !== undefined && v !== null;
    const who = typeof a.user === 'string' ? conn.memberName(a.user) : '';
    // A reason, when there is one, goes after the sentence.
    const reason = typeof a.reason === 'string' ? a.reason : null;
    // The name of a channel or a group that is still there; the log outlives both.
    const channelOf = (id: unknown) => {
      const ch = typeof id === 'string' ? conn.channel(id) : undefined;
      return ch && ch.kind !== 'dm' ? ch.name : null;
    };
    const groupOf = (id: unknown) => conn.groups.find((g) => g.id === id)?.name ?? null;
    const k = a.k as Logged;
    switch (k) {
      case 'leave':
        return t('dialogs.audit.leave');
      case 'role': {
        const role = typeof a.role === 'string' && Object.hasOwn(ROLE_GIVEN, a.role) ? (a.role as Role) : null;
        return t(role ? ROLE_GIVEN[role] : 'dialogs.audit.roleOther', { name: who });
      }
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
      case 'bot':
        if (typeof a.on !== 'boolean') return t('dialogs.audit.unknown');
        return a.on ? t('dialogs.audit.botOn', { name: who }) : t('dialogs.audit.botOff', { name: who });
      case 'bot_invite':
        return t('dialogs.audit.botInvite');
      case 'bot_join':
        // Written by the server, under whoever came in: whose invite it was is its word.
        return typeof a.by === 'string'
          ? t('dialogs.audit.botJoin', { name: conn.memberName(a.by) })
          : t('dialogs.audit.unknown');
      case 'invite_create':
        return t('dialogs.audit.inviteCreate');
      case 'invite_revoke':
        return t('dialogs.audit.inviteRevoke');
      case 'channel_create':
        if (a.kind === 'text') return t('dialogs.audit.channelText', { name: String(a.name) });
        if (a.kind === 'voice') return t('dialogs.audit.channelVoice', { name: String(a.name) });
        return t('dialogs.audit.channelOther', { name: String(a.name) });
      case 'channel_delete':
        return t('dialogs.audit.channelDelete');
      case 'channel_update': {
        // One entry can change several things. The sentences are for what this app sends in
        // one; any other mix is said in general.
        const changed = [a.name, a.topic, a.position].filter(given).length;
        const channel = channelOf(a.id);
        if (given(a.name) && changed === 1) return t('dialogs.audit.channelRename', { name: String(a.name) });
        if (given(a.name) && given(a.topic) && changed === 2) {
          return t('dialogs.audit.channelRenameTopic', { name: String(a.name) });
        }
        if (given(a.topic) && changed === 1) {
          return channel === null ? t('dialogs.audit.channelTopicGone') : t('dialogs.audit.channelTopic', { channel });
        }
        if (given(a.position) && changed === 1) {
          return channel === null ? t('dialogs.audit.channelMoveGone') : t('dialogs.audit.channelMove', { channel });
        }
        return t('dialogs.audit.channelChange');
      }
      case 'acl_set': {
        const list = PERMS.find((p) => p.perm === a.perm);
        if (!list) return t('dialogs.audit.aclOther');
        const subjects = Array.isArray(a.subjects) ? a.subjects.filter((s): s is string => typeof s === 'string') : [];
        const named = subjects.map((s) => conn.subjectName(s)).join(', ');
        const perm = t(list.label);
        // The list for all channels taken away: who may is what the app starts with.
        const start = list.everyone ? t('dialogs.acl.everyone') : t('dialogs.acl.modsAndUp');
        if (a.channel === '') return t('dialogs.audit.aclDefaults', { perm, who: named || start });
        const channel = channelOf(a.channel);
        const may = named || t('dialogs.audit.aclBackToDefault');
        return channel === null
          ? t('dialogs.audit.aclChannelGone', { perm, who: may })
          : t('dialogs.audit.aclChannel', { channel, perm, who: may });
      }
      case 'group_create':
        return t('dialogs.audit.groupCreate', { name: String(a.name) });
      case 'group_update': {
        const group = groupOf(a.id);
        if (given(a.name) && given(a.color)) return t('dialogs.audit.groupRenameColour', { name: String(a.name) });
        if (given(a.name)) return t('dialogs.audit.groupRename', { name: String(a.name) });
        if (!given(a.color)) return t('dialogs.audit.groupChange');
        return group === null ? t('dialogs.audit.groupColourGone') : t('dialogs.audit.groupColour', { group });
      }
      case 'group_delete':
        return t('dialogs.audit.groupDelete');
      case 'group_member': {
        const group = groupOf(a.group);
        if (a.on) {
          return group === null
            ? t('dialogs.audit.groupAddGone', { name: who })
            : t('dialogs.audit.groupAdd', { name: who, group });
        }
        return group === null
          ? t('dialogs.audit.groupRemoveGone', { name: who })
          : t('dialogs.audit.groupRemove', { name: who, group });
      }
      case 'server_update':
        if (given(a.name) && !given(a.invites_by)) return t('dialogs.audit.renameServer', { server: String(a.name) });
        if (!given(a.name) && a.invites_by === 'member') return t('dialogs.audit.invitesByMember');
        if (!given(a.name) && a.invites_by === 'mod') return t('dialogs.audit.invitesByMod');
        return t('dialogs.audit.serverChange');
      case 'tables':
        return a.on ? t('dialogs.audit.tablesOn') : t('dialogs.audit.tablesOff');
      case 'cases': {
        if (a.on === true && !given(a.group)) return t('dialogs.audit.casesOn');
        if (a.on === false && !given(a.group)) return t('dialogs.audit.casesOff');
        if (given(a.on) || !given(a.group)) return t('dialogs.audit.casesChange');
        if (a.group === '') return t('dialogs.audit.casesGroupNone');
        const group = groupOf(a.group);
        return group === null ? t('dialogs.audit.casesGroupGone') : t('dialogs.audit.casesGroup', { group });
      }
      case 'case_gift':
        return t('dialogs.audit.caseGift', { name: who, n: String(Number(a.n) || 0) });
      case 'file_move':
        return t('dialogs.audit.fileMove', {
          from: String(a.from),
          to: `${a.folder === '/' ? '' : a.folder}/${a.name}`,
        });
      case 'file_delete':
        return t('dialogs.audit.fileDelete', { name: String(a.name) });
      case 'keep': {
        if (typeof a.on !== 'boolean') return t('dialogs.audit.unknown');
        const channel = channelOf(a.channel);
        if (channel === null) return a.on ? t('dialogs.audit.keepGone') : t('dialogs.audit.unkeepGone');
        return a.on ? t('dialogs.audit.keep', { channel }) : t('dialogs.audit.unkeep', { channel });
      }
      case 'message_delete':
        return typeof a.author === 'string'
          ? t('dialogs.audit.messageDelete', { name: conn.memberName(a.author) })
          : t('dialogs.audit.messageDeleteSomeone');
      default:
        // For the compiler: an action added to the protocol has no sentence here yet.
        k satisfies never;
        return t('dialogs.audit.unknown');
    }
  }
</script>

<Modal title={t('dialogs.moderation.title')} {onclose} wide>
  <div class="seg" role="tablist" aria-label={t('dialogs.moderation.title')}>
    {#each TABS as entry (entry.id)}
      <button
        role="tab"
        id="mod-tab-{entry.id}"
        data-testid="mod-tab-{entry.id}"
        aria-selected={tab === entry.id}
        aria-controls="mod-panel"
        onclick={() => (tab = entry.id)}
      >
        {t(entry.label)}
      </button>
    {/each}
  </div>

  <div class="list scroll" role="tabpanel" id="mod-panel" aria-labelledby="mod-tab-{tab}">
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
    padding-bottom: var(--s2);
  }
</style>
