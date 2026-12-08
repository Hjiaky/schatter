<script lang="ts">
  // A command someone ran in a channel, drawn as one quiet line: "Mia ran deploy Staging", so that
  // nothing a bot does in a shared room was caused out of sight (feature `commands`). Made from
  // the signed `cmd`, never from the text beside it; every word is drawn as text, never markup.
  import { untrack } from 'svelte';
  import type { ServerConn, UiMessage } from '../lib/server.svelte';
  import { runWords, type Run } from '../lib/command';
  import { t } from '../lib/i18n.svelte';
  import { formatFull, formatTime } from '../lib/util';
  import { person } from '../lib/people.svelte';
  import Avatar from './Avatar.svelte';
  import Icon from './Icon.svelte';
  import T from './T.svelte';

  let { conn, m, run, ondelete }: { conn: ServerConn; m: UiMessage; run: Run; ondelete: (m: UiMessage) => void } = $props();

  // Labels and names come from the bot's list: asked for once where none is known for this place.
  $effect(() => {
    if (conn.commands?.channel !== m.channel) untrack(() => conn.askCommands(m.channel));
  });

  const words = $derived(
    runWords(run, {
      member: (id) => conn.members[id]?.name,
      channel: (id) => conn.channels.find((c) => c.id === id && c.kind !== 'dm')?.name,
      list: conn.commands?.channel === m.channel ? conn.commands.bots?.find((b) => b.bot === run.bot)?.commands : undefined,
    }),
  );
</script>

<article class="msg ran" data-testid="command-line" data-id={m.id} data-author={m.author} data-bot={run.bot}>
  <div class="gutter">
    <span class="face" use:person={{ conn, id: m.author, hover: false, quiet: true }}>
      <Avatar id={m.author} name={conn.memberName(m.author)} size={18} src={conn.avatarOf(m.author)} bot={conn.isBot(m.author)} />
    </span>
  </div>
  <p class="body" title={t('chat.command.for', { bot: conn.memberName(run.bot) })}>
    <T k="chat.command.ran" params={{ name: conn.memberName(m.author), command: words[0], args: words.slice(1).join(' ') }}>
      {#snippet who(w: string)}<span class="who" use:person={{ conn, id: m.author, hover: false }}>{w}</span>{/snippet}
      {#snippet cmd(w: string)}<span class="mono">{w}</span>{/snippet}
    </T>
    <time datetime={new Date(m.at).toISOString()} title={formatFull(m.at)}>{formatTime(m.at)}</time>
  </p>
  {#if conn.canDelete(m)}
    <div class="tools toolbar rides">
      <button class="icon-btn" aria-label={t('chat.deleteMessage')} data-testid="message-delete" onclick={() => ondelete(m)}>
        <Icon name="trash" size={16} />
      </button>
    </div>
  {/if}
</article>

<style>
  .ran {
    position: relative;
    display: flex;
    align-items: center;
    column-gap: var(--s4);
    margin-top: var(--s3);
    padding: 0 var(--s5);
    font-size: var(--fs-s);
    color: var(--text-3);
  }

  .gutter {
    display: flex;
    justify-content: flex-end;
    width: 36px;
    flex: none;
  }

  .face {
    display: grid;
  }

  .body {
    margin: 0;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .who {
    color: var(--text-2);
    cursor: pointer;
  }

  .mono {
    color: var(--text-2);
  }

  time {
    margin-left: var(--s2);
  }

  .tools {
    position: absolute;
    right: var(--s5);
    top: 50%;
    translate: 0 -50%;
    opacity: 0;
  }

  .ran:hover .tools,
  .ran:focus-within .tools {
    opacity: 1;
  }
</style>
