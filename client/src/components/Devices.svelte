<script lang="ts">
  // One's own devices on one server with encrypted channels: each app and each browser is one.
  import { autofocus } from '../lib/actions';
  import { t } from '../lib/i18n.svelte';
  import { MAX_OWN, kindName } from '../lib/mls/words';
  import type { ServerConn } from '../lib/server.svelte';
  import { formatDate, shortId } from '../lib/util';

  let { conn, several }: { conn: ServerConn; several: boolean } = $props();

  const mine = $derived([...conn.devices].sort((a, b) => Number(b.key === conn.enc.key) - Number(a.key === conn.enc.key) || b.ts - a.ts));
  let asked = $state<string | null>(null);
</script>

<section data-testid="own-devices">
  <h3>{t('encrypted.own')}{several ? ` · ${conn.name}` : ''}</h3>
  <p class="hint">{t('encrypted.ownWhy', { count: MAX_OWN })}</p>
  {#if conn.enc.trouble}
    <p class="error-text" role="alert" data-testid="own-trouble">{t(conn.enc.trouble === 'lacks' ? 'encrypted.cannot' : conn.enc.trouble === 'storage' ? 'encrypted.cannotStore' : 'encrypted.cannotEnded')}</p>
  {/if}
  {#if conn.deviceOut === 'full'}<p class="error-text" role="alert" data-testid="own-full">{t('encrypted.ownFull', { count: MAX_OWN })}</p>{/if}
  {#if conn.deviceOut === 'removed' || conn.deviceOut === 'copied'}
    <p class="error-text" role="alert" data-testid="own-gone">{t(conn.deviceOut === 'copied' ? 'encrypted.copied' : 'encrypted.ownGone')}</p>
    <div><button class="btn" data-testid="own-again" onclick={() => conn.addDevice()}>{t('encrypted.ownAgain')}</button></div>
  {/if}
  <ul>
    {#each mine as d (d.key)}
      {@const here = d.key === conn.enc.key}
      <li>
        <div class="line">
          <span class="words">
            <span>{kindName(d.kind)} <span class="mono hint" title={d.key}>{shortId(d.key)}</span></span>
            <span class="hint">{here ? t('encrypted.ownThis') : d.seen ? t('encrypted.ownSeen', { date: formatDate(d.seen) }) : t('encrypted.ownSince', { date: formatDate(d.ts) })}</span>
          </span>
          {#if !here}
            <button class="btn quiet" data-testid="device-remove" aria-label="{t('encrypted.ownRemove')}: {kindName(d.kind)} {shortId(d.key)}" onclick={() => (asked = d.key)}>{t('common.remove')}</button>
          {/if}
        </div>
        {#if asked === d.key}
          <div class="ask" role="alertdialog" aria-labelledby="device-{d.key}">
            <p id="device-{d.key}">{t('encrypted.ownRemoveWhy')}</p>
            <div class="line end">
              <button class="btn quiet" onclick={() => (asked = null)}>{t('common.cancel')}</button>
              <button
                class="btn danger"
                use:autofocus
                data-testid="device-remove-go"
                onclick={() => {
                  conn.removeDevice(d.key);
                  asked = null;
                }}>{t('encrypted.ownRemove')}</button
              >
            </div>
          </div>
        {/if}
      </li>
    {/each}
  </ul>
</section>

<style>
  section,
  ul {
    display: grid;
    gap: var(--s2);
  }

  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }

  h3 {
    font-size: var(--fs-m);
  }

  .line {
    display: flex;
    align-items: center;
    gap: var(--s2);
  }

  .line.end {
    justify-content: flex-end;
  }

  .words {
    flex: 1;
    min-width: 0;
    display: grid;
  }

  .ask {
    display: grid;
    gap: var(--s2);
    margin-top: var(--s2);
    padding: var(--s3);
    border-radius: var(--radius-s);
    background: var(--fill);
  }
</style>
