<script lang="ts">
  // Saving the identity as a file, with a password on it or without. Stands in the settings, and in
  // a dialog before another identity takes its place (Dialogs.svelte).
  import { onDestroy } from 'svelte';
  import { autofocus } from '../lib/actions';
  import { t, type Key } from '../lib/i18n.svelte';
  import { downloadIdentity, exportIdentity, lockIdentity, passwordProblem, type Identity, type Work } from '../lib/identity';

  let { identity, onclose }: { identity: Identity; onclose: () => void } = $props();

  let protect = $state(true);
  let password = $state('');
  let again = $state('');
  let error = $state<string | null>(null);
  let work = $state.raw<Work<string> | null>(null);

  async function save(e: SubmitEvent) {
    e.preventDefault();
    if (work) return;
    error = null;
    if (!protect) {
      downloadIdentity(identity, exportIdentity(identity));
      return onclose();
    }
    const problem = passwordProblem(password);
    if (problem) return void (error = t(problem as Key));
    // Compared as they are made into the key: the same letter typed two ways is the same.
    if (password.normalize('NFKC') !== again.normalize('NFKC')) return void (error = t('settings.identity.passwordDiffers'));
    work = lockIdentity(identity, password);
    try {
      downloadIdentity(identity, await work.done);
      onclose();
    } catch (err) {
      error = (err as Error).message;
    }
    work = null;
  }

  onDestroy(() => {
    work?.stop();
    password = again = '';
  });
</script>

<form onsubmit={save} data-testid="identity-export-form">
  <p class="hint">{t('settings.identity.exportBody')}</p>
  <label class="check">
    <input type="checkbox" bind:checked={protect} disabled={!!work} data-testid="export-protect" />
    <span>{t('settings.identity.protect')}</span>
  </label>
  {#if protect}
    <label class="field">
      <span class="label">{t('settings.identity.password')}</span>
      <input class="input" type="password" autocomplete="new-password" bind:value={password} disabled={!!work} data-testid="export-password" use:autofocus />
    </label>
    <label class="field">
      <span class="label">{t('settings.identity.passwordAgain')}</span>
      <input class="input" type="password" autocomplete="new-password" bind:value={again} disabled={!!work} data-testid="export-again" />
    </label>
    <p class="hint">{t('settings.identity.passwordLost')}</p>
  {:else}
    <p class="hint">{t('settings.identity.unprotected')}</p>
  {/if}
  {#if error}<p class="error-text" role="alert" data-testid="export-error">{error}</p>{/if}
  <div class="actions">
    <button type="button" class="btn quiet" onclick={onclose}>{t('common.cancel')}</button>
    <button class="btn primary" disabled={!!work} data-testid="export-save">{t(work ? 'settings.identity.locking' : 'settings.identity.save')}</button>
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
