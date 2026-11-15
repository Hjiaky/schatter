<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { dismissable } from '../lib/actions';
  import type { Member } from '../lib/protocol';
  import type { ServerConn } from '../lib/server.svelte';
  import { copyText, shortId } from '../lib/util';
  import Avatar from './Avatar.svelte';

  let { conn }: { conn: ServerConn } = $props();

  let openFor = $state<string | null>(null);
  let copied = $state(false);

  const rank = { owner: 0, admin: 1, member: 2 } as const;
  const sorted = $derived(
    Object.values(conn.members).sort(
      (a, b) => rank[a.role] - rank[b.role] || a.name.localeCompare(b.name) || a.id.localeCompare(b.id),
    ),
  );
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

  function setRole(m: Member, role: 'admin' | 'member') {
    conn.setRole(m.id, role);
    openFor = null;
  }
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
              <Avatar
                id={m.id}
                name={m.name}
                size={28}
                dim={!m.online}
                speaking={app.voice.conn === conn && !!app.voice.speaking[m.id]}
              />
              <span class="truncate">{m.name}</span>
              {#if m.role !== 'member'}
                <span class="role">{m.role}</span>
              {/if}
            </button>
            {#if openFor === m.id}
              <div class="popover card" role="menu" use:dismissable={() => (openFor = null)}>
                <p class="who">
                  <span class="truncate">{m.name}{m.id === conn.me?.id ? ' (you)' : ''}</span>
                  <span class="hint mono" title={m.id}>{shortId(m.id)}</span>
                </p>
                <button class="menu-item" role="menuitem" onclick={() => copyId(m.id)}>
                  {copied ? 'Copied' : 'Copy identity key'}
                </button>
                {#if isOwner && m.id !== conn.me?.id && m.role === 'member'}
                  <button class="menu-item" role="menuitem" data-testid="make-admin" onclick={() => setRole(m, 'admin')}>
                    Make admin
                  </button>
                {:else if isOwner && m.id !== conn.me?.id && m.role === 'admin'}
                  <button class="menu-item" role="menuitem" data-testid="remove-admin" onclick={() => setRole(m, 'member')}>
                    Remove admin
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
