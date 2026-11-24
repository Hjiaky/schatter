<script lang="ts">
  import { dismissable } from '../lib/actions';
  import { app } from '../lib/app.svelte';
  import { formatNumber, t, type Key } from '../lib/i18n.svelte';
  import { MAX_POKE_LEN, rankOf, type Member, type Role } from '../lib/protocol';
  import type { ServerConn } from '../lib/server.svelte';
  import { ONE_DECIMAL, copyText, formatBytes, formatDay, formatSpan, settle, shortId } from '../lib/util';
  import Avatar from './Avatar.svelte';

  let { conn }: { conn: ServerConn } = $props();

  const ROLE_LABEL: Record<Role, Key> = {
    owner: 'people.role.owner',
    admin: 'people.role.admin',
    mod: 'people.role.mod',
    member: 'people.role.member',
  };

  let openFor = $state<string | null>(null);
  /** The members' rows by id: each is the opener of its card. */
  let rows = $state<Record<string, HTMLButtonElement | null>>({});
  let copied = $state(false);
  /** The line of the poke being written, while its field is open. */
  let pokeText = $state<string | null>(null);

  const sorted = $derived(
    Object.values(conn.members).sort(
      (a, b) => rankOf(b.role) - rankOf(a.role) || a.name.localeCompare(b.name) || a.id.localeCompare(b.id),
    ),
  );
  const myRank = $derived(conn.me ? rankOf(conn.me.role) : 0);
  const online = $derived(sorted.filter((m) => m.online));
  const offline = $derived(sorted.filter((m) => !m.online));
  const isOwner = $derived(conn.me?.role === 'owner');

  // While someone's card is open, how they are connected is asked for anew
  // every few seconds, and the clock the durations are counted from ticks.
  // ponytail: asked, not told. A request every four seconds for as long as the card stays
  // open, whether or not anything changed; one card is open at a time, so that is what one
  // window costs the server. The way up is for the server to send `presence` again to
  // whoever asked, when it changes, and for this to ask once.
  let now = $state(Date.now());
  $effect(() => {
    const user = openFor;
    if (!user || !conn.has('presence')) return;
    const ask = () => {
      now = Date.now();
      conn.loadPresence(user);
    };
    ask();
    const timer = setInterval(ask, 4000);
    return () => clearInterval(timer);
  });
  const percent = (share: number | undefined) => (share === undefined ? '–' : `${formatNumber(share * 100, ONE_DECIMAL)} %`);

  function toggle(id: string) {
    copied = false;
    pokeText = null;
    openFor = openFor === id ? null : id;
  }

  function poke(m: Member) {
    conn.poke(m.id, pokeText ?? '');
    pokeText = null;
    openFor = null;
  }

  async function copyId(id: string) {
    copied = await copyText(id);
  }

  function setRole(m: Member, role: Role) {
    conn.setRole(m.id, role);
    openFor = null;
  }

  function moderate(m: Member, action: 'timeout' | 'kick' | 'ban') {
    openFor = null;
    app.dialog = { kind: 'moderate', conn, user: m.id, action };
  }

  function act(run: () => void) {
    openFor = null;
    run();
  }

  const timedOut = (m: Member) => (m.muted_until ?? 0) > Date.now();
</script>

{#snippet group(title: string, list: Member[])}
  {#if list.length > 0}
    <section aria-label={title}>
      <p class="label head">{title}</p>
      <ul>
        {#each list as m (m.id)}
          <li>
            <button
              class="member"
              class:away={!m.online}
              data-testid="member-{m.id}"
              aria-haspopup="menu"
              aria-expanded={openFor === m.id}
              bind:this={rows[m.id]}
              onclick={() => toggle(m.id)}
            >
              <Avatar id={m.id} name={m.name} size={28} dim={!m.online} src={conn.pictureUrl(m.avatar)} />
              <span class="truncate">{m.name}</span>
              {#each conn.groups.filter((g) => m.groups?.includes(g.id)) as g (g.id)}
                <span class="swatch small" title={g.name} style:background={g.color}></span>
              {/each}
              {#if timedOut(m)}
                <span class="role">{t('people.timedOut')}</span>
              {:else if m.role !== 'member'}
                <span class="role">{t(ROLE_LABEL[m.role])}</span>
              {/if}
            </button>
            {#if openFor === m.id}
              <div class="popover card" role="menu" use:dismissable={{ close: () => (openFor = null), opener: rows[m.id] }}>
                <p class="who">
                  <span class="truncate">{m.id === conn.me?.id ? t('people.nameYou', { name: m.name }) : m.name}</span>
                  <span class="hint mono" title={m.id}>{shortId(m.id)}</span>
                </p>
                {#if conn.presence[m.id]}
                  {@const p = conn.presence[m.id]}
                  {@const idle = now - (p.active_at ?? now)}
                  <dl class="facts" data-testid="presence">
                    {#if p.online_since}
                      <dt>{t('people.connectedFor')}</dt>
                      <dd data-testid="presence-online">{formatSpan(now - p.online_since)}</dd>
                      <dt>{t('people.idleFor')}</dt>
                      <dd>{idle < 60_000 ? t('people.activeNow') : formatSpan(idle)}</dd>
                    {:else}
                      <dt>{t('people.connected')}</dt>
                      <dd>{t('people.notConnected')}</dd>
                    {/if}
                  </dl>
                  <details class="more">
                    <summary data-testid="presence-details">{t('people.details')}</summary>
                    <dl class="facts">
                      <dt>{t('people.memberSince')}</dt>
                      <dd>{formatDay(p.joined_at)}</dd>
                      {#if p.online_since}
                        <dt>{t('people.devices')}</dt>
                        <dd>{p.devices}</dd>
                      {/if}
                      {#if p.voice}
                        <dt>{t('people.inVoiceFor')}</dt>
                        <dd>{formatSpan(now - p.voice.since)}</dd>
                        <dt>{t('people.ping')}</dt>
                        <dd>{p.voice.rtt === undefined ? '–' : `${Math.round(p.voice.rtt)} ms`}</dd>
                        <dt>{t('people.lossUp')}</dt>
                        <dd>{percent(p.voice.loss_up)}</dd>
                        <dt>{t('people.lossDown')}</dt>
                        <dd>{percent(p.voice.loss_down)}</dd>
                        <dt>{t('people.sending')}</dt>
                        <dd>{formatBytes(p.voice.rate_up)}/s</dd>
                        <dt>{t('people.receiving')}</dt>
                        <dd>{formatBytes(p.voice.rate_down)}/s</dd>
                        <dt>{t('people.sentInAll')}</dt>
                        <dd>{formatBytes(p.voice.bytes_up)}</dd>
                        <dt>{t('people.receivedInAll')}</dt>
                        <dd>{formatBytes(p.voice.bytes_down)}</dd>
                      {/if}
                    </dl>
                  </details>
                {/if}
                {#if conn.has('dm') && m.id !== conn.me?.id}
                  <button
                    class="menu-item"
                    role="menuitem"
                    data-testid="member-message"
                    onclick={() =>
                      act(() => {
                        conn.openDm(m.id);
                        app.drawer = 'none';
                      })}
                  >
                    {t('people.message')}
                  </button>
                {/if}
                {#if conn.has('poke') && m.online && m.id !== conn.me?.id}
                  {#if pokeText === null}
                    <button class="menu-item" role="menuitem" data-testid="member-poke" onclick={() => (pokeText = '')}>
                      {t('people.poke')}
                    </button>
                  {:else}
                    <form
                      class="poke"
                      onsubmit={(e) => {
                        e.preventDefault();
                        poke(m);
                      }}
                    >
                      <!-- svelte-ignore a11y_autofocus -->
                      <input
                        class="input"
                        data-testid="poke-text"
                        maxlength={MAX_POKE_LEN}
                        placeholder={t('people.poke.placeholder')}
                        aria-label={t('people.poke.placeholder')}
                        autofocus
                        bind:value={pokeText}
                      />
                      <button class="btn primary" data-testid="poke-send">{t('people.poke.send')}</button>
                    </form>
                  {/if}
                {/if}
                <button class="menu-item" role="menuitem" data-testid="member-copy-id" onclick={() => copyId(m.id)}>
                  {copied ? t('common.copied') : t('people.copyIdentity')}
                </button>
                {#if conn.has('dm') && m.id !== conn.me?.id}
                  {@const blocked = conn.blocked.includes(m.id)}
                  <button
                    class="menu-item"
                    role="menuitem"
                    data-testid="member-block"
                    onclick={() => act(() => conn.block(m.id, !blocked))}
                  >
                    {blocked ? t('people.unblock') : t('people.block')}
                  </button>
                {/if}
                {#if isOwner && m.id !== conn.me?.id && m.role !== 'admin'}
                  <button class="menu-item" role="menuitem" data-testid="make-admin" onclick={() => setRole(m, 'admin')}>
                    {t('people.makeAdmin')}
                  </button>
                {:else if isOwner && m.id !== conn.me?.id && m.role === 'admin'}
                  <button class="menu-item" role="menuitem" data-testid="remove-admin" onclick={() => setRole(m, 'member')}>
                    {t('people.removeAdmin')}
                  </button>
                {/if}
                {#if conn.has('mod') && conn.canManage && m.id !== conn.me?.id && rankOf(m.role) < myRank}
                  {#if m.role === 'member'}
                    <button class="menu-item" role="menuitem" data-testid="make-mod" onclick={() => setRole(m, 'mod')}>
                      {t('people.makeMod')}
                    </button>
                  {:else if m.role === 'mod'}
                    <button class="menu-item" role="menuitem" data-testid="remove-mod" onclick={() => setRole(m, 'member')}>
                      {t('people.removeMod')}
                    </button>
                  {/if}
                {/if}
                {#if conn.canManage && conn.groups.length > 0}
                  <p class="label groups-head">{t('people.groups')}</p>
                  {#each conn.groups as g (g.id)}
                    <label class="menu-item check">
                      <input
                        type="checkbox"
                        data-testid="member-group-{g.name}"
                        checked={m.groups?.includes(g.id)}
                        onchange={(e) => {
                          conn.setGroupMember(g.id, m.id, e.currentTarget.checked);
                          settle(e.currentTarget, () => conn.members[m.id]?.groups?.includes(g.id) ?? false);
                        }}
                      />
                      <span class="truncate">{g.name}</span>
                    </label>
                  {/each}
                {/if}
                {#if conn.outranks(m.id)}
                  {@const inVoice = conn.voice[m.id]}
                  {#if inVoice}
                    <button
                      class="menu-item"
                      role="menuitem"
                      data-testid="mod-voice-mute"
                      onclick={() => act(() => conn.voiceMute(m.id, !inVoice.gagged))}
                    >
                      {inVoice.gagged ? t('people.voiceUnmute') : t('people.voiceMute')}
                    </button>
                    <button
                      class="menu-item"
                      role="menuitem"
                      data-testid="mod-voice-kick"
                      onclick={() => act(() => conn.voiceKick(m.id))}
                    >
                      {t('people.voiceKick')}
                    </button>
                  {/if}
                  {#if timedOut(m)}
                    <button class="menu-item" role="menuitem" data-testid="mod-end-timeout" onclick={() => act(() => conn.timeout(m.id, null))}>
                      {t('people.endTimeout')}
                    </button>
                  {:else}
                    <button
                      class="menu-item"
                      role="menuitem"
                      data-testid="mod-timeout"
                      onclick={() => moderate(m, 'timeout')}
                    >
                      {t('people.timeOut')}
                    </button>
                  {/if}
                  <button class="menu-item danger" role="menuitem" data-testid="mod-kick" onclick={() => moderate(m, 'kick')}>
                    {t('people.kick')}
                  </button>
                  <button class="menu-item danger" role="menuitem" data-testid="mod-ban" onclick={() => moderate(m, 'ban')}>
                    {t('people.ban')}
                  </button>
                {/if}
              </div>
            {/if}
          </li>
        {/each}
      </ul>
    </section>
  {/if}
{/snippet}

<div class="members scroll">
  {@render group(t('people.group.online'), online)}
  {@render group(t('people.group.offline'), offline)}
</div>

<style>
  .members {
    height: 100%;
    padding: var(--s3) var(--s2) var(--s4);
    display: flex;
    flex-direction: column;
    gap: var(--s4);
  }

  .head {
    height: var(--h-icon);
    display: flex;
    align-items: center;
    padding-left: var(--s2);
  }

  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }

  li {
    position: relative;
  }

  .member {
    display: flex;
    align-items: center;
    gap: var(--s3);
    width: 100%;
    height: var(--h-control);
    padding: 0 var(--s2);
    border-radius: var(--radius-s);
    color: var(--text-2);
    transition: background var(--dur) var(--ease);
  }

  .member:hover,
  .member[aria-expanded='true'] {
    background: var(--fill);
    color: var(--text);
  }

  .member.away {
    color: var(--text-3);
  }

  .poke {
    display: flex;
    gap: var(--s2);
    padding: var(--s1) var(--s2);
  }

  .groups-head {
    padding: var(--s2) var(--s3) 0;
  }

  .role {
    margin-left: auto;
    font-size: var(--fs-s);
    color: var(--text-3);
  }

  .card {
    top: 42px;
    left: 0;
    right: 0;
  }

  .who {
    display: grid;
    padding: var(--s1) var(--s3) var(--s2);
  }

  .facts {
    display: grid;
    grid-template-columns: 1fr auto;
    gap: 2px var(--s3);
    margin: 0;
    padding: 0 var(--s3) var(--s2);
    font-size: var(--fs-s);
    color: var(--text-2);
  }

  .facts dd {
    margin: 0;
    text-align: right;
    color: var(--text);
    font-variant-numeric: tabular-nums;
  }

  .more summary {
    padding: 0 var(--s3) var(--s2);
    font-size: var(--fs-s);
    color: var(--text-2);
    cursor: pointer;
  }
</style>
