import {h} from '../../ui/dom.ts';

/**
 * A kind's colon as it is written (the full-width "："), drawn as a colon is beside a Latin word, against it with a
 * space's room after: the written one is kept in the text (copied, heard), the one seen is the face's own.
 */
export const kindColon = (): HTMLElement => h('span', {class: 'kind-colon'}, h('span', {class: 'kind-colon-said'}, '：'));
/** A kind as it is written (Fix：), its colon tucked against a Latin word; after a Japanese one it is as it is written. */
export const kindWords = (kind: string): Node[] =>
  /[A-Za-z0-9-]$/.test(kind) ? [document.createTextNode(kind), kindColon()] : [document.createTextNode(`${kind}：`)];
/** A line of a file whose first word is a Latin kind (an issue's Fix：…): its colon tucked the same way. */
export function kindLine(text: string): Node[] {
  const m = /^(\s*[A-Za-z][A-Za-z0-9-]{0,15})：/.exec(text);
  return m ? [document.createTextNode(m[1]), kindColon(), document.createTextNode(text.slice(m[0].length))] : [document.createTextNode(text)];
}
