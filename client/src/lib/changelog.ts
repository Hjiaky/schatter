// The patch notes (CHANGELOG.md at the top of the repository), read into
// versions for Settings → About. The file is bundled at build time; this only
// splits it up. Nothing here becomes HTML: the text is rendered as text, with
// the inline marks of messages (`parseInline` in markup.ts).
//
// The form it reads:
//
//   ## 0.1.3 (2026-11-24)        a version, newest first; "## Unreleased" for what is not out yet
//   **Voice**                    a group within it (or "### Voice")
//   - An item, which may go on   an item; indented lines continue it
//     on the next line.
//   Any other line               a paragraph; a blank line ends it
//
// What stands before the first version (the title, a preface) is left out.

export type ChangeGroup = {
  /** The group's heading, or null for what stands under the version itself. */
  title: string | null;
  /** Paragraphs, in order, before the items. */
  notes: string[];
  items: string[];
};

export type Release = {
  /** "0.1.3", or "Unreleased" as written. */
  version: string;
  date: string | null;
  unreleased: boolean;
  groups: ChangeGroup[];
};

/** More than any real file has; what is past it is not shown. */
const MAX_RELEASES = 200;
const MAX_LINES = 20_000;

const RELEASE = /^##(?!#)\s+(.+?)\s*$/;
const DATED = /^(.+?)\s+\((.+)\)$/;
const GROUP = /^(?:\*\*(.+)\*\*|###\s+(.+?))\s*$/;
const ITEM = /^[-*]\s+(.*)$/;

/** Splits the patch notes into versions, in the order of the file. */
export function parseChangelog(text: string): Release[] {
  const releases: Release[] = [];
  let release: Release | null = null;
  let group: ChangeGroup | null = null;
  /** What the next indented or plain line continues: an item, a paragraph, or nothing. */
  let open: { list: string[]; at: number } | null = null;

  const groupNow = (): ChangeGroup => {
    if (!group) {
      group = { title: null, notes: [], items: [] };
      release!.groups.push(group);
    }
    return group;
  };

  for (const raw of text.split(/\r?\n/, MAX_LINES)) {
    const line = raw.trimEnd();
    const head = RELEASE.exec(line);
    if (head) {
      if (releases.length >= MAX_RELEASES) break;
      const dated = DATED.exec(head[1]);
      const version = (dated ? dated[1] : head[1]).replace(/^v(?=\d)/i, '');
      release = {
        version,
        date: dated ? dated[2] : null,
        unreleased: /^unreleased$/i.test(version),
        groups: [],
      };
      releases.push(release);
      group = null;
      open = null;
      continue;
    }
    if (!release) continue;
    if (!line.trim()) {
      open = null;
      continue;
    }
    const title = GROUP.exec(line);
    if (title) {
      group = { title: (title[1] ?? title[2]).trim(), notes: [], items: [] };
      release.groups.push(group);
      open = null;
      continue;
    }
    const item = ITEM.exec(line);
    if (item) {
      const list = groupNow().items;
      list.push(item[1].trim());
      open = { list, at: list.length - 1 };
      continue;
    }
    // An indented line goes on with the item above; a plain one with the paragraph.
    const indented = /^\s/.test(line);
    if (open && (indented || open.list === group?.notes)) {
      open.list[open.at] = `${open.list[open.at]} ${line.trim()}`;
      continue;
    }
    const notes = groupNow().notes;
    notes.push(line.trim());
    open = { list: notes, at: notes.length - 1 };
  }

  for (const r of releases) r.groups = r.groups.filter((g) => g.notes.length || g.items.length);
  return releases;
}

/** Which release is the one running: by its version, or -1 when none in the notes is. */
export function releaseIndex(releases: Release[], version: string | null | undefined): number {
  const wanted = version?.trim().replace(/^v(?=\d)/i, '');
  if (!wanted) return -1;
  return releases.findIndex((r) => !r.unreleased && r.version === wanted);
}
