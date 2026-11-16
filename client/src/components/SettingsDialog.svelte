<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { exportIdentity } from '../lib/identity';
  import { MAX_NAME_LEN } from '../lib/protocol';
  import { keyLabel } from '../lib/settings.svelte';
  import { copyText, shortId } from '../lib/util';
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
  let fileInput = $state<HTMLInputElement>();

  const nameChanged = $derived(name.trim() !== '' && name.trim() !== app.identity.name);

  $effect(() => {
    void voice.status; // device labels become available once the microphone was granted
    void voice.listInputs().then((list) => (devices = list));
  });

  let notifyDenied = $state(false);

  // Asked for only here, when the user switches it on; never on load.
  async function toggleNotifications() {
    if (s.notifications && typeof Notification !== 'undefined' && Notification.permission !== 'granted') {
      const answer = await Notification.requestPermission();
      notifyDenied = answer !== 'granted';
      if (notifyDenied) s.notifications = false;
    }
    changed(false);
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

  function captureKey(e: KeyboardEvent) {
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
        disabled={typeof Notification === 'undefined'}
        onchange={toggleNotifications}
      />
      <span>Notify me about new messages while this window is in the background</span>
    </label>
    {#if notifyDenied}
      <p class="hint">The browser did not allow notifications for this page.</p>
    {/if}
  </section>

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
    grid-template-columns: 1fr 1fr;
    padding: var(--s1);
    border-radius: var(--radius-s);
    background: var(--bg-3);
  }

  .seg button {
    height: 32px;
    border-radius: 6px;
    text-align: center;
    color: var(--text-2);
    transition: background 0.14s var(--ease);
  }

  .seg button[aria-checked='true'] {
    background: var(--bg-2);
    color: var(--text);
  }
</style>
