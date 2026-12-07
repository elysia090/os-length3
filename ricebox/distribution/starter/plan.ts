// One author-controlled, build-time declaration, and the normalized data served with its site.
import {systemProfile} from '../format/system-prompt-route.ts';
import type {PublishedActivation} from '../format/activation.ts';
import {GUEST_SCREEN_LIMITS} from '../../everyday/terminal/vt.ts';

const sha256 = /^[a-f0-9]{64}$/;
const localText = (value: unknown): value is string =>
  typeof value === 'string' && value.length > 0 && value.length <= 4096 && !value.includes('\0');

function object(value: unknown, fields: readonly string[], label: string): Record<string, unknown> {
  if (!value || typeof value !== 'object' || Array.isArray(value) || Object.keys(value).some(key => !fields.includes(key))) {
    throw new Error('Invalid ' + label);
  }
  return value as Record<string, unknown>;
}

function pin(value: unknown): value is string {
  return typeof value === 'string' && sha256.test(value);
}

function cells(value: unknown, limit: number): value is number {
  return typeof value === 'number' && Number.isInteger(value) && value > 0 && value <= limit;
}

function geometry({cols = 80, rows = 24, autoStart = true}: Record<string, unknown>) {
  if (!cells(cols, GUEST_SCREEN_LIMITS.columns) || !cells(rows, GUEST_SCREEN_LIMITS.rows)) {
    throw new Error('Terminal geometry must be 1–240 columns by 1–100 rows');
  }
  if (typeof autoStart !== 'boolean') throw new Error('terminal.autoStart must be true or false');
  return {cols, rows, autoStart};
}
function terminal(value: unknown, defaultArgv?: readonly string[]) {
  const {argv = defaultArgv, ...view} =
    object(value, ['argv', 'cols', 'rows', 'autoStart'], 'terminal declaration');
  if (!Array.isArray(argv) || !argv.length || argv.length > 64 || !argv.every(localText) ||
      !argv[0].startsWith('/') || !argv[0].slice(1).split('/').every(part => part && part !== '.' && part !== '..')) {
    throw new Error('terminal.argv must start with an absolute guest executable');
  }
  return {argv: [...argv] as string[], ...geometry(view)};
}
function workspaceRequest(value: unknown) {
  if (value !== undefined && value !== 'required') throw new Error('Unknown system workspace policy');
  return value;
}
function systemTerminal(value: unknown, workspace?: 'required') {
  const view = object(value, ['cols', 'rows', 'autoStart'], 'system terminal declaration');
  if (workspace && view.autoStart !== undefined && view.autoStart !== false)
    throw new Error('A system workspace requires an explicit launch');
  return geometry(workspace ? {...view, autoStart: false} : view);
}

function guestPlan(guest: unknown) {
  const {directory = './prepared', webrootSha256, mukSha256} =
    object(guest, ['directory', 'webrootSha256', 'mukSha256'], 'prepared guest declaration');
  if (!localText(directory)) throw new Error('guest.directory must name a local prepared directory');
  if (!pin(webrootSha256) || !pin(mukSha256)) throw new Error('guest requires trusted SHA-256 pins for webroot.json and muk.json');
  return {directory, webrootSha256, mukSha256};
}

export function authoredPlan(value: unknown, defaultGuest?: ReturnType<typeof guestPlan>) {
  const {guest, terminal: requested} = object(value, ['guest', 'terminal'], 'Ricebox declaration; only guest and terminal are supported');
  if (guest && typeof guest === 'object' && 'profile' in guest) {
    const {profile, directory = './capsule', releaseSha256, workspace: requestedWorkspace} =
      object(guest, ['profile', 'directory', 'releaseSha256', 'workspace'], 'system guest declaration');
    if (profile !== systemProfile || !localText(directory) || !pin(releaseSha256))
      throw new Error('System guest requires an exact profile, directory and release pin');
    const workspace = workspaceRequest(requestedWorkspace);
    return {mode: 'system' as const, guest: {directory, releaseSha256, ...(workspace && {workspace})},
      terminal: systemTerminal(requested ?? {}, workspace)};
  }
  return {
    mode: 'package' as const,
    guest: guest === undefined && defaultGuest ? defaultGuest : guestPlan(guest),
    terminal: terminal(requested === undefined ? {} : requested, ['/bin/sh', '-i']),
  };
}

export function stagedPlan(value: unknown) {
  if (value && typeof value === 'object' && 'v' in value && value.v === 4) {
    const {releaseSha256, terminal: requested, workspace: requestedWorkspace} =
      object(value, ['v', 'releaseSha256', 'terminal', 'workspace'], 'staged system Prompt');
    if (!pin(releaseSha256)) throw new Error('Invalid staged system guest identity');
    const workspace = workspaceRequest(requestedWorkspace);
    return {v: 4 as const, releaseSha256, ...(workspace && {workspace}),
      terminal: systemTerminal(requested, workspace)};
  }
  const {v, generation, makerSha256, program, activation, writableHome = false, terminal: requested} =
    object(value, ['v', 'generation', 'makerSha256', 'program', 'activation', 'writableHome', 'terminal'], 'staged terminal declaration');
  if (typeof writableHome !== 'boolean') throw new Error('Invalid staged guest home');
  const common = {writableHome, terminal: terminal(requested)};
  if (v === 3 && activation && typeof activation === 'object' &&
      !('generation' in (value as object)) && !('makerSha256' in (value as object)) && !('program' in (value as object))) {
    // Full descriptor verification is done by the sole execution owner, not by
    // a second page-side loader. Never interpret a broken v3 header as v1.
    return {v: 3 as const, activation: activation as PublishedActivation, ...common};
  }
  if (v !== 1 || 'activation' in (value as object) || !pin(generation) || !pin(makerSha256) || !localText(program) || !program.startsWith('/')) {
    throw new Error('Invalid staged guest identity');
  }
  return {v: 1 as const, generation, makerSha256, program, ...common};
}
