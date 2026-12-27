<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n.svelte';
  import CameraPicture from './CameraPicture.svelte';
  import CameraSettings from './CameraSettings.svelte';
  import Icon from './Icon.svelte';
  import Modal from './Modal.svelte';

  /** What our camera shows, before anybody else sees it, and what the others will see of it. */
  const camera = app.voice.camera;
  const turns = $derived(camera.two && matchMedia('(pointer: coarse)').matches);
</script>

<Modal title={t('voice.camera.title')} onclose={() => camera.lookAway()}>
  <div class="ask">
    <div class="look" data-testid="camera-look">
      {#if camera.preview}
        <CameraPicture stream={camera.preview} />
        <span class="hint note">{t('voice.camera.notYet')}</span>
        {#if turns}
          <button class="icon-btn turn" data-testid="camera-look-turn" aria-label={t('voice.camera.turn')} title={t('voice.camera.turn')} onclick={() => void camera.flip()}>
            <Icon name="turn" size={16} />
          </button>
        {/if}
      {:else if camera.error}
        <p class="wrong" role="alert">{camera.error}</p>
      {:else}
        <span class="breath" aria-label={t('voice.camera.waiting')}></span>
      {/if}
    </div>
    <CameraSettings short />
    <p class="hint" data-testid="camera-stills-hint">{t('voice.camera.stills')}</p>
    <div class="row">
      <button class="btn" onclick={() => camera.lookAway()}>{t('common.cancel')}</button>
      <button class="btn primary" data-testid="camera-go" disabled={!camera.preview || !app.voice.connected} onclick={() => void camera.go()}>
        {t('voice.camera.go')}
      </button>
    </div>
  </div>
</Modal>

<style>
  .ask {
    display: grid;
    gap: var(--s4);
  }

  .look {
    position: relative;
    display: grid;
    place-items: center;
    aspect-ratio: 16 / 9;
    max-height: 50dvh;
    border-radius: var(--radius-s);
    background: var(--media);
    color: var(--on-media);
    overflow: hidden;
  }

  .look :global(video) {
    position: absolute;
    inset: 0;
  }

  .wrong {
    margin: 0;
    padding: var(--s4);
    text-align: center;
  }

  .note {
    position: absolute;
    left: var(--s2);
    bottom: var(--s2);
    padding: 0 var(--s2);
    border-radius: var(--radius-s);
    background: var(--media-scrim);
    color: var(--on-media);
  }

  .turn {
    position: absolute;
    top: var(--s2);
    right: var(--s2);
    color: var(--on-media);
    background: var(--media-scrim);
  }

  .row {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: var(--s2);
  }

  p {
    margin: 0;
  }
</style>
