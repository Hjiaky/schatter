<script lang="ts" module>
  import { t, tn } from '../lib/i18n.svelte';
  import { formatFull } from '../lib/util';
  import type { ServerConn } from '../lib/server.svelte';

  export type Invite = ServerConn['invites'][number];

  /** How often an invite was used, of how many times it may be. */
  export const inviteUses = (i: Invite): string =>
    i.max_uses ? tn('dialogs.modInvites.usedOf', i.uses, { max: i.max_uses }) : tn('dialogs.modInvites.used', i.uses);

  /** When an invite ends, or that it did. */
  export const inviteEnd = (i: Invite): string => {
    if (!i.expires_at) return t('dialogs.modInvites.never');
    return i.expires_at < Date.now() ? t('dialogs.modInvites.expired') : t('dialogs.modInvites.expires', { date: formatFull(i.expires_at) });
  };
</script>

<script lang="ts">
  // The links we made ourselves that still let someone in, under the dialog that makes them:
  // whoever may make one can end it again, without a moderator (whose dialog lists everyone's).
  let { conn, onrevoke }: { conn: ServerConn; onrevoke: (code: string) => void } = $props();

  // Asked for when the dialog opens, and again once a link was made or the connection is back.
  $effect(() => {
    void conn.lastInvite;
    if (conn.status === 'ready') conn.loadInvites();
  });

  const open = $derived(
    conn.invites.filter(
      (i) => i.created_by === conn.me?.id && (!i.max_uses || i.uses < i.max_uses) && (!i.expires_at || i.expires_at > Date.now()),
    ),
  );
</script>

{#if open.length > 0}
  <section aria-labelledby="my-invites">
    <h3 class="label" id="my-invites">{t('dialogs.invite.yours')}</h3>
    <div class="list scroll">
      {#each open as i (i.code)}
        <div class="item" data-testid="my-invite">
          <div class="what">
            <span class="mono truncate">{i.code}</span>
            <span class="hint">{inviteUses(i)} · {inviteEnd(i)}</span>
          </div>
          <button
            class="btn danger"
            data-testid="my-invite-revoke"
            aria-label={t('dialogs.invite.revokeOne', { code: i.code })}
            disabled={!conn.connected}
            onclick={() => {
              conn.revokeInvite(i.code);
              onrevoke(i.code);
            }}
          >
            {t('dialogs.modInvites.revoke')}
          </button>
        </div>
      {/each}
    </div>
  </section>
{/if}

<style>
  section {
    display: grid;
    gap: var(--s2);
  }

  .list {
    display: grid;
    gap: var(--s2);
    max-height: min(32vh, 240px);
    align-content: start;
  }

  .item {
    display: flex;
    align-items: center;
    gap: var(--s3);
    padding: var(--s1) 0;
  }

  .what {
    flex: 1;
    min-width: 0;
    display: grid;
  }
</style>
