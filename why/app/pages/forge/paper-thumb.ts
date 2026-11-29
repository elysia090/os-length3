import {h} from '../../ui/dom.ts';

// The wide paper keeps a small position mark when there is nothing to scroll.
// With overflow the same thumb follows the scrollport and can be taken by the pointer.
export function paperThumb(host: HTMLElement, port: HTMLElement): () => void {
  const thumb = h('div', {class: 'forge-paper-thumb', 'aria-hidden': 'true'});
  host.append(thumb);
  let range = 0, travel = 0;
  let drag: {id: number; y: number; top: number} | undefined;

  function sync() {
    const view = port.clientHeight, total = port.scrollHeight;
    if (!view) return;
    range = Math.max(0, total - view);
    const length = range > 0 ? Math.min(view, Math.max(24, view * view / total)) : 24;
    travel = view - length;
    thumb.toggleAttribute('data-scrollable', range > 0);
    thumb.style.setProperty('--thumb-length', `${length}px`);
    thumb.style.setProperty('--thumb-at', `${range > 0 ? travel * Math.max(0, Math.min(range, port.scrollTop)) / range : 0}px`);
  }

  const size = new ResizeObserver(sync);
  size.observe(port);
  for (const child of port.children) size.observe(child);
  port.addEventListener('scroll', sync, {passive: true});
  thumb.addEventListener('pointerdown', (e) => {
    if (e.button !== 0 || !range || !travel) return;
    e.preventDefault();
    e.stopPropagation();
    drag = {id: e.pointerId, y: e.clientY, top: port.scrollTop};
    thumb.setPointerCapture(e.pointerId);
  });
  thumb.addEventListener('pointermove', (e) => {
    if (drag?.id === e.pointerId && travel) port.scrollTop = drag.top + (e.clientY - drag.y) * range / travel;
  });
  thumb.addEventListener('lostpointercapture', () => { drag = undefined; });
  thumb.addEventListener('click', (e) => e.stopPropagation());

  return () => {
    size.disconnect();
    port.removeEventListener('scroll', sync);
  };
}
