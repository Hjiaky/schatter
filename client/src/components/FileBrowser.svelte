<script lang="ts">
  import { onDestroy } from 'svelte';
  import { app } from '../lib/app.svelte';
  import { autofocus, dismissable } from '../lib/actions';
  import { folderTree, validFileName, validFolder } from '../lib/files';
  import type { FileEntry, MetaFile } from '../lib/protocol';
  import type { ServerConn } from '../lib/server.svelte';
  import { formatBytes, formatDay } from '../lib/util';
  import Icon from './Icon.svelte';
  import Modal from './Modal.svelte';

  let { conn, channel, onclose }: { conn: ServerConn; channel?: string; onclose: () => void } = $props();

  const managed = $derived(conn.managedChannels);
  // The dialog opens at the channel it was asked for, else the one in view.
  let chosen = $state<string | undefined>(undefined);
  const chan = $derived(
    [chosen, channel, conn.activeChannel].find((id) => managed.some((c) => c.id === id)) ?? managed[0]?.id,
  );
  let folder = $state('/');
  /** Folders made here that hold no file yet; they live only in this dialog. */
  let made = $state<Record<string, string[]>>({});

  type SortKey = 'name' | 'size' | 'ts' | 'uploader';
  let sortKey = $state<SortKey>('name');
  let sortUp = $state(true);

  type Ask =
    | { k: 'rename' | 'move' | 'delete'; f: FileEntry }
    | { k: 'folder'; f?: FileEntry };
  let ask = $state<Ask | null>(null);
  let text = $state('');
  let problem = $state<string | null>(null);
  let menu = $state<{ f: FileEntry; top: number; right: number } | null>(null);

  interface Upload {
    name: string;
    sent: number;
    of: number;
  }
  let ups = $state<Upload[]>([]);
  let input = $state<HTMLInputElement>();

  $effect(() => {
    if (chan) conn.loadFiles(chan);
  });
  onDestroy(() => conn.forgetFiles());

  const entries = $derived(chan ? (conn.fileEntries[chan] ?? []) : []);
  // As in chat: no uploads where the server takes none or `attach` is missing.
  const canUpload = $derived(!!chan && !!conn.info?.limits?.upload && conn.can(chan, 'attach'));
  const parentOf = (f: string) => f.slice(0, f.lastIndexOf('/')) || '/';
  const join = (dir: string, name: string) => (dir === '/' ? '' : dir) + '/' + name;
  const leaf = (f: string) => f.slice(f.lastIndexOf('/') + 1);
  const depth = (f: string) => (f === '/' ? 0 : f.split('/').length - 1);

  const folders = $derived(folderTree([...entries.map((e) => e.folder), ...(made[chan ?? ''] ?? [])]));

  const here = $derived(entries.filter((e) => e.folder === folder));
  const subs = $derived(folders.filter((f) => f !== '/' && parentOf(f) === folder));

  const files = $derived.by(() => {
    const by: Record<SortKey, (e: FileEntry) => string | number> = {
      name: (e) => e.name.toLowerCase(),
      size: (e) => e.size,
      ts: (e) => e.ts,
      uploader: (e) => conn.memberName(e.uploader).toLowerCase(),
    };
    const key = by[sortKey];
    const sign = sortUp ? 1 : -1;
    return [...here].sort((a, b) => (key(a) < key(b) ? -sign : key(a) > key(b) ? sign : 0));
  });

  const placeholderFolder = $derived(folder !== '/' && !here.length && !subs.length);

  function sortBy(k: SortKey) {
    if (sortKey === k) sortUp = !sortUp;
    else (sortKey = k), (sortUp = true);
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
    if (id === chan) return go('/');
    go('/');
    chosen = id;
  }

  function openMenu(e: MouseEvent, f: FileEntry) {
    if (menu?.f.id === f.id) {
      menu = null;
      return;
    }
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    menu = { f, top: r.bottom + 4, right: window.innerWidth - r.right };
  }

  function start(a: Ask) {
    menu = null;
    problem = null;
    text = a.k === 'rename' ? a.f.name : '';
    ask = a;
  }

  function submit(e: SubmitEvent) {
    e.preventDefault();
    if (!ask || !chan) return;
    const name = text.trim();
    if (ask.k === 'rename') {
      if (!validFileName(name)) return void (problem = 'That is not a usable file name: no slashes, at most 255 bytes.');
      if (name !== ask.f.name) conn.moveFile(chan, ask.f, ask.f.folder, name);
    } else if (ask.k === 'folder') {
      const target = join(folder, name);
      if (!validFileName(name) || !validFolder(target)) {
        return void (problem = 'That is not a usable folder name: one name, up to 64 bytes, at most eight levels.');
      }
      if (ask.f) conn.moveFile(chan, ask.f, target, ask.f.name);
      else {
        made[chan] = [...(made[chan] ?? []), target];
        go(target);
      }
    }
    ask = null;
  }

  function moveTo(f: FileEntry, target: string) {
    if (chan && target !== f.folder) conn.moveFile(chan, f, target, f.name);
    ask = null;
  }

  function remove(f: FileEntry) {
    if (chan) conn.deleteFile(chan, f);
    ask = null;
  }

  function show(f: FileEntry) {
    if (!chan) return;
    const ch = chan;
    onclose();
    // Jumping first: selecting the channel would start a history load that a jump waits behind.
    conn.jump(ch, f.msg);
    app.selectChannel(conn, ch);
  }

  async function upload(list: File[]) {
    if (!chan) return;
    const ch = chan;
    const dir = folder;
    const max = conn.info?.limits?.upload ?? 0;
    const most = conn.info?.limits?.files_per_msg ?? 10;
    const done: MetaFile[] = [];
    for (const file of list) {
      if (file.size === 0) conn.notice = `${file.name} is empty.`;
      else if (file.size > max) conn.notice = `${file.name} is larger than the ${formatBytes(max)} this server takes.`;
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
          if (done.some((d) => d.h === f.h)) conn.notice = 'That file is already attached.';
          else done.push(f);
        } catch (e) {
          conn.notice = e instanceof Error ? e.message : 'The upload failed.';
        }
        ups = ups.filter((u) => u !== row);
      }
    }
    // One message announces each batch; the dialog follows from the message that comes back.
    for (let i = 0; i < done.length; i += most) {
      try {
        conn.sendMessage(ch, '', { files: done.slice(i, i + most), dir });
      } catch (e) {
        conn.notice = e instanceof Error ? e.message : 'The message could not be sent.';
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
  const gb = (n: number) => (n >= 1e9 ? `${(n / 1e9).toFixed(1)} GB` : formatBytes(n));
  const title = $derived(conn.storage ? `Files, ${gb(conn.storage.used)} of ${gb(conn.storage.quota)}` : 'Files');
</script>

{#if ask?.k === 'move'}
  {@const f = ask.f}
  <Modal title="Move {f.name}" onclose={() => (ask = null)}>
    <div class="list" data-testid="files-move-list">
      {#each folders as target (target)}
        <button class="menu-item" data-testid="files-move-to" disabled={target === f.folder} onclick={() => moveTo(f, target)}>
          {target}
        </button>
      {/each}
      <button class="menu-item" data-testid="files-move-new" onclick={() => start({ k: 'folder', f })}>New folder…</button>
    </div>
  </Modal>
{:else if ask?.k === 'delete'}
  {@const f = ask.f}
  <Modal title="Delete {f.name}" onclose={() => (ask = null)}>
    <p>The file is removed for everyone. The message that carried it stays and shows "File removed".</p>
    <div class="actions">
      <button class="btn quiet" onclick={() => (ask = null)}>Cancel</button>
      <button class="btn danger" data-testid="files-confirm" use:autofocus onclick={() => remove(f)}>Delete</button>
    </div>
  </Modal>
{:else if ask}
  <Modal title={ask.k === 'rename' ? 'Rename file' : 'New folder'} onclose={() => (ask = null)}>
    <form onsubmit={submit}>
      <label class="field">
        <span class="label">{ask.k === 'rename' ? 'Name' : `Name, inside ${folder}`}</span>
        <input class="input" data-testid="files-prompt-input" bind:value={text} autocomplete="off" use:autofocus />
      </label>
      {#if problem}<p class="error-text" role="alert">{problem}</p>{/if}
      <div class="actions">
        <button type="button" class="btn quiet" onclick={() => (ask = null)}>Cancel</button>
        <button class="btn primary" data-testid="files-prompt-ok" disabled={!text.trim()}>OK</button>
      </div>
    </form>
  </Modal>
{:else}
  <Modal {title} {onclose} huge>
    <div class="browser">
      <nav class="tree scroll" data-testid="files-tree" aria-label="Channels and folders">
        {#each managed as c (c.id)}
          <button class="node" class:on={c.id === chan && folder === '/'} onclick={() => choose(c.id)}>
            <Icon name={c.restricted ? 'lock' : 'hash'} size={16} />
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
          <span class="path truncate">#{chanName} {folder}</span>
          {#if canUpload}
            <button class="btn" data-testid="files-upload" onclick={() => input?.click()}>
              <Icon name="upload" size={16} /> Upload
            </button>
          {/if}
          <button class="btn" data-testid="files-new-folder" onclick={() => start({ k: 'folder' })}>New folder</button>
          <input class="hidden" type="file" multiple data-testid="files-input" bind:this={input} onchange={picked} />
        </div>
        {#if conn.notice}<p class="error-text" role="status">{conn.notice}</p>{/if}
        {#if placeholderFolder}
          <p class="hint">This folder is empty. It disappears when you leave it, unless a file is put in.</p>
        {/if}

        <div class="table scroll">
          <div class="row head">
            <button class="cell name" onclick={() => sortBy('name')}>Name{arrow('name')}</button>
            <button class="cell" onclick={() => sortBy('size')}>Size{arrow('size')}</button>
            <button class="cell" onclick={() => sortBy('ts')}>Date{arrow('ts')}</button>
            <button class="cell" onclick={() => sortBy('uploader')}>From{arrow('uploader')}</button>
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
              <span class="cell name truncate" title={f.name}>{f.name}</span>
              <span class="cell">{formatBytes(f.size)}</span>
              <span class="cell">{formatDay(f.ts)}</span>
              <span class="cell truncate">{conn.memberName(f.uploader)}</span>
              <span class="cell act">
                <button class="icon-btn" data-testid="files-menu" aria-label="Actions for {f.name}" aria-haspopup="menu" onclick={(e) => openMenu(e, f)}>⋯</button>
              </span>
            </div>
          {:else}
            {#if !subs.length && !ups.length}<p class="hint">No files here.</p>{/if}
          {/each}
        </div>
      </div>
    </div>

    {#if menu}
      {@const f = menu.f}
      {@const mine = conn.canActOnFile(f.uploader)}
      <div class="popover pop" style:top="{menu.top}px" style:right="{menu.right}px" role="menu" use:dismissable={() => (menu = null)}>
        <!-- A new tab: `download` is ignored for another server's address, and this tab holds the call. -->
        <a class="menu-item" role="menuitem" data-testid="files-download" href={conn.fileUrl(f.hash, f.name)} download={f.name} target="_blank" rel="noopener" onclick={() => (menu = null)}>Download</a>
        {#if mine}
          <button class="menu-item" role="menuitem" data-testid="files-rename" onclick={() => start({ k: 'rename', f })}>Rename</button>
          <button class="menu-item" role="menuitem" data-testid="files-move" onclick={() => start({ k: 'move', f })}>Move to…</button>
        {/if}
        <button class="menu-item" role="menuitem" data-testid="files-show" onclick={() => show(f)}>Show in chat</button>
        {#if mine}
          <button class="menu-item danger" role="menuitem" data-testid="files-delete" onclick={() => start({ k: 'delete', f })}>Delete</button>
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
    .row > :nth-child(3),
    .row > :nth-child(4) {
      display: none;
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
