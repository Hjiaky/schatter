<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n.svelte';
  import { autofocus } from '../lib/actions';
  import { cleanName, nameError } from '../lib/util';

  let name = $state('');
  // What a server would refuse is said here, while it can still be changed.
  const problem = $derived(name.trim() ? nameError(cleanName(name), app.nameLimit) : null);

  function submit(e: SubmitEvent) {
    e.preventDefault();
    app.setName(name);
  }
</script>

<div class="welcome">
  <form onsubmit={submit}>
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
    <p class="hint">{t('sidebar.welcome.hint')}</p>
  </form>
</div>

<style>
  .welcome {
    height: 100dvh;
    display: grid;
    place-items: center;
    padding: var(--s5);
    background: var(--surface);
  }

  form {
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
