<script module lang="ts">
  type Tab = 'profile' | 'voice' | 'camera' | 'screen' | 'messages' | 'look' | 'keys' | 'about';
  // Opening the settings again lands where they were left, until the page is reloaded.
  let last: Tab = 'profile';
</script>

<script lang="ts">
  import { autofocus } from '../lib/actions';
  import { app } from '../lib/app.svelte';
  import type { AttentionTrigger } from '../lib/attention';
  import { IDENTITY_EXT, IDENTITY_MOST, readIdentity, type Identity, type Locked } from '../lib/identity';
  import { keyring } from '../lib/keyring.svelte';
  import IdentityExport from './IdentityExport.svelte';
  import IdentityUnlock from './IdentityUnlock.svelte';
  import type { DesktopKey } from '../lib/protocol';
  import { canChooseOutput, choosable } from '../lib/devices';
  import { GATE_MAX_DB, GATE_MIN_DB, SCREEN_MBIT, type ScreenFps, keyLabel } from '../lib/settings.svelte';
  import { shareDetail } from '../lib/voice.svelte';
  import { ACCENT_MAX_CHROMA, ACCENT_PICKS, THEMES, accentColour, accentNow } from '../lib/themes';
  import { LOCALES, formatNumber, t, type Key } from '../lib/i18n.svelte';
  import { cleanName, copyText, formatBytes, fingerprint, nameError } from '../lib/util';
  import { cardLook } from '../lib/look';
  import { KEYS, tookKey, writes } from '../lib/keys';
  import CameraSettings from './CameraSettings.svelte';
  import Avatar from './Avatar.svelte';
  import SkinBand from './SkinBand.svelte';
  import Changelog from './Changelog.svelte';
  import Modal from './Modal.svelte';
  import ShareSound from './ShareSound.svelte';
  import T from './T.svelte';
  import Term from './Term.svelte';

  // `open`: the page asked for by whoever opened the settings (one's own card asks for the profile).
  let { onclose, open }: { onclose: () => void; open?: 'profile' | 'about' } = $props();

  // The names of the themes, which are kept in lib/themes.ts in English. An id not listed here shows its own name.
  const THEME_NAME: Record<string, Key> = {
    'moss-dark': 'settings.theme.mossDark',
    'moss-light': 'settings.theme.mossLight',
    'contrast-dark': 'settings.theme.contrastDark',
    slate: 'settings.theme.slate',
    paper: 'settings.theme.paper',
    plum: 'settings.theme.plum',
    tide: 'settings.theme.tide',
    dawn: 'settings.theme.dawn',
    oxblood: 'settings.theme.oxblood',
  };

  const voice = app.voice;
  const s = app.settings.data;

  /** What may make the taskbar icon blink, in the order the settings list it. */
  const ATTENTION_LABEL: [AttentionTrigger, Key][] = [
    ['join', 'settings.messages.blinkJoin'],
    ['dm', 'settings.messages.blinkDm'],
    ['poke', 'settings.messages.blinkPoke'],
    ['stream', 'settings.messages.blinkStream'],
    ['leave', 'settings.messages.blinkLeave'],
  ];

  const tabs = $derived(
    (
      [
        ['profile', 'settings.tab.profile'],
        ['voice', 'settings.tab.voice'],
        ['camera', 'settings.tab.camera'],
        ['screen', 'settings.tab.screen'],
        ['messages', 'settings.tab.messages'],
        ['look', 'settings.tab.look'],
        ['keys', 'settings.tab.keys'],
        ['about', 'settings.tab.about'],
      ] as const
    )
      .filter(([id]) => (id !== 'screen' || voice.canShare) && (id !== 'camera' || voice.supported))
      .map(([id, label]) => ({ id, label })),
  );
  // svelte-ignore state_referenced_locally
  let picked = $state<Tab>(open ?? last);
  const tab = $derived(tabs.some((x) => x.id === picked) ? picked : 'profile');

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
    const i = tabs.findIndex((x) => x.id === tab);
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

  let noStreamLog = $state(false);
  function saveStreamLog() {
    noStreamLog = voice.streamLog.empty;
    if (noStreamLog) return;
    const head = `Schatter ${desktop ? `desktop ${desktop.version}` : 'web'}, ${navigator.userAgent}, ${navigator.hardwareConcurrency} threads`;
    const a = document.createElement('a');
    a.href = URL.createObjectURL(new Blob([voice.streamLog.text(head)], { type: 'text/plain' }));
    a.download = 'schatter-streams.txt';
    a.click();
    // Let go of once the browser has had time to start saving it.
    setTimeout(() => URL.revokeObjectURL(a.href), 60_000);
  }

  let name = $state(app.identity.name);
  let copied = $state(false);
  let importError = $state<string | null>(null);
  let imported = $state(false);
  let devices = $state<MediaDeviceInfo[]>([]);
  let capturing = $state(false);
  const desktop = window.schatterDesktop;
  /** The key to talk is heard in other programs too: switched on, and this desktop has a way. */
  /** Whether the desktop took the key it was asked for (its portal, on Wayland). */
  const took = $derived(
    app.talkWay === 'portal' && voice.pttElsewhere.key ? tookKey([keyLabel(s.pttKey), voice.pttElsewhere.asked], voice.pttElsewhere.key) : 'same',
  );
  const elsewhere = $derived(s.pttElsewhere && !!app.talkWay && app.talkWay !== 'none');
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
  // What a server would refuse is said here, before the name is sent anywhere.
  const nameProblem = $derived(nameChanged ? nameError(cleanName(name), app.nameLimit) : null);

  const inputs = $derived(choosable(devices, 'audioinput'));
  const outputs = $derived(choosable(devices, 'audiooutput'));
  // Where a browser cannot send its sound elsewhere, there is nothing to choose.
  const pickOutput = canChooseOutput();

  $effect(() => {
    void voice.status; // device labels become available once the microphone was granted
    void voice.testing;
    void voice.listDevices().then((list) => (devices = list));
  });
  // A device plugged in or out while the settings are open is in the lists at once.
  $effect(() => {
    const md = navigator.mediaDevices;
    if (typeof md?.addEventListener !== 'function') return;
    const update = () => void voice.listDevices().then((list) => (devices = list));
    md.addEventListener('devicechange', update);
    return () => md.removeEventListener('devicechange', update);
  });

  let notifyDenied = $state(false);

  // The page follows these two settings by itself (App.svelte); here they are only stored.
  const maxChroma = ACCENT_MAX_CHROMA;
  const hues = Array.from({ length: 13 }, (_, i) => i * 30);
  const parts = [0, 0.25, 0.5, 0.75, 1];
  const PICK_NAME: Record<(typeof ACCENT_PICKS)[number]['key'], Key> = {
    red: 'settings.look.pick.red',
    orange: 'settings.look.pick.orange',
    yellow: 'settings.look.pick.yellow',
    green: 'settings.look.pick.green',
    teal: 'settings.look.pick.teal',
    blue: 'settings.look.pick.blue',
    violet: 'settings.look.pick.violet',
    pink: 'settings.look.pick.pink',
  };
  // What the sliders and quick picks would look like in the theme worn now: theme.js may move
  // the lightness of a strong colour, so a plain oklch() of hue and strength would show something else.
  const pickColours = $derived(ACCENT_PICKS.map((p) => accentColour(s.theme, p)));
  const hueColours = $derived(s.accent ? hues.map((hue) => accentColour(s.theme, { hue, chroma: s.accent!.chroma })) : []);
  const partColours = $derived(s.accent ? parts.map((part) => accentColour(s.theme, { hue: s.accent!.hue, chroma: part * maxChroma })) : []);

  function pickAccent(hue: number, chroma: number) {
    s.accent = { hue, chroma };
    app.settings.save();
  }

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

  let cardInput = $state<HTMLInputElement>();
  let cardError = $state<string | null>(null);
  /** What the card shows without a picture of one's own: the item worn on the server in view, else the key's picture. */
  const ownLook = $derived(cardLook(app.identity.pub, app.active?.skinOf(app.identity.pub)));

  const cardBand = $derived(app.cardPicture ? `url(${JSON.stringify(app.cardPicture)})` : undefined);

  async function chooseCard(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = '';
    if (!file) return;
    try {
      cardError = null;
      await app.setCard(file);
    } catch (err) {
      cardError = (err as Error).message;
    }
  }

  function removeCard() {
    cardError = null;
    void app.setCard(null);
  }

  function saveName(e: SubmitEvent) {
    e.preventDefault();
    if (app.setName(name)) name = app.identity.name;
  }

  async function copyKey() {
    copied = await copyText(app.identity.pub);
  }

  // Saving it as a file, and taking one: one of the two at a time, under the buttons.
  let exporting = $state(false);
  let locked = $state.raw<Locked | null>(null);
  // An identity from a file is asked about before it takes the place of the one in use.
  let offered = $state.raw<Identity | null>(null);

  function doExport() {
    exporting = true;
    locked = null;
    imported = false;
  }

  async function doImport(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = '';
    if (!file) return;
    importError = null;
    imported = false;
    offered = null;
    locked = null;
    exporting = false;
    try {
      if (file.size > IDENTITY_MOST) throw new Error(t('core.identity.notFile'));
      const found = readIdentity(await file.text());
      if ('locked' in found) locked = found.locked;
      else offer(found);
    } catch (err) {
      importError = (err as Error).message;
    }
  }

  function offer(next: Identity) {
    locked = null;
    if (next.pub === app.identity.pub) importError = t('settings.identity.already');
    else offered = next;
  }

  function replaceIdentity() {
    if (!offered) return;
    imported = app.takeIdentity(offered);
    if (!imported) importError = t('core.keyring.notKept');
    name = app.identity.name;
    offered = null;
  }

  let sealing = $state(false);
  /** Asked for here, so the system may ask back: for its password, or for a new one. */
  async function sealNow() {
    sealing = true;
    const why = await keyring.seal(app.identity, true);
    sealing = false;
    // Still switched off: the line above does not say what went wrong.
    importError = why && keyring.how === 'off' ? t(`settings.keyring.${why}`) : null;
  }

  /** Asked whether to switch the sealing off. */
  let stopping = $state(false);
  async function stopSealing() {
    stopping = false;
    importError = (await keyring.switchOff(app.identity)) ? null : t('core.keyring.notKept');
  }

  /** The window's keys where this page runs (lib/keys.ts), named in its language: "Strg+Umschalt+S". */
  const windowKeys = KEYS.flatMap((k) => {
    const key = desktop ? k.desktop : k.browser;
    if (!key) return [];
    const words = { Ctrl: t('settings.shortcuts.ctrl'), Shift: t('settings.shortcuts.shift'), PageDown: t('settings.shortcuts.pageDown') };
    const shown = key.replace(/Ctrl|Shift|PageDown/g, (m) => words[m as keyof typeof words]);
    return [{ action: k.action, shown }];
  });

  function changed(reacquire: boolean) {
    app.settings.save();
    if (reacquire) void voice.refreshInput();
    else voice.applyGate();
  }

  const mbit = $derived(formatNumber(voice.screenProfile.maxBitrate / 1_000_000, { maximumFractionDigits: 1 }));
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

<Modal title={t('settings.title')} {onclose} large>
  <div class="layout">
    <!-- svelte-ignore a11y_interactive_supports_focus (the chosen tab takes the focus, the arrow keys move it) -->
    <div class="seg nav" role="tablist" aria-label={t('settings.title')} onkeydown={navKey}>
      {#each tabs as entry (entry.id)}
        <button
          type="button"
          role="tab"
          id="settings-tab-{entry.id}"
          data-testid="settings-tab-{entry.id}"
          aria-selected={tab === entry.id}
          aria-controls="settings-panel"
          tabindex={tab === entry.id ? 0 : -1}
          onclick={() => pick(entry.id)}
        >
          {t(entry.label)}
        </button>
      {/each}
    </div>

    <div class="pane" role="tabpanel" id="settings-panel" data-testid="settings-panel" aria-labelledby="settings-tab-{tab}">
      {#if tab === 'profile'}
        <section>
          <form class="line" onsubmit={saveName}>
            <label class="field grow">
              <span class="label">{t('common.name')}</span>
              <input
                class="input"
                data-testid="settings-name"
                bind:value={name}
                maxlength={app.nameLimit}
                autocomplete="nickname"
                spellcheck="false"
              />
            </label>
            {#if nameChanged}
              <button class="btn primary" data-testid="settings-name-save" disabled={!!nameProblem}>{t('common.save')}</button>
            {/if}
          </form>
          {#if nameProblem}<p class="error-text" role="alert" data-testid="name-error">{nameProblem}</p>{/if}
          <div class="line picture">
            <Avatar id={app.identity.pub} name={app.identity.name} size={56} src={app.picture} />
            {#if !app.guestEverywhere}
              <button class="btn" data-testid="avatar-choose" onclick={() => pictureInput?.click()}>{t('settings.picture.choose')}</button>
            {/if}
            {#if app.picture}
              <button class="btn quiet" data-testid="avatar-remove" onclick={() => app.setAvatar(null)}>{t('common.remove')}</button>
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
          <p class="hint" data-testid="picture-hint">{t(app.guestEverywhere ? 'settings.picture.guest' : 'settings.picture.hint')}</p>
          {#if pictureError}<p class="error-text" role="alert">{pictureError}</p>{/if}
        </section>

        {#if app.cardOffered}
          <!-- The picture behind the top of one's card: chosen, seen, removed, as the picture above. -->
          <section data-testid="card-picture">
            <h3>{t('settings.card.title')}</h3>
            <div class="line picture">
              <span class="band" style:background-image={cardBand}>
                {#if !app.cardPicture}<SkinBand seed={ownLook.seed} tier={ownLook.tier} heat={ownLook.heat} still />{/if}
              </span>
              <button class="btn" data-testid="card-choose" onclick={() => cardInput?.click()}>{t('settings.card.choose')}</button>
              {#if app.cardPicture}
                <button class="btn quiet" data-testid="card-remove" onclick={removeCard}>{t('common.remove')}</button>
              {/if}
              <input bind:this={cardInput} type="file" accept="image/png,image/jpeg,image/gif" hidden data-testid="card-file" onchange={chooseCard} />
            </div>
            <!-- With none chosen, the band is a stand-in, said so that it is not taken for a picture set. -->
            {#if !app.cardPicture}
              <p class="hint" data-testid="card-stand-in">{t(app.active?.skinOf(app.identity.pub) ? 'settings.card.worn' : 'settings.card.fromKey')}</p>
            {/if}
            <p class="hint">{t(app.cardPicture ? 'settings.card.hintSet' : 'settings.card.hint')}</p>
            {#if cardError}<p class="error-text" role="alert" data-testid="card-error">{cardError}</p>{/if}
          </section>
        {/if}

        <section>
          <h3>{t('settings.identity.title')}</h3>
          <p class="hint">
            <T k="settings.identity.about">
              {#snippet key(words: string)}<Term tip={t('settings.identity.keyTip')}>{words}</Term>{/snippet}
            </T>
          </p>
          <div class="line">
            <span class="key">
              <span class="label">
                <Term tip={t('settings.identity.pubKeyTip')}>{t('settings.identity.pubKey')}</Term>
              </span>
              <span class="mono" title={app.identity.pub} data-testid="fingerprint">{fingerprint(app.identity.pub)}</span>
            </span>
            <button class="btn quiet" onclick={copyKey}>{copied ? t('common.copied') : t('common.copy')}</button>
          </div>
          <div class="line">
            <button class="btn" data-testid="identity-export" onclick={doExport}>{t('settings.identity.export')}</button>
            <button class="btn" data-testid="identity-import" onclick={() => fileInput?.click()}>{t('settings.identity.import')}</button>
            <input
              bind:this={fileInput}
              type="file"
              accept=".{IDENTITY_EXT},.json,application/json"
              hidden
              data-testid="identity-file"
              onchange={doImport}
            />
          </div>
          {#if exporting}
            <div class="tray">
              <IdentityExport identity={app.identity} onclose={() => (exporting = false)} />
            </div>
          {:else if locked}
            <div class="tray">
              <IdentityUnlock {locked} onopen={offer} oncancel={() => (locked = null)} />
            </div>
          {:else if offered}
            <div class="ask" role="alertdialog" aria-labelledby="identity-ask">
              <p id="identity-ask">
                {t('settings.identity.replaceBody', {
                  name: offered.name || t('settings.identity.unnamed'),
                  key: fingerprint(offered.pub),
                  current: app.identity.name || t('settings.identity.unnamed'),
                })}
              </p>
              <div class="line">
                <button class="btn quiet" onclick={() => (offered = null)}>{t('common.cancel')}</button>
                <button class="btn" onclick={doExport}>{t('settings.identity.exportFirst')}</button>
                <button class="btn danger" data-testid="identity-replace" onclick={replaceIdentity}>{t('settings.identity.replace')}</button>
              </div>
            </div>
          {/if}
          {#if importError}<p class="error-text" role="alert">{importError}</p>{/if}
          {#if imported}<p class="hint" role="status">{t('settings.identity.imported', { name: app.identity.name })}</p>{/if}
          {#if keyring.how}
            {@const how = keyring.how}
            <p class="hint" data-testid="keyring" data-how={how}>{t(`settings.keyring.${how}`)} {t('settings.keyring.backup')}</p>
            {#if stopping}
              <div class="ask" role="alertdialog" aria-labelledby="unseal-ask">
                <p id="unseal-ask"><strong>{t('settings.keyring.unsealTitle')}</strong> {t('settings.keyring.unsealBody')}</p>
                <div class="line">
                  <button class="btn quiet" use:autofocus onclick={() => (stopping = false)}>{t('common.cancel')}</button>
                  <button class="btn danger" data-testid="keyring-unseal-go" onclick={stopSealing}>{t('settings.keyring.unseal')}</button>
                </div>
              </div>
            {:else}
              <div class="line">
                {#if how !== 'sealed' && how !== 'next' && how !== 'boot' && how !== 'unsure'}
                  <button class="btn" disabled={sealing} data-testid="keyring-seal" onclick={sealNow}>{t('settings.keyring.seal')}</button>
                {/if}
                {#if how !== 'off'}
                  <button class="btn quiet" data-testid="keyring-unseal" onclick={() => (stopping = true)}>{t('settings.keyring.unseal')}</button>
                {/if}
              </div>
            {/if}
          {/if}
        </section>
      {:else if tab === 'voice'}
        <section>
          {#if !voice.supported}
            <p class="hint">
              {window.isSecureContext ? t('settings.voice.noBrowser') : t('settings.voice.needsHttps')}
            </p>
          {/if}
          <label class="field">
            <span class="label">{t('settings.voice.microphone')}</span>
            <select class="select" data-testid="input-device" bind:value={s.inputDevice} onchange={() => changed(true)}>
              <option value="">{t('settings.voice.systemDefault')}</option>
              {#each inputs as d, i (d.deviceId)}
                <option value={d.deviceId}>{d.label || t('settings.voice.microphoneN', { n: i + 1 })}</option>
              {/each}
            </select>
          </label>
          {#if pickOutput}
            <label class="field">
              <span class="label">{t('settings.voice.output')}</span>
              <select
                class="select"
                data-testid="output-device"
                bind:value={s.outputDevice}
                onchange={() => {
                  app.settings.save();
                  voice.applyOutput();
                }}
              >
                <option value="">{t('settings.voice.systemDefault')}</option>
                {#each outputs as d, i (d.deviceId)}
                  <option value={d.deviceId}>{d.label || t('settings.voice.outputN', { n: i + 1 })}</option>
                {/each}
              </select>
            </label>
          {/if}

          <div class="field">
            <span class="label">{t('settings.voice.othersHearMe')}</span>
            <div class="seg" role="radiogroup" aria-label={t('settings.voice.othersHearMe')}>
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
                {t('settings.voice.vad')}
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
                {t('settings.voice.open')}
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
                {t('settings.voice.ptt')}
              </button>
            </div>
          </div>

          {#if s.mode === 'ptt'}
            <div class="line">
              <span class="grow hint" data-testid="mode-says">
                {t(!elsewhere ? 'settings.voice.pttHint' : app.talkWay !== 'portal' ? 'settings.voice.pttHintAlso' : voice.pttElsewhere.state === 'refused' ? 'settings.voice.pttHint' : took !== 'same' ? 'settings.voice.pttHintPortalOther' : 'settings.voice.pttHintPortal')}
              </span>
              <button class="btn" data-testid="ptt-key" onclick={() => (capturing = true)}>
                {capturing ? t('settings.pressKey') : keyLabel(s.pttKey)}
              </button>
            </div>
            {#if app.talkWay}
              <!-- The desktop app only: a browser is told of no key pressed in another program. -->
              <label class="check">
                <input
                  type="checkbox"
                  data-testid="ptt-elsewhere"
                  disabled={app.talkWay === 'none'}
                  checked={elsewhere}
                  onchange={(e) => {
                    s.pttElsewhere = e.currentTarget.checked;
                    changed(false);
                  }}
                />
                <span>{t('settings.voice.elsewhere')}</span>
              </label>
              <p class="hint" data-testid="ptt-elsewhere-says">
                {app.talkWay === 'none'
                  ? t('settings.voice.elsewhereNone')
                  : app.talkWay === 'portal'
                    ? t('settings.voice.elsewherePortal')
                    : t('settings.voice.elsewhereLook')}
              </p>
              {#if elsewhere}
                {#if writes(s.pttKey) && voice.pttElsewhere.state !== 'refused' && took !== 'other'}
                  <p class="hint" data-testid="ptt-elsewhere-writes">
                    {app.talkWay === 'portal' ? t('settings.voice.elsewhereWritesPortal') : t('settings.voice.elsewhereWrites')}
                  </p>
                {/if}
                {#if voice.pttElsewhere.state === 'asked'}
                  <p class="hint" role="status">{t('settings.voice.elsewhereAsked')}</p>
                {:else if voice.pttElsewhere.state === 'refused'}
                  <p class="error-text" role="alert" data-testid="ptt-elsewhere-refused">
                    {app.talkWay === 'portal' ? t('settings.voice.elsewhereRefusedPortal') : t('settings.voice.elsewhereRefused')}
                  </p>
                {:else if voice.pttElsewhere.key}
                  <p class="hint" data-testid="ptt-elsewhere-key">{t('settings.voice.elsewhereKey', { key: voice.pttElsewhere.key })}</p>
                {/if}
              {/if}
            {/if}
          {:else if s.mode === 'open'}
            <p class="hint" data-testid="mode-says">{t('settings.voice.openHint')}</p>
          {/if}

          {#if s.mode === 'vad' && voice.noGate && voice.supported}
            <!-- Sliders for a gate that is not there would move nothing. -->
            <p class="hint" data-testid="no-gate">{t('settings.voice.noGate')}</p>
          {:else if s.mode === 'vad'}
            <label class="field">
              <span class="label">
                {t('settings.voice.gate')}
                <Term tip={t('settings.voice.gateTip')}><span class="mono">{s.gateThreshold} dB</span></Term>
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
                ? t('settings.voice.levelIdle')
                : voice.micVoice
                  ? t('settings.voice.levelVoice')
                  : t('settings.voice.levelNoise')}
            </p>
            <label class="field">
              <span class="label">
                <T k="settings.voice.hold" params={{ seconds: formatNumber(s.gateHold / 1000, { minimumFractionDigits: 2, maximumFractionDigits: 2 }) }}>
                  {#snippet term(words: string)}<Term tip={t('settings.voice.holdTip')}>{words}</Term>{/snippet}
                  {#snippet value(words: string)}<span class="mono">{words}</span>{/snippet}
                </T>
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
                <button class="btn" data-testid="mic-test" onclick={() => voice.stopTest()}>{t('settings.voice.stopTest')}</button>
              {:else if !voice.active}
                <button class="btn" data-testid="mic-test" onclick={() => voice.startTest()}>{t('settings.voice.test')}</button>
              {/if}
              <label class="check grow">
                <input
                  type="checkbox"
                  data-testid="mic-monitor"
                  checked={voice.monitoring}
                  disabled={!voice.testing && !voice.active}
                  onchange={(e) => voice.setMonitoring(e.currentTarget.checked)}
                />
                <span>{t('settings.voice.monitor')}</span>
              </label>
            </div>
            {#if voice.error && !voice.active}<p class="error-text" role="alert">{voice.error}</p>{/if}
          {/if}
          <label class="check">
            <input type="checkbox" data-testid="join-muted" bind:checked={s.joinMuted} onchange={() => changed(false)} />
            <span>{t('settings.voice.joinMuted')}</span>
          </label>
        </section>

        <section>
          <h3>{t('settings.sound.title')}</h3>
          <label class="check">
            <input type="checkbox" data-testid="noise-suppression" bind:checked={s.noiseSuppression} onchange={() => changed(true)} />
            <span>
              <Term tip={t('settings.sound.noiseTip')}>{t('settings.sound.noise')}</Term>
            </span>
          </label>
          <label class="check">
            <input type="checkbox" data-testid="echo-cancellation" bind:checked={s.echoCancellation} onchange={() => changed(true)} />
            <span>
              <Term tip={t('settings.sound.echoTip')}>{t('settings.sound.echo')}</Term>
            </span>
          </label>
          <label class="check">
            <input type="checkbox" data-testid="auto-gain" bind:checked={s.autoGainControl} onchange={() => changed(true)} />
            <span>
              <Term tip={t('settings.sound.gainTip')}>{t('settings.sound.gain')}</Term>
            </span>
          </label>
        </section>

        <section>
          <h3>{t('settings.tones.title')}</h3>
          <label class="check">
            <input type="checkbox" data-testid="cue-toggle" bind:checked={s.sounds} onchange={() => changed(false)} />
            <span>{t('settings.tones.toggle')}</span>
          </label>
          {#if s.sounds}
            <label class="field">
              <span class="label">{t('settings.tones.volume')}</span>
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
          <p class="hint">{t('settings.tones.hint')}</p>
        </section>

        {#if desktop}
          <section>
            <h3>{t('settings.keys.title')}</h3>
            {#each [['mute', 'settings.keys.mute'], ['deafen', 'settings.keys.deafen']] as const as [name, label] (name)}
              <div class="line">
                <span class="grow">
                  {#if name === 'deafen'}
                    <Term tip={t('settings.keys.deafenTip')}>{t(label)}</Term>
                  {:else}{t(label)}{/if}
                </span>
                <button class="btn" data-testid="desktop-key-{name}" onclick={() => (capturingDesktop = name)}>
                  {capturingDesktop === name ? t('settings.pressKey') : (s.desktopKeys[name] ?? t('settings.keys.none'))}
                </button>
                {#if s.desktopKeys[name]}
                  <button class="btn quiet" onclick={() => setDesktopKey(name, null)}>{t('settings.keys.none')}</button>
                {/if}
              </div>
              {#if taken === name || app.desktopKeysRefused.includes(name)}
                <p class="hint">{t('settings.keys.taken')}</p>
              {:else if notUsable === name}
                <p class="hint">{t('settings.keys.unusable')}</p>
              {/if}
            {/each}
            <p class="hint">
              <T k="settings.keys.rules">
                {#snippet modkey(words: string)}<Term tip={t('settings.keys.superTip')}>{words}</Term>{/snippet}
              </T>
            </p>
          </section>
        {/if}
      {:else if tab === 'camera'}
        <section>
          <CameraSettings />
        </section>
      {:else if tab === 'screen'}
        <section>
          <div class="field">
            <span class="label">{t('settings.screen.what')}</span>
            <div class="seg" role="radiogroup" aria-label={t('settings.screen.what')}>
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
                {t('settings.screen.detail')}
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
                {t('settings.screen.motion')}
              </button>
            </div>
          </div>
          <p class="hint">{t('settings.screen.hint')}</p>
          <div class="pair">
            <label class="field">
              <span class="label">
                <Term tip={t('settings.screen.resTip')}>{t('settings.screen.res')}</Term>
              </span>
              <select class="select" data-testid="screen-res" bind:value={s.screenRes} onchange={screenChanged}>
                <option value="720">720p</option>
                <option value="1080">1080p</option>
                <option value="1440">1440p</option>
                <option value="source">{t('settings.screen.source')}</option>
              </select>
            </label>
            <label class="field">
              <span class="label">
                <Term tip={t('settings.screen.fpsTip')}>{t('settings.screen.fps')}</Term>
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
              <Term tip={t('settings.screen.bitrateTip')}>{t('settings.screen.bitrate')}</Term>
            </span>
            <select class="select" data-testid="screen-mbit" bind:value={s.screenMbit} onchange={screenChanged}>
              <option value={0}>{t('settings.screen.auto')}</option>
              {#each SCREEN_MBIT as m (m)}
                <option value={m}>{m} Mbit/s</option>
              {/each}
            </select>
          </label>
          <p class="hint">{t('settings.screen.upTo', { mbit })}</p>
          {#if voice.shareStats}
            <p class="hint" data-testid="screen-stats">{t('settings.screen.now', { detail: shareDetail(voice.shareStats) })}</p>
          {/if}
          <ShareSound />
          {#if window.schatterDesktop?.shareTitle}
            <label class="check">
              <input type="checkbox" data-testid="send-window-title" bind:checked={s.sendWindowTitle} onchange={() => changed(false)} />
              <span>{t('settings.screen.title')}</span>
            </label>
            <p class="hint">{t('settings.screen.titleHint')}</p>
          {/if}
          {#if gpu}
            <label class="check">
              <input type="checkbox" data-testid="gpu-encoding" checked={gpu.on} onchange={(e) => void setGpu(e.currentTarget.checked)} />
              <span>{t('settings.screen.gpu')}</span>
            </label>
            <p class="hint">
              {t('settings.screen.gpuHint')}
              {#if gpu.on !== gpu.running}{t('settings.screen.gpuRestart')}{/if}
            </p>
          {/if}
        </section>
      {:else if tab === 'messages'}
        <section>
          <h3>{t('settings.messages.notifications')}</h3>
          <label class="check">
            <input
              type="checkbox"
              data-testid="notifications-toggle"
              bind:checked={s.notifications}
              disabled={typeof Notification === 'undefined' && !window.schatterDesktop}
              onchange={toggleNotifications}
            />
            <span>{t('settings.messages.notify')}</span>
          </label>
          {#if notifyDenied}
            <p class="hint">{t('settings.messages.denied')}</p>
          {/if}
          <label class="check">
            <input
              type="checkbox"
              data-testid="notify-preview"
              bind:checked={s.notifyPreview}
              disabled={!s.notifications}
              onchange={() => changed(false)}
            />
            <span>{t('settings.messages.preview')}</span>
          </label>
          <label class="check">
            <input
              type="checkbox"
              data-testid="notify-reactions"
              bind:checked={s.notifyReactions}
              disabled={!s.notifications}
              onchange={() => changed(false)}
            />
            <span>{t('settings.messages.reactions')}</span>
          </label>
          <p class="hint">{t('settings.messages.countHint')}</p>
        </section>
        <section>
          <h3>{t('settings.messages.blink')}</h3>
          {#each ATTENTION_LABEL as [trigger, label] (trigger)}
            <label class="check">
              <input type="checkbox" data-testid="blink-{trigger}" bind:checked={s.attention[trigger]} onchange={() => app.settings.save()} />
              <span>{t(label)}</span>
            </label>
          {/each}
          <p class="hint">{t(window.schatterDesktop ? 'settings.messages.blinkHint' : 'settings.messages.blinkHintBrowser')}</p>
        </section>
        <section>
          <h3>{t('settings.messages.photos')}</h3>
          <label class="check">
            <input type="checkbox" data-testid="strip-location" bind:checked={s.stripLocation} onchange={() => changed(false)} />
            <span>{t('settings.messages.location')}</span>
          </label>
        </section>
      {:else if tab === 'look'}
        <section>
          <label class="field">
            <span class="label">{t('settings.language.label')}</span>
            <select class="select" data-testid="language" bind:value={s.language} onchange={() => app.settings.save()}>
              <option value="system">{t('settings.language.system')}</option>
              {#each LOCALES as locale (locale.id)}
                <option value={locale.id}>{locale.name}</option>
              {/each}
            </select>
          </label>
          <div class="themes" role="radiogroup" aria-label={t('settings.look.theme')}>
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
              <span class="truncate">{t('settings.look.system')}</span>
            </button>
            {#each THEMES as theme (theme.id)}
              <button
                type="button"
                role="radio"
                class="theme"
                data-testid="theme-{theme.id}"
                aria-checked={s.theme === theme.id}
                onclick={() => pickTheme(theme.id)}
              >
                <span class="look" data-theme={theme.id} aria-hidden="true">
                  <b class="rail"></b><b class="side"></b>
                  <span class="half"><i class="line"></i><i class="pill"></i></span>
                </span>
                <span class="truncate">{THEME_NAME[theme.id] ? t(THEME_NAME[theme.id]) : theme.name}</span>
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
              <T k="settings.look.accent">
                {#snippet accent(words: string)}<Term tip={t('settings.look.accentTip')}>{words}</Term>{/snippet}
              </T>
            </span>
          </label>
          <div class="picks" role="group" aria-label={t('settings.look.picks')}>
            {#each ACCENT_PICKS as pick, i (pick.key)}
              <button
                type="button"
                class="pick"
                data-testid="accent-pick-{pick.key}"
                aria-pressed={s.accent?.hue === pick.hue && s.accent?.chroma === pick.chroma}
                title={t(PICK_NAME[pick.key])}
                aria-label={t(PICK_NAME[pick.key])}
                style:--pick={pickColours[i]}
                onclick={() => pickAccent(pick.hue, pick.chroma)}
              ></button>
            {/each}
          </div>
          {#if s.accent}
            <div class="preview" data-testid="accent-preview" aria-hidden="true">
              <span class="sample">{t('settings.look.preview')}</span>
              <span class="sample-text">{t('settings.look.preview')}</span>
            </div>
            <div class="pair">
              <label class="field">
                <span class="label">{t('settings.look.colour')}</span>
                <span class="spectrum" aria-hidden="true">
                  {#each hueColours as colour, i (i)}<i style:background={colour}></i>{/each}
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
                <span class="label">{t('settings.look.strength')}</span>
                <span class="spectrum" aria-hidden="true">
                  {#each partColours as colour, i (i)}<i style:background={colour}></i>{/each}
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
            <p class="hint">{t('settings.look.accentHint')}</p>
          {/if}
          <label class="check">
            <input type="checkbox" data-testid="faces-toggle" bind:checked={s.faces} onchange={() => changed(false)} />
            <span>{t('settings.look.faces')}</span>
          </label>
          <label class="check">
            <input type="checkbox" data-testid="less-motion-toggle" bind:checked={s.lessMotion} onchange={() => changed(false)} />
            <span>{t('settings.look.lessMotion')}</span>
          </label>
        </section>
      {:else if tab === 'keys'}
        <section data-testid="window-keys">
          {#each windowKeys as k (k.action)}
            <div class="line">
              <span class="grow">{t(`settings.shortcuts.${k.action}`)}</span>
              <span class="mono" data-testid="window-key-{k.action}">{k.shown}</span>
            </div>
          {/each}
          <p class="hint">{t('settings.shortcuts.hint')}</p>
          {#if !desktop}<p class="hint">{t('settings.shortcuts.browser')}</p>{/if}
        </section>
      {:else}
        <section>
          <p class="hint" data-testid="version">
            {#if desktop?.version}
              <T k="settings.about.versionDesktop" params={{ version: __APP_VERSION__, build: __APP_BUILD__, desktop: desktop.version }}>
                {#snippet mono(words: string)}<span class="mono">{words}</span>{/snippet}
              </T>
            {:else}
              <T k="settings.about.version" params={{ version: __APP_VERSION__, build: __APP_BUILD__ }}>
                {#snippet mono(words: string)}<span class="mono">{words}</span>{/snippet}
              </T>
            {/if}
          </p>
          <p class="hint">
            <T k="settings.about.source">
              {#snippet source(words: string)}<a href={__APP_SOURCE__} target="_blank" rel="noopener noreferrer" data-testid="source-link">{words}</a>{/snippet}
            </T>
          </p>
        </section>
        {#if app.homeOffers.length > 0}
          <section>
            <h3>{t('settings.about.getApp')}</h3>
            {#if app.homeOffers.length > 1}<p class="hint">{t('settings.about.twoApps')}</p>{/if}
            {#each app.homeOffers as offer (offer.app)}
              <div class="offer" data-testid="offer-{offer.app}">
                <h4>{t(offer.app === 'native' ? 'settings.about.nativeApp' : 'settings.about.webApp')}</h4>
                <p class="hint">{t(offer.app === 'native' ? 'settings.about.nativeHint' : 'settings.about.appHint')}</p>
                <p class="hint">
                  <a href={offer.href} target="_blank" rel="noopener" data-testid="{offer.app}-download">{t('settings.about.download', { version: offer.version })}</a>
                  ({formatBytes(offer.size)})
                </p>
                <p class="hint">
                  <!-- i18n-check: an algorithm's name, the same in every language -->
                  <Term tip={t('settings.about.hashTip')}>SHA-256</Term>: <code class="hash selectable">{offer.sha256}</code>
                </p>
              </div>
            {/each}
          </section>
        {/if}
        <section>
          <h3>{t('settings.about.log')}</h3>
          <p class="hint">{t('settings.about.logHint')}</p>
          <div class="row"><button class="btn" data-testid="stream-log" onclick={saveStreamLog}>{t('settings.about.logSave')}</button></div>
          {#if noStreamLog}<p class="hint" role="status">{t('settings.about.logNone')}</p>{/if}
        </section>
        <section>
          <h3>{t('settings.about.changes')}</h3>
          <p class="hint">{t('settings.about.changesHint')}</p>
          <Changelog desktopVersion={desktop?.version} />
        </section>
        {#if desktop && (app.appUpdate || app.appOffer)}
          {@const u = app.appUpdate}
          {@const offer = app.appOffer}
          <section data-testid="app-update-settings">
            <h3>{t('settings.about.update')}</h3>
            {#if u?.state === 'loading'}
              <p class="hint">{t('sidebar.app.updateLoading', { version: u.version, server: u.server, part: u.part })}</p>
            {:else if u?.state === 'ready'}
              <p class="hint">{t('sidebar.app.updateLoaded', { version: u.version })}</p>
              <button class="btn primary" onclick={() => app.restartToUpdate()}>{t('sidebar.app.restart')}</button>
            {:else if offer}
              <p class="hint">{t('sidebar.app.updateOffer', { version: offer.version, server: offer.server })}</p>
              {#if offer.self}
                <p class="hint">{t('settings.about.updateSigned')}</p>
                <button class="btn" onclick={() => app.loadAppUpdate(offer)}>{t('sidebar.app.update')}</button>
              {:else}
                <!-- The browser loads it, and nothing checks what it gets. -->
                <p class="hint">{t('settings.about.updateHint', { server: offer.server })}</p>
                <p class="hint">
                  <a href={offer.href} target="_blank" rel="noopener">{t('settings.about.download', { version: offer.version })}</a>
                  ({formatBytes(offer.size)})
                </p>
              {/if}
            {/if}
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

  .ask {
    display: grid;
    gap: var(--s2);
    padding: var(--s3);
    border-radius: var(--radius-s);
    background: var(--danger-soft);
  }

  /* What a button above opened, set off from the page. */
  .tray {
    padding: var(--s4);
    border-radius: var(--radius-s);
    background: var(--surface-side);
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

  /* The band of a card, at half its size: 150 by 48. */
  .band {
    flex: none;
    width: 150px;
    aspect-ratio: 300 / 96;
    overflow: hidden;
    border-radius: var(--radius-s);
    background-color: var(--surface-rail);
    background-size: cover;
    background-position: center;
  }

  .key {
    flex: 1;
    display: grid;
    color: var(--text-2);
  }

  .offer {
    display: grid;
    gap: var(--s1);
    margin-top: var(--s3);
  }

  .offer h4,
  .offer p {
    margin: 0;
  }

  .offer h4 {
    font-size: inherit;
    font-weight: var(--w-strong);
  }

  .hash {
    font-family: var(--mono);
    overflow-wrap: anywhere;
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
  }

  /* Quick picks for an accent of one's own, each in the colour it would be in this theme. */
  .picks {
    display: flex;
    flex-wrap: wrap;
    gap: var(--s2);
  }

  .pick {
    width: var(--h-small);
    height: var(--h-small);
    padding: 2px;
    border: 2px solid transparent;
    border-radius: var(--radius-full);
    background: var(--pick) content-box;
    cursor: pointer;
  }

  .pick[aria-pressed='true'] {
    border-color: var(--text);
  }

  /* The accent as it is worn: as a ground with writing on it, and as writing. */
  .preview {
    display: flex;
    align-items: center;
    gap: var(--s3);
  }

  .preview .sample {
    padding: var(--s1) var(--s3);
    border-radius: var(--radius-s);
    background: var(--accent);
    color: var(--on-accent);
  }

  .preview .sample-text {
    color: var(--accent);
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
