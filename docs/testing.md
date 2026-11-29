# テスト

## コマンド

```sh
bun run format      # Biomeで整形
bun run format:check
bun run lint
bun run lint:fix    # 安全なLint修正を適用
bun run typecheck
bun run check       # BiomeとTypeScriptのチェック
bun run test       # Vitest
bun run test:e2e   # Playwright
bun run test:rust  # Rust workspace tests
bun run test:all   # 上記を順番に実行
bun run build      # TypeScriptとViteの本番ビルド
```

## テストの配置

- `vitest/`: フロントエンドのユニットテストとコンポーネントテスト
- `e2e/`: Playwrightによる画面・操作フローのテスト
- Rustの各クレート内: Rustユニットテスト
- `src-tauri/tests/`: Rust統合テストと共有フィクスチャ

テストは1つの論理的な振る舞いが分かる名前にし、重要な互換性やファイル保護の条件を検証します。画像処理や永続化の変更では、通常の成功経路だけでなく失敗・キャンセル・復旧時の振る舞いも対象にしてください。

## 書き出し比較

レンダラー比較の実行方法、フィクスチャ、指標は[書き出しレンダラーの比較基準](export-renderer-baseline.md)を参照します。アプリ全体のE2Eや実機でしか確認できない動作は、Rustコア単体の成功と区別して報告してください。
