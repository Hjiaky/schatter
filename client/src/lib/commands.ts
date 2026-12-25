// The commands a bot offers under its messages: `cmds` in the signed `meta`, each one the exact
// text a press sends, in the name of whoever presses. So what is on the button is what is said, and
// only what can be read for what it is becomes a button: the server's rule (`command_ok` in proto/), held
// here again, because the server is not trusted either.

import { nameProblem } from './protocol.ts';

/** Most commands one message offers, and characters in one: `MAX_COMMANDS`, `MAX_COMMAND_LEN` in proto/. */
export const MAX_COMMANDS = 8;
export const MAX_COMMAND = 48;
/** Most of them in the line above the composer. */
export const MAX_LISTED = 12;

/** Whether `s` may stand on a button: `/` and a letter or digit, one line, nothing invisible, single spaces. */
export function commandOk(s: unknown): s is string {
  return (
    typeof s === 'string' &&
    s.length <= 2 * MAX_COMMAND &&
    /^\/[\p{Alphabetic}\p{N}]/u.test(s) &&
    !s.endsWith(' ') &&
    !s.includes('  ') &&
    !/[^\S ]|\p{Cs}/u.test(s) &&
    nameProblem(s, MAX_COMMAND) === null
  );
}

/** The commands a message's `meta` offers. One list with something wrong in it is no list: no honest server passed it on. */
export function commandsIn(meta: string | undefined): string[] {
  if (!meta) return [];
  let cmds: unknown;
  try {
    cmds = (JSON.parse(meta) as { cmds?: unknown } | null)?.cmds;
  } catch {
    return [];
  }
  if (!Array.isArray(cmds) || cmds.length > MAX_COMMANDS || !cmds.every(commandOk)) return [];
  return new Set(cmds).size === cmds.length ? cmds : [];
}

/**
 * The commands to list for a draft that starts with `/`: those that go on from what is typed,
 * from the newest message on, each once. `offered` are the lists in the channel, oldest first.
 */
export function commandsFor(draft: string, offered: readonly string[][]): string[] {
  if (!draft.startsWith('/') || draft.length > MAX_COMMAND) return [];
  const typed = draft.toLowerCase();
  const out = new Set<string>();
  for (let i = offered.length - 1; i >= 0; i--) {
    for (const c of offered[i]) {
      if (c === draft || !c.toLowerCase().startsWith(typed)) continue;
      out.add(c);
      if (out.size >= MAX_LISTED) return [...out];
    }
  }
  return [...out];
}
