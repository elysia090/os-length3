// Optional, per Commands check. Digest identities only; never an execution trace.
const RECENT = 8, ADMISSION_SCAN = 32;
type Role = 'maker' | 'program';
type Phase = 'selected' | 'verified' | 'admitted';
type End = 'wait-status' | 'runner-error' | 'no-status';
type Seen = {role: Role; sha256: string; module?: WeakRef<WebAssembly.Module>};
export interface PublishedReport {
  index: string;
  end: End;
  recent: {role: Role; sha256: string; phase: Phase}[];
  omitted: boolean;
  admissionLimited: boolean;
}

export function observePublished(index: string) {
  const recent = new Map<string, Seen>();
  let omitted = false;
  return {
    select(key: string, role: Role, sha256: string) {
      const prior = recent.get(key);
      if (prior && !prior.module) return; // repeated polls of the same load
      recent.delete(key);
      if (recent.size === RECENT) {
        recent.delete(recent.keys().next().value!);
        omitted = true;
      }
      recent.set(key, {role, sha256});
    },
    verified(key: string, module: WebAssembly.Module) {
      const seen = recent.get(key);
      if (seen) seen.module = new WeakRef(module); // do not retain compiled artifacts for logging
    },
    report(end: End, installed: Iterable<WebAssembly.Module>, size: number): PublishedReport {
      const admitted = new Set<WebAssembly.Module>();
      let scanned = 0;
      for (const module of installed) {
        admitted.add(module);
        if (++scanned === ADMISSION_SCAN) break;
      }
      return {
        index, end, omitted, admissionLimited: size > ADMISSION_SCAN,
        recent: [...recent.values()].map(({role, sha256, module}) => {
          const m = module?.deref();
          // Present in the kernel's image cache at the end, not evidence that
          // a guest instance ran this image or installed an effective table.
          const phase: Phase = m && admitted.has(m) ? 'admitted' : module ? 'verified' : 'selected';
          return {role, sha256, phase};
        }),
      };
    },
  };
}

const digest = (v: unknown): v is string => typeof v === 'string' && v.length === 64 && /^[a-f0-9]{64}$/.test(v);
const record = (v: unknown): v is Record<string, unknown> => v !== null && typeof v === 'object';

/** Whitelist the child report before adding it to a mismatching row. */
export function formatPublishedReport(value: unknown): string {
  if (!record(value) || !digest(value.index) || (value.end !== 'wait-status' && value.end !== 'runner-error' && value.end !== 'no-status') ||
      typeof value.omitted !== 'boolean' || typeof value.admissionLimited !== 'boolean' ||
      !Array.isArray(value.recent) || value.recent.length > RECENT) return '';
  const images: string[] = [];
  for (const r of value.recent) {
    if (!record(r) || (r.role !== 'maker' && r.role !== 'program') || !digest(r.sha256) ||
        (r.phase !== 'selected' && r.phase !== 'verified' && r.phase !== 'admitted')) return '';
    images.push(r.role + ':' + r.sha256 + '=' + r.phase);
  }
  return 'published AOT index=' + value.index + ' end=' + value.end +
    ' images=' + (images.join(',') || 'none') + (value.omitted ? ' earlier-images-omitted' : '') +
    (value.admissionLimited ? ' admission-scan-limited' : '');
}
