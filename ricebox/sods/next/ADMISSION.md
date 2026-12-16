# 同じ入場検査で、元の効果・カット・実バイトを結ぶ

## 対象

Word64 アフィンで、外部要求や分岐のない**任意の正規化済み効果列**。全合法初期値・任意の指定カットが対象。x86の具体的な命令列への個別証明ではない。入力は同次座標1を含む。生x86を正規化するパーサ、権限取得、およびCLIのホスト入出力はこの定理の外。

## 一つの検査

Rustの専用ランナーは、独立の元の効果列と、実コンパイラの木で選んだ区間の合成係数と、実際に出力された **Wasmモジュール全バイト** をLeanに渡す。

- `proof/CutAdmission.lean::check` は形式・区間・同次座標を検査し、候補係数を元の効果から再計算した行と照合する。
- モジュール全体から、ABIに一致する単一の関数本体を得る。importやstartはなく、不要な追記も拒否する。本体の正確な命令列も照合する。
- `accepted_real_wasm_cut` により、その同じ検査の受理から、元の指定カットと実バイトの形式Wasm上の実行がすべての初期語で一致する。入力バッファが正しく積まれ互いに重ならないことを前提とし、出力窓の外のバイトも不変。消費と退役は、この静かな効果列ではともに `min(fuel,len-pc)`。
- `examples/admit_cut.rs` で、Lean承認がない場合はbindしない。承認後に別の区間を選び直さず、承認された合成行そのものを同じモジュールバイトで既存の検査済みカーネルに与える。この専用ランナー内では毎回必須。通常Rust APIに組み込んだ普遍的な実行時ゲートではない。

## 再現

Rust 1.91、Lean 4.27。試作ルートで:

```sh
build="$(mktemp -d)"
export LEAN_PATH="$build"
for p in Affine Growth MatrixTransfer WasmTransfer MatrixPayload CutAdmission AdmitCut; do
  lean -DwarningAsError=true -o "$build/$p.olean" "proof/$p.lean" || exit
done
out="$(mktemp -d)"
cargo run --release --offline --locked --example admit_cut -- normalized "$out/case" 1 2
cargo run --release --offline --locked --example admit_cut -- normalized "$out/reject" 1 2 wasm
```

最後のコマンドは拒否が正解。独立の行入力には `matrix-file NEW_DIR PC FUEL none INPUT_FILE` を使う。テキストは payload 語数・セル数、それに続く行優先の64-bit非負係数。選んだLeanバイナリとproofファイルは信頼する。外部コマンドの成功と読み出しを検査してから、元の不変バイトを実行に渡す。

検証済み: 内部カット・ゼロ予算・終端・x86由来の正規化入力・任意行入力の5件。ゼロと終端はカーネル0回、残りは各1回。係数、元の正規化効果、カット位置、妥当なWasmカスタムセクションの付加の各改変はLeanが拒否し、実行は0回。追加セクションの拒否は**この形式の不一致**であり、不正な任意Wasmや真の逐次性の証拠ではない。

## 残り

- 現行の Rust 検査器が Lean の検査と等価であることは未証明。専用ランナーの現物接続は通常Rust実行全域の定理ではない。実Wasmの意味を証明した箇所と、Rust側の狭い融合カーネルの実行照合も同じ主張ではない。
- 区間の検査は今はカットごと。長さ (l)、行列次元 (d) では再合成 (O(ld^3)) に加え、入力とモジュールの走査。速度比較はしていない。全grantを一つの証明書にするには、合成木を一度検査して任意区間の被覆証明を共有するのが次の入り口。
- 入場の健全性と翻訳の全域性は別。任意の合法x86からこの正規化入力が得られる、また分岐・I/O・メモリや観測順位を含む全効果でも同じ定理が成り立つ、とはまだ言えない。旧SodsとPRは変更していない。
