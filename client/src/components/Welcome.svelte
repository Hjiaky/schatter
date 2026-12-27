<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n.svelte';
  import { autofocus } from '../lib/actions';
  import { cleanName, fingerprint, nameError } from '../lib/util';
  import { IDENTITY_EXT, IDENTITY_MOST, readIdentity, type Identity, type Locked } from '../lib/identity';
  import IdentityUnlock from './IdentityUnlock.svelte';

  let name = $state('');
  // What a server would refuse is said here, while it can still be changed.
  const problem = $derived(name.trim() ? nameError(cleanName(name), app.nameLimit) : null);

  // Starting from an identity file instead of a new key, as in the native client. One with a name
  // starts at once; one without is given the name asked for here.
  let fileInput = $state<HTMLInputElement>();
  let taken = $state<string | null>(null);
  let fileError = $state<string | null>(null);
  let locked = $state.raw<Locked | null>(null);
  function take(id: Identity) {
    locked = null;
    if (app.takeIdentity(id)) taken = id.pub;
    else fileError = t('core.keyring.notKept');
  }
  async function takeFile(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = '';
    if (!file) return;
    fileError = null;
    try {
      if (file.size > IDENTITY_MOST) throw new Error(t('core.identity.notFile'));
      const found = readIdentity(await file.text());
      if ('locked' in found) locked = found.locked;
      else take(found);
    } catch (err) {
      fileError = (err as Error).message;
    }
  }

  function submit(e: SubmitEvent) {
    e.preventDefault();
    app.setName(name);
  }
</script>

<div class="welcome">
  {#if locked}
    <div class="column">
      <h1>{t('settings.identity.unlockTitle')}</h1>
      <IdentityUnlock {locked} onopen={take} oncancel={() => (locked = null)} />
    </div>
  {:else}
  <form class="column" onsubmit={submit}>
    <img class="mark" src="/favicon.svg" alt="" width="48" height="48" draggable="false" />
    <h1>Schatter</h1>
    <label class="field">
      <span class="label">{t('sidebar.welcome.name')}</span>
      <input
        class="input"
        data-testid="name-input"
        bind:value={name}
        maxlength={app.nameLimit}
        autocomplete="nickname"
        spellcheck="false"
        use:autofocus
      />
    </label>
    {#if problem}<p class="error-text" role="alert" data-testid="name-error">{problem}</p>{/if}
    <button class="btn primary" data-testid="name-submit" disabled={!name.trim() || !!problem}>{t('sidebar.welcome.continue')}</button>
    {#if taken}
      <p class="hint" role="status">{t('sidebar.welcome.taken', { key: fingerprint(taken) })}</p>
    {:else}
      <p class="hint">{t('sidebar.welcome.hint')}</p>
    {/if}
    <button type="button" class="btn quiet" data-testid="welcome-file" onclick={() => fileInput?.click()}>{t('sidebar.welcome.file')}</button>
    <input bind:this={fileInput} type="file" accept=".{IDENTITY_EXT},.json,application/json" hidden data-testid="welcome-identity-file" onchange={takeFile} />
    {#if fileError}<p class="error-text" role="alert">{fileError}</p>{/if}
  </form>
  {/if}
</div>

<style>
  .welcome {
    height: 100dvh;
    display: grid;
    place-items: center;
    padding: var(--s5);
    background: var(--surface);
  }

  .column {
    width: min(320px, 100%);
    display: grid;
    gap: var(--s4);
  }

  h1 {
    font-size: var(--fs-l);
    margin-bottom: var(--s5);
  }

  .hint {
    margin-top: var(--s2);
  }
</style>
