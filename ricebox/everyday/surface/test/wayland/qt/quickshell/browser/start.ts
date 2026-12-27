import type {Start} from '../../../../../../../distribution/runtime/guest/guest.worker.ts';

const LISTENER = '/usr/local/bin/wayland-listener', SOCKET = '/run/user/0/wayland-0', POINTER = '/etc/ricebox/pointer.qml';
/** The fixture's display and stock Quickshell as its client, in one box, at pipes; its frames come out through the mirrored directory. */
export function quickshellStart({listener, utc, qml}: {listener: Uint8Array; utc: Uint8Array; qml?: Uint8Array}): Start {
  const config = JSON.stringify({
    ociVersion: '1.0.2',
    process: {
      args: [LISTENER, SOCKET, '/display-out', '/usr/bin/quickshell', '--no-color', '--path', qml ? POINTER : '/etc/ricebox/shell.qml'],
      cwd: '/root', noNewPrivileges: true,
      env: ['PATH=/usr/bin', 'HOME=/root', 'LANG=C.UTF-8', 'XDG_RUNTIME_DIR=/run/user/0', 'TZ=UTC0',
        'QT_QPA_PLATFORM=wayland', 'WAYLAND_DISPLAY=wayland-0', 'QT_QUICK_BACKEND=software', 'QSG_INFO=1',
        'QT_WAYLAND_DISABLE_WINDOWDECORATION=1', 'QT_PLUGIN_PATH=/usr/lib/x86_64-linux-gnu/qt6/plugins',
        'QML_IMPORT_PATH=/usr/lib/x86_64-linux-gnu/qt6/qml'],
    },
    root: {path: '/', readonly: false},
    mounts: [
      {destination: '/proc', type: 'proc', source: 'proc'},
      {destination: '/dev', type: 'tmpfs', source: 'tmpfs', options: ['nosuid', 'mode=755', 'size=65536k']},
      {destination: '/dev/shm', type: 'tmpfs', source: 'tmpfs', options: ['nosuid', 'nodev', 'mode=1777']},
      {destination: '/display-out', type: 'bind', source: '/display-channel', options: ['bind', 'rw', 'nosuid', 'nodev', 'noexec']},
    ],
    linux: {
      namespaces: ['pid', 'network', 'ipc', 'uts', 'mount', 'user'].map(type => ({type})),
      uidMappings: [{containerID: 0, hostID: 0, size: 1}], gidMappings: [{containerID: 0, hostID: 0, size: 1}],
    },
  });
  return {
    type: 'start', terminal: false,
    box: {config, words: ['run', '--lend', '/', '--lend', '/display-channel', '--ids', '0-0', '-b', '/run/box', 'quickshell']},
    mirror: '/display-channel', dirs: ['/display-out'],
    files: [{path: LISTENER, bytes: listener, mode: 0o755}, {path: '/etc/localtime', bytes: utc}, ...(qml ? [{path: POINTER, bytes: qml}] : [])],
  };
}
