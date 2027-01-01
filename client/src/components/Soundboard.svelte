<script lang="ts">
  import { dismissable } from '../lib/actions';
  import { app } from '../lib/app.svelte';
  import { bodyUpTo, sha256Hex } from '../lib/files';
  import { t } from '../lib/i18n.svelte';
  import { limitOf, type Role, type Sound } from '../lib/protocol';
  import type { ServerConn } from '../lib/server.svelte';
  import { MAX_LOCAL_SOUND, type LocalSound } from '../lib/sounds.svelte';
  import { cleanName, nameError } from '../lib/util';
  import Icon from './Icon.svelte';
  import { cssColour, inkOn } from '../lib/colour';

  // `anchor` is the voice controls the board is placed by, `opener` the button in them that opens it.
  let {
    conn,
    anchor,
    opener,
    onclose,
  }: { conn: ServerConn; anchor?: HTMLElement; opener?: HTMLElement; onclose: () => void } = $props();

  const voice = app.voice;
  const mine = $derived(app.sounds.list);
  const slots = $derived(conn.soundSlots);
  const board = $derived(conn.soundboard);
  const canPlay = $derived(voice.canPlay && voice.conn === conn);
  /** Characters the name of a server sound may have, as the server says. */
  const nameLimit = $derived(limitOf(conn.info, 'name'));

  // New buttons take the next of these, so a fresh board is not all one colour.
  const COLORS = ['#b4553d', '#c08a2e', '#5f7a3a', '#3f7d74', '#44689c', '#7a5a9c', '#a14a78', '#6b6257'];
  const nextColor = (count: number) => COLORS[count % COLORS.length];

  // A small panel beside the voice controls, placed once from where those
  // controls are. A press anywhere else or Escape puts it away.
  let place = $state('left: 8px; bottom: 8px');
  $effect(() => {
    const panel = anchor?.getBoundingClientRect();
    if (!panel) return;
    const width = Math.min(360, innerWidth - 16);
    const beside = panel.right + 12 + width <= innerWidth - 8;
    // Beside the controls where there is room, above them on a narrow screen.
    place = beside
      ? `left: ${panel.right + 12}px; bottom: ${Math.max(8, innerHeight - panel.bottom)}px`
      : `left: ${Math.max(8, Math.min(panel.left, innerWidth - width - 8))}px; bottom: ${innerHeight - panel.top + 8}px`;
  });

  // A dialog opened from the keyboard takes its place: Escape is then the dialog's.
  $effect(() => {
    if (app.dialog) onclose();
  });

  let editing = $state(false);
  /** The button whose name, colour and role are being changed. */
  let open = $state<string | null>(null);
  let problem = $state<string | null>(null);
  let myFile = $state<HTMLInputElement>();
  let serverFile = $state<HTMLInputElement>();

  const mineKey = (s: LocalSound) => `mine:${s.id}`;
  const serverKey = (s: Sound) => `server:${s.file}`;

  function press(key: string, load: () => Promise<ArrayBuffer>) {
    if (editing) open = open === key ? null : key;
    else void voice.playSound(key, load);
  }

  const fetchSound = (s: Sound) => async () => {
    const response = await fetch(`${conn.base}/api/file/${s.file}`);
    const bytes = response.ok ? await bodyUpTo(response, MAX_LOCAL_SOUND) : null;
    // The same key is the same sound on every server, so no server says what another's button plays.
    if (!bytes || (await sha256Hex(bytes as BufferSource)) !== s.file) throw new Error('not this sound');
    return bytes.buffer as ArrayBuffer;
  };

  async function addMine(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = '';
    if (file) await app.sounds.add(file, nextColor(mine.length));
  }

  function changeMine(s: LocalSound, change: Partial<LocalSound>) {
    void app.sounds.put({ ...s, ...change });
  }

  // Delete asks first, in place, as the native client does: a sound for everyone is gone for them all.
  let asking = $state<string | null>(null);

  function removeMine(s: LocalSound) {
    voice.forgetSound(mineKey(s));
    open = null;
    void app.sounds.remove(s.id);
  }

  function addServer(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = '';
    if (!file) return;
    const [maxBytes] = conn.pictureLimits;
    if (file.size > maxBytes) {
      problem = t('people.sound.serverTooLarge', { kb: Math.floor(maxBytes / 1024) });
      return;
    }
    problem = null;
    const reader = new FileReader();
    reader.onload = () => {
      // Named after its file, as far as that is a name the server takes; it can be renamed.
      const given = cleanName([...cleanName(file.name.replace(/\.[^.]*$/, ''))].slice(0, nameLimit).join(''));
      const name = nameError(given, nameLimit) ? t('people.sound.defaultName') : given;
      conn.addSound(name, nextColor(board.sounds.length), 'member', String(reader.result));
    };
    reader.readAsDataURL(file);
  }

  function changeServer(s: Sound, change: Partial<Sound>) {
    const next = { ...s, ...change };
    problem = null;
    if (change.name !== undefined) {
      // What the server would refuse in a new name is said here and not sent.
      next.name = cleanName(change.name);
      problem = nameError(next.name, nameLimit);
    }
    if (!problem) conn.updateSound(s.id, next.name, next.color, next.role);
  }

  function removeServer(s: Sound) {
    voice.forgetSound(serverKey(s));
    open = null;
    conn.deleteSound(s.id);
  }
</script>

{#snippet remove(key: string, ask: string, go: () => void)}
  {#if asking === key}
    <span class="ask" role="alert">{ask}</span>
    <button class="btn" onclick={() => (asking = null)}>{t('common.cancel')}</button>
    <button class="btn danger" data-testid="sound-delete-yes" onclick={() => ((asking = null), go())}>{t('common.delete')}</button>
  {:else}
    <button class="btn danger" data-testid="sound-delete" onclick={() => (asking = key)}>{t('common.delete')}</button>
  {/if}
{/snippet}

<aside
  class="board popover"
  style={place}
  aria-label={t('people.soundboard')}
  data-testid="soundboard"
  use:dismissable={{ close: onclose, opener }}
>
  <div class="top">
    <h2>{t('people.soundboard')}</h2>
    <label class="volume">
      <Icon name="speaker" size={16} />
      <input
        type="range"
        min="0"
        max="100"
        aria-label={t('people.soundboardVolume')}
        value={Math.round(app.settings.data.soundVolume * 100)}
        oninput={(e) => voice.setSoundVolume(Number(e.currentTarget.value) / 100)}
      />
    </label>
    <button class="btn" class:primary={editing} data-testid="sound-edit" onclick={() => ((editing = !editing), (open = null))}>
      {editing ? t('common.done') : t('common.edit')}
    </button>
    <button class="icon-btn" data-testid="sound-close" aria-label={t('people.closeSoundboard')} onclick={onclose}>
      <Icon name="x" size={16} />
    </button>
  </div>
  {#if !canPlay}
    <p class="hint" data-testid="sound-idle">
      {voice.conn === conn && voice.silenced
        ? t('people.sound.silenced')
        : voice.conn === conn && voice.active && !voice.canPlay
          ? t('people.sound.noMix')
          : t('people.sound.join')}
    </p>
  {:else if conn.channel(voice.channelId)}
    <!-- Who hears it, before a press plays it to them. -->
    <p class="hint truncate" data-testid="sound-plays-to">{t('people.sound.playsTo', { channel: conn.channel(voice.channelId)!.name })}</p>
  {/if}
  {#if problem ?? app.sounds.error}<p class="error-text" role="alert">{problem ?? app.sounds.error}</p>{/if}

  <div class="areas">
    <section aria-label={t('people.mySounds')}>
      <h3>{t('people.mine')} <span class="hint">{t('people.sound.count', { shown: Math.min(mine.length, slots), total: slots })}</span></h3>
      <div class="pads">
        {#each mine as s, i (s.id)}
          {@const key = mineKey(s)}
          <button
            class="pad"
            class:on={voice.playing === key}
            class:open={open === key}
            style:--c={cssColour(s.color)}
            style:--ink={inkOn(s.color)}
            class:pale={inkOn(s.color) === '#1a1a1a'}
            data-testid="sound-mine"
            aria-pressed={voice.playing === key}
            disabled={!editing && (!canPlay || i >= slots)}
            title={i >= slots ? t('people.sound.fewerSlots') : s.name}
            onclick={() => press(key, () => s.file.arrayBuffer())}
          >
            <span class="truncate">{s.name}</span>
          </button>
        {/each}
        {#if mine.length < slots}
          <button class="pad add" data-testid="sound-add-mine" aria-label={t('people.sound.addMine')} onclick={() => myFile?.click()}>
            <Icon name="plus" />
          </button>
        {/if}
      </div>
      {#if slots === 0 && mine.length === 0}
        <p class="hint">{t('people.sound.noOwn')}</p>
      {:else}
        <p class="hint">{t('people.sound.localOnly')}</p>
      {/if}
      {#each mine as s (s.id)}
        {#if open === mineKey(s)}
          <div class="editor">
            <input
              class="input"
              aria-label={t('common.name')}
              maxlength="32"
              value={s.name}
              onchange={(e) => changeMine(s, { name: e.currentTarget.value.trim() || s.name })}
            />
            <input type="color" aria-label={t('people.sound.colour')} value={s.color} onchange={(e) => changeMine(s, { color: e.currentTarget.value })} />
            {@render remove(mineKey(s), t('people.sound.deleteOwnAsk'), () => removeMine(s))}
          </div>
        {/if}
      {/each}
      <input bind:this={myFile} type="file" accept="audio/*" hidden data-testid="sound-file-mine" onchange={addMine} />
    </section>

    <section aria-label={t('people.serverSounds')}>
      <h3>{t('people.server')}</h3>
      <div class="pads">
        {#each board.sounds as s (s.id)}
          {@const key = serverKey(s)}
          <button
            class="pad"
            class:on={voice.playing === key}
            class:open={open === key}
            style:--c={cssColour(s.color) ?? COLORS[7]}
            style:--ink={inkOn(s.color) ?? inkOn(COLORS[7])}
            class:pale={inkOn(s.color) === '#1a1a1a'}
            data-testid="sound-server"
            aria-pressed={voice.playing === key}
            disabled={editing ? !conn.canManage : !canPlay}
            title={s.name}
            onclick={() => press(key, fetchSound(s))}
          >
            <span class="truncate">{s.name}</span>
          </button>
        {/each}
        {#if conn.canManage}
          <button class="pad add" data-testid="sound-add-server" aria-label={t('people.sound.addServer')} onclick={() => serverFile?.click()}>
            <Icon name="plus" />
          </button>
        {/if}
      </div>
      {#if board.sounds.length === 0 && !conn.canManage}
        <p class="hint">{t('people.sound.noneForRole')}</p>
      {/if}
      {#each board.sounds as s (s.id)}
        {#if open === serverKey(s) && conn.canManage}
          <div class="editor">
            <input
              class="input"
              aria-label={t('common.name')}
              maxlength={nameLimit}
              value={s.name}
              onchange={(e) => changeServer(s, { name: e.currentTarget.value })}
            />
            <input
              type="color"
              aria-label={t('people.sound.colour')}
              value={s.color ?? COLORS[7]}
              onchange={(e) => changeServer(s, { color: e.currentTarget.value })}
            />
            <select
              class="select"
              aria-label={t('people.sound.whoMayPlay')}
              data-testid="sound-role"
              value={s.role}
              onchange={(e) => changeServer(s, { role: e.currentTarget.value as Role })}
            >
              <option value="member">{t('people.sound.everyone')}</option>
              <option value="mod">{t('people.sound.modsUp')}</option>
              <option value="admin">{t('people.sound.admins')}</option>
            </select>
            {@render remove(serverKey(s), t('people.sound.deleteAsk'), () => removeServer(s))}
          </div>
        {/if}
      {/each}
      <input bind:this={serverFile} type="file" accept="audio/*" hidden data-testid="sound-file-server" onchange={addServer} />
    </section>
  </div>

</aside>

<style>
  .board {
    position: fixed;
    z-index: var(--z-panel);
    width: min(360px, calc(100vw - 16px));
    max-height: min(70dvh, 560px);
    overflow: hidden auto;
    display: grid;
    /* One column no wider than the panel, whatever a row would like to be. */
    grid-template-columns: minmax(0, 1fr);
    gap: var(--s3);
    padding: var(--s3) var(--s4) var(--s4);
    background: var(--surface);
    animation: settle var(--dur) var(--ease);
  }

  .top {
    display: flex;
    align-items: center;
    gap: var(--s2);
  }

  h2 {
    font-size: var(--fs-m);
    color: var(--text);
  }

  .volume {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: var(--s2);
    color: var(--text-2);
  }

  .volume input {
    flex: 1;
    min-width: 0;
    accent-color: var(--accent);
  }

  .areas {
    display: grid;
    gap: var(--s4);
  }

  section {
    display: grid;
    gap: var(--s2);
    align-content: start;
    min-width: 0;
  }

  h3 {
    font-size: var(--fs-m);
    color: var(--text);
  }

  .pads {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(72px, 1fr));
    gap: var(--s2);
  }

  .pad {
    display: grid;
    place-items: center;
    min-width: 0;
    height: 44px;
    padding: 0 var(--s2);
    border-radius: var(--radius-s);
    background: var(--c);
    /* Dark on a pale colour, white on a deep one; the shadow only under white. */
    color: var(--ink, var(--on-media));
    font-size: var(--fs-s);
    font-weight: var(--w-strong);
    text-shadow: 0 1px 2px var(--media-veil);
    outline: 2px solid transparent;
    outline-offset: 2px;
    transition:
      filter var(--dur) var(--ease),
      outline-color var(--dur) var(--ease);
  }

  .pad.pale {
    text-shadow: none;
  }

  .pad:hover:not(:disabled) {
    filter: brightness(1.12);
  }

  .pad:disabled {
    opacity: 0.45;
  }

  .pad.on,
  .pad.open {
    outline-color: var(--text);
  }

  .pad.on {
    filter: brightness(1.25);
  }

  .pad.add {
    background: var(--fill);
    color: var(--text-2);
    text-shadow: none;
  }

  .editor {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-end;
    gap: var(--s2);
  }

  .ask {
    flex-basis: 100%;
    color: var(--text);
  }

  .editor .input {
    flex: 1;
    min-width: 0;
  }

  .editor input[type='color'] {
    width: 40px;
    height: var(--h-control);
    padding: 0;
    border: 0;
    background: none;
  }

</style>
