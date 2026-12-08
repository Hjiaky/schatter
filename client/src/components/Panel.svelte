<script lang="ts">
  // What a bot shows beyond text (docs/design/bots-proposal.md, sections 4 and 12): the client
  // draws, the bot names. Fields are a well, a status one line with its state, buttons ride the
  // bottom edge of the row, a choice is a menu. Every label and value is plain text: it is
  // set as text, never parsed for marks, links or mentions, and it carries no colour or size of
  // its own. `panel` is what `readPanel` (lib/panel.ts) returned, so its limits hold here.
  //
  // Without `onpress` (a server that does not list `press`) buttons and choices are drawn and
  // cannot be pressed: they are said to be unavailable to a screen reader and left out of the tab
  // order. With it, a press is the person's own: the button pressed (or the choice) takes the
  // accent and the one waiting indicator runs on it until `pressed` is null again; meanwhile the
  // others wait (one press at a time for a panel). `said` is how the last press ended without an
  // answer, in one line that a screen reader is told.
  import { clockOf, progressAt, progressMoving, type Panel, type PanelState } from '../lib/panel';
  import { ticker, ticking } from '../lib/ticker.svelte';
  import { t } from '../lib/i18n.svelte';
  import Icon from './Icon.svelte';

  let {
    panel,
    rides = true,
    onpress,
    pressed = null,
    said = null,
  }: {
    panel: Panel;
    /** Whether the buttons ride the bottom edge of the row; false where reactions already do, and they sit in the row. */
    rides?: boolean;
    /** A button was pressed, or an option chosen: its id. */
    onpress?: (id: string) => void;
    /** The button or option waiting for its answer. */
    pressed?: string | null;
    /** How the last press ended without an answer ("No answer from Harbour."), or nothing. */
    said?: string | null;
  } = $props();

  const waiting = $derived(pressed !== null);
  /** A press of someone who may press, and is not waiting for another one. */
  const pressing = (id: string) => {
    if (onpress && !waiting) onpress(id);
  };

  // The last block of buttons rides the edge, after everything else; another one stays in the row.
  const edge = $derived(panel.blocks.reduce((at, b, i) => (b.k === 'buttons' ? i : at), -1));
  const body = $derived(panel.blocks.filter((_, i) => i !== edge));
  const edged = $derived(panel.blocks[edge]);
  const note = $derived(onpress ? undefined : t('chat.panel.notYet'));

  const stateWord = (s: PanelState) =>
    s === 'idle' ? t('chat.panel.state.idle') : s === 'busy' ? t('chat.panel.state.busy') : s === 'done' ? t('chat.panel.state.done') : t('chat.panel.state.failed');
</script>

{#snippet buttons(items: { id: string; label: string; tone?: 'danger' }[], riding: boolean)}
  <div class="presses" class:riding data-testid="panel-buttons">
    {#each items as item (item.id)}
      <button
        class="press"
        class:rides={riding}
        class:danger={item.tone === 'danger'}
        data-testid="panel-button"
        data-id={item.id}
        aria-pressed={pressed === null ? undefined : pressed === item.id}
        aria-disabled={!onpress || (waiting && pressed !== item.id) ? 'true' : undefined}
        aria-busy={pressed === item.id ? 'true' : undefined}
        tabindex={onpress ? undefined : -1}
        title={note}
        onclick={() => pressing(item.id)}
      >
        {#if pressed === item.id}<span class="breath" aria-hidden="true"></span><span class="sr">{t('chat.panel.waiting')}: </span>{/if}
        <span class="said">{item.label}</span>
      </button>
    {/each}
  </div>
{/snippet}

<div class="panel" data-testid="panel">
  <div role="status">
    {#if said}
      <p class="status" data-testid="panel-said"><Icon name="warning" size={14} /> <span>{said}</span></p>
    {/if}
  </div>
  {#each body as b, i (i)}
    {#if b.k === 'fields'}
      <dl class="well" data-testid="panel-fields">
        {#each b.rows as [label, value], r (r)}
          <div><dt class="said">{label}</dt><dd class="said">{value}</dd></div>
        {/each}
      </dl>
    {:else if b.k === 'status'}
      <p class="status" data-testid="panel-status" data-state={b.state}>
        {#if b.state === 'busy'}<span class="breath" aria-hidden="true"></span>{:else}<span class="lamp {b.state}" aria-hidden="true"></span>{/if}
        <span class="sr">{stateWord(b.state)}: </span><span class="said">{b.text}</span>
      </p>
    {:else if b.k === 'choice'}
      {@const chosen = b.options.find((o) => o.id === pressed)?.id ?? ''}
      <label class="choice" data-testid="panel-choice" data-id={b.id}>
        <span class="label said"
          >{b.label}{#if chosen}<span class="breath" aria-hidden="true"></span><span class="sr">, {t('chat.panel.waiting')}</span>{/if}</span
        >
        <!-- Nothing is chosen until it is pressed: the menu rests on an empty line and returns to it.
             Choosing presses: the option stays shown, in the accent, while it waits for its answer. -->
        <select
          class="select said"
          class:mine={!!chosen}
          disabled={!onpress}
          aria-busy={chosen ? 'true' : undefined}
          title={note}
          value={chosen}
          onchange={(e) => {
            const id = e.currentTarget.value;
            e.currentTarget.value = chosen;
            if (id && id !== chosen) pressing(id);
          }}
        >
          <option value=""></option>
          {#each b.options as o (o.id)}
            <option value={o.id}>{o.label}</option>
          {/each}
        </select>
      </label>
    {:else if b.k === 'progress'}
      <!-- How far along, counted on by this page's one clock (lib/ticker): a thin bar and the two
           times, in the tone of secondary text, never the accent, which would say "yours". -->
      {@const now = ticker.current}
      {@const at = progressAt(b, now)}
      {@const times = `${clockOf(at, b.of)} / ${clockOf(b.of, b.of)}`}
      <div
        class="progress"
        role="progressbar"
        aria-valuemin="0"
        aria-valuemax={b.of}
        aria-valuenow={at}
        aria-valuetext={times}
        data-testid="panel-progress"
        data-at={at}
        data-of={b.of}
        data-running={b.since !== undefined}
        use:ticking={progressMoving(b, now)}
      >
        <span class="track"><span class="fill" style:width="{(at / b.of) * 100}%"></span></span>
        <span class="time">{times}</span>
      </div>
    {:else if b.k === 'buttons'}
      {@render buttons(b.items, false)}
    {/if}
  {/each}
  {#if edged?.k === 'buttons'}
    {@render buttons(edged.items, rides)}
  {/if}
</div>

<style>
  /* What a bot states, one line each, in a well a tone under the page. */
  .well {
    display: grid;
    gap: var(--s1);
    width: 320px;
    max-width: 100%;
    margin: var(--s2) 0;
    padding: var(--s2) var(--s3);
    border-radius: var(--radius-s);
    background: var(--surface-rail);
    box-shadow: inset 0 0 0 1px var(--ring);
    font-size: var(--fs-s);
  }

  .well div {
    display: flex;
    justify-content: space-between;
    gap: var(--s4);
  }

  /* The label keeps its width; a long value ends in "…" inside the well. */
  .well dt {
    flex: none;
    color: var(--text-3);
  }

  .well dd {
    min-width: 0;
    color: var(--text);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  /* Text a bot wrote stays inside its own line, whatever direction it runs in. */
  .said {
    unicode-bidi: isolate;
    overflow-wrap: anywhere;
  }

  .status {
    display: flex;
    align-items: center;
    gap: var(--s2);
    min-height: var(--h-chip);
    font-size: var(--fs-s);
    color: var(--text-2);
  }

  .lamp {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--text-3);
  }

  .lamp.done {
    background: var(--accent);
  }

  .lamp.failed {
    background: var(--danger);
  }

  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }

  /* Buttons ride the bottom edge of their message, where reactions ride: the row ends at their
     middle (the message takes that room itself). A reaction is a pill; something to press is a rectangle. */
  .presses {
    position: relative;
    display: flex;
    flex-wrap: wrap;
    gap: var(--s2);
    margin: var(--s2) 0;
  }

  .presses.riding {
    margin-bottom: calc(var(--h-small) / -2);
  }

  .press {
    display: inline-flex;
    align-items: center;
    gap: var(--s2);
    height: var(--h-small);
    max-width: 100%;
    padding: 0 var(--s3);
    border-radius: var(--radius-s);
    background: var(--fill);
    font-size: var(--fs-s);
    outline: 1px solid transparent;
    outline-offset: -1px;
    transition:
      background var(--dur) var(--ease),
      outline-color var(--dur) var(--ease);
  }

  /* Pressable now, so reached by Tab: the ring every control shows, which the outline above would hide. */
  .press:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  .press .said {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .press:hover:not([aria-disabled]) {
    background: var(--fill-hover);
  }

  .press.danger {
    color: var(--danger);
  }

  /* Drawn, not yet pressable: quieter, and the pointer does not promise anything. */
  .press[aria-disabled] {
    color: var(--text-3);
    cursor: default;
  }

  /* Pressed by you, like a reaction of yours: the accent says "yours". */
  .press[aria-pressed='true'] {
    background: color-mix(in srgb, var(--accent) 16%, var(--fill));
    outline-color: var(--accent);
  }

  .press .breath {
    background: var(--accent);
  }

  /* Chosen by you and waiting: the accent says "yours", as on a pressed button. */
  .select.mine {
    outline: 1px solid var(--accent);
    outline-offset: -1px;
    background-color: color-mix(in srgb, var(--accent) 16%, var(--fill));
  }

  .choice .breath {
    display: inline-block;
    margin-inline-start: var(--s2);
    background: var(--accent);
  }

  .progress {
    display: flex;
    align-items: center;
    gap: var(--s3);
    max-width: 420px;
    margin: var(--s2) 0 var(--s1);
  }

  .track {
    flex: 1;
    height: 4px;
    overflow: hidden;
    border-radius: var(--radius-full);
    background: var(--fill-hover);
  }

  .fill {
    display: block;
    height: 100%;
    border-radius: var(--radius-full);
    background: var(--text-2);
    transition: width var(--dur) var(--ease);
  }

  /* The times still move once a second; the bar does not glide between them. */
  @media (prefers-reduced-motion: reduce) {
    .fill {
      transition: none;
    }
  }

  .time {
    flex: none;
    font-size: var(--fs-s);
    font-variant-numeric: tabular-nums;
    color: var(--text-2);
  }

  .choice {
    display: grid;
    gap: var(--s1);
    width: 240px;
    max-width: 100%;
    margin: var(--s2) 0;
  }
</style>
