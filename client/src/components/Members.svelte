<script lang="ts">
  import { dismissable } from '../lib/actions';
  import { app } from '../lib/app.svelte';
  import { rankOf, type Member, type Role } from '../lib/protocol';
  import type { ServerConn } from '../lib/server.svelte';
  import { copyText, shortId } from '../lib/util';
  import Avatar from './Avatar.svelte';

  let { conn }: { conn: ServerConn } = $props();

  let openFor = $state<string | null>(null);
  let copied = $state(false);

  const sorted = $derived(
    Object.values(conn.members).sort(
      (a, b) => rankOf(b.role) - rankOf(a.role) || a.name.localeCompare(b.name) || a.id.localeCompare(b.id),
    ),
  );
  const myRank = $derived(conn.me ? rankOf(conn.me.role) : 0);
  const online = $derived(sorted.filter((m) => m.online));
  const offline = $derived(sorted.filter((m) => !m.online));
  const isOwner = $derived(conn.me?.role === 'owner');

  function toggle(id: string) {
    copied = false;
    openFor = openFor === id ? null : id;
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
              onclick={() => toggle(m.id)}
            >
              <Avatar id={m.id} name={m.name} size={28} dim={!m.online} />
              <span class="truncate">{m.name}</span>
              {#each conn.groups.filter((g) => m.groups?.includes(g.id)) as g (g.id)}
                <span class="tag" title={g.name} style:background={g.color ?? 'var(--text-3)'}></span>
              {/each}
              {#if timedOut(m)}
                <span class="role">timed out</span>
              {:else if m.role !== 'member'}
                <span class="role">{m.role}</span>
              {/if}
            </button>
            {#if openFor === m.id}
              <div class="popover card" role="menu" use:dismissable={() => (openFor = null)}>
                <p class="who">
                  <span class="truncate">{m.name}{m.id === conn.me?.id ? ' (you)' : ''}</span>
                  <span class="hint mono" title={m.id}>{shortId(m.id)}</span>
                </p>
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
                    Message
                  </button>
                {/if}
                <button class="menu-item" role="menuitem" onclick={() => copyId(m.id)}>
                  {copied ? 'Copied' : 'Copy identity key'}
                </button>
                {#if conn.has('dm') && m.id !== conn.me?.id}
                  {@const blocked = conn.blocked.includes(m.id)}
                  <button
                    class="menu-item"
                    role="menuitem"
                    data-testid="member-block"
                    onclick={() => act(() => conn.block(m.id, !blocked))}
                  >
                    {blocked ? 'Unblock' : 'Block'}
                  </button>
                {/if}
                {#if isOwner && m.id !== conn.me?.id && m.role !== 'admin'}
                  <button class="menu-item" role="menuitem" data-testid="make-admin" onclick={() => setRole(m, 'admin')}>
                    Make admin
                  </button>
                {:else if isOwner && m.id !== conn.me?.id && m.role === 'admin'}
                  <button class="menu-item" role="menuitem" data-testid="remove-admin" onclick={() => setRole(m, 'member')}>
                    Remove admin
                  </button>
                {/if}
                {#if conn.has('mod') && myRank >= 2 && m.id !== conn.me?.id && rankOf(m.role) < myRank}
                  {#if m.role === 'member'}
                    <button class="menu-item" role="menuitem" data-testid="make-mod" onclick={() => setRole(m, 'mod')}>
                      Make moderator
                    </button>
                  {:else if m.role === 'mod'}
                    <button class="menu-item" role="menuitem" onclick={() => setRole(m, 'member')}>
                      Remove moderator
                    </button>
                  {/if}
                {/if}
                {#if conn.canManage && conn.groups.length > 0}
                  <p class="label groups-head">Groups</p>
                  {#each conn.groups as g (g.id)}
                    <label class="menu-item check">
                      <input
                        type="checkbox"
                        data-testid="member-group-{g.name}"
                        checked={m.groups?.includes(g.id)}
                        onchange={(e) => conn.setGroupMember(g.id, m.id, e.currentTarget.checked)}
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
                      onclick={() => act(() => conn.voiceMute(m.id, !inVoice.gagged))}
                    >
                      {inVoice.gagged ? 'Allow to speak again' : 'Mute in voice'}
                    </button>
                    <button
                      class="menu-item"
                      role="menuitem"
                      data-testid="mod-voice-kick"
                      onclick={() => act(() => conn.voiceKick(m.id))}
                    >
                      Disconnect from voice
                    </button>
                  {/if}
                  {#if timedOut(m)}
                    <button class="menu-item" role="menuitem" onclick={() => act(() => conn.timeout(m.id, null))}>
                      End timeout
                    </button>
                  {:else}
                    <button
                      class="menu-item"
                      role="menuitem"
                      data-testid="mod-timeout"
                      onclick={() => moderate(m, 'timeout')}
                    >
                      Time out…
                    </button>
                  {/if}
                  <button class="menu-item danger" role="menuitem" data-testid="mod-kick" onclick={() => moderate(m, 'kick')}>
                    Kick…
                  </button>
                  <button class="menu-item danger" role="menuitem" data-testid="mod-ban" onclick={() => moderate(m, 'ban')}>
                    Ban…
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
  {@render group('Online', online)}
  {@render group('Offline', offline)}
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
    height: 32px;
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
    height: 40px;
    padding: 0 var(--s2);
    border-radius: var(--radius-s);
    color: var(--text-2);
    transition: background 0.14s var(--ease);
  }

  .member:hover,
  .member[aria-expanded='true'] {
    background: var(--bg-3);
    color: var(--text);
  }

  .member.away {
    color: var(--text-3);
  }

  .tag {
    width: 8px;
    height: 8px;
    flex: none;
    border-radius: 50%;
  }

  .groups-head {
    padding: var(--s2) var(--s3) 0;
  }

  .check {
    display: flex;
    align-items: center;
    gap: var(--s2);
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
</style>
