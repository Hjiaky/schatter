<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { exportIdentity } from '../lib/identity';
  import { type DesktopKey, MAX_NAME_LEN } from '../lib/protocol';
  import { GATE_MAX_DB, GATE_MIN_DB, keyLabel } from '../lib/settings.svelte';
  import { copyText, formatBytes, shortId } from '../lib/util';
  import Avatar from './Avatar.svelte';
  import Modal from './Modal.svelte';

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

  const mbit = $derived(
    (app.settings.screenProfile.maxBitrate / 1_000_000).toLocaleString(undefined, { maximumFractionDigits: 1 }),
  );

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
      <span>Soft tone when someone joins or leaves</span>
    </label>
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
          <select class="select" data-testid="screen-fps" bind:value={s.screenFps} onchange={screenChanged}>
            <option value={15}>15</option>
            <option value={30}>30</option>
            <option value={60}>60</option>
          </select>
        </label>
      </div>
      <div class="field">
        <span class="label">When the connection is tight, keep</span>
        <div class="seg" role="radiogroup" aria-label="Sharpness or smoothness">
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
            Sharpness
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
            Smoothness
          </button>
        </div>
      </div>
      <p class="hint">Up to {mbit} Mbit/s. Sharpness suits text and code, smoothness suits games and video.</p>
    </section>
  {/if}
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
    min-height: 40px;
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
    min-height: 32px;
    color: var(--text-2);
    cursor: pointer;
  }

  .check input {
    width: 16px;
    height: 16px;
    margin: 0;
    accent-color: var(--accent);
  }

  .seg {
    display: grid;
    grid-auto-flow: column;
    grid-auto-columns: 1fr;
    padding: var(--s1);
    border-radius: var(--radius-s);
    background: var(--fill);
  }

  .seg button {
    height: 32px;
    border-radius: var(--radius-xs);
    text-align: center;
    color: var(--text-2);
    transition: background var(--dur) var(--ease);
  }

  /* The level bar lies under the slider, so the thumb marks the threshold on it. */
  .meter {
    position: relative;
    display: block;
    height: 28px;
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
    height: 28px;
    border-radius: var(--radius-full);
    background: var(--text);
  }

  .meter input::-moz-range-thumb {
    width: 4px;
    height: 28px;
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

  .seg button[aria-checked='true'] {
    background: var(--surface);
    color: var(--text);
  }
</style>
