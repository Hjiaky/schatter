<script lang="ts">
  // The password of an identity file, wherever one is taken: at the first start, in the settings,
  // dropped on the window, and where the system's keyring does not open what is kept (Locked.svelte).
  // It knows nothing of the app, which is not there yet in the last of these.
  import { onDestroy } from 'svelte';
  import { autofocus } from '../lib/actions';
  import { t } from '../lib/i18n.svelte';
  import { lockedName, unlockIdentity, type Identity, type Locked, type Work } from '../lib/identity';

  let { locked, onopen, oncancel }: { locked: Locked; onopen: (id: Identity) => void; oncancel: () => void } = $props();

  let password = $state('');
  let error = $state<string | null>(null);
  let work = $state.raw<Work<Identity> | null>(null);
  let field = $state<HTMLInputElement>();

  async function open(e: SubmitEvent) {
    e.preventDefault();
    if (work || !password) return;
    error = null;
    work = unlockIdentity(locked, password);
    try {
      const id = await work.done;
      password = '';
      onopen(id);
    } catch (err) {
      // To be tried again as often as wanted: the file is on their own disk.
      error = (err as Error).message;
      queueMicrotask(() => field?.select());
    }
    work = null;
  }

  onDestroy(() => {
    work?.stop();
    password = '';
  });
</script>

<form onsubmit={open} data-testid="identity-unlock-form">
  <p class="hint">{t('settings.identity.unlockBody', { name: lockedName(locked) })}</p>
  <label class="field">
    <span class="label">{t('settings.identity.password')}</span>
    <input class="input" type="password" autocomplete="off" bind:value={password} bind:this={field} readonly={!!work} data-testid="unlock-password" use:autofocus />
  </label>
  {#if error}<p class="error-text" role="alert" data-testid="unlock-error">{error}</p>{/if}
  <p class="hint">{t('settings.identity.unlockLost')}</p>
  <div class="actions">
    <button type="button" class="btn quiet" onclick={oncancel}>{t('common.cancel')}</button>
    <button class="btn primary" disabled={!!work || !password} data-testid="unlock-go">{t(work ? 'settings.identity.unlocking' : 'settings.identity.unlock')}</button>
  </div>
</form>

<style>
  form {
    display: grid;
    gap: var(--s4);
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    flex-wrap: wrap;
    gap: var(--s2);
  }
</style>
