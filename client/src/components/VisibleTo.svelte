<script lang="ts">
  // Who sees a channel, as one choice. The server's own list for all channels is one of them
  // only where it has one: without it, what applies is one of the others.
  import type { Visible } from '../lib/visibility';
  import type { ServerConn } from '../lib/server.svelte';
  import { t } from '../lib/i18n.svelte';

  let {
    conn,
    value,
    disabled = false,
    onchoose,
  }: { conn: ServerConn; value: Visible; disabled?: boolean; onchoose: (v: Visible, control: HTMLSelectElement) => void } = $props();

  const fallback = $derived(conn.acl['']?.view ?? []);
</script>

<label class="field">
  <span class="label">{t('dialogs.visible.label')}</span>
  <select
    class="select"
    data-testid="visible-to"
    {value}
    {disabled}
    onchange={(e) => onchoose(e.currentTarget.value as Visible, e.currentTarget)}
  >
    {#if fallback.length}
      <option value="default">{t('dialogs.acl.serverDefault', { names: fallback.map((s) => conn.subjectName(s)).join(', ') })}</option>
    {/if}
    <option value="all">{t('dialogs.visible.all')}</option>
    <option value="regular">{t('dialogs.visible.regular')}</option>
    <option value="mod">{t('dialogs.visible.mod')}</option>
    <option value="custom">{t('dialogs.visible.custom')}</option>
  </select>
  {#if value === 'all' && conn.guestMode}
    <span class="hint">{t('dialogs.visible.allNote')}</span>
  {/if}
</label>
