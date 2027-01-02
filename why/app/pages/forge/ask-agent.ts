import {errorText} from '../../../api/errors.ts';
import {t} from '../../../text/i18n.ts';
import type {Hands} from '../../../agent/loop.ts';
import {agentUse} from '../../../device/agent-key.ts';
import {fileHands, tail} from '../../../repo/agent-hands.ts';
import {work as workOf} from '../../../repo/history.ts';
import {store} from '../../../repo/repos.ts';
import {atWork, told} from '../agent/agent.ts';
import {Player, type Stage} from '../agent/play.ts';
import {agentTermFor} from '../agent/terminal.ts';
import {agentSessionFor} from '../prompt/session.ts';

interface Desk {
  /** The file in hand, for the Agent to know what is being talked about. */
  front(): {path: string; line: number; text: string} | null;
  /** The Agent's own paper, laid among the repo's. */
  lay(repo: string, element: HTMLElement): void;
  /** A file laid without taking the person's hand; false when it cannot be. */
  place(repo: string, path: string): boolean;
  /** The papers at work now, the last one in front. */
  frame(repo: string, keys: string[]): void;
  open(repo: string, path: string): void;
}

/**
 * `agent …` run in the person's own shell: the line is the person's, shown run there at once (refused, why, as a command
 * says it). The Agent works on a paper of its own beside the repo's files, played at a person's pace while it works at
 * its own. Nothing it does is typed into the person's shell, and nothing waits on them.
 */
export async function askAgent(repo: string, question: string, desk: Desk, ran: (output: string, status: number) => void) {
  let use;
  try { use = await agentUse(); } catch (e) { ran(`agent: ${errorText(e)}`, 1); return; }
  if (!use) { ran(`agent: ${t('No API key configured on this device; set one in Runtime')}`, 1); return; }
  ran('', 0);
  const term = agentTermFor(repo), front = desk.front();
  desk.lay(repo, term.element);
  const row = term.asked(question);
  const stage: Stage = {
    typing: () => term.typing(),
    shown: (line, output, status) => term.shown(line, output, status),
    running: (line) => term.running(line),
    saying: () => term.saying(),
    hand: (lane) => term.element.classList.toggle('hand', lane === 'agent'),
    place: (path) => desk.place(repo, path),
    frame: (keys) => desk.frame(repo, keys.length ? keys : ['agent']),
  };
  stage.frame([]);
  // On an issue's work the Agent was handed it, and writes; on main it reads and runs only.
  const w = await workOf(repo).catch(() => null);
  const at = w?.issue ? (w.issue.startsWith('issue/') ? w.issue : `issue/${w.issue}`) : null;
  const issue = at ? (await store.read(repo, at).catch(() => null))?.text ?? '' : null;
  const hands: Hands = {...fileHands(repo, issue !== null), run: async (command) => {
    const r = await agentSessionFor(repo).run(command);
    return {...r, given: await tail(r.output)};
  }};
  try { await atWork(term, row, repo, use, await told(repo, front, issue), question, hands, new Player(repo, stage), (path) => desk.open(repo, path)); }
  // Its work done, its hand is gone from its paper.
  finally { stage.hand?.(null); }
}
