<script lang="ts">
  // The desktop app's identity is sealed with the system's keyring, and the keyring does not open
  // it. Shown instead of the app, which has nobody to be until then (main.ts). Nothing is changed
  // unless the person says what is to happen.
  import { onDestroy } from 'svelte';
  import { autofocus } from '../lib/actions';
  import { t } from '../lib/i18n.svelte';
  import { IDENTITY_EXT, IDENTITY_MOST, readIdentity, type Identity, type Locked } from '../lib/identity';
  import { keyring } from '../lib/keyring.svelte';
  import type { KeyringWhy } from '../lib/protocol';
  import { followTheme } from '../lib/themes';
  import { cleanName, fingerprint } from '../lib/util';
  import IdentityUnlock from './IdentityUnlock.svelte';

  let { first, onopen }: { first: KeyringWhy; onopen: () => void } = $props();

  // svelte-ignore state_referenced_locally
  let why = $state<KeyringWhy>(first);
  let busy = $state(false);
  let asked = $state(false);
  let locked = $state.raw<Locked | null>(null);
  let error = $state<string | null>(null);
  let fileInput = $state<HTMLInputElement>();
  let gone = false;
  /** An answer that may take as long as a person does is waited for, by one at a time. */
  let waiting = false;
  const whose = keyring.whose;

  followTheme();

  async function look(again: boolean) {
    if (again) busy = true;
    // The system may be asking the person right now: that takes as long as it takes.
    const now = await keyring.open({ ms: again ? 3000 : 60_000, again });
    if (again) busy = false;
    if (gone) return;
    if (!now) {
      // Who was asked for is there: a file still being opened replaces nobody.
      gone = true;
      await keyring.clean().catch((e) => console.error('[schatter] the keyring', e));
      return onopen();
    }
    why = now;
    if (now === 'late') void wait();
  }
  async function wait() {
    if (waiting) return;
    waiting = true;
    while (why === 'late' && !gone) await look(false);
    waiting = false;
  }
  // svelte-ignore state_referenced_locally
  if (first === 'late') void wait();
  onDestroy(() => (gone = true));

  async function takeFile(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = '';
    if (!file) return;
    error = null;
    try {
      if (file.size > IDENTITY_MOST) throw new Error(t('core.identity.notFile'));
      const found = readIdentity(await file.text());
      if ('locked' in found) locked = found.locked;
      else take(found);
    } catch (err) {
      error = (err as Error).message;
    }
  }

  function take(id: Identity | null) {
    if (gone) return;
    if (keyring.replaceShut(id && { ...id, name: id.name || cleanName(whose.name) })) onopen();
    else error = t('core.keyring.notKept');
  }
</script>

<div class="locked" data-testid="identity-locked">
  <div class="box">
    <img class="mark" src="/favicon.svg" alt="" width="48" height="48" draggable="false" />
    <h1>{t('core.keyring.title')}</h1>
    {#if whose.pub}
      <p class="whose">{t('core.keyring.whose', { name: whose.name || t('settings.identity.unnamed'), key: fingerprint(whose.pub) })}</p>
    {/if}
    {#if locked}
      <IdentityUnlock {locked} onopen={take} oncancel={() => (locked = null)} />
    {:else}
      <p role="status" data-testid="locked-why" data-why={why}>{t(`core.keyring.${why === 'asks' ? 'locked' : why}`)}</p>
      <p class="hint">{t('core.keyring.kept')}</p>
      <button class="btn primary" disabled={busy} data-testid="locked-again" onclick={() => look(true)}>{t('core.view.again')}</button>
      <button class="btn" data-testid="locked-file" onclick={() => fileInput?.click()}>{t('core.keyring.file')}</button>
      <input bind:this={fileInput} type="file" accept=".{IDENTITY_EXT},.json,application/json" hidden data-testid="locked-file-input" onchange={takeFile} />
      {#if asked}
        <div class="ask">
          <p>{t('core.keyring.freshAsk')}</p>
          <div class="line">
            <button class="btn quiet" use:autofocus onclick={() => (asked = false)}>{t('common.cancel')}</button>
            <button class="btn danger" data-testid="locked-fresh-go" onclick={() => take(null)}>{t('core.keyring.freshGo')}</button>
          </div>
        </div>
      {:else}
        <button class="btn quiet" data-testid="locked-fresh" onclick={() => (asked = true)}>{t('core.keyring.fresh')}</button>
      {/if}
    {/if}
    {#if error}<p class="error-text" role="alert">{error}</p>{/if}
  </div>
</div>

<style>
  .locked {
    min-height: 100dvh;
    display: grid;
    place-items: center;
    padding: var(--s5);
    background: var(--surface);
  }

  .box {
    width: min(400px, 100%);
    display: grid;
    gap: var(--s4);
  }

  h1 {
    font-size: var(--fs-l);
  }

  .whose {
    color: var(--text-2);
  }

  .ask {
    display: grid;
    gap: var(--s2);
    padding: var(--s3);
    border-radius: var(--radius-s);
    background: var(--danger-soft);
  }

  .line {
    display: flex;
    justify-content: flex-end;
    flex-wrap: wrap;
    gap: var(--s2);
  }
</style>
