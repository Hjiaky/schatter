<script lang="ts">
  import { onDestroy } from 'svelte';
  import { app } from '../lib/app.svelte';
  import { formatNumber, t } from '../lib/i18n.svelte';
  import { autofocus, dismissable } from '../lib/actions';
  import { folderTree, validFileName, validFolder } from '../lib/files';
  import type { FileEntry, MetaFile } from '../lib/protocol';
  import type { ServerConn } from '../lib/server.svelte';
  import { ONE_DECIMAL, formatBytes, formatDay } from '../lib/util';
  import Icon from './Icon.svelte';
  import Modal from './Modal.svelte';

  let { conn, channel, onclose }: { conn: ServerConn; channel?: string; onclose: () => void } = $props();

  const managed = $derived(conn.managedChannels);
  // The dialog opens at the channel it was asked for, else the one in view.
  // An admin who asked for none starts at the files of all channels, which is `''`.
  let chosen = $state<string | undefined>(undefined);
  const all = $derived(conn.allFiles && !(chosen ?? channel));
  const chan = $derived(
    all
      ? undefined
      : ([chosen, channel, conn.activeChannel].find((id) => managed.some((c) => c.id === id)) ?? managed[0]?.id),
  );
  const view = $derived(all ? '' : chan);
  let folder = $state('/');
  /** Folders made here that hold no file yet; they live only in this dialog. */
  let made = $state<Record<string, string[]>>({});

  type SortKey = 'name' | 'size' | 'ts' | 'uploader' | 'channel';
  // One channel is sorted by name; all of them by date, the newest first. Until a column is pressed.
  let sorted = $state<{ key: SortKey; up: boolean } | null>(null);
  const sortKey = $derived(sorted?.key ?? (all ? 'ts' : 'name'));
  const sortUp = $derived(sorted?.up ?? !all);
  let filter = $state('');

  type Ask =
    | { k: 'rename' | 'move' | 'delete'; f: FileEntry }
    | { k: 'folder'; f?: FileEntry };
  let ask = $state<Ask | null>(null);
  let text = $state('');
  let problem = $state<string | null>(null);
  /** The menu of one file, placed under the button that opened it; that button puts it away again. */
  let menu = $state<{ f: FileEntry; top: number; right: number; opener: HTMLElement } | null>(null);

  interface Upload {
    name: string;
    sent: number;
    of: number;
  }
  let ups = $state<Upload[]>([]);
  let input = $state<HTMLInputElement>();

  $effect(() => {
    if (view !== undefined) conn.loadFiles(view);
  });
  onDestroy(() => conn.forgetFiles());

  const entries = $derived(view !== undefined ? (conn.fileEntries[view] ?? []) : []);
  // As in chat: no uploads where the server takes none or `attach` is missing.
  const canUpload = $derived(!!chan && !!conn.info?.limits?.upload && conn.can(chan, 'attach'));
  const parentOf = (f: string) => f.slice(0, f.lastIndexOf('/')) || '/';
  const join = (dir: string, name: string) => (dir === '/' ? '' : dir) + '/' + name;
  const leaf = (f: string) => f.slice(f.lastIndexOf('/') + 1);
  const depth = (f: string) => (f === '/' ? 0 : f.split('/').length - 1);

  /** The channel a file is in, wherever it is listed. */
  const chanOf = (f: FileEntry) => f.channel ?? chan;
  // Of the channel in view; in the list of all, of the channel whose file is being moved.
  const folders = $derived.by(() => {
    const of = all ? ask?.k === 'move' && ask.f.channel : chan;
    const listed = all ? entries.filter((e) => e.channel === of) : entries;
    return folderTree([...listed.map((e) => e.folder), ...(made[of || ''] ?? [])]);
  });

  const wanted = $derived(filter.trim().toLowerCase());
  const here = $derived(
    all ? entries.filter((e) => e.name.toLowerCase().includes(wanted)) : entries.filter((e) => e.folder === folder),
  );
  const subs = $derived(all ? [] : folders.filter((f) => f !== '/' && parentOf(f) === folder));

  const files = $derived.by(() => {
    const by: Record<SortKey, (e: FileEntry) => string | number> = {
      name: (e) => e.name.toLowerCase(),
      size: (e) => e.size,
      ts: (e) => e.ts,
      uploader: (e) => conn.memberName(e.uploader).toLowerCase(),
      channel: (e) => (conn.channel(e.channel ?? '')?.name ?? '').toLowerCase(),
    };
    const key = by[sortKey];
    const sign = sortUp ? 1 : -1;
    return [...here].sort((a, b) => (key(a) < key(b) ? -sign : key(a) > key(b) ? sign : 0));
  });

  const placeholderFolder = $derived(!all && folder !== '/' && !here.length && !subs.length);

  function sortBy(k: SortKey) {
    sorted = { key: k, up: sortKey === k ? !sortUp : true };
  }

  /** Opens a folder; a new one that is still empty is let go of, as the hint says. */
  function go(f: string) {
    if (chan && !entries.some((e) => e.folder === folder || e.folder.startsWith(folder + '/'))) {
      made[chan] = (made[chan] ?? []).filter((m) => m !== folder);
    }
    folder = f;
    menu = null;
  }

  function choose(id: string) {
    go('/');
    if (id === view) return;
    chosen = id;
    sorted = null;
    filter = '';
  }

  function openMenu(e: MouseEvent, f: FileEntry) {
    if (menu?.f.id === f.id) {
      menu = null;
      return;
    }
    const opener = e.currentTarget as HTMLElement;
    const r = opener.getBoundingClientRect();
    menu = { f, top: r.bottom + 4, right: window.innerWidth - r.right, opener };
  }

  function start(a: Ask) {
    menu = null;
    problem = null;
    text = a.k === 'rename' ? a.f.name : '';
    ask = a;
  }

  function submit(e: SubmitEvent) {
    e.preventDefault();
    const ch = ask?.f ? chanOf(ask.f) : chan;
    if (!ask || !ch) return;
    const name = text.trim();
    if (ask.k === 'rename') {
      if (!validFileName(name)) return void (problem = t('files.badName'));
      if (name !== ask.f.name) conn.moveFile(ch, ask.f, ask.f.folder, name);
    } else if (ask.k === 'folder') {
      const target = join(folder, name);
      if (!validFileName(name) || !validFolder(target)) {
        return void (problem = t('files.badFolder'));
      }
      if (ask.f) conn.moveFile(ch, ask.f, target, ask.f.name);
      else {
        made[ch] = [...(made[ch] ?? []), target];
        go(target);
      }
    }
    ask = null;
  }

  function moveTo(f: FileEntry, target: string) {
    const ch = chanOf(f);
    if (ch && target !== f.folder) conn.moveFile(ch, f, target, f.name);
    ask = null;
  }

  function remove(f: FileEntry) {
    const ch = chanOf(f);
    if (ch) conn.deleteFile(ch, f);
    ask = null;
  }

  function show(f: FileEntry) {
    const ch = chanOf(f);
    if (!ch) return;
    onclose();
    // Jumping first: selecting the channel would start a history load that a jump waits behind.
    conn.jump(ch, f.msg);
    app.selectChannel(conn, ch);
  }

  async function upload(picked: File[]) {
    if (!chan) return;
    const ch = chan;
    // An identity file is never put in a channel's files: it holds a key.
    const list = await app.withoutIdentities(picked);
    const dir = folder;
    const max = conn.info?.limits?.upload ?? 0;
    const most = conn.info?.limits?.files_per_msg ?? 10;
    const done: MetaFile[] = [];
    for (const file of list) {
      if (file.size === 0) conn.notice = t('files.fileEmpty', { name: file.name });
      else if (file.size > max) conn.notice = t('files.tooLarge', { name: file.name, max: formatBytes(max) });
      else {
        const row: Upload = $state({ name: file.name, sent: 0, of: file.size });
        ups.push(row);
        try {
          const f = await conn.upload(ch, file, {
            spoiler: false,
            onProgress: (sent, of) => ((row.sent = sent), (row.of = of)),
            signal: new AbortController().signal,
          });
          // One upload backs one attachment: the same bytes twice would fail the whole message.
          if (done.some((d) => d.h === f.h)) conn.notice = t('files.duplicate');
          else done.push(f);
        } catch (e) {
          conn.notice = e instanceof Error ? e.message : t('files.uploadFailed');
        }
        ups = ups.filter((u) => u !== row);
      }
    }
    // One message announces each batch; the dialog follows from the message that comes back.
    for (let i = 0; i < done.length; i += most) {
      try {
        conn.sendMessage(ch, '', { files: done.slice(i, i + most), dir });
      } catch (e) {
        conn.notice = e instanceof Error ? e.message : t('files.sendFailed');
      }
    }
  }

  function picked(e: Event) {
    const el = e.currentTarget as HTMLInputElement;
    const list = [...(el.files ?? [])];
    el.value = '';
    void upload(list);
  }

  function dropped(e: DragEvent) {
    if (!canUpload) return;
    e.preventDefault();
    void upload([...(e.dataTransfer?.files ?? [])]);
  }

  const arrow = (k: SortKey) => (sortKey === k ? (sortUp ? ' ▲' : ' ▼') : '');
  const chanName = $derived(managed.find((c) => c.id === chan)?.name ?? '');
  const gb = (n: number) => (n >= 1e9 ? `${formatNumber(n / 1e9, ONE_DECIMAL)} GB` : formatBytes(n));
  const title = $derived(
    conn.storage
      ? t('files.titleUsage', { used: gb(conn.storage.used), quota: gb(conn.storage.quota) })
      : t('files.title'),
  );
</script>

{#if ask?.k === 'move'}
  {@const f = ask.f}
  <Modal title={t('files.moveTitle', { name: f.name })} onclose={() => (ask = null)}>
    <div class="list" data-testid="files-move-list">
      {#each folders as target (target)}
        <button class="menu-item" data-testid="files-move-to" disabled={target === f.folder} onclick={() => moveTo(f, target)}>
          {target}
        </button>
      {/each}
      <button class="menu-item" data-testid="files-move-new" onclick={() => start({ k: 'folder', f })}>{t('files.newFolderMore')}</button>
    </div>
  </Modal>
{:else if ask?.k === 'delete'}
  {@const f = ask.f}
  <Modal title={t('files.deleteTitle', { name: f.name })} onclose={() => (ask = null)}>
    <p>{t('files.deleteHint')}</p>
    <div class="actions">
      <button class="btn quiet" onclick={() => (ask = null)}>{t('common.cancel')}</button>
      <button class="btn danger" data-testid="files-confirm" use:autofocus onclick={() => remove(f)}>{t('common.delete')}</button>
    </div>
  </Modal>
{:else if ask}
  <Modal title={ask.k === 'rename' ? t('files.renameTitle') : t('files.newFolder')} onclose={() => (ask = null)}>
    <form onsubmit={submit}>
      <label class="field">
        <span class="label">{ask.k === 'rename' ? t('common.name') : t('files.nameInside', { folder })}</span>
        <input class="input" data-testid="files-prompt-input" bind:value={text} autocomplete="off" use:autofocus />
      </label>
      {#if problem}<p class="error-text" role="alert">{problem}</p>{/if}
      <div class="actions">
        <button type="button" class="btn quiet" onclick={() => (ask = null)}>{t('common.cancel')}</button>
        <button class="btn primary" data-testid="files-prompt-ok" disabled={!text.trim()}>{t('files.ok')}</button>
      </div>
    </form>
  </Modal>
{:else}
  <Modal {title} {onclose} huge>
    <div class="browser">
      <nav class="tree scroll" data-testid="files-tree" aria-label={t('files.treeLabel')}>
        {#if conn.allFiles}
          <button class="node" class:on={all} data-testid="files-all" onclick={() => choose('')}>
            <Icon name="file" size={16} />
            <span class="truncate">{t('files.allChannels')}</span>
          </button>
        {/if}
        {#each managed as c (c.id)}
          <button class="node" class:on={c.id === chan && folder === '/'} onclick={() => choose(c.id)}>
            <Icon name={c.kind === 'voice' ? 'speaker' : c.restricted ? 'eye-off' : 'hash'} size={16} />
            <span class="truncate">{c.name}</span>
          </button>
          {#if c.id === chan}
            {#each folders as f (f)}
              <button
                class="node"
                class:on={f === folder}
                data-testid="files-node"
                style:padding-left="{(depth(f) + 2) * 12}px"
                onclick={() => go(f)}
              >
                <span class="truncate">{f === '/' ? '/' : leaf(f)}</span>
              </button>
            {/each}
          {/if}
        {/each}
      </nav>

      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div class="pane" data-testid="files-list" ondragover={(e) => canUpload && e.preventDefault()} ondrop={dropped}>
        <div class="bar">
          {#if all}
            <input
              class="input path"
              type="search"
              data-testid="files-filter"
              bind:value={filter}
              placeholder={t('files.filter')}
              aria-label={t('files.filter')}
              autocomplete="off"
            />
          {:else}
            <span class="path truncate">#{chanName} {folder}</span>
          {/if}
          {#if canUpload}
            <button class="btn" data-testid="files-upload" onclick={() => input?.click()}>
              <Icon name="upload" size={16} /> {t('files.upload')}
            </button>
          {/if}
          {#if !all}
            <button class="btn" data-testid="files-new-folder" onclick={() => start({ k: 'folder' })}>{t('files.newFolder')}</button>
          {/if}
          <input class="hidden" type="file" multiple data-testid="files-input" bind:this={input} onchange={picked} />
        </div>
        {#if conn.notice}<p class="error-text" role="status">{conn.notice}</p>{/if}
        {#if placeholderFolder}
          <p class="hint">{t('files.emptyFolder')}</p>
        {/if}

        {#if all && conn.filesMore}
          <p class="hint" data-testid="files-more">{t('files.onlyNewest', { count: entries.length })}</p>
        {/if}

        <div class="table scroll" class:all>
          <div class="row head">
            <button class="cell name" onclick={() => sortBy('name')}>{t('common.name')}{arrow('name')}</button>
            {#if all}
              <button class="cell" onclick={() => sortBy('channel')}>{t('files.channel')}{arrow('channel')}</button>
            {/if}
            <button class="cell" onclick={() => sortBy('size')}>{t('files.size')}{arrow('size')}</button>
            <button class="cell" onclick={() => sortBy('ts')}>{t('files.date')}{arrow('ts')}</button>
            <button class="cell" onclick={() => sortBy('uploader')}>{t('files.from')}{arrow('uploader')}</button>
            <span class="cell act"></span>
          </div>
          {#each subs as f (f)}
            <div class="row">
              <button class="cell name folder" data-testid="files-folder" onclick={() => go(f)}>▸ {leaf(f)}</button>
            </div>
          {/each}
          {#each ups as u (u)}
            <div class="row">
              <span class="cell name truncate">{u.name}</span>
              <span class="cell">{Math.round((u.sent / u.of) * 100)}%</span>
            </div>
          {/each}
          {#each files as f (f.id)}
            <div class="row" data-testid="files-row">
              <span class="cell name truncate" title={all ? join(f.folder, f.name) : f.name}>{f.name}</span>
              {#if all}
                <button class="cell chan truncate" data-testid="files-channel" onclick={() => choose(f.channel ?? '')}>
                  {conn.channel(f.channel ?? '')?.name ?? ''}
                </button>
              {/if}
              <span class="cell">{formatBytes(f.size)}</span>
              <span class="cell">{formatDay(f.ts)}</span>
              <span class="cell truncate">{conn.memberName(f.uploader)}</span>
              <span class="cell act">
                <button class="icon-btn" data-testid="files-menu" aria-label={t('files.actionsFor', { name: f.name })} aria-haspopup="menu" onclick={(e) => openMenu(e, f)}>⋯</button>
              </span>
            </div>
          {:else}
            {#if !subs.length && !ups.length}<p class="hint">{t('files.noneHere')}</p>{/if}
          {/each}
        </div>
      </div>
    </div>

    {#if menu}
      {@const f = menu.f}
      {@const mine = conn.canActOnFile(f.uploader)}
      <div class="popover pop" style:top="{menu.top}px" style:right="{menu.right}px" role="menu" use:dismissable={{ close: () => (menu = null), opener: menu.opener }}>
        <!-- A new tab: `download` is ignored for another server's address, and this tab holds the call. -->
        <a class="menu-item" role="menuitem" data-testid="files-download" href={conn.fileUrl(f.hash, f.name)} download={f.name} target="_blank" rel="noopener" onclick={() => (menu = null)}>{t('files.download')}</a>
        {#if mine}
          <button class="menu-item" role="menuitem" data-testid="files-rename" onclick={() => start({ k: 'rename', f })}>{t('common.rename')}</button>
          <button class="menu-item" role="menuitem" data-testid="files-move" onclick={() => start({ k: 'move', f })}>{t('files.moveTo')}</button>
        {/if}
        <button class="menu-item" role="menuitem" data-testid="files-show" onclick={() => show(f)}>{t('files.showInChat')}</button>
        {#if mine}
          <button class="menu-item danger" role="menuitem" data-testid="files-delete" onclick={() => start({ k: 'delete', f })}>{t('common.delete')}</button>
        {/if}
      </div>
    {/if}
  </Modal>
{/if}

<style>
  .browser {
    display: grid;
    grid-template-columns: 200px minmax(0, 1fr);
    gap: var(--s4);
    height: min(520px, 70vh);
  }

  /* On a narrow screen the tree goes above the list. */
  @media (max-width: 640px) {
    .browser {
      grid-template-columns: minmax(0, 1fr);
      grid-template-rows: minmax(0, 1fr) minmax(0, 2fr);
    }
  }

  .tree {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-height: 0;
  }

  .node {
    display: flex;
    align-items: center;
    gap: var(--s2);
    min-height: var(--h-icon);
    padding: 0 var(--s2);
    border-radius: var(--radius-s);
    color: var(--text-2);
    text-align: left;
  }

  .node:hover,
  .node.on {
    background: var(--fill);
    color: var(--text);
  }

  .pane {
    display: flex;
    flex-direction: column;
    gap: var(--s2);
    min-width: 0;
    min-height: 0;
  }

  .bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s2);
  }

  .path {
    flex: 1;
    min-width: 0;
    color: var(--text-2);
  }

  .hidden {
    display: none;
  }

  .table {
    flex: 1;
    min-height: 0;
  }

  .row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 72px 96px minmax(0, 96px) 36px;
    align-items: center;
    min-height: var(--h-row);
    border-radius: var(--radius-s);
  }

  /* Of all channels, with the channel as a second column. */
  .all .row {
    grid-template-columns: minmax(0, 1fr) minmax(0, 120px) 72px 96px minmax(0, 96px) 36px;
  }

  .row:hover:not(.head) {
    background: var(--fill);
  }

  .cell {
    padding: 0 var(--s2);
    text-align: left;
    color: var(--text-2);
    font-size: var(--fs-s);
  }

  .head .cell {
    color: var(--text-3);
  }

  .cell.chan:hover {
    color: var(--text);
    text-decoration: underline;
  }

  .cell.name {
    color: var(--text);
    font-size: inherit;
  }

  .folder {
    min-height: var(--h-row);
  }

  @media (max-width: 640px) {
    .row {
      grid-template-columns: minmax(0, 1fr) 64px 36px;
    }

    /* Date and uploader give way on a narrow screen. */
    .table:not(.all) .row > :nth-child(3),
    .row > :nth-child(4),
    .all .row > :nth-child(5) {
      display: none;
    }

    .all .row {
      grid-template-columns: minmax(0, 1fr) minmax(0, 96px) 64px 36px;
    }
  }

  .pop {
    position: fixed;
  }

  .pop a {
    text-decoration: none;
  }

  .list {
    display: grid;
    gap: var(--s1);
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--s2);
  }

  form {
    display: grid;
    gap: var(--s4);
  }
</style>
