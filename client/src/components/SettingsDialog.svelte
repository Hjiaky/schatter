<script module lang="ts">
  type Tab = 'profile' | 'voice' | 'screen' | 'messages' | 'look' | 'about';
  // Opening the settings again lands where they were left, until the page is reloaded.
  let last: Tab = 'profile';
</script>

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
  import Term from './Term.svelte';

  let { onclose }: { onclose: () => void } = $props();

  const voice = app.voice;
  const s = app.settings.data;

  const tabs = $derived(
    (
      [
        ['profile', 'Profile'],
        ['voice', 'Voice'],
        ['screen', 'Screen sharing'],
        ['messages', 'Messages'],
        ['look', 'Appearance'],
        ['about', 'About'],
      ] as const
    )
      .filter(([id]) => id !== 'screen' || voice.canShare)
      .map(([id, label]) => ({ id, label })),
  );
  let picked = $state<Tab>(last);
  const tab = $derived(tabs.some((t) => t.id === picked) ? picked : 'profile');

  function pick(id: Tab) {
    picked = last = id;
    // The test is seen on the voice page only; it does not go on unseen.
    if (id !== 'voice') {
      voice.stopTest();
      voice.setMonitoring(false);
    }
  }

  /** Arrow keys, Home and End move between the tabs; the tab that has the focus is the one shown. */
  function navKey(e: KeyboardEvent) {
    const i = tabs.findIndex((t) => t.id === tab);
    const to =
      e.key === 'ArrowRight' || e.key === 'ArrowDown'
        ? (i + 1) % tabs.length
        : e.key === 'ArrowLeft' || e.key === 'ArrowUp'
          ? (i - 1 + tabs.length) % tabs.length
          : e.key === 'Home'
            ? 0
            : e.key === 'End'
              ? tabs.length - 1
              : -1;
    if (to < 0) return;
    e.preventDefault();
    pick(tabs[to].id);
    ((e.currentTarget as HTMLElement).children[to] as HTMLElement).focus();
  }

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

<Modal title="Settings" {onclose} large>
  <div class="layout">
    <!-- svelte-ignore a11y_interactive_supports_focus (the chosen tab takes the focus, the arrow keys move it) -->
    <div class="seg nav" role="tablist" aria-label="Settings" onkeydown={navKey}>
      {#each tabs as t (t.id)}
        <button
          type="button"
          role="tab"
          id="settings-tab-{t.id}"
          data-testid="settings-tab-{t.id}"
          aria-selected={tab === t.id}
          aria-controls="settings-panel"
          tabindex={tab === t.id ? 0 : -1}
          onclick={() => pick(t.id)}
        >
          {t.label}
        </button>
      {/each}
    </div>

    <div class="pane" role="tabpanel" id="settings-panel" data-testid="settings-panel" aria-labelledby="settings-tab-{tab}">
      {#if tab === 'profile'}
        <section>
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
          <p class="hint">PNG, JPEG or GIF. Name and picture are shown to the members of every server you are on.</p>
          {#if pictureError}<p class="error-text" role="alert">{pictureError}</p>{/if}
        </section>

        <section>
          <h3>Identity</h3>
          <p class="hint">
            There is no account and no password. You are a
            <Term tip="A long secret number that this device made up. It proves to every server that you are you. It never leaves this device unless you export it."
              >key</Term
            > kept on this device, the same on every server. To be the same person on another device, export it here and
            import it there. Whoever holds the file can be you, so keep it safe.
          </p>
          <div class="line">
            <span class="key">
              <span class="label">
                <Term tip="The half of your key that others may see. Servers and members know you by it; your name can change, this cannot. Sharing it is safe."
                  >Public key</Term
                >
              </span>
              <span class="mono" title={app.identity.pub} data-testid="fingerprint">{shortId(app.identity.pub)}</span>
            </span>
            <button class="btn quiet" onclick={copyKey}>{copied ? 'Copied' : 'Copy'}</button>
          </div>
          <div class="line">
            <button class="btn" data-testid="identity-export" onclick={doExport}>Export to a file</button>
            <button class="btn" data-testid="identity-import" onclick={() => fileInput?.click()}>Import from a file</button>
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
      {:else if tab === 'voice'}
        <section>
          {#if !voice.supported}
            <p class="hint">
              {window.isSecureContext
                ? 'This browser does not support voice.'
                : 'Voice needs a secure connection. Open this server over HTTPS to use the microphone.'}
            </p>
          {/if}
          <label class="field">
            <span class="label">Microphone</span>
            <select class="select" data-testid="input-device" bind:value={s.inputDevice} onchange={() => changed(true)}>
              <option value="">System default</option>
              {#each devices as d, i (d.deviceId || i)}
                {#if d.deviceId && d.deviceId !== 'default'}
                  <option value={d.deviceId}>{d.label || `Microphone ${i + 1}`}</option>
                {/if}
              {/each}
            </select>
          </label>

          <div class="field">
            <span class="label">Others hear me</span>
            <div class="seg" role="radiogroup" aria-label="Others hear me">
              <button
                type="button"
                role="radio"
                data-testid="mode-vad"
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
                data-testid="mode-ptt"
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
              <span class="grow hint" data-testid="mode-says">
                Others hear you only while you hold this key. It works while this window has the focus.
              </span>
              <button class="btn" data-testid="ptt-key" onclick={() => (capturing = true)}>
                {capturing ? 'Press a key' : keyLabel(s.pttKey)}
              </button>
            </div>
          {:else if s.mode === 'open'}
            <p class="hint" data-testid="mode-says">The microphone stays open: others hear everything, also while you are quiet.</p>
          {/if}

          {#if s.mode === 'vad'}
            <label class="field">
              <span class="label">
                Open the microphone above
                <Term tip="How loud a sound must be before others hear it, in decibels: -70 is very quiet, -10 is loud. Raise it if your keyboard or breathing gets through. Lower it if the start of your words is cut off."
                  ><span class="mono">{s.gateThreshold} dB</span></Term
                >
              </span>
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
                <Term tip="Bridges the short pauses between words. Longer: the end of a sentence is never cut off, but others hear more of your room after you stop."
                  >Keep it open after speech</Term
                >
                for <span class="mono">{(s.gateHold / 1000).toFixed(2)} s</span>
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
            <input type="checkbox" data-testid="join-muted" bind:checked={s.joinMuted} onchange={() => changed(false)} />
            <span>Join voice channels with the microphone muted</span>
          </label>
        </section>

        <section>
          <h3>Clean up my sound</h3>
          <label class="check">
            <input type="checkbox" data-testid="noise-suppression" bind:checked={s.noiseSuppression} onchange={() => changed(true)} />
            <span>
              <Term tip="Takes steady background noise out of your microphone: a fan, a hum, rain. Switch it off if your voice sounds dull or music gets mangled."
                >Noise suppression</Term
              >
            </span>
          </label>
          <label class="check">
            <input type="checkbox" data-testid="echo-cancellation" bind:checked={s.echoCancellation} onchange={() => changed(true)} />
            <span>
              <Term tip="Keeps your microphone from sending what your speakers play, so the others do not hear themselves back. With headphones it is not needed."
                >Echo cancellation</Term
              >
            </span>
          </label>
          <label class="check">
            <input type="checkbox" data-testid="auto-gain" bind:checked={s.autoGainControl} onchange={() => changed(true)} />
            <span>
              <Term tip="Turns your microphone up while you are quiet and down while you are loud, so the others hear you at an even level."
                >Automatic microphone level</Term
              >
            </span>
          </label>
        </section>

        <section>
          <h3>Tones</h3>
          <label class="check">
            <input type="checkbox" data-testid="cue-toggle" bind:checked={s.sounds} onchange={() => changed(false)} />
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
          <p class="hint">How loud one person is: the slider under their name in the voice channel. The soundboard has its own.</p>
        </section>

        {#if desktop}
          <section>
            <h3>Keys that work in other programs</h3>
            {#each [['mute', 'Mute'], ['deafen', 'Deafen']] as const as [name, label] (name)}
              <div class="line">
                <span class="grow">
                  {#if name === 'deafen'}
                    <Term tip="You hear nobody, and nobody hears you.">{label}</Term>
                  {:else}{label}{/if}
                </span>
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
            <p class="hint">
              They work while a game or another window is in front. A key needs Ctrl, Alt or
              <Term tip="The key with the Windows sign; Command on a Mac.">Super</Term>, unless it is F1 to F24. Only
              letters, digits and F-keys.
            </p>
          </section>
        {/if}
      {:else if tab === 'screen'}
        <section>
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
          <p class="hint">
            When the connection is tight, text and code stays sharp and may stutter; games and video stay smooth and get
            coarser. Each kind keeps its own frame rate.
          </p>
          <div class="pair">
            <label class="field">
              <span class="label">
                <Term tip="How many dots the picture has. More shows small writing clearly and needs a faster connection. 1080p is a full HD screen.">Resolution</Term>
              </span>
              <select class="select" data-testid="screen-res" bind:value={s.screenRes} onchange={screenChanged}>
                <option value="720">720p</option>
                <option value="1080">1080p</option>
                <option value="1440">1440p</option>
                <option value="source">As large as the screen</option>
              </select>
            </label>
            <label class="field">
              <span class="label">
                <Term tip="Pictures per second. 60 is smooth for games; 15 is enough for text and needs the least.">Frame rate</Term>
              </span>
              <select class="select" data-testid="screen-fps" value={screenFps} onchange={fpsChanged}>
                <option value={15}>15</option>
                <option value={30}>30</option>
                <option value={60}>60</option>
              </select>
            </label>
          </div>
          <label class="field">
            <span class="label">
              <Term tip="How much data your share may send each second. More looks better. Everyone watching gets the same picture, so a lower value helps a viewer on a slow connection."
                >Bitrate</Term
              >
            </span>
            <select class="select" data-testid="screen-mbit" bind:value={s.screenMbit} onchange={screenChanged}>
              <option value={0}>Automatic</option>
              {#each SCREEN_MBIT as m (m)}
                <option value={m}>{m} Mbit/s</option>
              {/each}
            </select>
          </label>
          <p class="hint">With these choices: up to {mbit} Mbit/s.</p>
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
      {:else if tab === 'messages'}
        <section>
          <h3>Notifications</h3>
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
          <label class="check">
            <input
              type="checkbox"
              data-testid="notify-preview"
              bind:checked={s.notifyPreview}
              disabled={!s.notifications}
              onchange={() => changed(false)}
            />
            <span>Show what the message says in the notification</span>
          </label>
          <p class="hint">
            Which messages count (every one, only mentions, none) is chosen per server and per channel: the server's menu,
            Notifications. This switch is for this device only.
          </p>
        </section>
        <section>
          <h3>Photos</h3>
          <label class="check">
            <input type="checkbox" data-testid="strip-location" bind:checked={s.stripLocation} onchange={() => changed(false)} />
            <span>Remove location data from photos before they are sent</span>
          </label>
        </section>
      {:else if tab === 'look'}
        <section>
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
            <span>
              An
              <Term tip="The one colour that marks what is yours or new: the main button, unread counts, your reactions, who is speaking.">accent colour</Term>
              of my own
            </span>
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
          <label class="check">
            <input type="checkbox" data-testid="faces-toggle" bind:checked={s.faces} onchange={() => changed(false)} />
            <span>People without a picture get a small face that talks, instead of their initials</span>
          </label>
        </section>
      {:else}
        <section>
          <p class="hint" data-testid="version">
            Schatter <span class="mono">{__APP_VERSION__}</span>, build <span class="mono">{__APP_BUILD__}</span>{#if desktop?.version}, desktop app <span class="mono">{desktop.version}</span>{/if}
          </p>
        </section>
        {#if app.homeOffer}
          {@const offer = app.homeOffer}
          <section>
            <h3>Get the desktop app</h3>
            <p class="hint">
              Its own window, a tray icon that shows whether you are muted, and keys for muting that work while a game is
              in front.
            </p>
            <p class="hint">
              <a href={offer.href} target="_blank" rel="noopener" data-testid="desktop-download">Download version {offer.version}</a>
              ({formatBytes(offer.size)})
            </p>
            <p class="hint">
              <Term tip="A fingerprint of the file. Work it out for the file you downloaded (Linux: sha256sum, Windows: certutil -hashfile FILE SHA256). If it is the same as this one, the file arrived unchanged."
                >SHA-256</Term
              >: <code class="hash">{offer.sha256}</code>
            </p>
          </section>
        {/if}
      {/if}
    </div>
  </div>
</Modal>

<style>
  /* The groups stand beside what they hold; on a phone above it, three to a row, all in view. */
  .layout {
    display: grid;
    grid-template-columns: 168px minmax(0, 1fr);
    gap: var(--s5);
    align-items: start;
    /* As tall as the dialog gets, so it does not jump from tab to tab. */
    min-height: 600px;
  }

  .nav {
    position: sticky;
    top: 0;
    grid-auto-flow: row;
  }

  .nav button {
    padding: 0 var(--s3);
    text-align: left;
  }

  @media (max-width: 640px) {
    .layout {
      grid-template-columns: minmax(0, 1fr);
      gap: var(--s4);
      min-height: 0;
    }

    .nav {
      position: static;
      grid-template-columns: repeat(3, minmax(0, 1fr));
    }

    .nav button {
      padding: 0;
      font-size: var(--fs-s);
      text-align: center;
    }
  }

  .pane {
    display: grid;
    gap: var(--s5);
    min-width: 0;
  }

  section {
    display: grid;
    gap: var(--s3);
    min-width: 0;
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

  /* Beside a button where there is room for a sentence, else under it. */
  .check.grow {
    flex-basis: 240px;
  }

  .picture {
    align-items: center;
  }

  .key {
    flex: 1;
    display: grid;
    color: var(--text-2);
  }

  .hash {
    font-family: var(--mono);
    overflow-wrap: anywhere;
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
