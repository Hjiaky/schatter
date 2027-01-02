<script lang="ts">
  // Every shared part and every token on one page. A new part is built here
  // first; a theme is judged here. Not part of the release build (main.ts).
  import Avatar from '../components/Avatar.svelte';
  import Icon, { iconNames } from '../components/Icon.svelte';
  import Term from '../components/Term.svelte';
  import UserCard from '../components/UserCard.svelte';
  import SkinBand from '../components/SkinBand.svelte';
  import { FINISHES, METAL_SHEET, ODDS, TIERS, metalPiece, metalSheet, skinOf, type Tier } from '../lib/skin';
  import Unbox from './Unbox.svelte';
  import { THEMES } from '../lib/themes';

  // /#specimen=<theme id> opens in that theme, for e2e/specimen.mjs.
  let theme = $state(/^#specimen=([\w-]+)/.exec(location.hash)?.[1] ?? document.documentElement.dataset.theme ?? '');
  $effect(() => {
    if (theme) window.schatterTheme?.apply({ theme });
  });

  const surfaces = ['surface-rail', 'surface-side', 'surface', 'fill', 'fill-hover'];
  const inks = ['text', 'text-2', 'text-3', 'accent', 'danger'];
  const solids = [
    ['accent', 'on-accent'],
    ['accent-strong', 'on-accent'],
    ['danger', 'on-danger'],
    ['accent-soft', 'text'],
    ['danger-soft', 'danger'],
    ['live', 'on-accent'],
    ['media', 'on-media'],
  ];
  const spaces = ['s1', 's2', 's3', 's4', 's5', 's6', 's7'];
  const radii = ['radius-xs', 'radius-s', 'radius', 'radius-l', 'radius-full'];
  const heights = ['h-control', 'h-row', 'h-icon', 'h-small', 'h-chip', 'h-count'];
  // Pictures for the cards, drawn here so that the page needs nothing from anywhere.
  const scene = (sky: string, far: string, near: string, sun: string) =>
    'data:image/svg+xml,' +
    encodeURIComponent(
      `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 300 96"><rect width="300" height="96" fill="${sky}"/>` +
        `<circle cx="214" cy="40" r="17" fill="${sun}"/><path d="M0 62 60 34l48 22 54-30 62 28 76-22v64H0z" fill="${far}"/>` +
        `<path d="M0 82 70 58l64 20 58-16 108 24v10H0z" fill="${near}"/></svg>`,
    );
  const dusk = scene('#3d4a5c', '#2c3646', '#1f2733', '#e9b872');
  const marsh = scene('#70806a', '#4f5f4c', '#394638', '#e7e2d7');
  let menuFor = $state(false);
  /** Seeds that work out to a finish of a tier: the first few there are. */
  const samples = (tier: Tier, finish: string, count: number) => {
    const out: string[] = [];
    for (let n = 0; out.length < count && n < 400; n++) if (skinOf(`s${n}`, tier).finish === finish) out.push(`s${n}`);
    return out;
  };
  // Made-up keys, to see what keys work out to.
  const keys = Array.from({ length: 15 }, (_, i) => `${(i * 2654435761).toString(16)}f3a91c2${i}`);

  const people = [
    ['a1', 'Olivia'],
    ['b2', 'Gus'],
    ['c3', 'Mei'],
    ['d4', 'Ada Lovelace'],
  ];
</script>

<main class="scroll" data-testid="specimen">
  <header>
    <h1>Specimen</h1>
    <p class="hint">Every shared part and every token. docs/design/identity.md.</p>
    <div class="row">
      {#each THEMES as t (t.id)}
        <button class="chip" aria-pressed={theme === t.id} onclick={() => (theme = t.id)}>
          {t.name}
        </button>
      {/each}
    </div>
  </header>

  <section>
    <h2>Surfaces and writing</h2>
    <div class="grid">
      {#each surfaces as s (s)}
        <div class="tile" style:background="var(--{s})">
          <span class="mono">--{s}</span>
          {#each inks as ink (ink)}
            <span style:color="var(--{ink})">{ink}: the quiet room</span>
          {/each}
        </div>
      {/each}
    </div>
    <div class="row">
      {#each solids as [bg, fg] (bg)}
        <span class="solid" style:background="var(--{bg})" style:color="var(--{fg})">{bg}</span>
      {/each}
    </div>
  </section>

  <section>
    <h2>Type</h2>
    <p class="large">20 px, for the one title of a place</p>
    <p>15 px, for what people say and most of what the app says</p>
    <p class="hint">13 px, for what stands beside: times, hints, labels</p>
    <p class="mono">13 px mono, for keys and addresses</p>
  </section>

  <section>
    <h2>Space, shape, height</h2>
    <div class="row end">
      {#each spaces as s (s)}
        <span class="measure"><i style:width="var(--{s})" style:height="var(--{s})"></i><span class="mono">{s}</span></span>
      {/each}
    </div>
    <div class="row end">
      {#each radii as r (r)}
        <span class="measure"><i class="shape" style:border-radius="var(--{r})"></i><span class="mono">{r}</span></span>
      {/each}
    </div>
    <div class="row end">
      {#each heights as h (h)}
        <span class="measure"><i class="bar" style:height="var(--{h})"></i><span class="mono">{h}</span></span>
      {/each}
    </div>
  </section>

  <section>
    <h2>Buttons</h2>
    <div class="row">
      <button class="btn">Plain</button>
      <button class="btn primary">Primary</button>
      <button class="btn danger">Delete message</button>
      <button class="btn quiet">Quiet</button>
      <button class="btn primary" disabled>Disabled</button>
      <button class="btn"><Icon name="upload" /> With an icon</button>
    </div>
    <div class="row">
      <button class="icon-btn" aria-label="Reply"><Icon name="reply" /></button>
      <button class="icon-btn" aria-label="Add reaction"><Icon name="smile" /></button>
      <button class="icon-btn on" aria-label="Muted"><Icon name="mic-off" /></button>
      <button class="icon-btn" aria-label="Disabled" disabled><Icon name="trash" /></button>
    </div>
  </section>

  <section>
    <h2>Fields</h2>
    <div class="grid">
      <label class="field">
        <span class="label">Name</span>
        <input id="specimen-name" class="input" placeholder="What others call you" />
        <span class="hint">Shown to the members of every server you are on.</span>
      </label>
      <label class="field">
        <span class="label">Filled</span>
        <input id="specimen-filled" class="input" value="Olivia" />
        <span class="error-text">That name is taken here.</span>
      </label>
      <label class="field">
        <span class="label">Choice</span>
        <select id="specimen-choice" class="select">
          <option>Every message</option>
          <option>Only when I am mentioned</option>
        </select>
      </label>
    </div>
  </section>

  <section>
    <h2>Menu</h2>
    <div class="popover still">
      <button class="menu-item"><Icon name="reply" /> Reply</button>
      <button class="menu-item"><Icon name="copy" /> Copy text</button>
      <button class="menu-item" disabled><Icon name="pencil" /> Edit message</button>
      <button class="menu-item danger"><Icon name="trash" /> Delete message</button>
    </div>
  </section>

  <section>
    <h2>Small parts</h2>
    <div class="row">
      <span class="count">3</span>
      <span class="count">128</span>
      <span class="dot" aria-label="Unread"></span>
      <span class="swatch" style:background="#5b8c5a"></span>
      <span class="swatch small" style:background="#44689c"></span>
      <span class="swatch"></span>
    </div>
    <div class="row">
      <button class="chip" aria-pressed="false">❤️ <span class="n">2</span></button>
      <button class="chip" aria-pressed="true">👍 <span class="n">5</span></button>
      <button class="chip" aria-pressed="false">🎉 <span class="n">1</span></button>
      <div class="toolbar">
        <button class="icon-btn" aria-label="Add reaction"><Icon name="smile" size={16} /></button>
        <button class="icon-btn" aria-label="Reply"><Icon name="reply" size={16} /></button>
        <button class="icon-btn" aria-label="Delete message"><Icon name="trash" size={16} /></button>
      </div>
    </div>
    <div class="seg narrow" role="radiogroup" aria-label="Transmit mode">
      <button role="radio" aria-checked="true">Voice</button>
      <button role="radio" aria-checked="false">Always</button>
      <button role="radio" aria-checked="false">Key</button>
    </div>
  </section>

  <section>
    <h2>Explained term</h2>
    <p class="hint">A word that needs explaining. Hover, focus or tap it.</p>
    <label class="field">
      <span class="label">
        Open the microphone above
        <Term tip="How loud a sound must be before others hear it. Raise it if your keyboard gets through.">-45 dB</Term>
      </span>
    </label>
    <p>
      Whoever holds your <Term tip="A long secret number that this device made up. It proves that you are you.">key</Term> can be you.
    </p>
    <div class="row">
      <span class="float tip open still">The explanation as it stands when open: a float with small writing.</span>
    </div>
  </section>

  <section>
    <h2>Edge controls</h2>
    <p class="hint">A small control rides the edge of what it belongs to. The middle message is shown as it looks under the pointer.</p>
    <div class="thread">
      <div class="line"><Avatar id="a1" name="Olivia" /><p>Shall we move the meeting to the garden?</p></div>
      <div class="line under">
        <Avatar id="b2" name="Gus" />
        <p>Yes. I will bring the long table.</p>
        <div class="toolbar rides top">
          <button class="icon-btn" aria-label="Add reaction"><Icon name="smile" size={16} /></button>
          <button class="icon-btn" aria-label="Reply"><Icon name="reply" size={16} /></button>
          <button class="icon-btn" aria-label="Delete message"><Icon name="trash" size={16} /></button>
        </div>
        <div class="bottom">
          <button class="chip rides" aria-pressed="true">❤️ <span class="n">2</span></button>
          <button class="chip rides" aria-pressed="false">🌿 <span class="n">1</span></button>
          <button class="chip rides" aria-label="Add reaction"><Icon name="smile" size={14} /></button>
        </div>
      </div>
      <div class="line"><Avatar id="c3" name="Mei" /><p>Arrived. Nothing to add.</p></div>
    </div>
    <div class="row">
      <span class="server"><span class="count rides">3</span></span>
      <span class="server"><span class="count rides">128</span></span>
    </div>
  </section>

  <section>
    <h2>Floats</h2>
    <div class="row top">
      <div class="popover still">
        <button class="menu-item"><Icon name="reply" /> Reply</button>
        <button class="menu-item danger"><Icon name="trash" /> Delete message</button>
      </div>
      <div class="float ground panel">
        <input id="specimen-search" class="input" placeholder="Search emoji" />
        <p class="hint">A float that holds controls stands on the main surface.</p>
      </div>
    </div>
  </section>

  <section>
    <h2>People</h2>
    <div class="row">
      {#each people as [id, name] (id)}
        <Avatar {id} {name} />
      {/each}
      <Avatar id="a1" name="Olivia" speaking />
      <Avatar id="b2" name="Gus" dim />
      <Avatar id="c3" name="Mei" size={56} />
      <Avatar id="a1" name="Relay" bot />
      <Avatar id="b2" name="Weather" bot size={20} />
      <span class="breath" aria-label="Loading"></span>
    </div>
  </section>

  <section>
    <h2>A person's card (prototype)</h2>
    <p class="hint">Opens when the pointer rests on a person, wherever one is shown. A click keeps it open; the other button opens the rest.</p>
    {#each TIERS as tier (tier)}
      <div class="tier" data-testid="tier-{tier}">
        <p class="tier-name">{tier[0].toUpperCase() + tier.slice(1)} <span class="hint">{ODDS[tier]} in 100</span></p>
        <div class="skins">
          {#each FINISHES[tier] as finish (finish)}
            {@const heats = finish === 'liquid metal' ? [0.3, 0.8, 0.9, 0.95, 0.99, 1] : finish === 'tempered' ? [0.3, 0.9, 0.9, 0.9, 0.9, 0.9] : [0.3, 0.9]}
            {#each samples(tier, finish, heats.length) as k, i (k)}
              <figure>
                <span class="skin"><SkinBand seed={k} {tier} heat={heats[i]} /></span>
                <figcaption class="hint">{finish} {skinOf(k, tier).seed}, heat {heats[i].toFixed(2)}</figcaption>
              </figure>
            {/each}
          {/each}
        </div>
      </div>
    {/each}
    <div class="tier" data-testid="metal-sheet">
      <p class="tier-name">Liquid metal, the whole sheet <span class="hint">each box is the piece of one pattern number</span></p>
      {#each [0.3, 1] as heat (heat)}
        <div class="sheet">
          <img src={metalSheet(heat, 40)} alt="" />
          {#each samples('gold', 'liquid metal', 6) as k (k)}
            {@const pattern = skinOf(k, 'gold').seed}
            {@const piece = metalPiece(pattern)}
            <span
              class="piece"
              style:left="{(piece.x / METAL_SHEET.wide) * 100}%"
              style:top="{(piece.y / METAL_SHEET.high) * 100}%"
              style:width="{(300 / 96 / METAL_SHEET.wide) * 100}%"
              style:height="{(1 / METAL_SHEET.high) * 100}%"
            >{pattern}</span>
          {/each}
        </div>
      {/each}
    </div>
    <h2>Opening a case (prototype)</h2>
    <Unbox />
    <h2>Cards</h2>
    <div class="row top cards" data-testid="cards">
      <UserCard id="b2" name="Gus" key="7f3a91c2…" background={dusk} role="moderator" groups={[{ name: 'Crew', color: '#c8553d' }]} status="In Lounge, speaking" live speaking>
        {#snippet actions()}
          <button class="btn primary">Message</button>
          <button class="btn">Poke</button>
          <button class="icon-btn" aria-label="More about Gus" aria-expanded={menuFor} onclick={() => (menuFor = !menuFor)}><Icon name="more" /></button>
        {/snippet}
        {#snippet extra()}
          <label class="field">
            <span class="label">Volume of Gus: 100 %</span>
            <input type="range" min="0" max="200" value="100" />
          </label>
        {/snippet}
      </UserCard>

      <UserCard id="c3" name="Mei" contact savedAs="Mei-Lin" key="04be7d15…" seed="5ad1f00c" tier="purple" heat={0.8} status="Online for 2 hours">
        {#snippet actions()}
          <button class="btn primary">Message</button>
          <button class="btn">Poke</button>
          <button class="icon-btn" aria-label="More about Mei"><Icon name="more" /></button>
        {/snippet}
      </UserCard>

      <UserCard id="a1" name="Olivia (you)" key="c19d0e44…" background={marsh} role="owner" status="Sharing your screen in Lounge" live>
        {#snippet actions()}
          <button class="btn">Choose a picture</button>
          <button class="btn quiet">Remove it</button>
        {/snippet}
      </UserCard>

      <UserCard id="d4" name="Bartholomew Fitzgerald-Montgomery" key="9a00b3f7…" seed="77c0ffee" tier="gold" heat={0.6} status="Not connected. Member since 3 March" away>
        {#snippet actions()}
          <button class="btn primary">Message</button>
          <button class="icon-btn" aria-label="More about Bartholomew"><Icon name="more" /></button>
        {/snippet}
      </UserCard>

      <div class="popover still" role="menu" aria-label="More about Gus">
        <button class="menu-item"><Icon name="copy" /> Copy identity key</button>
        <button class="menu-item"><Icon name="eye" /> Connection details</button>
        <button class="menu-item"><Icon name="users" /> Groups</button>
        <button class="menu-item"><Icon name="plus" /> Make moderator</button>
        <button class="menu-item"><Icon name="mic-off" /> Mute in voice</button>
        <button class="menu-item"><Icon name="timer" /> Time out</button>
        <button class="menu-item danger"><Icon name="x" /> Block</button>
        <button class="menu-item danger"><Icon name="hangup" /> Kick</button>
        <button class="menu-item danger"><Icon name="trash" /> Ban</button>
      </div>
    </div>
  </section>

  <section>
    <h2>Icons</h2>
    <div class="row">
      {#each iconNames as name (name)}
        <span class="icon" title={name}><Icon {name} /></span>
      {/each}
    </div>
  </section>
</main>

<style>
  main {
    height: 100%;
    padding: var(--s6) var(--s5) var(--s7);
    display: flex;
    flex-direction: column;
    gap: var(--s6);
  }

  header,
  section {
    display: flex;
    flex-direction: column;
    gap: var(--s3);
    width: 100%;
    max-width: 960px;
    margin: 0 auto;
  }

  h1 {
    font-size: var(--fs-l);
  }

  h2 {
    font-size: var(--fs-s);
    color: var(--text-3);
  }

  .large {
    font-size: var(--fs-l);
  }

  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(176px, 1fr));
    gap: var(--s3);
    align-items: start;
  }

  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s3);
  }

  .tier {
    display: grid;
    gap: var(--s2);
    padding: var(--s3) 0;
  }

  .tier-name {
    display: flex;
    align-items: baseline;
    gap: var(--s2);
    font-size: var(--fs-l);
  }

  .sheet {
    position: relative;
  }

  .sheet img {
    display: block;
    width: 100%;
    border-radius: var(--radius-s);
  }

  .piece {
    position: absolute;
    display: grid;
    place-items: center;
    border-radius: var(--radius-xs);
    outline: 2px solid var(--accent);
    background: var(--media-veil);
    color: var(--on-media);
    font-size: var(--fs-s);
  }

  .skins {
    display: grid;
    grid-template-columns: repeat(6, minmax(0, 1fr));
    gap: var(--s3);
  }

  .skins figure {
    margin: 0;
    display: grid;
    gap: var(--s1);
  }

  .skin {
    aspect-ratio: 300 / 96;
    overflow: hidden;
    border-radius: var(--radius-s);
  }

  .row.top {
    align-items: flex-start;
  }

  .narrow {
    max-width: 320px;
  }

  .panel {
    display: grid;
    gap: var(--s2);
    width: 240px;
    padding: var(--s3);
  }

  /* Three messages, as Chat.svelte lays them out; the middle one hovered. */
  .thread {
    display: flex;
    flex-direction: column;
    gap: var(--s4);
    padding: var(--s4) 0;
    border-radius: var(--radius);
    background: var(--surface);
  }

  .line {
    position: relative;
    display: flex;
    align-items: center;
    gap: var(--s4);
    padding: var(--s2) var(--s5);
  }

  .line.under {
    background: var(--surface-side);
    padding-bottom: calc(var(--s2) + var(--h-chip) / 2);
  }

  .line .top {
    position: absolute;
    top: 0;
    right: var(--s5);
    transform: translateY(-50%);
  }

  .line .bottom {
    position: absolute;
    bottom: 0;
    left: calc(var(--s5) + 36px + var(--s4));
    display: flex;
    gap: var(--s1);
    transform: translateY(50%);
  }

  .server {
    --ground: var(--surface-rail);
    position: relative;
    width: var(--h-control);
    height: var(--h-control);
    border-radius: 50%;
    background: var(--fill-hover);
    box-shadow: 0 0 0 var(--s3) var(--surface-rail);
    margin: var(--s3);
  }

  .server .count {
    position: absolute;
    right: -3px;
    bottom: -3px;
  }

  .row.end {
    align-items: flex-end;
    gap: var(--s5);
  }

  .tile {
    display: flex;
    flex-direction: column;
    gap: var(--s1);
    padding: var(--s3);
    border-radius: var(--radius);
    box-shadow: 0 0 0 1px var(--ring);
    font-size: var(--fs-s);
  }

  .solid {
    display: grid;
    place-items: center;
    min-height: var(--h-control);
    padding: 0 var(--s4);
    border-radius: var(--radius-s);
    font-size: var(--fs-s);
  }

  .measure {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: var(--s2);
    color: var(--text-3);
  }

  .measure i {
    display: block;
    background: var(--accent);
  }

  .measure .shape {
    width: var(--s7);
    height: var(--s7);
    background: var(--fill-hover);
  }

  .measure .bar {
    width: var(--s5);
    border-radius: var(--radius-xs);
    background: var(--fill-hover);
  }

  /* A menu that stays open where it stands, to be looked at. */
  .still {
    position: static;
    width: 240px;
    animation: none;
  }

  .icon {
    display: grid;
    place-items: center;
    width: var(--h-icon);
    height: var(--h-icon);
    color: var(--text-2);
  }
</style>
