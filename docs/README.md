# 開発ドキュメント

Lustraの開発と現行の設計意図を、目的ごとにまとめています。公開機能の概要と利用者向け情報は[README](../README.md)を参照してください。

- [アーキテクチャ](architecture.md): アプリの構成、フロントエンドとRustの境界
- [描画と書き出し](rendering.md): プレビュー、共有Rustレンダラー、色と比較テスト
- [セッション管理](session-management.md): 編集データ、履歴、保存と復元
- [テスト](testing.md): Unit、E2E、Rust、描画比較の実行方法
- [コーディング規約](coding-standards.md): 設計・命名・Lint・テストのレビュー基準
- [書き出しレンダラーの比較基準](export-renderer-baseline.md)
- [Portrait Card](portrait-card.md)
- [リリース管理](release-management.md)
- [Rust書き出しコア開発ガイド](../src-tauri/crates/lustra-core/README.md)
- [開発への参加](../CONTRIBUTING.md)

このドキュメントは実装とテストを基準に保ちます。細かな履歴はGit履歴、将来の作業はGitHub Issuesで管理してください。
