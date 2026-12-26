/** The Wayland presenter in its box, alone in its root, at pipes; its frames come out through the mirrored directory. */
export function rasterStart(elf: Uint8Array, args: readonly string[] = [], files: {path: string; bytes: Uint8Array; mode: number}[] = []) {
  const config = JSON.stringify({
    ociVersion: '1.0.2',
    process: {args: ['/usr/bin/wayland-presenter', '/proof', ...args], cwd: '/', env: ['LANG=C.UTF-8'], noNewPrivileges: true},
    root: {path: '/', readonly: true},
    mounts: [{destination: '/proof', type: 'bind', source: '/proof-channel', options: ['bind', 'rw', 'nosuid', 'nodev', 'noexec']}],
    linux: {
      namespaces: ['pid', 'network', 'ipc', 'uts', 'mount', 'user'].map(type => ({type})),
      uidMappings: [{containerID: 0, hostID: 0, size: 1}], gidMappings: [{containerID: 0, hostID: 0, size: 1}],
    },
  });
  return {
    type: 'start' as const, terminal: false,
    box: {config, words: ['run', '--lend', '/', '--lend', '/proof-channel', '--ids', '0-0', '-b', '/run/box', 'proof']},
    mirror: '/proof-channel', dirs: ['/proof'],
    files: [{path: '/usr/bin/wayland-presenter', bytes: elf, mode: 0o755}, ...files],
  };
}
