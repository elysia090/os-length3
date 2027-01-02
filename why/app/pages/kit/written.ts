/**
 * Words written where they are read: pressed, the caret is in them, with nothing drawn round them. Enter keeps what is
 * written and so does going elsewhere (`kept`, told only of a change); Escape leaves it as it was. At most `most`
 * characters; with `lines`, Shift and Enter is a new line. `enter` says where the keyboard goes on Enter.
 */
export function written(el: HTMLElement, o: {most: number; lines?: boolean; begun?: () => void; enter?: () => void; kept: (text: string, was: string) => void}) {
  el.contentEditable = 'plaintext-only';
  if (el.contentEditable !== 'plaintext-only') el.contentEditable = 'true';
  el.spellcheck = false;
  let was = '';
  el.addEventListener('focus', () => { o.begun?.(); was = el.textContent ?? ''; });
  el.addEventListener('keydown', (e) => {
    if (e.isComposing || e.keyCode === 229 || e.defaultPrevented) return;
    if (e.key === 'Enter' && !(o.lines && e.shiftKey) && !e.ctrlKey && !e.metaKey) {
      e.preventDefault();
      if (!e.repeat) { if (o.enter) o.enter(); else el.blur(); }
    } else if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); el.textContent = was; el.blur(); }
  });
  // Only its words are taken in: what is pasted comes as text.
  el.addEventListener('paste', (e) => {
    e.preventDefault();
    const text = e.clipboardData?.getData('text/plain') ?? '';
    getSelection()?.getRangeAt(0).deleteContents();
    getSelection()?.getRangeAt(0).insertNode(document.createTextNode(o.lines ? text : text.replace(/\s+/g, ' ')));
    getSelection()?.collapseToEnd();
    el.dispatchEvent(new Event('input', {bubbles: true}));
  });
  el.addEventListener('input', () => {
    const text = el.textContent ?? '';
    if ([...text].length > o.most) {
      el.textContent = [...text].slice(0, o.most).join('');
      caretAtEnd(el);
    }
    // Emptied, it holds nothing (a browser leaves a line feed), so its placeholder shows.
    else if (!text.trim() && !text.includes(' ')) el.textContent = '';
  });
  el.addEventListener('blur', () => {
    const now = (el.textContent ?? '').trim();
    if (!now) el.textContent = '';
    if (now !== was.trim()) o.kept(now, was);
  });
}
/** The caret after the last letter of something written in place. */
export function caretAtEnd(el: HTMLElement) {
  el.focus({preventScroll: true});
  getSelection()?.selectAllChildren(el);
  getSelection()?.collapseToEnd();
}
