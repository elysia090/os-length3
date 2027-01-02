/** An ordinary interactive BusyBox shell in a second, independent guest Worker. */
export function shellStart(busybox: Uint8Array) {
  const config = JSON.stringify({
    ociVersion: '1.0.2',
    process: {terminal: true, args: ['/bin/busybox', 'sh', '-i'], cwd: '/', noNewPrivileges: true,
      env: ['PATH=/bin', 'HOME=/', 'TERM=dumb', 'PS1=everyday$ ']},
    root: {path: '/', readonly: true},
    mounts: [
      {destination: '/proc', type: 'proc', source: 'proc'},
      {destination: '/dev', type: 'tmpfs', source: 'tmpfs', options: ['nosuid', 'strictatime', 'mode=755', 'size=65536k']},
      {destination: '/dev/pts', type: 'devpts', source: 'devpts', options: ['nosuid', 'noexec', 'newinstance', 'ptmxmode=0666', 'mode=0620']},
    ],
    linux: {
      namespaces: ['pid', 'network', 'ipc', 'uts', 'mount', 'user'].map(type => ({type})),
      uidMappings: [{containerID: 0, hostID: 0, size: 1}],
      gidMappings: [{containerID: 0, hostID: 0, size: 1}],
    },
  });
  return {
    type: 'start' as const,
    box: {config, words: ['run', '--lend', '/', '--ids', '0-0', '-b', '/run/box', 'shell']},
    files: [{path: '/bin/busybox', bytes: busybox, mode: 0o755}],
  };
}
