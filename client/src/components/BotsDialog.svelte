<script lang="ts">
  // The bots of a server, for its admins: who they are, who added each and what each reads,
  // and the two ways to add one. docs/design/bots-proposal.md, §7.
  import type { ServerConn } from '../lib/server.svelte';
  import { t, tn } from '../lib/i18n.svelte';
  import { copyText, formatDayPlain, formatFull } from '../lib/util';
  import Avatar from './Avatar.svelte';
  import Icon from './Icon.svelte';
  import Modal from './Modal.svelte';

  let { conn, onclose }: { conn: ServerConn; onclose: () => void } = $props();

  /** As many bots are asked after as the connection keeps answers for. */
  const ASKED = 64;

  let adding = $state(false);
  let way = $state<'member' | 'invite'>('member');
  let pick = $state('');
  let expires = $state(86400);
  /** The invite was asked for here, since the dialog opened: one made before is not shown. */
  let asked = $state(false);
  let copied = $state(false);

  const bots = $derived(conn.bots);
  // Only members who hold no role can be marked, and only by someone above them.
  const candidates = $derived(
    Object.values(conn.members)
      .filter((m) => m.role === 'member' && !m.bot && m.id !== conn.me?.id)
      .sort((a, b) => a.name.localeCompare(b.name)),
  );

  // What each bot reads is asked once when the list opens, and again when a bot joins it.
  const askedHere = new Set<string>();
  $effect(() => {
    for (const b of bots.slice(0, ASKED)) {
      if (askedHere.has(b.id)) continue;
      askedHere.add(b.id);
      conn.loadBotReads(b.id);
      if (b.bot_by) conn.knowName(b.bot_by);
    }
  });

  function line(id: string): string {
    const m = conn.members[id];
    const read = conn.botReads[id];
    const reads = read === undefined ? '' : read.length === 0 ? t('dialogs.bots.readsNone') : tn('dialogs.bots.reads', read.length);
    if (!m?.bot_by) return reads;
    return t('dialogs.bots.line', {
      name: conn.memberName(m.bot_by),
      date: m.bot_at ? formatDayPlain(m.bot_at) : '',
      reads,
    }).trim();
  }

  function mark(e: SubmitEvent) {
    e.preventDefault();
    if (!pick) return;
    conn.setBot(pick, true);
    pick = '';
  }

  const invite = $derived(asked ? conn.botInvite : null);
  const refused = $derived(asked ? conn.botInviteError : null);
  const making = $derived(asked && !invite && !refused);
  const link = $derived(invite ? conn.inviteLink(invite.code) : '');

  function makeInvite() {
    asked = true;
    copied = false;
    conn.createBotInvite(expires);
  }
</script>

<Modal title={t('dialogs.bots.title')} {onclose} wide>
  <div class="form" data-testid="bots">
    <p class="hint">{t('dialogs.bots.lead')}</p>
    <ul class="rows scroll">
      {#each bots as b (b.id)}
        <li data-testid="bot-row" data-user={b.id}>
          <Avatar id={b.id} name={b.name} size={36} src={conn.avatarOf(b.id)} bot dim={!b.online} />
          <div class="what">
            <span class="truncate">{b.name}</span>
            <span class="hint" data-testid="bot-line">{line(b.id)}</span>
          </div>
          <button
            class="btn danger"
            data-testid="bot-remove"
            title={t('dialogs.bots.removeHint', { name: b.name })}
            onclick={() => conn.setBot(b.id, false)}
          >
            {t('dialogs.bots.remove')}
          </button>
        </li>
      {:else}
        <li class="hint empty" data-testid="bots-empty">{t('dialogs.bots.empty')}</li>
      {/each}
    </ul>

    {#if !adding}
      <div class="actions">
        <button class="btn primary" data-testid="bot-add" onclick={() => (adding = true)}>
          <Icon name="plus" />
          {t('dialogs.bots.add')}
        </button>
      </div>
    {:else}
      <div class="seg" role="radiogroup" aria-label={t('dialogs.bots.ways')}>
        <button type="button" role="radio" data-testid="bot-way-member" aria-checked={way === 'member'} onclick={() => (way = 'member')}>
          {t('dialogs.bots.wayMember')}
        </button>
        <button type="button" role="radio" data-testid="bot-way-invite" aria-checked={way === 'invite'} onclick={() => (way = 'invite')}>
          {t('dialogs.bots.wayInvite')}
        </button>
      </div>
      {#if way === 'member'}
        {#if candidates.length}
          <form class="copy-row" onsubmit={mark}>
            <select class="select grow" data-testid="bot-pick" bind:value={pick} aria-label={t('dialogs.bots.memberLabel')}>
              <option value="" disabled>{t('dialogs.bots.memberLabel')}</option>
              {#each candidates as m (m.id)}
                <option value={m.id}>{m.name}</option>
              {/each}
            </select>
            <button class="btn primary" data-testid="bot-mark" disabled={!pick}>{t('dialogs.bots.mark')}</button>
          </form>
        {:else}
          <p class="hint">{t('dialogs.bots.memberNone')}</p>
        {/if}
      {:else}
        <p class="hint">{t('dialogs.bots.inviteLead')}</p>
        <label class="field">
          <span class="label">{t('dialogs.invite.expiresLabel')}</span>
          <select class="select" data-testid="bot-invite-expires" bind:value={expires} disabled={making} onchange={() => (asked = false)}>
            <option value={3600}>{t('dialogs.invite.expiresHour')}</option>
            <option value={86400}>{t('dialogs.invite.expiresDay')}</option>
            <option value={604800}>{t('dialogs.invite.expiresWeek')}</option>
          </select>
        </label>
        <div class="copy-row">
          <input
            class="input mono"
            data-testid="bot-invite-link"
            readonly
            value={link}
            placeholder={making ? t('dialogs.invite.creating') : t('dialogs.invite.noLink')}
            aria-label={t('dialogs.bots.inviteLabel')}
            onfocus={(e) => e.currentTarget.select()}
          />
          <!-- One button, so that the focus stays where it is when the link arrives. -->
          <button
            class="btn primary"
            data-testid={invite ? 'bot-invite-copy' : 'bot-invite-make'}
            disabled={!invite && (making || !conn.connected)}
            onclick={async () => (invite ? (copied = await copyText(link)) : makeInvite())}
          >
            {invite ? (copied ? t('common.copied') : t('common.copy')) : t('dialogs.bots.inviteMake')}
          </button>
        </div>
        {#if invite}
          <p class="hint" data-testid="bot-invite-for">{t('dialogs.bots.inviteFor', { date: formatFull(invite.until) })}</p>
        {/if}
        {#if refused}
          <p class="error-text" role="alert" data-testid="bot-invite-error">{refused}</p>
        {/if}
      {/if}
    {/if}
  </div>
</Modal>

<style>
  .form {
    display: grid;
    gap: var(--s4);
  }

  .actions {
    display: flex;
    justify-content: flex-end;
  }

  .copy-row {
    display: flex;
    gap: var(--s2);
  }

  .copy-row .input {
    flex: 1;
    min-width: 0;
  }

  .rows {
    display: grid;
    gap: var(--s3);
    max-height: min(50vh, 420px);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .rows li {
    display: flex;
    align-items: center;
    gap: var(--s3);
    min-width: 0;
  }

  .what {
    flex: 1;
    min-width: 0;
    display: grid;
  }

  .empty {
    padding: var(--s3) 0;
  }

  .grow {
    flex: 1;
    min-width: 0;
  }
</style>
