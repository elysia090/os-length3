import {t} from '../../../text/i18n.ts';
import {cut as record} from '../../../repo/history.ts';
import {store, validName} from '../../../repo/repos.ts';
import {remoteOnly} from '../../../shipto/lifecycle.ts';
import {Taken} from './name-in.ts';

/** Why a repo cannot be called `name`: thrown, to be said where it is written. */
export async function freeName(name: string) {
  if (!validName(name)) throw new Error(t('Letters, digits, . _ and - only'));
  if ((await store.names()).includes(name) || remoteOnly().some((r) => r.name === name)) throw new Taken(name);
}

/** A repo made from the one scaffold every repo starts from, and recorded as its first commit. */
export async function makeRepo(name: string) {
  await freeName(name);
  await store.create(name, 'standard');
  // Not recorded, it is still made: its first commit is then the first one made in it.
  await record(name, null, `Feat: ${name}`, '').catch(() => {});
}
