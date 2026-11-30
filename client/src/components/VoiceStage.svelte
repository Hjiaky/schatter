<script lang="ts">
  // The people in a voice channel, on the page of what is written there: discs joined by a
  // line, as in the mark. The line to whoever speaks takes the accent. The controls of a call
  // stay where they are, under the channel list; from here one can only join.
  // docs/design/identity.md, section 9.1.
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n.svelte';
  import type { Channel } from '../lib/protocol';
  import type { ServerConn } from '../lib/server.svelte';
  import { hueOf } from '../lib/util';
  import Avatar from './Avatar.svelte';
  import Icon from './Icon.svelte';

  let { conn, channel }: { conn: ServerConn; channel: Channel } = $props();

  const voice = app.voice;
  const QUIET = { channel: 'sidebar.occupant.listenOnly', moderator: 'sidebar.occupant.mutedByModerator' } as const;

  // Where a disc stands follows from who it is, so nobody moves when somebody else comes or
  // goes, except along the row. The picture is drawn from these numbers; nothing is measured.
  const SLOT = 88;
  const DISC = 48;
  const DRIFT = 10;
  const HEIGHT = DISC + 2 * DRIFT;

  const here = $derived(voice.isIn(conn, channel.id) && voice.status !== 'failed');
  const people = $derived(
    conn.occupants(channel.id).map((o, i) => ({
      o,
      name: conn.memberName(o.user),
      quiet: conn.silenced(o),
      speaking: here && !!voice.speaking[o.user],
      x: i * SLOT + SLOT / 2,
      y: HEIGHT / 2 + ((hueOf(o.user) % 5) - 2) * (DRIFT / 2),
    })),
  );
  // A watched screen needs the room, and the channel list still says who is there.
  const watching = $derived(here && Object.keys(voice.watching).length > 0);
</script>

{#if !watching}
  <section class="stage" data-testid="voice-stage" aria-label={t('voice.people.label', { name: channel.name })}>
    {#if people.length}
      <div class="people scroll">
        <div class="row" style:width="{people.length * SLOT}px" style:height="{HEIGHT}px">
          <svg width={people.length * SLOT} height={HEIGHT} aria-hidden="true">
            {#each people.slice(1) as p, i (p.o.user)}
              {@const before = people[i]}
              <line x1={before.x} y1={before.y} x2={p.x} y2={p.y} class:live={before.speaking || p.speaking} />
            {/each}
          </svg>
          <ul>
            {#each people as p (p.o.user)}
              <li data-testid="stage-user-{p.o.user}" data-speaking={p.speaking ? 'true' : 'false'} style:top="{p.y - DISC / 2}px">
                <span class="disc">
                  <Avatar id={p.o.user} name={p.name} size={DISC} src={conn.avatarOf(p.o.user)} speaking={p.speaking} />
                </span>
              </li>
            {/each}
          </ul>
        </div>
        <ul class="names" style:width="{people.length * SLOT}px">
          {#each people as p (p.o.user)}
            <li class:speaking={p.speaking}>
              <span class="truncate">{p.name}</span>
              {#if p.quiet}
                <span class="state" title={t(QUIET[p.quiet])}><Icon name="mic-off" size={14} /></span>
              {:else if p.o.deafened}
                <span class="state" title={t('sidebar.occupant.deafened')}><Icon name="headphones-off" size={14} /></span>
              {:else if p.o.muted}
                <span class="state" title={t('sidebar.occupant.muted')}><Icon name="mic-off" size={14} /></span>
              {:else if p.o.screen}
                <span class="state" title={t('sidebar.occupant.sharing')}><Icon name="screen" size={14} /></span>
              {/if}
            </li>
          {/each}
        </ul>
      </div>
    {:else}
      <p class="hint none" data-testid="stage-empty">{t('voice.people.none', { name: channel.name })}</p>
    {/if}
    {#if !here && voice.supported}
      <button class="btn primary" data-testid="stage-join" onclick={() => void voice.join(conn, channel.id)}>
        {t('voice.people.join')}
      </button>
    {/if}
  </section>
{/if}

<style>
  .stage {
    flex: none;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s3) var(--s4);
    margin: 0 var(--s5) var(--s2);
    padding: var(--s4);
    border-radius: var(--radius-l);
    background: var(--surface-rail);
  }

  .people {
    flex: 1;
    min-width: 0;
    overflow-x: auto;
    overflow-y: hidden;
  }

  .none {
    flex: 1;
  }

  .row {
    position: relative;
  }

  svg {
    position: absolute;
    inset: 0;
  }

  line {
    stroke: var(--fill-hover);
    stroke-width: 2;
    stroke-linecap: round;
    transition: stroke var(--dur) var(--ease);
  }

  line.live {
    stroke: var(--accent);
  }

  ul {
    margin: 0;
    padding: 0;
    list-style: none;
    display: flex;
  }

  .row li {
    position: relative;
    width: 88px;
    display: grid;
    justify-items: center;
    align-content: start;
  }

  /* The line stops short of a disc: a rim in the colour of the ground, wide enough to
     hold the ring of somebody speaking. */
  .disc {
    display: grid;
    border-radius: 50%;
    background: var(--surface-rail);
    box-shadow: 0 0 0 6px var(--surface-rail);
  }

  .names {
    margin-top: var(--s2);
  }

  .names li {
    width: 88px;
    min-width: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: var(--s1);
    padding: 0 var(--s1);
    font-size: var(--fs-s);
    color: var(--text-2);
    transition: color var(--dur) var(--ease);
  }

  .names li.speaking {
    color: var(--text);
  }

  .state {
    flex: none;
    display: grid;
    color: var(--text-3);
  }

  @media (max-width: 760px) {
    .stage {
      margin: 0 var(--s4) var(--s2);
    }
  }
</style>
