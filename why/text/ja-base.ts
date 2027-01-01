// Japanese for the base part of the OS (English text -> Japanese).
// Shared models and words: purposes, "/", fetching, repos, and the words
// several pages use alike.
export default {
  // purposes.ts: the rail's places (labels other than New repo stay as names)
  'Profile': 'プロフィール',
  'Work by Issue: commit, push, and submit to main as a Change. Review incoming Changes to Merge or Reject.':
    'Issue 単位で作業：コミット・プッシュして Change として main に提出。届いた Change はマージまたはリジェクトで処理。',
  'Where your repos are kept. Changes sync instantly; commits record history. Manage devices and passkeys.':
    'repo の保管場所。変更は即座に同期され、コミットで履歴を記録。デバイスやパスキーもここで管理。',
  'Plugin': 'プラグイン',
  'New repo': '新規 repo',
  'Create a repo': 'repo を作成',

  // system.ts: where each top-level directory of "/" comes from
  'distribution': 'ディストリビューション',
  'kernel': 'カーネル',
  'repo': 'repo',
  'repos': 'repo',
  'server': 'サーバー',
  'servers': 'サーバー',
  'empty': '空',
  'Distribution not fetched': 'ディストリビューションが取得されていません',

  // Distribution download and retry messages.
  'Failed to receive remainder': '残りのデータを受信できませんでした',
  'Size mismatch': 'サイズが一致しません',
  'Content mismatch': '内容が一致しません',
  'Connection timed out': '接続がタイムアウトしました',
  'Connection lost': '接続が切断されました',
  'Failed to load': '読み込めませんでした',

  // repos.ts

  // repo templates (why/repo/templates.json labels)
  'Standard': '標準',

  // Words several pages share
  'Commit': 'コミット',
  'Name': '名前',
  'name': '名前',
  'Save': '保存',
  'Cancel': 'キャンセル',
  'Create': '作成',
  'Detail': '詳細',
  'Binary': 'バイナリ',
  'Open in Forge': 'Forge で開く',
  'Failed to save: {message}': '保存できませんでした：{message}',
  '{n} file': '{n}ファイル',
  '{n} files': '{n}ファイル',
  '{n} line': '{n}行',
  '{n} lines': '{n}行',
  '{n} more line': '他{n}行',
  '{n} more lines': '他{n}行',
} as Record<string, string>;
