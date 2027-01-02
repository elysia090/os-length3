/** A field as tall as its words: measured as they change, and whenever it is given a width (shown, laid out, the window turned). */
export function grows(field: HTMLTextAreaElement): () => void {
  let width = 0;
  const fit = () => {
    if (!field.clientWidth) return;
    field.style.height = 'auto';
    field.style.height = `${field.scrollHeight}px`;
  };
  new ResizeObserver(() => {
    if (field.clientWidth === width) return;
    width = field.clientWidth;
    fit();
  }).observe(field);
  return fit;
}
