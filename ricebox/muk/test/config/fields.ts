// The members OCI names, as ../../src/bundle/oci.h lists them.
import {readFileSync} from 'node:fs';

export type Shape = 'SPEC' | 'PROCESS' | 'CONSOLE' | 'USER' | 'CAPABILITIES' | 'RLIMIT' | 'ROOT' | 'MOUNT' | 'LINUX' | 'NAMESPACE' | 'ID_MAPPING' |
  'RESOURCES' | 'HOOKS';
const header = readFileSync(new URL('../../src/bundle/oci.h', import.meta.url), 'utf8');
export const OCI_FIELDS = Object.fromEntries([...header.matchAll(/^#define OCI_FIELDS_(\w+) ((?:.*\\\n)*.*)$/gm)].map(([, shape, names]) =>
  [shape, [...names.matchAll(/"([A-Za-z]+)\\0"/g)].map(([, name]) => name)])) as Record<Shape, string[]>;
