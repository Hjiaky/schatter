<script lang="ts">
  // A chosen command, in place of the composer's line (feature `commands`): the bot's square,
  // the command's name, and each argument as a field. A member field completes like a mention,
  // a channel field likewise, a list is a menu; needed fields say so. Enter sends, Escape gives
  // the composer back as text. What the bot declared names the fields; nothing it sends later
  // opens or changes this.
  import { tick, untrack } from 'svelte';
  import type { ServerConn } from '../lib/server.svelte';
  import type { Channel } from '../lib/protocol';
  import { COMMAND_LIMITS, readableLine, validNumber, valueFits, type Command, type CommandArg, type Run } from '../lib/command';
  import { t } from '../lib/i18n.svelte';
  import Avatar from './Avatar.svelte';
  import Icon from './Icon.svelte';

  let {
    conn,
    bot,
    command,
    onsend,
    oncancel,
  }: {
    conn: ServerConn;
    bot: string;
    command: Command;
    /** The run, and the readable line to send with it. */
    onsend: (run: Run, line: string) => void;
    /** Escape: the line as text, to go back into the composer. */
    oncancel: (text: string) => void;
  } = $props();

  /** What stands in each field: typed text, or the id of what was chosen. */
  // Every field starts empty: a list that is needed starts on "Choose", never on its first option.
  const empty = (c: Command) => Object.fromEntries(c.args.map((a) => [a.name, '']));
  let values = $state<Record<string, string>>(untrack(() => empty(command)));
  /** What is typed into a member or channel field while nothing is chosen. */
  let typed = $state<Record<string, string>>({});
  let open = $state<string | null>(null);
  let openAt = $state(0);
  let fields: HTMLElement[] = $state([]);

  $effect(() => {
    void tick().then(() => fields[0]?.focus());
  });

  const names = {
    member: (id: string) => conn.members[id]?.name,
    channel: (id: string) => conn.channels.find((c) => c.id === id && c.kind !== 'dm')?.name,
  };

  /** What a member or channel field offers for what is typed in it. */
  function choices(arg: CommandArg): { id: string; label: string }[] {
    const q = (typed[arg.name] ?? '').toLowerCase().replace(/^[@#]/, '');
    if (arg.kind === 'member') {
      return Object.values(conn.members)
        .filter((m) => m.name.toLowerCase().includes(q))
        .sort((a, b) => Number(b.name.toLowerCase().startsWith(q)) - Number(a.name.toLowerCase().startsWith(q)) || a.name.localeCompare(b.name))
        .slice(0, 8)
        .map((m) => ({ id: m.id, label: m.name }));
    }
    return conn.channels
      .filter((c: Channel) => c.kind !== 'dm' && c.name.toLowerCase().includes(q))
      .slice(0, 8)
      .map((c) => ({ id: c.id, label: `#${c.name}` }));
  }

  const listed = $derived(open ? choices(command.args.find((a) => a.name === open)!) : []);

  function pick(arg: CommandArg, choice: { id: string; label: string }) {
    values[arg.name] = choice.id;
    typed[arg.name] = choice.label;
    open = null;
  }

  /** The run as filled in, or why not. */
  function build(): Run | string {
    const args: Run['args'] = [];
    for (const arg of command.args) {
      const raw = (arg.kind === 'member' || arg.kind === 'channel' ? values[arg.name] : values[arg.name]?.trim()) ?? '';
      if (!raw) {
        if (arg.need) return t('chat.command.missing', { name: arg.name });
        continue;
      }
      let value: string | number = raw;
      if (arg.kind === 'number') {
        value = Number(raw.replace(',', '.'));
        if (!validNumber(value)) return t('chat.command.notNumber', { name: arg.name });
      }
      if (!valueFits(arg, value)) return t('chat.command.invalid', { name: arg.name, max: COMMAND_LIMITS.text });
      args.push([arg.name, value]);
    }
    return { bot, name: command.name, args };
  }

  function send() {
    const run = build();
    if (typeof run === 'string') {
      // Said where the composer says what went wrong.
      conn.notice = run;
      return;
    }
    if (conn.notice) conn.notice = null;
    onsend(run, readableLine(run, { ...names, list: [command] }));
  }

  /** The line as it stands, as text: what Escape gives back to the composer. */
  function asText(): string {
    const words = [`/${command.name}`];
    for (const arg of command.args) {
      const v = arg.kind === 'member' || arg.kind === 'channel' ? typed[arg.name] : values[arg.name];
      if (v?.trim()) words.push(v.trim());
    }
    return words.join(' ');
  }

  function onKey(e: KeyboardEvent, arg: CommandArg) {
    if (e.isComposing) return;
    if (open === arg.name && listed.length > 0) {
      if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
        e.preventDefault();
        openAt = (openAt + (e.key === 'ArrowDown' ? 1 : -1) + listed.length) % listed.length;
        return;
      }
      if (e.key === 'Enter' || e.key === 'Tab') {
        e.preventDefault();
        pick(arg, listed[openAt]);
        return;
      }
    }
    if (e.key === 'Escape') {
      e.preventDefault();
      if (open) open = null;
      else oncancel(asText());
    } else if (e.key === 'Enter' && !e.shiftKey) {
      e.preventDefault();
      send();
    }
  }

  function onType(arg: CommandArg, text: string) {
    typed[arg.name] = text;
    // What is typed is not yet a choice.
    values[arg.name] = '';
    open = arg.name;
    openAt = 0;
  }
</script>

{#if open && listed.length > 0}
  {@const arg = command.args.find((a) => a.name === open)!}
  <ul class="suggest float" role="listbox" aria-label={arg.name} data-testid="command-choices">
    {#each listed as c, i (c.id)}
      <li>
        <button role="option" aria-selected={i === openAt} class="menu-item" onpointerdown={(e) => e.preventDefault()} onclick={() => pick(arg, c)}>
          <span class="truncate">{c.label}</span>
          {#if arg.kind === 'member'}<span class="hint mono">{c.id.slice(0, 6)}</span>{/if}
        </button>
      </li>
    {/each}
  </ul>
{/if}
<div class="command" data-testid="command-form" data-name={command.name} data-bot={bot}>
  <span class="who" title={conn.memberName(bot)}>
    <Avatar id={bot} name={conn.memberName(bot)} size={18} src={conn.avatarOf(bot)} bot />
  </span>
  <span class="mono name">{command.name}</span>
  {#each command.args as arg, i (arg.name)}
    <label class="arg" data-testid="command-field" data-name={arg.name} data-need={arg.need}>
      <span class="hint">{arg.need ? t('chat.command.needed', { name: arg.name }) : arg.name}</span>
      {#if arg.kind === 'choice'}
        <select
          class="select"
          bind:this={fields[i]}
          bind:value={values[arg.name]}
          aria-required={arg.need}
          onkeydown={(e) => onKey(e, arg)}
        >
          {#if !arg.need}<option value="">{t('chat.command.none.option')}</option>{/if}
          {#if arg.need}<option value="" disabled>{t('chat.command.choose')}</option>{/if}
          {#each arg.options ?? [] as o (o.id)}
            <option value={o.id}>{o.label}</option>
          {/each}
        </select>
      {:else if arg.kind === 'member' || arg.kind === 'channel'}
        <input
          class="input"
          bind:this={fields[i]}
          value={typed[arg.name] ?? ''}
          aria-required={arg.need}
          autocomplete="off"
          placeholder={arg.kind === 'member' ? '@' : '#'}
          oninput={(e) => onType(arg, e.currentTarget.value)}
          onfocus={() => {
            if (!values[arg.name]) {
              open = arg.name;
              openAt = 0;
            }
          }}
          onblur={() => {
            if (open === arg.name) open = null;
          }}
          onkeydown={(e) => onKey(e, arg)}
        />
      {:else}
        <input
          class="input"
          class:mono={arg.kind === 'number'}
          bind:this={fields[i]}
          bind:value={values[arg.name]}
          aria-required={arg.need}
          inputmode={arg.kind === 'number' ? 'decimal' : 'text'}
          maxlength={arg.kind === 'text' ? COMMAND_LIMITS.text : 24}
          autocomplete="off"
          onkeydown={(e) => onKey(e, arg)}
        />
      {/if}
    </label>
  {/each}
  {#if command.args.length === 0}
    <!-- Something has to hold the keyboard for Enter and Escape. -->
    <button class="link" bind:this={fields[0]} onkeydown={(e) => onKey(e, { name: '', kind: 'text', need: false })} onclick={send}>
      {command.desc}
    </button>
  {/if}
  <button class="icon-btn send" aria-label={t('chat.command.run', { name: command.name })} data-testid="command-send" onclick={send}>
    <Icon name="send" />
  </button>
</div>

<style>
  .command {
    display: flex;
    flex: 1;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s2);
    min-width: 0;
    padding: var(--s1) 0 var(--s1) var(--s2);
  }

  .who {
    display: grid;
    flex: none;
  }

  .name {
    color: var(--text);
  }

  .arg {
    display: flex;
    align-items: center;
    gap: var(--s2);
    padding-left: var(--s2);
    border-radius: var(--radius-s);
    background: var(--surface);
  }

  .arg :is(.input, .select) {
    width: 128px;
    min-height: var(--h-small);
    padding: 0 var(--s2);
    background: transparent;
  }

  .send {
    margin-left: auto;
  }

  .suggest {
    position: absolute;
    left: var(--s5);
    right: var(--s5);
    bottom: 100%;
    z-index: var(--z-raised);
    margin: 0;
    padding: var(--s1);
    list-style: none;
  }

  .suggest button {
    display: flex;
    gap: var(--s2);
    width: 100%;
  }

  .suggest button[aria-selected='true'] {
    background: var(--fill-hover);
  }

  .suggest .hint {
    margin-left: auto;
    flex: none;
  }
</style>
