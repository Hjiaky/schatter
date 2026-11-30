<script lang="ts">
  // PROTOTYPE. The people in a voice channel, on the page of what is written there: they sit
  // around a fire drawn in letters, as their faces are. The fire burns while somebody speaks
  // and glows while nobody does. When somebody shares a screen, they sit in front of that.
  // The controls of a call stay where they are, under the channel list; from here one can
  // join, and start watching.
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n.svelte';
  import type { Channel } from '../lib/protocol';
  import type { ServerConn } from '../lib/server.svelte';
  import Avatar from './Avatar.svelte';
  import Icon from './Icon.svelte';

  let { conn, channel }: { conn: ServerConn; channel: Channel } = $props();

  const voice = app.voice;
  const QUIET = { channel: 'sidebar.occupant.listenOnly', moderator: 'sidebar.occupant.mutedByModerator' } as const;

  const LOGS = ' ==###== ';
  const EMBERS = ['         ', '         ', '         ', '   .,.   ', LOGS].join('\n');
  const FLAMES = [
    ['    )    ', '   ( )   ', '  ) ( (  ', ' ( \\|/ ) ', LOGS],
    ['   (     ', '   ) )   ', '  ( ) )  ', ' ) \\|/ ( ', LOGS],
    ['     )   ', '  ( (    ', ' ( ) ( ) ', '  )\\|/(  ', LOGS],
  ].map((f) => f.join('\n'));
  const SCREEN = ['.---------.', '|         |', '|    >    |', '|         |', "'---------'", '    _|_    '].join('\n');

  const here = $derived(voice.isIn(conn, channel.id) && voice.status !== 'failed');
  const occupants = $derived(conn.occupants(channel.id));
  const sharer = $derived(occupants.find((o) => o.screen));
  const anySpeaking = $derived(here && occupants.some((o) => voice.speaking[o.user]));

  // The fire follows that somebody speaks, as a face's mouth does. Where less motion is asked
  // for it stands still, burning or glowing.
  let frame = $state(0);
  $effect(() => {
    if (!anySpeaking || sharer) return;
    if (window.matchMedia?.('(prefers-reduced-motion: reduce)').matches) return;
    const timer = setInterval(() => (frame = (frame + 1) % FLAMES.length), 180);
    return () => clearInterval(timer);
  });

  // Seats: columns of three on either side of the middle, the nearest first. How many columns
  // there are follows from the room; who finds no seat is counted in the last one.
  let width = $state(0);
  const size = $derived(width < 420 ? { first: 66, step: 58, disc: 32, dy: 60 } : { first: 100, step: 80, disc: 40, dy: 70 });
  const rings = $derived(Math.max(1, Math.floor((width / 2 - size.first - size.step / 2) / size.step) + 1));
  const seats = $derived(rings * 6);
  const seated = $derived(occupants.length > seats ? occupants.slice(0, seats - 1) : occupants);
  const more = $derived(occupants.length - seated.length);
  const ROW = [0, -1, 1];
  const place = (i: number) => {
    const side = i % 2 ? 1 : -1;
    const slot = Math.floor(i / 2);
    const row = ROW[slot % 3];
    // The outer two of a column lean in a little: an arc, not a queue.
    const x = size.first + Math.floor(slot / 3) * size.step - (row ? 10 : 0);
    return { left: width / 2 + side * x, top: size.dy + row * size.dy };
  };
  const height = $derived(2 * size.dy + size.disc + 24);
  const middle = $derived(size.dy + size.disc / 2);

  // A watched screen needs the room, and the channel list still says who is there.
  const watching = $derived(here && Object.keys(voice.watching).length > 0);
</script>

{#if !watching}
  <section class="stage" data-testid="voice-stage" aria-label={t('voice.people.label', { name: channel.name })}>
    <div class="room" bind:clientWidth={width} style:height="{height}px">
      <pre class="art" class:lit={anySpeaking && !sharer} style:top="{middle}px" aria-hidden="true">{sharer
          ? SCREEN
          : anySpeaking
            ? FLAMES[frame]
            : EMBERS}</pre>
      {#if width}
        <ul>
          {#each seated as o, i (o.user)}
            {@const at = place(i)}
            {@const quiet = conn.silenced(o)}
            {@const speaking = here && !!voice.speaking[o.user]}
            <li
              class:speaking
              data-testid="stage-user-{o.user}"
              data-speaking={speaking ? 'true' : 'false'}
              style:left="{at.left}px"
              style:top="{at.top}px"
              style:width="{size.step - 4}px"
            >
              <Avatar id={o.user} name={conn.memberName(o.user)} size={size.disc} src={conn.avatarOf(o.user)} {speaking} />
              <span class="name">
                <span class="truncate">{conn.memberName(o.user)}</span>
                {#if quiet}
                  <span class="state" title={t(QUIET[quiet])}><Icon name="mic-off" size={14} /></span>
                {:else if o.deafened}
                  <span class="state" title={t('sidebar.occupant.deafened')}><Icon name="headphones-off" size={14} /></span>
                {:else if o.muted}
                  <span class="state" title={t('sidebar.occupant.muted')}><Icon name="mic-off" size={14} /></span>
                {:else if o.screen}
                  <span class="state" title={t('sidebar.occupant.sharing')}><Icon name="screen" size={14} /></span>
                {/if}
              </span>
            </li>
          {/each}
          {#if more > 0}
            {@const at = place(seated.length)}
            <li data-testid="stage-more" style:left="{at.left}px" style:top="{at.top}px" style:width="{size.step - 4}px">
              <span class="more" style:width="{size.disc}px" style:height="{size.disc}px">+{more}</span>
            </li>
          {/if}
        </ul>
      {/if}
    </div>
    <div class="foot">
      {#if !occupants.length}
        <p class="hint" data-testid="stage-empty">{t('voice.people.none', { name: channel.name })}</p>
      {:else if sharer}
        <p class="hint">{t('voice.people.sharing', { name: conn.memberName(sharer.user) })}</p>
      {/if}
      {#if !here && voice.supported}
        <button class="btn primary" data-testid="stage-join" onclick={() => void voice.join(conn, channel.id)}>
          {t('voice.people.join')}
        </button>
      {:else if here && sharer && sharer.user !== conn.me?.id}
        <button class="btn" data-testid="stage-watch" onclick={() => voice.watch(sharer.user, true)}>
          {t('sidebar.screen.watchShort')}
        </button>
      {/if}
    </div>
  </section>
{/if}

<style>
  .stage {
    flex: none;
    margin: 0 var(--s5) var(--s2);
    padding: var(--s4);
    border-radius: var(--radius-l);
    background: var(--surface-rail);
  }

  .room {
    position: relative;
  }

  .art {
    position: absolute;
    left: 50%;
    margin: 0;
    transform: translate(-50%, -50%);
    font-family: var(--mono);
    font-size: var(--fs-s);
    line-height: 1.1;
    color: var(--text-3);
    transition: color var(--dur) var(--ease);
  }

  .art.lit {
    color: var(--live);
  }

  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li {
    position: absolute;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    justify-items: center;
    gap: var(--s1);
    transform: translateX(-50%);
  }

  .name {
    max-width: 100%;
    display: flex;
    align-items: center;
    gap: var(--s1);
    font-size: var(--fs-s);
    color: var(--text-2);
    transition: color var(--dur) var(--ease);
  }

  li.speaking .name {
    color: var(--text);
  }

  .state {
    flex: none;
    display: grid;
    color: var(--text-3);
  }

  .more {
    display: grid;
    place-items: center;
    border-radius: 50%;
    background: var(--fill);
    font-size: var(--fs-s);
    color: var(--text-2);
  }

  .foot {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: center;
    gap: var(--s2) var(--s4);
  }

  .foot:not(:empty) {
    margin-top: var(--s2);
  }

  @media (max-width: 760px) {
    .stage {
      margin: 0 var(--s4) var(--s2);
    }
  }
</style>
