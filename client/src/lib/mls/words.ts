// What is said of an encrypted channel, in one place for every screen that says it.
import { t, type Key } from '../i18n.svelte';
import { shortId } from '../util';
import type { ServerConn } from '../server.svelte';
import type { Line } from './desk';
import type { Shut } from './encrypted.svelte';

/** Devices one person can have on a server: MAX_OWN in mls/src/rules.rs. */
export const MAX_OWN = 10;

const KINDS: Record<string, Key> = {
  web: 'encrypted.kind.web',
  desktop: 'encrypted.kind.desktop',
  native: 'encrypted.kind.native',
  android: 'encrypted.kind.android',
  bot: 'encrypted.kind.bot',
};
export const kindName = (kind: string): string => t(KINDS[kind] ?? 'encrypted.kind.native');

const SHUT: Record<Shut, Key> = {
  form: 'encrypted.shut.form',
  no_key: 'encrypted.shut.noKey',
  split: 'encrypted.shut.split',
  author: 'encrypted.shut.author',
  old: 'encrypted.shut.old',
  damaged: 'encrypted.shut.damaged',
  later: 'encrypted.waiting',
};
/** What stands instead of a message that is not shown: in an encrypted channel why, in a conversation that it is so. */
export const shutText = (why: Shut | undefined): string => t(why ? SHUT[why] : 'chat.sealed.shut');

export function lineText(conn: ServerConn, line: Line): string {
  const names = (ids: string[]) => ids.map((id) => conn.memberName(id)).join(', ');
  switch (line.k) {
    case 'letIn':
      return t('encrypted.line.letIn', { name: conn.memberName(line.by), who: names(line.who) });
    case 'takenOut':
      return t('encrypted.line.takenOut', { who: names(line.who) });
    case 'device':
      return t('encrypted.line.device', { name: names(line.who), kind: kindName(line.kind) });
    case 'deviceGone':
      return t('encrypted.line.deviceGone', { name: names(line.who), kind: kindName(line.kind) });
    case 'keeper':
      return t('encrypted.line.keeper', { name: conn.memberName(line.by), who: names(line.who) });
    case 'keeperGone':
      return t('encrypted.line.keeperGone', { who: names(line.who) });
    case 'restarted':
      return t('encrypted.line.restarted', { name: conn.memberName(line.by) });
    case 'missed':
      return t('encrypted.missed');
    case 'bad':
      return line.by ? t('encrypted.bad', { name: names(line.who), who: conn.memberName(line.by) }) : t('encrypted.badNobody', { name: names(line.who) });
  }
}

/** How an encrypted channel stands for whoever looks at it. `writes`: what is written can go, now or soon. */
export interface Standing {
  is: 'open' | 'waiting' | 'keeper' | 'unproven' | 'broken' | 'closed' | 'off';
  writes: boolean;
  /** What is said of it; nothing where all is well. */
  text: string | null;
  /** Whom `text` names as new, for the yes to them. */
  strangers?: string[];
}

export function standing(conn: ServerConn, channel: string): Standing {
  const say = (is: Standing['is'], text: string | null, writes = false): Standing => ({ is, text, writes });
  if (!conn.can(channel, 'view')) return say('closed', t(conn.canManage ? 'encrypted.closedAdmin' : 'encrypted.closed'));
  const { trouble } = conn.enc;
  if (trouble) return say('off', t(trouble === 'lacks' ? 'encrypted.cannot' : trouble === 'storage' ? 'encrypted.cannotStore' : 'encrypted.cannotEnded'));
  if (!conn.has('mls')) return say('off', t('encrypted.off'));
  const status = conn.enc.status(channel);
  if (conn.deviceOut === 'removed') return say('off', t('encrypted.ownGone'));
  if (conn.deviceOut === 'copied') return say('off', t('encrypted.copied'));
  if (conn.deviceOut === 'full' && status?.is !== 'open') return say('off', t('encrypted.ownFull', { count: MAX_OWN }));
  switch (status?.is) {
    case 'open':
      return say('open', null, true);
    case 'unproven':
      return {
        ...say('unproven', t('encrypted.strangers', { names: status.strangers.map((id) => `${conn.memberName(id)} (${shortId(id)})`).join(', ') })),
        strangers: status.strangers,
      };
    case 'broken':
      return say('broken', t(status.why === 'set_back' ? 'encrypted.broken.setBack' : `encrypted.broken.${status.why}`));
    case 'closed':
      return say('closed', t('encrypted.closed'));
    case 'waiting':
      return status.keeper ? say('keeper', t('encrypted.waitingKeeper')) : say('waiting', t('encrypted.waiting'), true);
    default:
      return say('waiting', t('encrypted.waiting'));
  }
}
