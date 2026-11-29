import {h} from '../../ui/dom.ts';

/** Paint the scroll thumb independently of its hit area, without moving the writing. */
export function todoScroll(view: HTMLElement, content: HTMLElement, label: string, kind: 'paper' | 'files') {
  const thumb = h('span', {class: 'home-todo-scroll-thumb', hidden: '', 'aria-hidden': 'true'});
  const rail = h('div', {class: 'home-todo-scroll-' + kind}, view, thumb);
  view.classList.add('home-todo-scroll-view');
  view.setAttribute('role', 'region');
  view.setAttribute('aria-label', label);
  const geometry = () => {
    const height = view.clientHeight;
    const max = view.scrollHeight - height;
    // Leave the paper thumb on the first checkbox's top line.
    const inset = kind === 'paper' ? 9 : 0;
    const track = Math.max(0, height - inset);
    const size = Math.min(track, Math.max(kind === 'paper' ? 28 : 24, track * (height / (view.scrollHeight || 1))));
    return {max, inset, track, size, travel: track - size};
  };
  const sync = () => {
    const {max, inset, track, size, travel} = geometry();
    const scrolls = track > 0 && max > 1;
    thumb.hidden = !scrolls;
    if (scrolls) view.tabIndex = 0; else view.removeAttribute('tabindex');
    if (!scrolls) return;
    thumb.style.blockSize = size + 'px';
    thumb.style.insetBlockStart = (inset + travel * Math.max(0, Math.min(view.scrollTop, max)) / max) + 'px';
  };
  let quiet: number | undefined;
  view.addEventListener('scroll', () => {
    sync();
    rail.classList.add('home-todo-is-scrolling');
    clearTimeout(quiet);
    quiet = window.setTimeout(() => rail.classList.remove('home-todo-is-scrolling'), 650);
  }, {passive: true});
  const size = new ResizeObserver(sync);
  size.observe(view);
  size.observe(content);
  thumb.addEventListener('pointerdown', (e) => {
    if (e.button !== 0 || !e.isPrimary) return;
    e.preventDefault();
    thumb.setPointerCapture(e.pointerId);
    const y = e.clientY, start = view.scrollTop;
    const {max, travel} = geometry();
    const move = (next: PointerEvent) => {
      if (travel > 0) view.scrollTop = start + (next.clientY - y) * max / travel;
    };
    thumb.addEventListener('pointermove', move);
    thumb.addEventListener('lostpointercapture', () => thumb.removeEventListener('pointermove', move), {once: true});
  });
  return rail;
}
