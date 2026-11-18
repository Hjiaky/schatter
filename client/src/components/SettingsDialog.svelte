<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { exportIdentity } from '../lib/identity';
  import { type DesktopKey, MAX_NAME_LEN } from '../lib/protocol';
  import { GATE_MAX_DB, GATE_MIN_DB, SCREEN_MBIT, type ScreenFps, keyLabel } from '../lib/settings.svelte';
  import { shareDetail } from '../lib/voice.svelte';
  import { THEMES, accentNow } from '../lib/themes';
  import { copyText, formatBytes, shortId } from '../lib/util';
  import Avatar from './Avatar.svelte';
  import Modal from './Modal.svelte';
  import ShareSound from './ShareSound.svelte';

  let { onclose }: { onclose: () => void } = $props();

  const voice = app.voice;
  const s = app.settings.data;

  let name = $state(app.identity.name);
  let copied = $state(false);
  let importError = $state<string | null>(null);
  let imported = $state(false);
  let devices = $state<MediaDeviceInfo[]>([]);
  let capturing = $state(false);
  const desktop = window.schatterDesktop;
  let capturingDesktop = $state<DesktopKey | null>(null);
  let taken = $state<DesktopKey | null>(null);
  let notUsable = $state<DesktopKey | null>(null);
  let fileInput = $state<HTMLInputElement>();

  /** Where a level in dBFS sits on the meter, in percent. */
  const onMeter = (db: number) =>
    Math.min(100, Math.max(0, ((db - GATE_MIN_DB) / (GATE_MAX_DB - GATE_MIN_DB)) * 100));
  const micLive = $derived(voice.micLevel !== null);

  // The test ends with the dialog; a call goes on.
  $effect(() => () => {
    voice.stopTest();
    voice.setMonitoring(false);
  });

  const nameChanged = $derived(name.trim() !== '' && name.trim() !== app.identity.name);

  $effect(() => {
    void voice.status; // device labels become available once the microphone was granted
    void voice.listInputs().then((list) => (devices = list));
  });

  let notifyDenied = $state(false);

  // The page follows these two settings by itself (App.svelte); here they are only stored.
  const maxChroma = window.schatterTheme?.maxChroma ?? 0.15;
  const hues = Array.from({ length: 13 }, (_, i) => i * 30);

  function pickTheme(id: string) {
    s.theme = id;
    app.settings.save();
  }

  // An accent of one's own starts where the theme's is, so switching it on changes nothing yet.
  function toggleAccent(on: boolean) {
    s.accent = on ? accentNow() : null;
    app.settings.save();
  }

  // Asked for only here, when the user switches it on; never on load.
  async function toggleNotifications() {
    if (s.notifications && !window.schatterDesktop && typeof Notification !== 'undefined' && Notification.permission !== 'granted') {
      const answer = await Notification.requestPermission();
      notifyDenied = answer !== 'granted';
      if (notifyDenied) s.notifications = false;
    }
    changed(false);
  }

  let pictureInput = $state<HTMLInputElement>();
  let pictureError = $state<string | null>(null);

  async function choosePicture(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = '';
    if (!file) return;
    try {
      pictureError = null;
      await app.setAvatar(file);
    } catch (err) {
      pictureError = (err as Error).message;
    }
  }

  function saveName(e: SubmitEvent) {
    e.preventDefault();
    if (app.setName(name)) name = app.identity.name;
  }

  async function copyKey() {
    copied = await copyText(app.identity.pub);
  }

  function doExport() {
    const blob = new Blob([exportIdentity(app.identity)], { type: 'application/json' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = `schatter-identity-${app.identity.pub.slice(0, 8)}.json`;
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  }

  async function doImport(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = '';
    if (!file) return;
    importError = null;
    imported = false;
    try {
      app.importIdentity(await file.text());
      name = app.identity.name;
      imported = true;
    } catch (err) {
      importError = (err as Error).message;
    }
  }

  function changed(reacquire: boolean) {
    app.settings.save();
    if (reacquire) void voice.refreshInput();
    else voice.applyGate();
  }

  const mbit = $derived((voice.screenProfile.maxBitrate / 1_000_000).toLocaleString(undefined, { maximumFractionDigits: 1 }));
  /** The frame rate of the kind of share that is picked. */
  const screenFps = $derived(voice.screenProfile.fps);

  function fpsChanged(e: Event) {
    const fps = Number((e.currentTarget as HTMLSelectElement).value) as ScreenFps;
    if (app.settings.data.screenHint === 'motion') app.settings.data.screenGameFps = fps;
    else app.settings.data.screenFps = fps;
    screenChanged();
  }

  /** Linux desktop app: video encoding on the graphics card, which has to be asked for there. */
  let gpu = $state(desktop?.gpuEncoding?.() ?? null);

  async function setGpu(on: boolean) {
    if (!desktop?.setGpuEncoding || !gpu) return;
    if (await desktop.setGpuEncoding(on)) gpu = { ...gpu, on };
  }

  function screenChanged() {
    app.settings.save();
    void voice.applyScreenSettings();
  }

  /**
   * "Control+Alt+M" from a key press. The letter is what the key says (e.key), so on a German
   * keyboard the key labelled Y gives Y, not Z; unverified that the desktop then fires that same key.
   * Null while only modifiers are down, or for a key with no accelerator name or no Ctrl/Alt/Super.
   */
  function accelerator(e: KeyboardEvent): string | null {
    const fkey = /^F([1-9]|1\d|2[0-4])$/.test(e.code) ? e.code : null;
    const char = /^[a-z0-9]$/i.test(e.key) ? e.key.toUpperCase() : (e.code.match(/^(?:Key|Digit)(.)$/)?.[1] ?? null);
    const key = fkey ?? char;
    if (/^(Control|Shift|Alt|Meta)/.test(e.code)) return null;
    if (!key) return '';
    const mods = [e.ctrlKey && 'Control', e.altKey && 'Alt', e.metaKey && 'Super'].filter(Boolean);
    if (!mods.length && !fkey) return '';
    return [...mods, e.shiftKey && !(fkey && !mods.length) && 'Shift', key].filter(Boolean).join('+');
  }

  async function setDesktopKey(name: DesktopKey, key: string | null) {
    notUsable = taken = null;
    const next = { ...$state.snapshot(s.desktopKeys), [name]: key };
    const refused = await app.applyDesktopKeys(next);
    // Another key that stays refused is not this one's fault. If this one was refused, the key it had before (if any) stays registered.
    app.desktopKeysRefused = refused.filter((n) => n !== name);
    if (refused.includes(name)) {
      taken = name;
      return;
    }
    s.desktopKeys = next;
    app.settings.save();
  }

  function captureKey(e: KeyboardEvent) {
    if (capturingDesktop) {
      e.preventDefault();
      e.stopPropagation();
      const name = capturingDesktop;
      const key = e.key === 'Escape' ? null : accelerator(e);
      if (e.key === 'Escape') capturingDesktop = null;
      else if (key === '') {
        capturingDesktop = null;
        notUsable = name;
      } else if (key) {
        capturingDesktop = null;
        void setDesktopKey(name, key);
      }
      return;
    }
    if (!capturing) return;
    e.preventDefault();
    e.stopPropagation();
    capturing = false;
    if (e.key === 'Escape') return;
    s.pttKey = e.code;
    changed(false);
  }
</script>

<svelte:window onkeydowncapture={captureKey} />

<Modal title="Settings" {onclose} wide>
  <section>
    <h3>You</h3>
    <form class="line" onsubmit={saveName}>
      <label class="field grow">
        <span class="label">Name</span>
        <input
          class="input"
          data-testid="settings-name"
          bind:value={name}
          maxlength={MAX_NAME_LEN}
          autocomplete="nickname"
          spellcheck="false"
        />
      </label>
      {#if nameChanged}
        <button class="btn primary" data-testid="settings-name-save">Save</button>
      {/if}
    </form>
  </section>

  <section>
    <h3>Picture</h3>
    <div class="line picture">
      <Avatar id={app.identity.pub} name={app.identity.name} size={56} src={app.avatar ?? undefined} />
      <button class="btn" data-testid="avatar-choose" onclick={() => pictureInput?.click()}>Choose a picture</button>
      {#if app.avatar}
        <button class="btn quiet" data-testid="avatar-remove" onclick={() => app.setAvatar(null)}>Remove</button>
      {/if}
      <input
        bind:this={pictureInput}
        type="file"
        accept="image/png,image/jpeg,image/gif"
        hidden
        data-testid="avatar-file"
        onchange={choosePicture}
      />
    </div>
    <p class="hint">PNG, JPEG or GIF. Shown to the members of every server you are on.</p>
    <label class="check">
      <input type="checkbox" data-testid="faces-toggle" bind:checked={s.faces} onchange={() => changed(false)} />
      <span>People without a picture get a small face that talks, instead of their initials</span>
    </label>
    {#if pictureError}<p class="error-text" role="alert">{pictureError}</p>{/if}
    <label class="check">
      <input type="checkbox" data-testid="strip-location" bind:checked={s.stripLocation} onchange={() => changed(false)} />
      <span>Remove location data from photos before they are sent</span>
    </label>
  </section>

  <section>
    <h3>Appearance</h3>
    <div class="themes" role="radiogroup" aria-label="Theme">
      <button
        type="button"
        role="radio"
        class="theme"
        data-testid="theme-system"
        aria-checked={s.theme === 'system'}
        onclick={() => pickTheme('system')}
      >
        <span class="look split" aria-hidden="true">
          {#each ['moss-dark', 'moss-light'] as id (id)}
            <span class="half" data-theme={id}><i class="line"></i><i class="pill"></i></span>
          {/each}
        </span>
        <span class="truncate">Same as the system</span>
      </button>
      {#each THEMES as t (t.id)}
        <button
          type="button"
          role="radio"
          class="theme"
          data-testid="theme-{t.id}"
          aria-checked={s.theme === t.id}
          onclick={() => pickTheme(t.id)}
        >
          <span class="look" data-theme={t.id} aria-hidden="true">
            <b class="rail"></b><b class="side"></b>
            <span class="half"><i class="line"></i><i class="pill"></i></span>
          </span>
          <span class="truncate">{t.name}</span>
        </button>
      {/each}
    </div>
    <label class="check">
      <input
        type="checkbox"
        data-testid="accent-own"
        checked={s.accent !== null}
        onchange={(e) => toggleAccent(e.currentTarget.checked)}
      />
      <span>An accent colour of my own</span>
    </label>
    {#if s.accent}
      <div class="pair">
        <label class="field">
          <span class="label">Colour</span>
          <span class="spectrum" aria-hidden="true">
            {#each hues as h (h)}<i style:--hue={h}></i>{/each}
          </span>
          <input
            type="range"
            class="slider"
            data-testid="accent-hue"
            min="0"
            max="359"
            step="1"
            bind:value={s.accent.hue}
            oninput={() => app.settings.save()}
          />
        </label>
        <label class="field">
          <span class="label">Strength</span>
          <span class="spectrum" aria-hidden="true">
            {#each [0, 0.25, 0.5, 0.75, 1] as part (part)}<i class="own" style:--part={part * maxChroma}></i>{/each}
          </span>
          <input
            type="range"
            class="slider"
            data-testid="accent-chroma"
            min="0"
            max={maxChroma}
            step="0.005"
            bind:value={s.accent.chroma}
            oninput={() => app.settings.save()}
          />
        </label>
      </div>
      <p class="hint">The theme decides how light the accent is, so writing stays readable on it and next to it.</p>
    {/if}
  </section>

  <section>
    <h3>Identity</h3>
    <p class="hint">
      Your identity is a key on this device, the same on every server. Export it to use it elsewhere. Whoever
      holds the file can be you, so keep it safe.
    </p>
    <div class="line">
      <span class="mono key" title={app.identity.pub} data-testid="fingerprint">{shortId(app.identity.pub)}</span>
      <button class="btn quiet" onclick={copyKey}>{copied ? 'Copied' : 'Copy key'}</button>
      <button class="btn" data-testid="identity-export" onclick={doExport}>Export</button>
      <button class="btn" data-testid="identity-import" onclick={() => fileInput?.click()}>Import</button>
      <input
        bind:this={fileInput}
        type="file"
        accept="application/json,.json"
        hidden
        data-testid="identity-file"
        onchange={doImport}
      />
    </div>
    {#if importError}<p class="error-text" role="alert">{importError}</p>{/if}
    {#if imported}<p class="hint" role="status">Identity imported. Reconnecting as {app.identity.name}.</p>{/if}
  </section>

  {#if desktop}
    <section>
      <h3>Keys outside the window</h3>
      {#each [['mute', 'Mute'], ['deafen', 'Deafen']] as const as [name, label] (name)}
        <div class="line">
          <span class="grow">{label}</span>
          <button class="btn" data-testid="desktop-key-{name}" onclick={() => (capturingDesktop = name)}>
            {capturingDesktop === name ? 'Press a key' : (s.desktopKeys[name] ?? 'None')}
          </button>
          {#if s.desktopKeys[name]}
            <button class="btn quiet" onclick={() => setDesktopKey(name, null)}>None</button>
          {/if}
        </div>
        {#if taken === name || app.desktopKeysRefused.includes(name)}
          <p class="hint">This key is taken</p>
        {:else if notUsable === name}
          <p class="hint">This key cannot be used</p>
        {/if}
      {/each}
      <p class="hint">Work while another window has the focus. A key needs Ctrl, Alt or Super, unless it is F1 to F24. Only letters, digits and F-keys.</p>
    </section>
  {/if}

  <section>
    <h3>Voice</h3>
    {#if !voice.supported}
      <p class="hint">
        {window.isSecureContext
          ? 'This browser does not support voice.'
          : 'Voice needs a secure connection. Open this server over HTTPS to use the microphone.'}
      </p>
    {/if}
    <label class="field">
      <span class="label">Microphone</span>
      <select class="select" bind:value={s.inputDevice} onchange={() => changed(true)}>
        <option value="">System default</option>
        {#each devices as d, i (d.deviceId || i)}
          {#if d.deviceId && d.deviceId !== 'default'}
            <option value={d.deviceId}>{d.label || `Microphone ${i + 1}`}</option>
          {/if}
        {/each}
      </select>
    </label>

    <div class="field">
      <span class="label">Transmit</span>
      <div class="seg" role="radiogroup" aria-label="Transmit mode">
        <button
          type="button"
          role="radio"
          aria-checked={s.mode === 'vad'}
          onclick={() => {
            s.mode = 'vad';
            changed(false);
          }}
        >
          When I speak
        </button>
        <button
          type="button"
          role="radio"
          data-testid="mode-open"
          aria-checked={s.mode === 'open'}
          onclick={() => {
            s.mode = 'open';
            changed(false);
          }}
        >
          Always
        </button>
        <button
          type="button"
          role="radio"
          aria-checked={s.mode === 'ptt'}
          onclick={() => {
            s.mode = 'ptt';
            changed(false);
          }}
        >
          Push to talk
        </button>
      </div>
    </div>

    {#if s.mode === 'ptt'}
      <div class="line">
        <span class="grow hint">Hold the key while this window is focused.</span>
        <button class="btn" data-testid="ptt-key" onclick={() => (capturing = true)}>
          {capturing ? 'Press a key' : keyLabel(s.pttKey)}
        </button>
      </div>
    {/if}

    {#if s.mode === 'vad'}
      <label class="field">
        <span class="label">Open the microphone above <span class="mono">{s.gateThreshold} dB</span></span>
        <span class="meter" class:open={voice.micOpen} data-testid="mic-meter" data-open={voice.micOpen}>
          {#if micLive}
            <span class="level" style:width="{onMeter(voice.micLevel ?? GATE_MIN_DB)}%"></span>
          {/if}
          <input
            type="range"
            data-testid="gate-threshold"
            min={GATE_MIN_DB}
            max={GATE_MAX_DB}
            step="1"
            bind:value={s.gateThreshold}
            oninput={() => changed(false)}
          />
        </span>
      </label>
      <p class="hint">
        {!micLive
          ? 'Start the test, or join a voice channel, to see your level here.'
          : voice.micVoice
            ? 'Speak: the bar should pass the slider and change colour. Typing may pass the slider too, but only a voice keeps the microphone open.'
            : 'Speak: the bar should pass the slider. Stay quiet: it should stay left of it. This browser cannot tell a voice from noise, so anything louder opens the microphone.'}
      </p>
      <label class="field">
        <span class="label">
          Keep it open after speech for <span class="mono">{(s.gateHold / 1000).toFixed(2)} s</span>
        </span>
        <input
          type="range"
          data-testid="gate-hold"
          min="100"
          max="1500"
          step="50"
          bind:value={s.gateHold}
          oninput={() => changed(false)}
        />
      </label>
    {/if}

    {#if voice.supported}
      <div class="line">
        {#if voice.testing}
          <button class="btn" data-testid="mic-test" onclick={() => voice.stopTest()}>Stop the test</button>
        {:else if !voice.active}
          <button class="btn" data-testid="mic-test" onclick={() => voice.startTest()}>Test microphone</button>
        {/if}
        <label class="check grow">
          <input
            type="checkbox"
            data-testid="mic-monitor"
            checked={voice.monitoring}
            disabled={!voice.testing && !voice.active}
            onchange={(e) => voice.setMonitoring(e.currentTarget.checked)}
          />
          <span>Hear what the others hear from me (use headphones)</span>
        </label>
      </div>
      {#if voice.error && !voice.active}<p class="error-text" role="alert">{voice.error}</p>{/if}
    {/if}

    <label class="check">
      <input type="checkbox" bind:checked={s.noiseSuppression} onchange={() => changed(true)} />
      <span>Noise suppression</span>
    </label>
    <label class="check">
      <input type="checkbox" bind:checked={s.echoCancellation} onchange={() => changed(true)} />
      <span>Echo cancellation</span>
    </label>
    <label class="check">
      <input type="checkbox" bind:checked={s.autoGainControl} onchange={() => changed(true)} />
      <span>Automatic gain</span>
    </label>
    <label class="check">
      <input type="checkbox" bind:checked={s.sounds} onchange={() => changed(false)} />
      <span>Tone when someone joins, leaves or shares their screen</span>
    </label>
    {#if s.sounds}
      <label class="field">
        <span class="label">Volume of these tones</span>
        <input
          type="range"
          data-testid="cue-volume"
          min="0.05"
          max="1"
          step="0.05"
          bind:value={s.cueVolume}
          onchange={() => {
            app.settings.save();
            voice.cue('join');
          }}
        />
      </label>
    {/if}
    <label class="check">
      <input
        type="checkbox"
        data-testid="notifications-toggle"
        bind:checked={s.notifications}
        disabled={typeof Notification === 'undefined' && !window.schatterDesktop}
        onchange={toggleNotifications}
      />
      <span>Notify me about new messages while this window is in the background</span>
    </label>
    {#if notifyDenied}
      <p class="hint">The browser did not allow notifications for this page.</p>
    {/if}
  </section>

  {#if app.homeOffer}
    {@const offer = app.homeOffer}
    <section>
      <h3>Get the desktop app</h3>
      <p class="hint">
        <a href={offer.href} target="_blank" rel="noopener" data-testid="desktop-download">Download version {offer.version}</a>
        ({formatBytes(offer.size)}). SHA-256: <code>{offer.sha256}</code>
      </p>
    </section>
  {/if}

  {#if voice.canShare}
    <section>
      <h3>Screen sharing</h3>
      <div class="field">
        <span class="label">What you share</span>
        <div class="seg" role="radiogroup" aria-label="What you share">
          <button
            type="button"
            role="radio"
            data-testid="screen-hint-detail"
            aria-checked={s.screenHint === 'detail'}
            onclick={() => {
              s.screenHint = 'detail';
              screenChanged();
            }}
          >
            Text and code
          </button>
          <button
            type="button"
            role="radio"
            data-testid="screen-hint-motion"
            aria-checked={s.screenHint === 'motion'}
            onclick={() => {
              s.screenHint = 'motion';
              screenChanged();
            }}
          >
            Games and video
          </button>
        </div>
      </div>
      <div class="pair">
        <label class="field">
          <span class="label">Resolution</span>
          <select class="select" data-testid="screen-res" bind:value={s.screenRes} onchange={screenChanged}>
            <option value="720">720p</option>
            <option value="1080">1080p</option>
            <option value="1440">1440p</option>
            <option value="source">Source</option>
          </select>
        </label>
        <label class="field">
          <span class="label">Frame rate</span>
          <select class="select" data-testid="screen-fps" value={screenFps} onchange={fpsChanged}>
            <option value={15}>15</option>
            <option value={30}>30</option>
            <option value={60}>60</option>
          </select>
        </label>
      </div>
      <label class="field">
        <span class="label">Bitrate</span>
        <select class="select" data-testid="screen-mbit" bind:value={s.screenMbit} onchange={screenChanged}>
          <option value={0}>Automatic</option>
          {#each SCREEN_MBIT as m (m)}
            <option value={m}>{m} Mbit/s</option>
          {/each}
        </select>
      </label>
      <p class="hint">
        Up to {mbit} Mbit/s. When the connection is tight, text and code stays sharp and may stutter; games and video
        stay smooth and get coarser. Each kind keeps its own frame rate. Everyone watching gets the same picture, so a
        lower bitrate helps a viewer on a slow connection.
      </p>
      {#if voice.shareStats}
        <p class="hint" data-testid="screen-stats">Sending now: {shareDetail(voice.shareStats)}</p>
      {/if}
      <ShareSound />
      {#if gpu}
        <label class="check">
          <input type="checkbox" data-testid="gpu-encoding" checked={gpu.on} onchange={(e) => void setGpu(e.currentTarget.checked)} />
          <span>Encode shares on the graphics card</span>
        </label>
        <p class="hint">
          Leaves the processor to the game. On Linux this is experimental and works with AMD and Intel graphics; if a
          share stays black, switch it off again.
          {#if gpu.on !== gpu.running}Applies the next time the app starts.{/if}
        </p>
      {/if}
    </section>
  {/if}

  <section>
    <h3>About</h3>
    <p class="hint" data-testid="version">
      Schatter <span class="mono">{__APP_VERSION__}</span>, build <span class="mono">{__APP_BUILD__}</span>{#if desktop?.version}, desktop app <span class="mono">{desktop.version}</span>{/if}
    </p>
  </section>
</Modal>

<style>
  section {
    display: grid;
    gap: var(--s3);
    padding-bottom: var(--s4);
  }

  section:last-child {
    padding-bottom: 0;
  }

  h3 {
    font-size: var(--fs-m);
    color: var(--text);
  }

  .line {
    display: flex;
    align-items: flex-end;
    flex-wrap: wrap;
    gap: var(--s2);
  }

  .grow {
    flex: 1;
    min-width: 0;
  }

  .picture {
    align-items: center;
  }

  .key {
    flex: 1;
    min-height: var(--h-control);
    display: flex;
    align-items: center;
    color: var(--text-2);
  }

  .pair {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: var(--s4);
  }

  .check {
    display: flex;
    align-items: center;
    gap: var(--s3);
    min-height: var(--h-icon);
    color: var(--text-2);
    cursor: pointer;
  }

  .check input {
    width: 16px;
    height: 16px;
    margin: 0;
    accent-color: var(--accent);
  }

  .themes {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(132px, 1fr));
    gap: var(--s3);
  }

  .theme {
    display: grid;
    gap: var(--s1);
    font-size: var(--fs-s);
    color: var(--text-2);
    text-align: center;
  }

  .theme[aria-checked='true'] {
    color: var(--text);
  }

  /* A small picture of a theme: rail, side and main surface, a line of writing
     and its accent. It carries the theme itself, so the colours are that theme's. */
  .look {
    display: flex;
    height: 56px;
    border-radius: var(--radius-s);
    overflow: hidden;
    background: var(--surface);
    outline: 2px solid transparent;
    outline-offset: 2px;
    box-shadow: 0 0 0 1px var(--ring);
    transition: outline-color var(--dur) var(--ease);
  }

  .theme[aria-checked='true'] .look {
    outline-color: var(--text-2);
  }

  .look .rail {
    width: 10%;
    background: var(--surface-rail);
  }

  .look .side {
    width: 24%;
    background: var(--surface-side);
  }

  .look .half {
    flex: 1;
    display: flex;
    flex-direction: column;
    justify-content: flex-end;
    gap: var(--s1);
    padding: var(--s2);
    background: var(--surface);
  }

  .look .line {
    width: 70%;
    height: 4px;
    border-radius: var(--radius-full);
    background: var(--text-2);
  }

  .look .pill {
    width: 40%;
    height: 8px;
    border-radius: var(--radius-full);
    background: var(--accent);
  }

  /* What the slider below it chooses from. */
  .spectrum {
    display: flex;
    height: 8px;
    border-radius: var(--radius-full);
    overflow: hidden;
  }

  .spectrum i {
    flex: 1;
    background: oklch(var(--accent-l) var(--accent-c) var(--hue));
  }

  .spectrum i.own {
    background: oklch(var(--accent-l) var(--part) var(--accent-h));
  }

  .slider {
    width: 100%;
    margin: 0;
    accent-color: var(--accent);
  }

  /* The level bar lies under the slider, so the thumb marks the threshold on it. */
  .meter {
    position: relative;
    display: block;
    height: var(--h-small);
    border-radius: var(--radius-s);
    background: var(--fill);
    overflow: hidden;
  }

  .meter .level {
    position: absolute;
    inset: 0 auto 0 0;
    background: var(--text-3, var(--text-2));
    opacity: 0.45;
    /* style-check: the bar follows the microphone, faster than anything settles */
    transition: width 0.06s linear;
  }

  .meter.open .level {
    background: var(--accent);
    opacity: 0.7;
  }

  .meter input {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    margin: 0;
    appearance: none;
    background: transparent;
    cursor: pointer;
  }

  /* Only the thumb is drawn: a line across the bar. */
  .meter input::-webkit-slider-thumb {
    appearance: none;
    width: 4px;
    height: var(--h-small);
    border-radius: var(--radius-full);
    background: var(--text);
  }

  .meter input::-moz-range-thumb {
    width: 4px;
    height: var(--h-small);
    border: 0;
    border-radius: var(--radius-full);
    background: var(--text);
  }

  .meter input::-moz-range-track {
    background: transparent;
  }

  input[type='range'] {
    width: 100%;
    accent-color: var(--accent);
  }
</style>
