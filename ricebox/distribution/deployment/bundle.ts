// The config.json muk is given for one program of a root run from Node. A product's boxes are written by ../src/bundle.rs.

/** What a userns root may do in a box here: what a container is given by default, less the making of devices. */
const CAPS = ['CHOWN', 'DAC_OVERRIDE', 'FSETID', 'FOWNER', 'NET_RAW', 'SETGID', 'SETUID', 'SETFCAP', 'SETPCAP', 'NET_BIND_SERVICE', 'SYS_CHROOT', 'KILL', 'AUDIT_WRITE'].map((c) => `CAP_${c}`);
/**
 * A box of the root at `root` for one program: the config.json `muk run` is given, the same on both kernels
 * (but for where the root is, and which of the host's users its root is). As a Prompt's: the root read-only, its
 * own /dev and terminals, /proc of its own processes, /tmp and /root empty and its own, no network but loopback.
 */
export function bundle(root: string, argv: readonly string[], env: readonly string[], {uid = 0, gid = 0, terminal = false}: {uid?: number; gid?: number; terminal?: boolean} = {}): string {
  const tmpfs = (at: string, mode: string) => ({destination: at, type: 'tmpfs', source: 'tmpfs', options: ['nosuid', 'nodev', `mode=${mode}`]});
  return JSON.stringify({
    ociVersion: '1.0.2',
    process: {terminal, args: argv, env, cwd: '/root', capabilities: {bounding: CAPS, effective: CAPS, permitted: CAPS}, noNewPrivileges: true},
    root: {path: root, readonly: true},
    mounts: [
      {destination: '/proc', type: 'proc', source: 'proc'},
      {destination: '/dev', type: 'tmpfs', source: 'tmpfs', options: ['nosuid', 'strictatime', 'mode=755', 'size=65536k']},
      {destination: '/dev/pts', type: 'devpts', source: 'devpts', options: ['nosuid', 'noexec', 'newinstance', 'ptmxmode=0666', 'mode=0620']},
      tmpfs('/tmp', '1777'), tmpfs('/root', '700'),
    ],
    linux: {
      namespaces: ['pid', 'network', 'ipc', 'uts', 'mount', 'user'].map((type) => ({type})),
      uidMappings: [{containerID: 0, hostID: uid, size: 1}], gidMappings: [{containerID: 0, hostID: gid, size: 1}],
    },
  });
}
