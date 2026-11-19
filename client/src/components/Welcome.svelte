<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n.svelte';
  import { MAX_NAME_LEN } from '../lib/protocol';
  import { autofocus } from '../lib/actions';

  let name = $state('');

  function submit(e: SubmitEvent) {
    e.preventDefault();
    app.setName(name);
  }
</script>

<div class="welcome">
  <form onsubmit={submit}>
    <h1>Schatter</h1>
    <label class="field">
      <span class="label">{t('sidebar.welcome.name')}</span>
      <input
        class="input"
        data-testid="name-input"
        bind:value={name}
        maxlength={MAX_NAME_LEN}
        autocomplete="nickname"
        spellcheck="false"
        use:autofocus
      />
    </label>
    <button class="btn primary" data-testid="name-submit" disabled={!name.trim()}>{t('sidebar.welcome.continue')}</button>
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
