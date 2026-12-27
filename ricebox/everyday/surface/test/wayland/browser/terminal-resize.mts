import {GUEST_SCREEN_LIMITS} from './vt-screen.ts';

type Grid = {cols: number; rows: number};
export type ResizeRequest = {type: 'terminal-resize'} & Grid;
const same = (a: Grid, b: Grid) => a.cols === b.cols && a.rows === b.rows;
const valid = ({cols, rows}: Grid) => Number.isInteger(cols) && Number.isInteger(rows) &&
  cols >= 2 && cols <= GUEST_SCREEN_LIMITS.columns && rows >= 1 && rows <= GUEST_SCREEN_LIMITS.rows;

/** A hidden or undersized viewport isn't a zero-sized TTY. All sizes are CSS pixels, not DPR. */
export function fitTerminalGrid(width: number, height: number, cellWidth: number, cellHeight: number): Grid | undefined {
  if (![width, height, cellWidth, cellHeight].every(n => Number.isFinite(n) && n > 0)) return;
  const cols = Math.min(GUEST_SCREEN_LIMITS.columns, Math.floor(width / cellWidth));
  const rows = Math.min(GUEST_SCREEN_LIMITS.rows, Math.floor(height / cellHeight));
  if (cols >= 2 && rows >= 1) return {cols, rows};
}

/** The view and the guest's terminal take the latest size that fits, once there is a shell to hear of it. */
export function terminalResize(initial: Grid, post: (request: ResizeRequest) => void, apply: (grid: Grid) => void) {
  let applied = initial, latest: Grid | undefined, active = false;
  function follow() {
    if (!active || !latest || same(applied, latest)) return;
    applied = latest;
    apply(applied);
    post({type: 'terminal-resize', ...applied});
  }
  return {
    activate() { active = true; follow(); },
    offer(grid: Grid | undefined) { latest = grid && valid(grid) ? grid : undefined; follow(); },
    close() { active = false; latest = undefined; },
  };
}

/** Watch the fixed CSS output box and its font metric, never the guest row elements. */
export function watchTerminalGrid(output: HTMLElement, offer: (grid: Grid | undefined) => void): () => void {
  output.dataset.fit = '';
  const cell = output.ownerDocument.createElement('span');
  cell.className = 'vt-measure';
  cell.setAttribute('aria-hidden', 'true');
  output.append(cell);
  let box: DOMRectReadOnly | undefined;
  let closed = false;
  const observer = new ResizeObserver(entries => {
    if (closed) return;
    for (const entry of entries) if (entry.target === output) box = entry.contentRect;
    if (box) {
      const cellBox = cell.getBoundingClientRect();
      offer(fitTerminalGrid(box.width, box.height, cellBox.width, cellBox.height));
    }
  });
  observer.observe(output);
  observer.observe(cell);
  return () => {
    closed = true;
    observer.disconnect();
    cell.remove();
  };
}
