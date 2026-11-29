# テスト

## コマンド

```sh
bun run format      # Biomeで整形
bun run format:check
bun run lint
bun run lint:ci   # ベースラインを超えるLint違反がないか確認
bun run lint:fix    # 安全なLint修正を適用
bun run typecheck
bun run check       # Format、Lintベースライン、TypeScriptをチェック
bun run test       # Vitest
bun run test:e2e   # Playwright
bun run test:rust  # Rust workspace tests
bun run test:all   # Vitest、Playwright、Rust testsを順に実行
bun run build      # TypeScriptとViteの本番ビルド
```

## CIの範囲

- `code-quality.yml`: Biome整形、Lintベースライン、型チェック、Vitest、build、Playwright、Rust format・Clippy・testを確認します。
- `export-app.yml`: macOSとWindowsでRust Workspaceのチェックを実行します。
- `export-core.yml`: lustra-coreのクロスプラットフォーム描画結果を比較します。
- `validate-release.yml`: リリース設定とバージョン整合性、リリース補助スクリプトを確認します。

Lint Stage 1では、Biome全体の現行診断を`biome-lint-baseline.json`に記録し、同じファイル・ルール・重大度ごとに違反数が増えていないことをCIで確認します。ベースライン自体もPRのbaseと比較し、数値の増加を拒否します。既存違反を含むファイルを変更する場合も、新しい違反を増やさず、改善を進めてください。ベースラインは違反を解消した後に`bun run lint:ci --write`で意図的に更新します。

## テストの配置

- `vitest/`: フロントエンドのユニットテストとコンポーネントテスト
- `e2e/`: Playwrightによる画面・操作フローのテスト
- Rustの各クレート内: Rustユニットテスト
- `src-tauri/tests/`: Rust統合テストと共有フィクスチャ

テストは1つの論理的な振る舞いが分かる名前にし、重要な互換性やファイル保護の条件を検証します。画像処理や永続化の変更では、通常の成功経路だけでなく失敗・キャンセル・復旧時の振る舞いも対象にしてください。

## 書き出し比較

レンダラー比較の実行方法、フィクスチャ、指標は[書き出しレンダラーの比較基準](export-renderer-baseline.md)を参照します。アプリ全体のE2Eや実機でしか確認できない動作は、Rustコア単体の成功と区別して報告してください。
