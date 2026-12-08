<script lang="ts">
  // The palette: what `/` at the start of an empty composer opens (feature `commands`). The one
  // kind of floating surface there is, above the composer like the list of mentions: commands
  // grouped under their bot's square and name, filtered as one types. Keyboard first: the
  // composer keeps the focus and steers it (arrows, Enter, Escape); a pointer can choose too.
  // Every word in it is a bot's, drawn as text.
  import type { ServerConn } from '../lib/server.svelte';
  import type { Offered } from '../lib/command';
  import { t } from '../lib/i18n.svelte';
  import Avatar from './Avatar.svelte';

  let {
    conn,
    entries,
    loading,
    at,
    onchoose,
  }: {
    conn: ServerConn;
    entries: Offered[];
    /** The answer is on its way. */
    loading: boolean;
    /** Which entry the keyboard is on. */
    at: number;
    onchoose: (e: Offered) => void;
  } = $props();
</script>

<div class="float palette" role="listbox" aria-label={t('chat.command.label')} data-testid="command-palette">
  {#if entries.length === 0}
    {#if loading}
      <p class="empty"><span class="breath" aria-label={t('chat.loading')}></span></p>
    {:else}
      <p class="empty hint" data-testid="command-none">{t('chat.command.none')}</p>
    {/if}
  {/if}
  {#each entries as e, i (e.bot + ' ' + e.command.name)}
    {#if i === 0 || entries[i - 1].bot !== e.bot}
      <span class="group" role="presentation" data-testid="command-bot">
        <Avatar id={e.bot} name={conn.memberName(e.bot)} size={18} src={conn.avatarOf(e.bot)} bot />
        <span class="truncate">{conn.memberName(e.bot)}</span>
      </span>
    {/if}
    <button
      class="menu-item"
      role="option"
      aria-selected={i === at}
      data-testid="command-option"
      data-name={e.command.name}
      data-bot={e.bot}
      onpointerdown={(ev) => ev.preventDefault()}
      onclick={() => onchoose(e)}
    >
      <span class="mono name">{e.command.name}</span>
      {#if e.command.args.length}
        <span class="hint args truncate">{e.command.args.map((a) => a.name).join(' ')}</span>
      {/if}
      <span class="hint what truncate">{e.command.desc}</span>
    </button>
  {/each}
</div>

<style>
  .palette {
    position: absolute;
    left: var(--s5);
    right: var(--s5);
    bottom: 100%;
    z-index: var(--z-raised);
    display: grid;
    max-height: min(360px, 50vh);
    overflow-y: auto;
    padding: var(--s2);
  }

  .palette .menu-item[aria-selected='true'] {
    background: var(--fill-hover);
    color: var(--text);
  }

  .name {
    flex: none;
    color: var(--text);
  }

  .args {
    flex: none;
    max-width: 30%;
  }

  .what {
    margin-left: auto;
    min-width: 0;
  }

  .group {
    display: flex;
    align-items: center;
    gap: var(--s2);
    padding: var(--s2) var(--s3) var(--s1);
    font-size: var(--fs-s);
    color: var(--text-3);
  }

  .empty {
    margin: 0;
    padding: var(--s2) var(--s3);
  }
</style>
