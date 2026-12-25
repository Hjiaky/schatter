<script lang="ts">
  // Under a bot's message: the commands it offers. Each button says what it sends, and a press sends
  // exactly that as an ordinary message of ours, for everyone in the channel to see. Drawn only
  // where `conn.offers(m)`: the server could otherwise put words on buttons in a bot's name.
  import { t } from '../lib/i18n.svelte';
  import { commandsIn } from '../lib/commands';
  import type { ServerConn, UiMessage } from '../lib/server.svelte';

  let { conn, m, disabled, say }: { conn: ServerConn; m: UiMessage; disabled: boolean; say: (command: string) => void } = $props();

  const commands = $derived(commandsIn(m.meta));

  // A double click is one press.
  let rest = $state(false);
  let timer: ReturnType<typeof setTimeout> | undefined;
  $effect(() => () => clearTimeout(timer));

  function press(command: string) {
    if (rest) return;
    rest = true;
    timer = setTimeout(() => (rest = false), 600);
    say(command);
  }
</script>

{#if commands.length}
  <div class="commands" role="group" aria-label={t('chat.commandsOf', { name: conn.memberName(m.author) })} data-testid="commands">
    {#each commands as c (c)}
      <button class="typed" data-testid="command" {disabled} onclick={() => press(c)}><span class="mark">/</span>{c.slice(1)}</button>
    {/each}
  </div>
{/if}

<style>
  .commands {
    display: flex;
    flex-wrap: wrap;
    gap: var(--s1);
    width: fit-content;
    max-width: 100%;
    margin: var(--s1) 0;
    padding: var(--s1);
    border-radius: var(--radius);
    background: var(--fill);
  }
</style>
