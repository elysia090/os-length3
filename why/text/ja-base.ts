// Japanese for the base part of the OS (English text -> Japanese).
// Shared models and words: the places, "/", fetching, repos, and the words
// several pages use alike.
export default {
  'Profile': 'プロフィール',

  'Distribution not fetched': 'ディストリビューションが取得されていません',

  // Distribution download and retry messages.
  'Failed to receive remainder': '残りのデータを受信できませんでした',
  'Size mismatch': 'サイズが一致しません',
  'Content mismatch': '内容が一致しません',
  'Connection timed out': '接続がタイムアウトしました',
  'Connection lost': '接続が切断されました',
  'Failed to load': '読み込めませんでした',

  // Words several pages share
  'Commit': 'コミット',
  'Name': '名前',
  'name': '名前',
  'Cancel': 'キャンセル',
  'Open in Forge': 'Forge で開く',
  '{n} more line': '他{n}行',
  '{n} more lines': '他{n}行',
} as Record<string, string>;
