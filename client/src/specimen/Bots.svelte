<script lang="ts">
  // Bots, as docs/design/bots-proposal.md would have them: a mock with made-up
  // data, to judge the look before any of the protocol is fixed. Nothing here
  // talks to a server. The two buttons of the first panel answer, so that a
  // press can be watched: one is taken, one is never answered.
  import Avatar from '../components/Avatar.svelte';
  import Icon from '../components/Icon.svelte';

  type State = 'idle' | 'busy' | 'done' | 'failed';
  let pressed = $state<string | null>(null);
  let waiting = $state(false);
  let silent = $state(false);
  let status = $state<{ state: State; text: string }>({ state: 'idle', text: 'Two builds behind main' });
  let edited = $state(false);
  let timer: ReturnType<typeof setTimeout> | undefined;

  function press(id: string) {
    if (waiting) return;
    clearTimeout(timer);
    pressed = id;
    waiting = true;
    silent = false;
    if (id === 'deploy') {
      timer = setTimeout(() => {
        status = { state: 'busy', text: 'Deploying 4f2a91c to staging' };
        edited = true;
        timer = setTimeout(() => {
          status = { state: 'done', text: 'Staging runs 4f2a91c' };
          waiting = false;
          pressed = null;
        }, 2200);
      }, 600);
    } else {
      // In the app this would be some seconds; here it is short enough to watch.
      timer = setTimeout(() => {
        waiting = false;
        pressed = null;
        silent = true;
      }, 2600);
    }
  }

  const facts = [
    ['Build', '4f2a91c'],
    ['Branch', 'main'],
    ['Started', '13:58, by Mei'],
    ['Tests', '212 passed'],
  ];
  const commands = [
    ['status', 'target', 'What runs where'],
    ['deploy', 'target build', 'Put a build on a target'],
    ['log', 'target', 'The last lines of a target'],
  ];
</script>

{#snippet tile(name: string, size = 36)}
  <span class="bot" class:small={size < 24} style:width="{size}px" style:height="{size}px" style:font-size="{Math.max(10, Math.round(size * 0.42))}px" aria-hidden="true">{name[0]}</span>
{/snippet}

{#snippet dot(state: State)}
  {#if state === 'busy'}<span class="breath"></span>{:else}<span class="lamp {state}"></span>{/if}
{/snippet}

<section data-testid="bots">
  <h2>Bots (mock)</h2>
  <p class="hint">
    docs/design/bots-proposal.md. People are discs and carry the colour; a bot is a square and carries none. Press "Deploy to staging" and
    "Show log" in the first panel.
  </p>

  <!-- A channel as the app lays it out: messages, composer, members. -->
  <div class="window">
    <div class="main">
      <div class="bar"><Icon name="hash" size={18} /> <span>ops</span> <span class="hint">Builds and what runs where</span></div>

      <div class="msg head">
        <div class="gutter"><Avatar id="a1" name="Olivia" /></div>
        <div class="body">
          <div class="meta"><span class="author">Olivia</span><time>14:01</time></div>
          <div class="text">Is staging on last night's build?</div>
        </div>
      </div>

      <!-- A command somebody ran: one quiet line, so nothing a bot does was caused out of sight. -->
      <div class="msg ran">
        <div class="gutter"><Avatar id="b2" name="Gus" size={18} /></div>
        <div class="body">Gus ran <span class="mono">status</span> staging <time>14:02</time></div>
      </div>

      <div class="msg head acts">
        <div class="gutter">{@render tile('Harbour')}</div>
        <div class="body">
          <div class="meta">
            <span class="author by-bot">Harbour</span><span class="kind">bot</span><time>14:02</time>
            {#if edited}<span class="kind">edited</span>{/if}
          </div>
          <div class="text">Staging, as it stands.</div>
          <dl class="well">
            {#each facts as [label, value] (label)}
              <div><dt>{label}</dt><dd>{value}</dd></div>
            {/each}
          </dl>
          <p class="status">{@render dot(status.state)} {status.text}</p>
          {#if silent}
            <p class="status"><Icon name="warning" size={14} /> No answer from Harbour.</p>
          {/if}
          <div class="presses">
            <button class="press rides" aria-pressed={pressed === 'deploy'} onclick={() => press('deploy')} data-testid="bot-deploy">
              {#if pressed === 'deploy'}<span class="breath"></span>{/if} Deploy to staging
            </button>
            <button class="press rides" aria-pressed={pressed === 'log'} onclick={() => press('log')} data-testid="bot-log">
              {#if pressed === 'log'}<span class="breath"></span>{/if} Show log
            </button>
            <button class="press rides danger" aria-pressed="false">Roll back</button>
          </div>
        </div>
      </div>

      <div class="msg head">
        <div class="gutter"><Avatar id="c3" name="Mei" /></div>
        <div class="body">
          <div class="meta"><span class="author">Mei</span><time>14:03</time></div>
          <div class="text">Go ahead, the tests were green an hour ago.</div>
        </div>
      </div>

      <div class="msg head">
        <div class="gutter">{@render tile('Rota')}</div>
        <div class="body">
          <div class="meta"><span class="author by-bot">Rota</span><span class="kind">bot</span><time>14:05</time></div>
          <div class="text">Nobody is on call this Saturday.</div>
          <label class="choice">
            <span class="label">Take the shift</span>
            <select id="bots-choice" class="select">
              <option>Not me</option>
              <option>Morning, 8 to 14</option>
              <option>Evening, 14 to 20</option>
            </select>
          </label>
        </div>
      </div>

      <div class="write">
        <div class="composer"><span class="placeholder">Message #ops</span><span class="icon-btn"><Icon name="send" size={18} /></span></div>
      </div>
    </div>

    <aside class="members">
      <span class="label">Online, 3</span>
      <ul>
        {#each [['a1', 'Olivia', 'owner'], ['b2', 'Gus', 'moderator'], ['c3', 'Mei', '']] as [id, name, role] (id)}
          <li class="member"><Avatar {id} {name} size={28} /> <span class="truncate">{name}</span><span class="role">{role}</span></li>
        {/each}
      </ul>
      <div class="bots">
        <span class="member fold"><span class="chev">›</span> Bots, 2</span>
        <ul>
          <li class="member">{@render tile('Harbour', 28)} <span class="truncate">Harbour</span></li>
          <li class="member away">{@render tile('Rota', 28)} <span class="truncate">Rota</span><span class="role">not connected</span></li>
        </ul>
      </div>
    </aside>
  </div>

  <h2>A press, in each of its states</h2>
  <div class="states">
    <figure>
      <div class="presses still"><button class="press" aria-pressed="false">Deploy to staging</button></div>
      <figcaption class="hint">At rest. Never the accent: the accent says "yours".</figcaption>
    </figure>
    <figure>
      <div class="presses still">
        <button class="press" aria-pressed="true"><span class="breath"></span> Deploy to staging</button>
      </div>
      <figcaption class="hint">Yours, signed and sent. Waiting for the bot.</figcaption>
    </figure>
    <figure>
      <p class="status">{@render dot('done')} Staging runs 4f2a91c</p>
      <figcaption class="hint">Answered: the bot edited its message, and the message says so.</figcaption>
    </figure>
    <figure>
      <p class="status"><Icon name="warning" size={14} /> No answer from Harbour.</p>
      <figcaption class="hint">Nobody answered in time. The button is as it was.</figcaption>
    </figure>
    <figure>
      <div class="presses still"><button class="press" disabled>Deploy to staging</button></div>
      <p class="status">Harbour is not connected.</p>
      <figcaption class="hint">Said before anyone presses, not after.</figcaption>
    </figure>
  </div>

  <h2>Commands</h2>
  <div class="row top">
    <figure class="cmd">
      <div class="float palette" role="listbox" aria-label="Commands">
        <span class="group" role="presentation">{@render tile('Harbour', 18)} Harbour</span>
        {#each commands as [name, args, what], i (name)}
          <button class="menu-item" role="option" aria-selected={i === 0}>
            <span class="mono name">{name}</span><span class="hint">{args}</span><span class="hint what">{what}</span>
          </button>
        {/each}
        <span class="group" role="presentation">{@render tile('Rota', 18)} Rota</span>
        <button class="menu-item" role="option" aria-selected="false"><span class="mono name">shift</span><span class="hint">day</span><span class="hint what">Who is on call</span></button>
      </div>
      <div class="composer"><span>/st</span><span class="caret"></span></div>
      <figcaption class="hint">A stroke at the start of the line opens the list: commands under their bot, only bots that read this channel.</figcaption>
    </figure>

    <figure class="cmd">
      <div class="composer filled">
        {@render tile('Harbour', 18)}
        <span class="mono">deploy</span>
        <label class="arg"><span class="hint">target</span><select id="bots-target" class="select"><option>staging</option><option>live</option></select></label>
        <label class="arg"><span class="hint">build</span><input id="bots-build" class="input mono" value="4f2a91c" /></label>
        <span class="icon-btn end"><Icon name="send" size={18} /></span>
      </div>
      <figcaption class="hint">Chosen: its arguments are fields, a list is a menu. Escape gives the line back as text.</figcaption>
    </figure>
  </div>

  <h2>A bot's card, and the server's list of them</h2>
  <div class="row top">
    <div class="float ground card">
      <div class="who">
        {@render tile('Harbour', 56)}
        <div>
          <p class="large">Harbour</p>
          <p class="hint">bot</p>
        </div>
      </div>
      <p class="status">{@render dot('done')} Connected for 9 days</p>
      <dl class="well wide">
        <div><dt>Added by</dt><dd>Olivia, 12 November</dd></div>
        <div><dt>Reads</dt><dd>3 channels</dd></div>
        <div><dt>Writes in</dt><dd>#ops</dd></div>
        <div><dt>Key</dt><dd class="mono">7f3a91c2…</dd></div>
      </dl>
      <span class="label">Commands</span>
      <ul class="list">
        {#each commands as [name, , what] (name)}
          <li><span class="mono">{name}</span><span class="hint">{what}</span></li>
        {/each}
      </ul>
      <div class="row">
        <button class="btn primary">Message</button>
        <button class="icon-btn" aria-label="More about Harbour"><Icon name="more" /></button>
      </div>
    </div>

    <div class="settings">
      <p class="large">Bots</p>
      <p class="hint">A bot is a member that is a program. It sees the channels listed here and no others.</p>
      <ul class="list rows">
        <li>
          {@render tile('Harbour')}
          <div class="grow"><p>Harbour</p><p class="hint">Added by Olivia, 12 November. Reads 3 channels.</p></div>
          <button class="btn quiet">Channels</button>
          <button class="btn danger">Remove bot</button>
        </li>
        <li>
          {@render tile('Rota')}
          <div class="grow"><p>Rota</p><p class="hint">Added by Gus, 2 December. Reads 1 channel. Not connected since Friday.</p></div>
          <button class="btn quiet">Channels</button>
          <button class="btn danger">Remove bot</button>
        </li>
      </ul>
      <div class="row"><button class="btn primary"><Icon name="plus" /> Add a bot</button></div>
    </div>
  </div>
</section>

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: var(--s3);
    width: 100%;
    max-width: 960px;
    margin: 0 auto;
  }

  h2 {
    font-size: var(--fs-s);
    color: var(--text-3);
  }

  h2:not(:first-child) {
    margin-top: var(--s4);
  }

  p,
  dl,
  dd,
  figure,
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .large {
    font-size: var(--fs-l);
  }

  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s3);
  }

  .row.top {
    align-items: flex-start;
    gap: var(--s5);
  }

  /* The bot itself: a square where a person is a disc, in the tone of a control, with no
     colour of its own. Shape is not a theme's to change, so it reads in every theme. */
  .bot {
    display: inline-grid;
    place-items: center;
    flex: none;
    border-radius: var(--radius-s);
    background: var(--fill-hover);
    color: var(--text-2);
    font-family: var(--mono);
    font-weight: var(--w-strong);
    user-select: none;
  }

  .bot.small {
    border-radius: var(--radius-xs);
  }

  .window {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 232px;
    overflow: hidden;
    border-radius: var(--radius);
    background: var(--surface);
    box-shadow: 0 0 0 1px var(--ring);
  }

  .main {
    display: flex;
    flex-direction: column;
    padding-bottom: var(--s4);
  }

  .bar {
    display: flex;
    align-items: center;
    gap: var(--s2);
    padding: var(--s3) var(--s5);
    color: var(--text-2);
  }

  .bar .hint {
    margin-left: var(--s2);
  }

  /* Rows as Chat.svelte lays them out. */
  .msg {
    position: relative;
    display: flex;
    column-gap: var(--s4);
    padding: 2px var(--s5);
    transition: background var(--dur) var(--ease);
  }

  .msg.head {
    margin-top: var(--s4);
  }

  .msg:hover {
    background: var(--surface-side);
  }

  .gutter {
    display: flex;
    flex: none;
    width: 36px;
    justify-content: center;
    padding-top: 2px;
  }

  .body {
    flex: 1;
    min-width: 0;
  }

  .meta {
    display: flex;
    align-items: baseline;
    gap: var(--s2);
  }

  .author {
    font-weight: var(--w-strong);
  }

  /* A bot's name stands a tone back from a person's. */
  .author.by-bot {
    color: var(--text-2);
  }

  time,
  .kind {
    font-size: var(--fs-s);
    color: var(--text-3);
  }

  .msg.ran {
    margin-top: var(--s3);
    align-items: center;
    font-size: var(--fs-s);
    color: var(--text-3);
  }

  .msg.ran .gutter {
    padding: 0;
  }

  .msg.ran .mono {
    color: var(--text-2);
  }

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

  .well.wide {
    width: 100%;
    margin: 0;
  }

  .well div {
    display: flex;
    justify-content: space-between;
    gap: var(--s4);
  }

  .well dt {
    color: var(--text-3);
  }

  .well dd {
    color: var(--text);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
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

  /* Buttons ride the bottom edge of their message, where reactions ride: the row ends at their
     middle. A reaction is a pill; something to press is a rectangle. */
  .msg.acts {
    margin-bottom: calc(var(--h-small) / 2);
    padding-bottom: 0;
  }

  .presses {
    position: relative;
    display: flex;
    flex-wrap: wrap;
    gap: var(--s2);
    margin-top: var(--s2);
    margin-bottom: calc(var(--h-small) / -2);
  }

  .presses.still {
    margin: 0;
  }

  .press {
    display: inline-flex;
    align-items: center;
    gap: var(--s2);
    height: var(--h-small);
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

  .press:hover:not(:disabled) {
    background: var(--fill-hover);
  }

  .press.danger {
    color: var(--danger);
  }

  .press:disabled {
    color: var(--text-3);
  }

  /* Pressed by you, like a reaction of yours. */
  .press[aria-pressed='true'] {
    background: color-mix(in srgb, var(--accent) 16%, var(--fill));
    outline-color: var(--accent);
  }

  .press .breath {
    background: var(--accent);
  }

  .choice {
    display: grid;
    gap: var(--s1);
    width: 240px;
    max-width: 100%;
    margin: var(--s2) 0;
  }

  .write {
    padding: var(--s5) var(--s5) 0;
  }

  .composer {
    position: relative;
    display: flex;
    align-items: center;
    gap: var(--s2);
    min-height: var(--h-control);
    padding: var(--s2) var(--s2) var(--s2) var(--s4);
    border-radius: var(--radius);
    background: var(--fill);
  }

  .composer .icon-btn,
  .composer .end {
    margin-left: auto;
  }

  .placeholder {
    color: var(--text-3);
  }

  .caret {
    width: 1px;
    height: 1.2em;
    margin-left: calc(var(--s2) * -1);
    background: var(--accent);
  }

  .members {
    display: flex;
    flex-direction: column;
    gap: var(--s3);
    padding: var(--s3) var(--s2) var(--s4);
    background: var(--surface-side);
  }

  .members > .label {
    padding-left: var(--s2);
  }

  .member {
    display: flex;
    align-items: center;
    gap: var(--s3);
    height: var(--h-control);
    padding: 0 var(--s2);
    border-radius: var(--radius-s);
    color: var(--text-2);
  }

  .member.away {
    color: var(--text-3);
  }

  .member.fold {
    gap: var(--s2);
    height: var(--h-icon);
    font-size: var(--fs-s);
    color: var(--text-3);
  }

  .chev {
    display: inline-block;
    transform: rotate(90deg);
  }

  .role {
    margin-left: auto;
    font-size: var(--fs-s);
    color: var(--text-3);
    white-space: nowrap;
  }

  .bots {
    margin-top: auto;
  }

  .states {
    display: grid;
    grid-template-columns: repeat(5, minmax(0, 1fr));
    gap: var(--s4);
  }

  figure {
    display: flex;
    flex-direction: column;
    gap: var(--s2);
  }

  .states figure {
    padding: var(--s3);
    border-radius: var(--radius);
    background: var(--surface);
  }

  .states figcaption {
    margin-top: auto;
  }

  .cmd {
    flex: 1;
    min-width: 280px;
    justify-content: flex-end;
  }

  .palette {
    display: grid;
    padding: var(--s2);
  }

  .palette .menu-item[aria-selected='true'] {
    background: var(--fill-hover);
    color: var(--text);
  }

  .palette .name {
    color: var(--text);
  }

  .palette .what {
    margin-left: auto;
  }

  .group {
    display: flex;
    align-items: center;
    gap: var(--s2);
    padding: var(--s2) var(--s3) var(--s1);
    font-size: var(--fs-s);
    color: var(--text-3);
  }

  .composer.filled {
    flex-wrap: wrap;
    padding-left: var(--s3);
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
    width: 96px;
    min-height: var(--h-small);
    padding: 0 var(--s2);
    background: transparent;
  }

  .card {
    display: grid;
    gap: var(--s3);
    width: 300px;
    padding: var(--s4);
  }

  .who {
    display: flex;
    align-items: center;
    gap: var(--s4);
  }

  .list {
    display: grid;
    gap: var(--s1);
  }

  .list li {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: var(--s3);
  }

  .settings {
    flex: 1;
    min-width: 320px;
    display: grid;
    gap: var(--s3);
    padding: var(--s5);
    border-radius: var(--radius);
    background: var(--surface);
  }

  .list.rows {
    gap: var(--s3);
  }

  .list.rows li {
    align-items: center;
    justify-content: flex-start;
  }

  .grow {
    flex: 1;
    min-width: 0;
  }

  @media (max-width: 760px) {
    .window {
      grid-template-columns: minmax(0, 1fr);
    }

    .members {
      display: none;
    }

    .states {
      grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    }
  }
</style>
