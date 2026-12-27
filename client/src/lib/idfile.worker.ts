// The slow part of an identity file's password (lib/idfile.ts), beside the page: worked out in the
// page it would stand still for a second, and for a file made to be slow much longer. One question,
// one answer, and the worker is ended (`atWork` in identity.ts).
import { IdFileError, lockIdFile, openLocked, type Locked } from './idfile';

export type Asked = { open: Locked; password: string } | { lock: { secret: string; pub: string; name: string }; password: string };
export type Answer = { done: string } | { why: string };

onmessage = (e: MessageEvent<Asked>) => {
  const asked = e.data;
  let answer: Answer;
  try {
    answer = { done: 'open' in asked ? openLocked(asked.open, asked.password) : lockIdFile(asked.lock, asked.password) };
  } catch (why) {
    answer = { why: why instanceof IdFileError ? why.key : 'core.identity.damaged' };
  }
  postMessage(answer);
};
