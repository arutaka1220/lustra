# 描画と書き出し

## プレビュー

フロントエンドのプレビューは編集結果を操作しながら確認するためのものです。Reactの状態更新と高頻度なポインター描画を分離し、操作中に画像を繰り返しデコードしないようにします。PixiJSのリソースは不要になったときに解放し、描画対象の切り替えやコンポーネント終了時にライフサイクルを閉じます。

プレビュー実装は`src/features/editor`以下にあります。個別のレンダラーやキャッシュの責務はソースと関連テストを参照してください。

## Rust書き出し

macOSとWindowsの書き出しは共通の`src-tauri/crates/lustra-core`を使います。Tauri側はIPC、権限、ジョブの進捗とキャンセル、保存先、出力ファイルの保護を担当し、コア側はデコード、幾何計算、フレームとテキストの合成、色変換、エンコードを担当します。Linuxはデスクトップ配布対象ではありませんが、コアのビルドとテストを行います。

Tauri側の書き出し処理は`src-tauri/src/export/`に分かれています。`destination.rs`は保存先の許可、`worker.rs`はジョブ・進捗・キャンセル、`output.rs`は一時ファイル・重複回避・出力の安全な削除を担当します。`metadata.rs`と`rust_core.rs`はそれぞれメタデータ処理とコアレンダラーへの接続を担当します。`export.rs`には共有型と公開する機能を置き、Tauriコマンドの登録は`src-tauri/src/lib.rs`で行います。 lustra-coreの公開描画APIと合成順は`src-tauri/crates/lustra-core/src/raster.rs`に置き、画像変形は`raster/transform.rs`、BlurとEdge Stretchは`raster/effects.rs`、影とインセットは`raster/decorations.rs`に分けています。描画テストは`raster/tests/`でレンダリング・エフェクト・装飾に分けます。

ICC付き画像はコアの色管理処理を通します。不正なICCや未対応色空間は、誤ったプロファイルを付けて成功扱いにせずエラーとして扱います。GPS情報や機器シリアル番号などの出力可否はユーザーの書き出し設定に従います。

## 一致検証

プレビューとRust書き出しでは別の描画実装を使うため、差分が発生し得ます。共有レイアウト定義とレンダラー比較フィクスチャを使い、寸法、画素差、SSIMを確認します。比較条件・許容値・実行方法は[書き出しレンダラーの比較基準](export-renderer-baseline.md)と[lustra-coreガイド](../src-tauri/crates/lustra-core/README.md)を正とします。
