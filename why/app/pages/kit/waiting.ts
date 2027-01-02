import * as inbox from '../../../shipto/inbox.ts';
import {kindWords} from './kinds.ts';

/** A conversation's last word as a row says it: named as it was written (Review：…, Question：…), then its first line. */
export const wordLine = (th: inbox.Thread): Node[] => {
  // A notice the Remote left is said as the reader says it, not by the words it was kept with.
  const notice = inbox.noticeWords(th.last.target, th.last.mine, th.name || inbox.shown(th.address));
  if (notice) return [document.createTextNode(notice)];
  return [...(th.last.type === 'message' ? [] : kindWords(th.last.type[0].toUpperCase() + th.last.type.slice(1))), document.createTextNode(th.last.body.split('\n')[0])];
};

/** Word that waits, conversations not read whose last word is not one's own, newest first. */
export const waiting = (threads: inbox.Thread[], most: number) =>
  threads.filter((x) => x.unread > 0 && !x.last.mine).sort((a, b) => b.last.time - a.last.time).slice(0, most);
