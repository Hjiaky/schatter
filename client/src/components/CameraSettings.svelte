<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { choosable } from '../lib/devices';
  import { formatNumber, t } from '../lib/i18n.svelte';
  import CameraPicture from './CameraPicture.svelte';
  import Term from './Term.svelte';

  /**
   * Which camera, how large and how often. `short`: only which one, in the question before it goes
   * on, where the picture stands above already.
   */
  let { short = false }: { short?: boolean } = $props();

  const voice = app.voice;
  const camera = voice.camera;
  const s = $derived(app.settings.data);
  const mbit = $derived(formatNumber(camera.profile.maxBitrate / 1_000_000, { maximumFractionDigits: 1 }));

  let devices = $state<MediaDeviceInfo[]>([]);
  const cameras = $derived(choosable(devices, 'videoinput'));
  const list = () => void voice.listDevices().then((all) => (devices = all));
  $effect(() => {
    // What they are called is only known once one was opened.
    void camera.preview;
    void camera.capture;
    list();
  });
  $effect(() => {
    const md = navigator.mediaDevices;
    if (typeof md?.addEventListener !== 'function') return;
    md.addEventListener('devicechange', list);
    return () => md.removeEventListener('devicechange', list);
  });

  function changed() {
    app.settings.save();
    void camera.refresh();
  }

  // What was only looked at in the settings ends with them.
  $effect(() => () => {
    if (!short && !camera.asking) camera.lookAway();
  });
  const shown = $derived(camera.capture ?? camera.preview);
</script>

<label class="field">
  <span class="label">{t('settings.camera.device')}</span>
  <select class="select" data-testid={short ? 'camera-device-ask' : 'camera-device'} bind:value={s.cameraDevice} onchange={changed}>
    <option value="">{t('settings.voice.systemDefault')}</option>
    {#each cameras as d, i (d.deviceId)}
      <option value={d.deviceId}>{d.label || t('settings.camera.deviceN', { n: i + 1 })}</option>
    {/each}
  </select>
</label>
{#if !short}
  <div class="pair">
    <label class="field">
      <span class="label"><Term tip={t('settings.camera.resTip')}>{t('settings.camera.res')}</Term></span>
      <select class="select" data-testid="camera-res" bind:value={s.cameraRes} onchange={changed}>
        <option value="360">360p</option>
        <option value="720">720p</option>
        <option value="1080">1080p</option>
      </select>
    </label>
    <label class="field">
      <span class="label"><Term tip={t('settings.camera.fpsTip')}>{t('settings.camera.fps')}</Term></span>
      <select class="select" data-testid="camera-fps" bind:value={s.cameraFps} onchange={changed}>
        <option value={15}>15 fps</option>
        <option value={30}>30 fps</option>
      </select>
    </label>
  </div>
  <p class="hint">{t('settings.camera.upTo', { mbit })}</p>
  {#if shown}
    <div class="look" data-testid="camera-settings-look"><CameraPicture stream={shown} /></div>
  {:else if camera.error}
    <p class="hint" role="alert">{camera.error}</p>
  {/if}
  {#if !camera.capture}
    <button class="btn" data-testid="camera-look-toggle" onclick={() => (camera.preview ? camera.lookAway() : void camera.look())}>
      {camera.preview ? t('settings.camera.lookAway') : t('settings.camera.look')}
    </button>
  {/if}
  <label class="check">
    <input type="checkbox" data-testid="camera-ask" bind:checked={s.cameraPreview} onchange={() => app.settings.save()} />
    <span>{t('settings.camera.ask')}</span>
  </label>
  <p class="hint">{t('settings.camera.askHint')}</p>
  <p class="hint">{t('voice.camera.stills')}</p>
{/if}

<style>
  .look {
    aspect-ratio: 16 / 9;
    max-height: 40dvh;
    border-radius: var(--radius-s);
    background: var(--media);
    overflow: hidden;
  }

  .btn {
    justify-self: start;
  }

  p {
    margin: 0;
  }
</style>
