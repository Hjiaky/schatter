// A bot's commands: the list a bot declares, and a command as a message runs it (`meta.cmd`).
// docs/design/bots-proposal.md, section 15.
//
// A list comes from a server, signed by its bot; a run comes in a message, signed by whoever ran
// it. Both are outside what this client trusts, so `readList` and `readRun` hold them to every
// limit of the document and never throw, whatever they are given. A list that breaks any is not
// offered; a run that breaks any is not drawn as a command, and its text stands alone. Nothing in
// either is parsed as markup or as a link: everything here is drawn as text.

export type ArgKind = 'text' | 'number' | 'member' | 'channel' | 'choice';

export interface CommandArg {
  name: string;
  kind: ArgKind;
  need: boolean;
  /** Exactly when `kind` is `choice`: 2 to 12, ids different. */
  options?: { id: string; label: string }[];
}

export interface Command {
  name: string;
  desc: string;
  args: CommandArg[];
}

/** A bot's list, as the server handed it over and this client checked it. */
export interface BotCommands {
  bot: string;
  ts: number;
  commands: Command[];
}

/** A command as a message runs it, read for its form. */
export interface Run {
  bot: string;
  name: string;
  /** Name and value, in the order they came; names differ. */
  args: [name: string, value: string | number][];
}

/** The numbers of `proto::command`. */
export const COMMAND_LIMITS = {
  listBytes: 16 * 1024,
  commands: 20,
  name: 24,
  desc: 100,
  args: 4,
  minOptions: 2,
  options: 12,
  label: 40,
  text: 200,
  number: 9_007_199_254_740_991,
  /** Bots one answer lists; more than four times that is no answer to read. */
  bots: 16,
  /** Characters of `meta` that are looked at at all: far above what the limits allow. */
  meta: 65536,
} as const;

const KINDS: readonly string[] = ['text', 'number', 'member', 'channel', 'choice'];
const NAME = /^[a-z0-9]{1,24}$/;
const OPTION_ID = /^[a-z0-9_-]{1,32}$/;
const USER = /^[0-9a-f]{64}$/;
const CHANNEL = /^[0-9a-f]{1,64}$/;
// As `proto::panel::valid_text`: no control character, nothing that turns the line around or
// breaks it, not white space alone.
const CONTROL = /\p{Cc}/u;
const DECEPTIVE = /[\u202A-\u202E\u2066-\u2069\u2028\u2029]/u;
const BLANK = /^\p{White_Space}*$/u;

const plain = (x: unknown): x is Record<string, unknown> => typeof x === 'object' && x !== null && !Array.isArray(x);
const only = (x: Record<string, unknown>, names: readonly string[]) => Object.keys(x).every((k) => names.includes(k));

/** A text of 1 to `max` characters (Unicode scalar values) by the rule of a panel's text. */
export function validText(x: unknown, max: number): x is string {
  if (typeof x !== 'string' || x.length === 0 || x.length > max * 2) return false;
  let n = 0;
  for (const _ of x) if (++n > max) return false;
  return !CONTROL.test(x) && !DECEPTIVE.test(x) && !BLANK.test(x);
}

export const validName = (x: unknown): x is string => typeof x === 'string' && NAME.test(x);

class Broken extends Error {}

function readArg(a: unknown): CommandArg {
  if (!plain(a) || !only(a, ['name', 'kind', 'need', 'options'])) throw new Broken();
  if (!validName(a.name) || typeof a.kind !== 'string' || !KINDS.includes(a.kind)) throw new Broken();
  if (a.need !== undefined && typeof a.need !== 'boolean') throw new Broken();
  const arg: CommandArg = { name: a.name, kind: a.kind as ArgKind, need: a.need === true };
  if (a.kind !== 'choice') {
    if (a.options !== undefined) throw new Broken();
    return arg;
  }
  const o = a.options;
  if (!Array.isArray(o) || o.length < COMMAND_LIMITS.minOptions || o.length > COMMAND_LIMITS.options) throw new Broken();
  const ids = new Set<string>();
  arg.options = o.map((x) => {
    if (!plain(x) || !only(x, ['id', 'label'])) throw new Broken();
    if (typeof x.id !== 'string' || !OPTION_ID.test(x.id) || ids.has(x.id) || !validText(x.label, COMMAND_LIMITS.label)) throw new Broken();
    ids.add(x.id);
    return { id: x.id, label: x.label };
  });
  return arg;
}

/** The list `commands` (the JSON string, as signed) holds, or null. Never throws. */
export function readList(commands: unknown): Command[] | null {
  try {
    if (typeof commands !== 'string' || /[\n\r]/.test(commands)) return null;
    if (new TextEncoder().encode(commands).length > COMMAND_LIMITS.listBytes) return null;
    const top: unknown = JSON.parse(commands);
    if (!plain(top) || !only(top, ['v', 'list']) || top.v !== 1 || !Array.isArray(top.list)) return null;
    if (top.list.length > COMMAND_LIMITS.commands) return null;
    const names = new Set<string>();
    return top.list.map((c): Command => {
      if (!plain(c) || !only(c, ['name', 'desc', 'args'])) throw new Broken();
      if (!validName(c.name) || names.has(c.name) || !validText(c.desc, COMMAND_LIMITS.desc)) throw new Broken();
      names.add(c.name);
      let args: CommandArg[] = [];
      if (c.args !== undefined) {
        if (!Array.isArray(c.args) || c.args.length > COMMAND_LIMITS.args) throw new Broken();
        args = c.args.map(readArg);
        if (new Set(args.map((a) => a.name)).size !== args.length) throw new Broken();
      }
      return { name: c.name, desc: c.desc, args };
    });
  } catch {
    return null;
  }
}

/** The run a message's `meta` carries, read for its form alone, or null. Never throws. */
export function readRun(meta: unknown): Run | null {
  try {
    if (typeof meta !== 'string' || meta.length > COMMAND_LIMITS.meta) return null;
    const m: unknown = JSON.parse(meta);
    // A command is a line and nothing else: `cmd` alone.
    if (!plain(m) || !Object.hasOwn(m, 'cmd') || Object.keys(m).length !== 1) return null;
    const c = m.cmd;
    if (!plain(c) || !only(c, ['bot', 'name', 'args'])) return null;
    if (typeof c.bot !== 'string' || !USER.test(c.bot) || !validName(c.name) || !plain(c.args)) return null;
    const entries = Object.entries(c.args);
    if (entries.length > COMMAND_LIMITS.args) return null;
    const args: Run['args'] = [];
    for (const [name, value] of entries) {
      if (!validName(name)) return null;
      // Every value a server takes is a text of at most 200 characters (an id is one too) or a
      // number; anything else is no run there could be.
      if (typeof value === 'string') {
        if (!validText(value, COMMAND_LIMITS.text)) return null;
      } else if (typeof value !== 'number' || !validNumber(value)) return null;
      args.push([name, value]);
    }
    return { bot: c.bot, name: c.name, args };
  } catch {
    return null;
  }
}

export const validNumber = (n: number) => Number.isFinite(n) && Math.abs(n) <= COMMAND_LIMITS.number;

/** Whether `run` fits `command`: every argument declared and of its kind, every needed one there. */
export function fits(run: Run, command: Command): boolean {
  if (run.name !== command.name) return false;
  for (const [name, value] of run.args) {
    const arg = command.args.find((a) => a.name === name);
    if (!arg || !valueFits(arg, value)) return false;
  }
  return command.args.every((a) => !a.need || run.args.some(([n]) => n === a.name));
}

/** Whether `value` is one `arg` takes, by its form. */
export function valueFits(arg: CommandArg, value: string | number): boolean {
  switch (arg.kind) {
    case 'text':
      return validText(value, COMMAND_LIMITS.text);
    case 'number':
      return typeof value === 'number' && validNumber(value);
    case 'member':
      return typeof value === 'string' && USER.test(value);
    case 'channel':
      return typeof value === 'string' && CHANNEL.test(value);
    case 'choice':
      return typeof value === 'string' && !!arg.options?.some((o) => o.id === value);
  }
}

/** `meta` of a run: `{"cmd":{…}}`. */
export function runMeta(run: Run): string {
  return JSON.stringify({ cmd: { bot: run.bot, name: run.name, args: Object.fromEntries(run.args) } });
}

/** What a bot signs when it declares its list: `proto::commands_payload`. */
export const commandsPayload = (serverId: string, ts: number, commands: string) => `schatter-commands-v1\n${serverId}\n${ts}\n${commands}`;

/**
 * The words of a run, as one quiet line says them after "ran": its name and each value, a member
 * by name and a channel by `#name` where they are known, an option by its label where the list
 * is known. Plain text only.
 */
export function runWords(
  run: Run,
  names: { member(id: string): string | undefined; channel(id: string): string | undefined; list?: Command[] },
): string[] {
  const command = names.list?.find((c) => c.name === run.name);
  const words = [run.name];
  for (const [name, value] of run.args) {
    if (typeof value === 'number') {
      words.push(String(value));
      continue;
    }
    const arg = command?.args.find((a) => a.name === name);
    const option = arg?.options?.find((o) => o.id === value);
    const member = (!arg || arg.kind === 'member') && USER.test(value) ? names.member(value) : undefined;
    const channel = (!arg || arg.kind === 'channel') && CHANNEL.test(value) ? names.channel(value) : undefined;
    words.push(option?.label ?? member ?? (channel !== undefined ? `#${channel}` : value));
  }
  return words;
}

/** The readable line older clients show: `/deploy Staging Mia`. */
export function readableLine(run: Run, names: Parameters<typeof runWords>[1]): string {
  return `/${runWords(run, names).join(' ')}`;
}

/** A command offered in the palette, under its bot. */
export interface Offered {
  bot: string;
  command: Command;
}

/**
 * What the palette offers for `query` (what follows the `/`): the commands whose name holds it,
 * those that start with it first, grouped under their bot in the order the bots came.
 */
export function offered(bots: BotCommands[], query: string): Offered[] {
  const q = query.toLowerCase();
  const out: Offered[] = [];
  for (const b of bots) {
    const hits = b.commands.filter((c) => c.name.includes(q));
    hits.sort((x, y) => Number(y.name.startsWith(q)) - Number(x.name.startsWith(q)));
    for (const command of hits) out.push({ bot: b.bot, command });
  }
  return out;
}
