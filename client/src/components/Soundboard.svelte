<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { rankOf, type Role, type Sound } from '../lib/protocol';
  import type { ServerConn } from '../lib/server.svelte';
  import type { LocalSound } from '../lib/sounds.svelte';
  import Icon from './Icon.svelte';

  let { conn, onclose }: { conn: ServerConn; onclose: () => void } = $props();

  const voice = app.voice;
  const mine = $derived(app.sounds.list);
  const slots = $derived(conn.soundSlots);
  const board = $derived(conn.soundboard);
  const isAdmin = $derived(rankOf(conn.me?.role ?? 'member') >= 2);
  const isOwner = $derived(conn.me?.role === 'owner');
  const canPlay = $derived(voice.canPlay && voice.conn === conn);

  // New buttons take the next of these, so a fresh board is not all one colour.
  const COLORS = ['#b4553d', '#c08a2e', '#5f7a3a', '#3f7d74', '#44689c', '#7a5a9c', '#a14a78', '#6b6257'];
  const nextColor = (count: number) => COLORS[count % COLORS.length];

  // A small panel beside the voice controls: it stays open while one chats,
  // and is placed once from where those controls are.
  let place = $state('left: 8px; bottom: 8px');
  $effect(() => {
    const panel = document.querySelector('[data-testid="voice-panel"]')?.getBoundingClientRect();
    if (!panel) return;
    const width = Math.min(360, innerWidth - 16);
    const beside = panel.right + 12 + width <= innerWidth - 8;
    // Beside the controls where there is room, above them on a narrow screen.
    place = beside
      ? `left: ${panel.right + 12}px; bottom: ${Math.max(8, innerHeight - panel.bottom)}px`
      : `left: ${Math.max(8, Math.min(panel.left, innerWidth - width - 8))}px; bottom: ${innerHeight - panel.top + 8}px`;
  });

  function onKey(e: KeyboardEvent) {
    if (e.key === 'Escape' && !app.dialog) onclose();
  }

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
    if (!response.ok) throw new Error('gone');
    return response.arrayBuffer();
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
      problem = `A sound on the server may be at most ${Math.floor(maxBytes / 1024)} KB.`;
      return;
    }
    problem = null;
    const reader = new FileReader();
    reader.onload = () => {
      const name = file.name.replace(/\.[^.]*$/, '').slice(0, 32) || 'Sound';
      conn.addSound(name, nextColor(board.sounds.length), 'member', String(reader.result));
    };
    reader.readAsDataURL(file);
  }

  function changeServer(s: Sound, change: Partial<Sound>) {
    const next = { ...s, ...change };
    if (next.name.trim()) conn.updateSound(s.id, next.name.trim(), next.color, next.role);
  }

  function removeServer(s: Sound) {
    voice.forgetSound(serverKey(s));
    open = null;
    conn.deleteSound(s.id);
  }

  function setSlots(role: 'member' | 'mod' | 'admin', value: string) {
    const n = Math.min(64, Math.max(0, Math.round(Number(value)) || 0));
    conn.setSoundSlots({ ...board.slots, [role]: n });
  }
</script>

<svelte:window onkeydown={onKey} />

<aside class="board popover" style={place} aria-label="Soundboard" data-testid="soundboard">
  <div class="top">
    <h2>Soundboard</h2>
    <label class="volume">
      <Icon name="speaker" size={16} />
      <input
        type="range"
        min="0"
        max="100"
        aria-label="Soundboard volume"
        value={Math.round(app.settings.data.soundVolume * 100)}
        oninput={(e) => voice.setSoundVolume(Number(e.currentTarget.value) / 100)}
      />
    </label>
    <button class="btn" class:primary={editing} data-testid="sound-edit" onclick={() => ((editing = !editing), (open = null))}>
      {editing ? 'Done' : 'Edit'}
    </button>
    <button class="icon-btn" data-testid="sound-close" aria-label="Close the soundboard" onclick={onclose}>
      <Icon name="x" size={16} />
    </button>
  </div>
  {#if !canPlay}
    <p class="hint" data-testid="sound-idle">
      {voice.conn === conn && voice.active && !voice.canPlay
        ? 'This browser cannot mix sounds into your voice.'
        : 'Join a voice channel here to play sounds. The others hear them like your voice.'}
    </p>
  {/if}
  {#if problem ?? app.sounds.error}<p class="error-text" role="alert">{problem ?? app.sounds.error}</p>{/if}

  <div class="areas">
    <section aria-label="My sounds">
      <h3>Mine <span class="hint">{Math.min(mine.length, slots)} of {slots}</span></h3>
      <div class="pads">
        {#each mine as s, i (s.id)}
          {@const key = mineKey(s)}
          <button
            class="pad"
            class:on={voice.playing === key}
            class:open={open === key}
            style:--c={s.color}
            data-testid="sound-mine"
            aria-pressed={voice.playing === key}
            disabled={!editing && (!canPlay || i >= slots)}
            title={i >= slots ? 'Your role keeps fewer sounds here' : s.name}
            onclick={() => press(key, () => s.file.arrayBuffer())}
          >
            <span class="truncate">{s.name}</span>
          </button>
        {/each}
        {#if mine.length < slots}
          <button class="pad add" data-testid="sound-add-mine" aria-label="Add a sound of mine" onclick={() => myFile?.click()}>
            <Icon name="plus" />
          </button>
        {/if}
      </div>
      {#if slots === 0 && mine.length === 0}
        <p class="hint">Your role keeps no sounds of its own on this server.</p>
      {:else}
        <p class="hint">Your own sounds stay in this browser.</p>
      {/if}
      {#each mine as s (s.id)}
        {#if open === mineKey(s)}
          <div class="editor">
            <input
              class="input"
              aria-label="Name"
              maxlength="32"
              value={s.name}
              onchange={(e) => changeMine(s, { name: e.currentTarget.value.trim() || s.name })}
            />
            <input type="color" aria-label="Colour" value={s.color} onchange={(e) => changeMine(s, { color: e.currentTarget.value })} />
            <button class="btn danger" onclick={() => removeMine(s)}>Delete</button>
          </div>
        {/if}
      {/each}
      <input bind:this={myFile} type="file" accept="audio/*" hidden data-testid="sound-file-mine" onchange={addMine} />
    </section>

    <section aria-label="Server sounds">
      <h3>Server</h3>
      <div class="pads">
        {#each board.sounds as s (s.id)}
          {@const key = serverKey(s)}
          <button
            class="pad"
            class:on={voice.playing === key}
            class:open={open === key}
            style:--c={s.color ?? COLORS[7]}
            data-testid="sound-server"
            aria-pressed={voice.playing === key}
            disabled={editing ? !isAdmin : !canPlay}
            title={s.name}
            onclick={() => press(key, fetchSound(s))}
          >
            <span class="truncate">{s.name}</span>
          </button>
        {/each}
        {#if isAdmin}
          <button class="pad add" data-testid="sound-add-server" aria-label="Add a server sound" onclick={() => serverFile?.click()}>
            <Icon name="plus" />
          </button>
        {/if}
      </div>
      {#if board.sounds.length === 0 && !isAdmin}
        <p class="hint">No sounds for your role yet.</p>
      {/if}
      {#each board.sounds as s (s.id)}
        {#if open === serverKey(s) && isAdmin}
          <div class="editor">
            <input
              class="input"
              aria-label="Name"
              maxlength="32"
              value={s.name}
              onchange={(e) => changeServer(s, { name: e.currentTarget.value })}
            />
            <input
              type="color"
              aria-label="Colour"
              value={s.color ?? COLORS[7]}
              onchange={(e) => changeServer(s, { color: e.currentTarget.value })}
            />
            <select
              class="select"
              aria-label="Who may play it"
              data-testid="sound-role"
              value={s.role}
              onchange={(e) => changeServer(s, { role: e.currentTarget.value as Role })}
            >
              <option value="member">Everyone</option>
              <option value="mod">Moderators and up</option>
              <option value="admin">Admins</option>
            </select>
            <button class="btn danger" onclick={() => removeServer(s)}>Delete</button>
          </div>
        {/if}
      {/each}
      <input bind:this={serverFile} type="file" accept="audio/*" hidden data-testid="sound-file-server" onchange={addServer} />
    </section>
  </div>

  {#if isOwner && editing}
    <section class="slots" aria-label="Sounds of their own per role">
      <h3>Own sounds per role</h3>
      <div class="editor">
        {#each [['member', 'Members'], ['mod', 'Moderators'], ['admin', 'Admins']] as const as [role, label] (role)}
          <label class="field">
            <span class="label">{label}</span>
            <input
              class="input"
              type="number"
              min="0"
              max="64"
              data-testid="sound-slots-{role}"
              value={board.slots[role]}
              onchange={(e) => setSlots(role, e.currentTarget.value)}
            />
          </label>
        {/each}
      </div>
    </section>
  {/if}
</aside>

<style>
  .board {
    position: fixed;
    z-index: 40;
    width: min(360px, calc(100vw - 16px));
    max-height: min(70dvh, 560px);
    overflow: hidden auto;
    display: grid;
    /* One column no wider than the panel, whatever a row would like to be. */
    grid-template-columns: minmax(0, 1fr);
    gap: var(--s3);
    padding: var(--s3) var(--s4) var(--s4);
    background: var(--bg-2);
    animation: settle 0.14s var(--ease);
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
    color: #fff;
    font-size: var(--fs-s);
    font-weight: 500;
    text-shadow: 0 1px 2px rgb(0 0 0 / 0.45);
    outline: 2px solid transparent;
    outline-offset: 2px;
    transition:
      filter 0.14s var(--ease),
      outline-color 0.14s var(--ease);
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
    background: var(--bg-3);
    color: var(--text-2);
    text-shadow: none;
  }

  .editor {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-end;
    gap: var(--s2);
  }

  .editor .input {
    flex: 1;
    min-width: 0;
  }

  .editor input[type='color'] {
    width: 40px;
    height: 40px;
    padding: 0;
    border: 0;
    background: none;
  }

  .slots .field {
    flex: 1;
  }
</style>
