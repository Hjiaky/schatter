<script lang="ts">
  // The people in a voice channel, on the page of what is written there: they sit around a
  // fire drawn in letters, as their faces are. The fire burns while somebody speaks and glows
  // while nobody does. Beside it stands each shared screen, and whoever watches it sits in
  // front of it. The controls of a call stay where they are, under the channel list; from
  // here one can join, and start watching.
  // docs/design/identity.md, section 9.1.
  import { apart } from '../lib/apart.svelte';
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n.svelte';
  import type { Channel, VoiceState } from '../lib/protocol';
  import type { ServerConn } from '../lib/server.svelte';
  import { person as card } from '../lib/people.svelte';
  import Avatar from './Avatar.svelte';
  import Icon from './Icon.svelte';

  let { conn, channel }: { conn: ServerConn; channel: Channel } = $props();

  const voice = app.voice;
  const QUIET = { channel: 'sidebar.occupant.listenOnly', moderator: 'sidebar.occupant.mutedByModerator' } as const;

  // The fire, five lines of nine letters. It burns low while people sit there, and high while
  // one of them speaks; with nobody there it only glows.
  const LOGS = ' ==###== ';
  const fire = (...frames: string[][]) => frames.map((f) => [...f, LOGS].join('\n'));
  const EMBERS = fire(['         ', '         ', '         ', '   .,.   '])[0];
  const LOW = fire(
    ['         ', '         ', '    )    ', '   (|/   '],
    ['         ', '         ', '   (     ', '   \\|)   '],
    ['         ', '         ', '    ,    ', '   (|)   '],
  );
  const HIGH = fire(
    ['    )    ', '   ( )   ', '  ) ( (  ', ' ( \\|/ ) '],
    ['   (     ', '   ) )   ', '  ( ) )  ', ' ) \\|/ ( '],
    ['     )   ', '  ( (    ', ' ( ) ( ) ', '  )\\|/(  '],
  );

  const here = $derived(voice.isIn(conn, channel.id) && voice.status !== 'failed');
  const occupants = $derived(conn.occupants(channel.id));
  // A screen and who sits in front of it. The server says who watches; only who is in this
  // channel is given a seat, and at one screen only.
  const FRONT = 6;
  const FRONT_DISC = 32;
  const screens = $derived.by(() => {
    const taken = new Set<string>();
    return occupants
      .filter((o) => o.screen)
      .map((o) => {
        const folk = occupants.filter((v) => v.user !== o.user && !taken.has(v.user) && (o.viewers ?? []).includes(v.user));
        for (const v of folk) taken.add(v.user);
        const shown = folk.length > FRONT ? folk.slice(0, FRONT - 1) : folk;
        return { o, shown, more: folk.length - shown.length };
      });
  });
  const atScreen = $derived(new Set(screens.flatMap((s) => s.shown.map((v) => v.user))));
  const fireFolk = $derived(occupants.filter((o) => !atScreen.has(o.user) && !screens.some((s) => s.more && (s.o.viewers ?? []).includes(o.user))));
  /** The picture of a screen, where it is here already: our own capture. Nothing is asked of the server for it. */
  const picture = (user: string) => (user === conn.me?.id && here ? voice.capture : null);
  const show = (el: HTMLVideoElement, stream: MediaStream) => {
    el.srcObject = stream;
    void el.play().catch(() => {});
    return { destroy: () => void (el.srcObject = null) };
  };
  const anySpeaking = $derived(here && occupants.some((o) => voice.speaking[o.user]));

  // The fire moves, slowly while it burns low. Where less motion is asked for, by the system
  // or in the settings, it stands still.
  const flames = $derived(!occupants.length ? null : anySpeaking ? HIGH : LOW);
  let frame = $state(0);
  $effect(() => {
    if (!flames || app.settings.data.lessMotion) return;
    if (window.matchMedia?.('(prefers-reduced-motion: reduce)').matches) return;
    const timer = setInterval(() => (frame = (frame + 1) % 3), flames === HIGH ? 180 : 520);
    return () => clearInterval(timer);
  });

  // Seats: columns of three on either side of the middle, the nearest first. How many columns
  // there are follows from the room; who finds no seat is counted in the last one.
  let width = $state(0);
  const size = $derived(width < 420 ? { first: 66, step: 58, disc: 32, dy: 60 } : { first: 100, step: 80, disc: 40, dy: 70 });
  const rings = $derived(Math.max(1, Math.floor((width / 2 - size.first - size.step / 2) / size.step) + 1));
  const seats = $derived(rings * 6);
  const seated = $derived(fireFolk.length > seats ? fireFolk.slice(0, seats - 1) : fireFolk);
  const more = $derived(fireFolk.length - seated.length);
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

  // A watched screen or camera needs the room, and the channel list still says who is there.
  const watching = $derived(
    here && (Object.keys(voice.watching).some((user) => !apart.has(user)) || Object.keys(voice.camera.watching).length > 0),
  );
</script>

{#snippet person(o: VoiceState, disc: number)}
  {@const quiet = conn.silenced(o)}
  {@const speaking = here && !!voice.speaking[o.user]}
  <!-- Whoever sits here opens their card: with their volume, for someone in the call. -->
  <button class="who" use:card={{ conn, id: o.user }}>
  <Avatar id={o.user} name={conn.memberName(o.user)} size={disc} src={conn.avatarOf(o.user)} bot={conn.isBot(o.user)} {speaking} />
  <span class="name" class:speaking>
    <span class="truncate">{conn.memberName(o.user)}</span>
    {#if quiet}
      <span class="state" title={t(QUIET[quiet])}><Icon name="mic-off" size={14} /></span>
    {:else if o.deafened}
      <span class="state" title={t('sidebar.occupant.deafened')}><Icon name="headphones-off" size={14} /></span>
    {:else if o.muted}
      <span class="state" title={t('sidebar.occupant.muted')}><Icon name="mic-off" size={14} /></span>
    {:else if o.screen}
      <span class="state" title={t('sidebar.occupant.sharing')}><Icon name="screen" size={14} /></span>
    {:else if o.camera}
      <span class="state" title={t('sidebar.occupant.camera')}><Icon name="camera" size={14} /></span>
    {/if}
  </span>
  </button>
{/snippet}

{#if !watching}
  <section class="stage" data-testid="voice-stage" aria-label={t('voice.people.label', { name: channel.name })}>
    <div class="spots">
      <div class="room" bind:clientWidth={width} style:height="{height}px">
        <pre class="art" data-testid="stage-fire" class:lit={!!flames} style:top="{middle}px" aria-hidden="true">{flames ? flames[frame] : EMBERS}</pre>
        {#if width}
          <ul>
            {#each seated as o, i (o.user)}
              {@const at = place(i)}
              <li
                class="seat"
                data-testid="stage-user-{o.user}"
                data-speaking={here && voice.speaking[o.user] ? 'true' : 'false'}
                style:left="{at.left}px"
                style:top="{at.top}px"
                style:width="{size.step - 4}px"
              >
                {@render person(o, size.disc)}
              </li>
            {/each}
            {#if more > 0}
              {@const at = place(seated.length)}
              <li class="seat" data-testid="stage-more" style:left="{at.left}px" style:top="{at.top}px" style:width="{size.step - 4}px">
                <span class="more" style:width="{size.disc}px" style:height="{size.disc}px">+{more}</span>
              </li>
            {/if}
          </ul>
        {/if}
      </div>
      {#each screens as s (s.o.user)}
        {@const name = conn.memberName(s.o.user)}
        {@const stream = picture(s.o.user)}
        {@const mayWatch = here && s.o.user !== conn.me?.id}
        <div class="screen" data-testid="stage-screen-{s.o.user}">
          {#if mayWatch}
            <button class="tv" data-testid="stage-watch-{s.o.user}" aria-label={t('sidebar.screen.watch', { name })} onclick={() => voice.watch(s.o.user, true)}>
              <span class="call">{t('sidebar.screen.watchShort')}</span>
              <span class="whose truncate">{name}</span>
            </button>
          {:else}
            <div class="tv">
              {#if stream}
                <video muted playsinline use:show={stream}></video>
              {:else}
                <Icon name="screen" />
              {/if}
              <span class="whose truncate">{name}</span>
            </div>
          {/if}
          <ul class="front">
            {#each s.shown as o (o.user)}
              <li data-testid="stage-user-{o.user}" data-speaking={here && voice.speaking[o.user] ? 'true' : 'false'}>
                {@render person(o, FRONT_DISC)}
              </li>
            {/each}
            {#if s.more > 0}
              <li><span class="more small">+{s.more}</span></li>
            {/if}
          </ul>
        </div>
      {/each}
    </div>
    {#if !occupants.length || (!here && voice.supported)}
      <div class="foot">
        {#if !occupants.length}
          <p class="hint" data-testid="stage-empty">{t('voice.people.none', { name: channel.name })}</p>
        {/if}
        {#if !here && voice.supported}
          <button class="btn primary" data-testid="stage-join" onclick={() => void voice.join(conn, channel.id)}>
            {t('voice.people.join')}
          </button>
        {/if}
      </div>
    {/if}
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

  .spots {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: center;
    gap: var(--s4) var(--s5);
  }

  .room {
    position: relative;
    flex: 1;
    min-width: 200px;
  }

  .screen {
    flex: none;
    width: 184px;
    display: grid;
    gap: var(--s2);
  }

  .tv {
    position: relative;
    width: 100%;
    aspect-ratio: 16 / 9;
    display: grid;
    place-items: center;
    overflow: hidden;
    border-radius: var(--radius-s);
    background: var(--media);
    color: var(--on-media);
    font-size: var(--fs-s);
  }

  .tv video {
    width: 100%;
    height: 100%;
    object-fit: contain;
  }

  .whose {
    position: absolute;
    inset: auto 0 0;
    padding: var(--s3) var(--s2) var(--s1);
    background: linear-gradient(transparent, var(--media-scrim));
    text-align: left;
  }

  .front {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    justify-content: center;
    gap: var(--s2) var(--s1);
    min-height: 54px;
  }

  .front li {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    justify-items: center;
    gap: var(--s1);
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

  .seat {
    position: absolute;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    justify-items: center;
    gap: var(--s1);
    transform: translateX(-50%);
  }

  .who {
    max-width: 100%;
    min-width: 0;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    justify-items: center;
    gap: var(--s1);
    border-radius: var(--radius-s);
  }

  .who:hover .name,
  .who:global([aria-expanded='true']) .name {
    color: var(--text);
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

  .name.speaking {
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

  .more.small {
    width: var(--h-icon);
    height: var(--h-icon);
  }

  .foot {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: center;
    gap: var(--s2) var(--s4);
  }

  .foot {
    margin-top: var(--s2);
  }

  @media (max-width: 760px) {
    .stage {
      margin: 0 var(--s4) var(--s2);
    }
  }
</style>
