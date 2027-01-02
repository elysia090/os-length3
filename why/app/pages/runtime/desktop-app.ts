import {h} from '../../ui/dom.ts';
import {bytes} from '../../../text/format.ts';
import {isNative} from '../../../api/host.ts';
import {t} from '../../../text/i18n.ts';
import {REMOTE_URL} from '../../../shipto/connection.ts';
import desktopPins from '../../../shipto/desktop-releases.json' with {type: 'json'};

const env = (import.meta as {env?: Record<string, string>}).env;
/** The published distribution release that supplies the installer. */
const RELEASE = env?.VITE_LENGTH3_RELEASE ?? '';

/** The app for this computer, on the web: the one file to take, offered once the Remote says it has it (.deb before AppImage). */
export function desktopApp(): HTMLElement {
  const slip = h('section', {class: 'slip', 'aria-labelledby': 'app-title', hidden: ''}, h('h3', {id: 'app-title'}, t('The app')));
  if (isNative) return slip;
  const pins = (desktopPins as Record<string, Partial<Record<'deb' | 'appimage', {file: string; bytes: number}>>>)[RELEASE] ?? {};
  const url = (file: string) => `${REMOTE_URL}/v1/desktop/${encodeURIComponent(file)}`;
  const there = async (file?: string) => { try { return !!file && (await fetch(url(file), {method: 'HEAD'})).ok; } catch { return false; } };
  void (async () => {
    const pin = await there(pins.deb?.file) ? pins.deb! : await there(pins.appimage?.file) ? pins.appimage! : null;
    if (!pin) return;
    slip.append(h('p', {}, t('For Linux on x86-64, {size}.', {size: bytes(pin.bytes)})), h('p', {class: 'muted'}, `why* ${env?.VITE_LENGTH3_WHY_VERSION ?? ''}`.trim()),
      h('div', {class: 'keys'}, h('a', {class: 'key', href: url(pin.file), download: pin.file}, t('Download'))));
    slip.hidden = false;
  })();
  return slip;
}
