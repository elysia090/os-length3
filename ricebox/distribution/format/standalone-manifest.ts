// Portable standalone payload. All paths are relative to the payload root,
// not to the launching process, workspace, or HTTP origin.
export type OwnedFile = {file: string; size: number; sha256: string};
export type RiceboxPayload = {
  schema: 1;
  version: string;
  guest: {directory: 'guest'; webrootSha256: string; mukSha256: string; indexSha256: string; rootSha256: string};
  worker: {v: 1; files: (OwnedFile & {path: string})[]};
  files: OwnedFile[];
};

export const digest = (value: unknown): value is string => typeof value === 'string' && /^[a-f0-9]{64}$/.test(value);

function path(value: unknown): value is string {
  return typeof value === 'string' && value.split('/').every(part => /^[A-Za-z0-9][A-Za-z0-9_.-]*$/.test(part));
}

function file(value: OwnedFile): boolean {
  return !!value && path(value.file) && Number.isSafeInteger(value.size) && value.size >= 0 && digest(value.sha256);
}

export function readPayload(value: unknown): RiceboxPayload {
  const m = value as RiceboxPayload;
  if (m?.schema !== 1 || !/^\d+\.\d+\.\d+$/.test(m.version) || m.guest?.directory !== 'guest' ||
      ![m.guest.webrootSha256, m.guest.mukSha256, m.guest.indexSha256, m.guest.rootSha256].every(digest) ||
      !Array.isArray(m.files) || m.files.length === 0 || !m.files.every(file) ||
      m.worker?.v !== 1 || !Array.isArray(m.worker.files) || m.worker.files.length === 0 ||
      !m.worker.files.every(item => file(item) && path(item.path) && item.path.startsWith('ricebox-js/'))) {
    throw new Error('Invalid Ricebox payload manifest.');
  }
  const files = new Map(m.files.map(f => [f.file, f]));
  if (files.size !== m.files.length || files.has('manifest.json') ||
      files.get('guest/webroot.json')?.sha256 !== m.guest.webrootSha256 ||
      files.get('guest/muk.json')?.sha256 !== m.guest.mukSha256 ||
      new Set(m.worker.files.map(f => f.path)).size !== m.worker.files.length ||
      m.worker.files.some(w => files.get(w.file)?.size !== w.size || files.get(w.file)?.sha256 !== w.sha256)) {
    throw new Error('Inconsistent Ricebox payload inventory.');
  }
  return m;
}
