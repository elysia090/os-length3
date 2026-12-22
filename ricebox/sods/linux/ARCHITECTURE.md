# Sods で Debian のコマンドを繰り返し実行する

同じ `startMachine` が返す CPU に `runBatch(argv, stdin, maxUnits)` を繰り返し渡す。リクエストを受け取る直前に戻るので、初回に Linux が行った初期化やマウントを次回から省ける。スナップショットはそのインスタンスが所有し、`discard()` やブラウザの再読み込みで消える。

## 責務

- Sods は x86-64 の CPU、物理メモリ、ページ変換、仮想時計、入出力と復元を扱う。スナップショットの契約は Rust と Wasm で共通。ブラウザと Node は生成 Wasm も実行する。ネイティブの [例](../examples/linux.rs) は追加のコンパイル要求を辞退する。
- Linux 6.12.117 がシステムコール、VFS、プロセス、COW、割り込みを処理する。1 CPU、100 Hz、NO_HZ_IDLE、ローカル UNIX ソケットを使用する。PCI、ACPI、initrd、ブロック層、MTD、DAX、UART、TTY、外部ネットワークは使わない。
- [muk の小さな PID 1](../../muk/src/vm-init.c) はマウント、引数の受け取り、子の権限設定、起動と回収を担当する。muk 本体と PATH 探索と終了状態の変換を共有する。子は UID/GID 1000、追加グループなし、no_new_privs で /workspace から始める。
- TSLinux はユーザー空間のシステムコールをホストへ委譲する起動で使う。ここで起動した Linux の仕事はすべてゲスト内で完結する。

## どこまで一度で済むか

1. `merge.py` は検証済みの非圧縮 EROFS を下から順に読み、上書き、whiteout、opaque、リンクを解決する。通常ファイルの開始ブロックを連結後の位置に直す。`0000` が統合メタデータ、続く `0001` 以降は元レイヤーへのリンク。統合時に通常ファイルを複写しない。削除されたファイルのデータも下層には残るので、秘密を含む層は配布しない。
2. SDK はこの順のバイト列を起動時に取り込む。インスタンス間でホスト物理ページを共有する機能はない。非圧縮 vmlinux の PT_LOAD を配置し、物理エントリから開始する。ゲスト物理 1 GiB からの EROFS は読み取り専用。2 GiB からの 16 KiB は制御・stdin・stdout・stderr 各1ページ。
3. `ramfs.c` は 4 KiB ブロックのフラットな EROFS のサブセットを読む。通常ファイルのデータは連続配置し、インライン格納を使わない。mmap は特殊 PTE で PFN を直接参照する。MAP_PRIVATE の書き込みは Linux が COW し、通常の read は呼び出し元へコピーする。
4. PID 1 が proc、sysfs、devtmpfs、tmpfs をマウントして fd 3 を初めて読む。Linux がポート 0x502 に通知すると `startMachine` が戻る。最初の入力を渡す直前に CPU、制御レジスタ、時計と割り込み、デバイス状態を保存し、直接書き込みの許可を取り消す。
5. 各リクエストは新しい引数、入力、32バイトの乱数を渡す。Linux は `add_vmfork_randomness` を呼び、種を消去する。子の終了を PID 1 が回収し、0x501 の通知で実行が止まる。ホストは制御ページの形式、状態、長さを検査して結果を返す。
6. 次の送信時には前回の最初の書き込みで退避した各フレームだけを戻す。復元量は変更した物理ページ数 D に対し 4096 × D バイト。ページテーブルの A/D 更新、バルク転送、ホスト入力も同じ記録を通す。変更されたコードの版と古いアクセス許可を失効させる。命令予算で中断した場合にも次回は同じ開始点へ戻る。

## 再利用できるもの

デコード結果は同じ CPU モード、同じ不変イメージ内の物理位置に対応させる。既に実行権を確認済みのページでは、既知の直線区間を最大64命令までまとめて登録できる。次のページは実行変換が確定済みのときだけ利用する。境界にまたがる命令は通常の取得で両側の権限を確認する。

生成 Wasm の候補は相対 PC と命令長から引く。ハッシュ一致だけで実行を許可しない。現在の仮想アドレスに対応する命令、分岐、実行権を検査して束縛する。書き込み可能なページでは、コード監視への移行時に同じ物理ページに向く全別名の書き込み許可を取り消す。

同じ候補位置に最大4本を保持し、最後に使った順で更新する。異なる仮想アドレスから同じページに戻ったときには、既存の命令の物理位置を候補の識別に使える。TLB から外れていても、実際の取得で記録した物理位置は残る。これを実行許可としては使わない。

短い反復は同じ配置での反復内の仕事量が最初に4096に達したときにも、一度だけ計画を試みる。数値上のループ範囲外に分岐しても、観測済みの単一後続をたどって元のループへ再合流する部分を含められる。追加の探索は全分岐で合計512節点まで。別ページから初めて戻った時点でも、保留していた生成コードの再利用を試す。証明できない経路は実際の命令位置で通常実行する。

## マッピングと実行の境界

- EROFS の初回フォルトでは、64 KiB 境界で区切った範囲の空き PTE を一度に埋める。範囲は VMA と EOF で切る。隣にある COW 済みのページは保持する。制御ページのオフセット 80 はフォルト数、96 は設定した PTE 数を示す。
- `placement.patch` は exec 時にスタックの上端から最大 4 ページ、最初の brk 拡張で最大 16 ページの連続フレームを確保する。スタックは上端から下向きに使う。確保できない場合や、その先の成長は通常の Linux の割り当てに従う。各ページの所有権、COW、保護、解放も Linux が管理する。
- 生成 Wasm は反復内の検証済みの連続範囲に対し、仮想アドレスと線形メモリ位置の差を local に保つ。次ページのアクセス許可を確認し、差が一致したときだけ範囲を伸ばす。1ワード分の書き込み許可をページ全体には広げない。復元や exec を越えて同じ仮想アドレスを仮定しない。
- 既知の実行可能な後続はページを越えて同じ関数のラベルにできる。新規のページごとに実行権を検証する。既に生成済みの別の本体を取り込むのは計画の先頭 16 節点までとし、同じ計画内のラベルには何度でも分岐できる。別関数への移動には `return_call_indirect` を使う。残り予算が反復の途中で切れた場合は実際の停止 PC と未消費の予算から再開する。
- ゲストの `SYSCALL` では RCX と R11 を保存し、カーネルの実行権で実際の入口を解決する。既知の不変コードでは呼び出しの直後も別の入口にする。`SYSRET` は実際の戻り PC と割り込み期限を確認する。権限が切り替わる経路ではユーザー側の変換をそのまま使えない。
- 生成コードから戻った位置では、その位置での到着回数が 1、2、4、… のときに EROFS の再配置を再試行する。逐次実行をそのまま継続できない命令では、同じ位置に 32 回以上戻っても入口が未処理なら通常の生成も検討する。カウントは生成の目安にだけ使う。

## 再現手順

Debian 13 amd64 でビルド用の Linux ソース、通常のカーネルビルド依存、erofs-utils、Python 3.13、jq、mawk、GCC 14 と開発ヘッダー、Node 24 を用意する。次のコマンドは ricebox/sods で実行する。`kernel.sh` は専用の Linux ソースツリーを変更する。

```sh
sods=$PWD
build=$(mktemp -d)
(cd "$LINUX_SRC" && KBUILD_OUTPUT="$build/kernel" sh "$sods/linux/kernel.sh")
GCC_LAYER=1 bash linux/debian.sh "$build/images"
cd "$build/images"
python3 "$sods/linux/merge.py" core base.erofs
python3 "$sods/linux/merge.py" py base.erofs python.erofs
python3 "$sods/linux/merge.py" cc base.erofs gcc.erofs
cd "$sods"
python3 linux/test/layers.py
kernel=$build/kernel/vmlinux
RUNS=12 node linux/test/batch.mjs compiler.wasm "$kernel" "$build/images/core" snapshot 32
for name in cli tools awk exec; do
    RUNS=1 node linux/test/batch.mjs compiler.wasm "$kernel" "$build/images/core" "$name" 32
done
RUNS=1 node linux/test/batch.mjs compiler.wasm "$kernel" "$build/images/py" python 64
RUNS=1 node linux/test/batch.mjs compiler.wasm "$kernel" "$build/images/cc" gcc 128
RUNS=2 node linux/test/batch.mjs compiler.wasm "$kernel" "$build/images/cc" mapping 128
cargo run --release --example linux -- "$kernel" "$build/images/core"
```

ブラウザでは [snapshot.mjs](test/snapshot.mjs) の `snapshot(compiler, image, rootfs, 12)` を同じバイト列で呼べる。Web Crypto を使える環境で実行する。計測は入力取得後から。先頭行は起動、以後は各要求の経過ミリ秒、リソース、仕事量、復元ページ数、出力。命令数は各行から起動時の値を引く。コンパイル数は前の行との差を取る。

## 現在の範囲

Debian 公式パッケージから取り出したバイナリを再コンパイルせずに使う。カーネルと PID 1 はこの構成専用。systemd、対話端末、永続化、全パッケージの互換性は対象外。SDK の起動入力は合計 128 MiB まで。既定 RAM は 32 MiB。1回の引数は最大256個、終端を含む UTF-8 で3840バイトまで。標準入出力と標準エラーはそれぞれ4096バイトまで。同じ CPU では同時に1件を扱う。

同じブラウザ内で2つの Wasm を比較するには [compare.mjs](test/compare.mjs) の
`compare(before, after, image, rootfs, 12, reverse, minimal)` を使う。
両者は同じバッチ ABI を備えている必要がある。各回で先に実行する側を入れ替える。
`reverse` で起動順も入れ替えられる。`minimal` を true にすると /usr/bin/true を実行する。
出力は変更前と変更後の順に並ぶ。
