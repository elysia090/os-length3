// The eight marks, and no more: each one line of an even weight, two pixels wide at whatever size it is drawn, its ends
// cut square. A place has no icon: its tab says its name.
const MARKS = {
  search: 'M10 16a6 6 0 1 0 0-12 6 6 0 0 0 0 12zM14.5 14.5 21 21',
  close: 'M5 5l14 14M19 5 5 19',
  down: 'M5 9l7 7 7-7',
  right: 'M3 12h17M13 5l7 7-7 7',
  more: 'M4 12h2M11 12h2M18 12h2',
  check: 'M4 12.5l5.5 5.5L20 6.5',
  plus: 'M12 4v16M4 12h16',
  undo: 'M9 5 4 10l5 5M4 10h10a5 5 0 0 1 0 10h-3',
} as const;
export type MarkName = keyof typeof MARKS;

export function mark(name: MarkName): SVGSVGElement {
  const ns = 'http://www.w3.org/2000/svg', svg = document.createElementNS(ns, 'svg'), path = document.createElementNS(ns, 'path');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('aria-hidden', 'true');
  svg.classList.add('mark');
  path.setAttribute('d', MARKS[name]);
  svg.append(path);
  return svg;
}
