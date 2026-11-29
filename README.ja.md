# Claude Manager

[English](README.md) · [繁體中文](README.zh-TW.md) · [简体中文](README.zh-CN.md) · **日本語**

Claude Manager は、1 台の Mac や Windows PC で複数の Claude Code アカウントを同時に使えるようにするアプリです。アカウントはそれぞれ専用の Linux サンドボックスで動き、専用のネットワークの出口と専用のブラウザを持ち、共有したフォルダだけが見えます。App の中で Claude と会話することも、どのターミナルからでも `claude1` や `claude2` と入力して、そのアカウントで作業を始めることもできます。

Claude Manager は独立したプロジェクトで、Anthropic との提携関係はなく、Anthropic の承認も受けていません。各アカウントは改変していない Claude Code を動かします。Claude Code はアカウントのサンドボックスの中に Anthropic からインストールされ、あなた自身の Claude アカウントでサインインします。

## 機能

- **アカウントとサンドボックス**：Claude アカウントはそれぞれ専用の Linux 仮想マシンで動き、ファイル、設定、サインイン状態は互いに分かれています。すべてのアカウントを、ひとつのリストで起動、停止、管理できます。
- **Claude との会話**：App の中で、各アカウントの Claude Code と会話できます。ツールの進み具合、ファイルの変更、権限の確認がはっきり見え、必要なときはワンクリックでターミナルに切り替えられます。
- **ターミナルコマンド**：`claude1`、`claude2` で、今いるフォルダで対応するアカウントの Claude Code が開きます。`cm` ではアカウント、フォルダ、プロキシサーバを管理できます。
- **共有フォルダ**：フォルダごとに、どのアカウントに共有するか、変更を許可するかを決められます。それ以外はサンドボックスから見えません。Mac では、共有したフォルダのサンドボックス内のパスがこのコンピュータとまったく同じです。
- **ネットワークの出口**：各アカウントは、指定したプロキシサーバだけを経由してインターネットにつながります。DNS の問い合わせも同じです。SOCKS5 は直接、HTTP(S)、Shadowsocks、VMess、VLESS、Trojan、Hysteria 2、WireGuard は同梱の Xray-core を経由します。
- **アカウントのブラウザ**：アカウントごとに Chromium ベースの専用ブラウザがあり、Cookie、サインイン状態、履歴は別々に保存され、通信はアカウントのネットワークの出口だけを経由します。
- **デスクトップ版**：ワンクリックで、Anthropic の Linux 版 Claude Desktop をアカウントのサンドボックスにインストールできます。どのウインドウもこのコンピュータのネイティブなウインドウとして表示されます。
- **MCP サーバ**：このコンピュータと各アカウントのサンドボックスに設定されている MCP サーバを 1 ページにまとめ、どのアカウントが使えるかを 1 つずつ決められます。
- **このコンピュータを操作**：アカウントの Claude は、このコンピュータでコマンドの実行、スクリーンショット、画面の読み取り、クリック、入力ができ、Mac や Windows のソフトウェアの開発とテストに向いています。いつでもワンクリックですべて停止できます。
- **SSH サーバー**：サーバーを一度登録してアカウントに使用を許可します。パスワードと秘密鍵はこのコンピュータのキーチェーンにだけ残ります。
- **コラボレーション**：アカウントやこのコンピュータの agent で役割のあるチームを組み、メンバーごとにモデルと推論の強さを選べます。監督がゴールをタスクに分けて最適なメンバーに割り当て、各タスクは自分のブランチで進み、リスクのあるものは別の AI がレビューし、ゴールの統合ブランチへ順にマージします。プッシュはしません。
- **会話の同期**：共有フォルダ内の会話は 1 つだけなので、どのアカウントからも、このコンピュータの Claude Code からも続きを話せます。
- **スマートフォン連携**：スマートフォンの Agent Manager で、このコンピュータの会話を確認し、操作できます。通信はすべてエンドツーエンドで暗号化されます。スマートフォン App は現在ダウンロードできません。後日あらためて公開します。
- **共有リンク、バックアップと移行**：Claude が作ったページをリンクとして公開できます。設定を暗号化したバックアップとして保存したり、アカウントを別のコンピュータに移したりできます。
- **アップデート**：新しいバージョンはこのリポジトリの GitHub Releases から届き、署名を確認できたものだけがインストールされます。

## ダウンロード

最新バージョンは [GitHub Releases](https://github.com/zoefix/claude-manager/releases/latest) からダウンロードできます。

- **macOS**：`Claude-Manager-<バージョン>-macos-arm64.zip`。展開して Claude Manager を「アプリケーション」フォルダに移動します。App はまだ Apple の公証を受けていないため、初回は「システム設定 › プライバシーとセキュリティ」で許可してください（[手順](https://cmc.moe/ja/docs/start/install-mac/)）。
- **Windows**：`Claude-Manager-<バージョン>-windows-x64-setup.exe`。インストーラはまだコード署名されていないため、SmartScreen に止められることがあります。「詳細情報 › 実行」を選んでください（[手順](https://cmc.moe/ja/docs/start/install-windows/)）。

各リリースでは、ファイルの SHA-256 を `SHA256SUMS` に記載しています。インストール後は App が自動でアップデートします。

## コミュニティ

質問や使い方の共有、新しいバージョンの知らせは、グループでどうぞ。

<table>
  <tr>
    <td align="center" width="33%">
      <a href="https://t.me/claude_manager_group"><img src="docs/images/community/telegram.png" width="180" alt="Telegram グループの QR コード"></a><br>
      <b>Telegram グループ</b><br>
      <a href="https://t.me/claude_manager_group">@claude_manager_group</a>
    </td>
    <td align="center" width="33%">
      <a href="https://qm.qq.com/q/jXX6M6zBu2"><img src="docs/images/community/qq.png" width="180" alt="QQ グループの QR コード"></a><br>
      <b>QQ グループ</b><br>
      <a href="https://qm.qq.com/q/jXX6M6zBu2">グループ番号 1138315552</a>
    </td>
    <td align="center" width="33%">
      <b>WeChat グループ</b><br>
      QR コードは毎週変わります。最新のものは <a href="https://cmc.moe/ja/community/#wechat">cmc.moe のコミュニティページ</a>で読み取ってください。
    </td>
  </tr>
</table>

## システム要件

| | Mac | Windows |
|---|---|---|
| プロセッサ | Apple シリコン（M1 以降） | 64 ビットの Intel または AMD。ハードウェア仮想化（Intel VT-x または AMD-V）を有効にすること |
| OS | macOS 26 以降 | Windows 10 22H2（ビルド 19045）以降、または Windows 11 |
| その他 | 「アプリケーション」フォルダから開くこと | インストールには管理者権限が必要。インストーラが Windows Hypervisor Platform を有効にします |

Intel プロセッサの Mac と Arm プロセッサの Windows PC には対応していません。起動中のアカウントはそれぞれメモリとディスクを使います。既定は CPU 4 コア、メモリ上限 4 GB、ディスク 32 GB で、メモリとディスクは必要な分だけ使われます。アカウントを保存するディスクには、30 GB 以上の空きを残すことをおすすめします。詳しくは[システム要件](https://cmc.moe/ja/docs/start/requirements/)をご覧ください。

ほかに次のものが必要です。

- **アカウントごとに Claude Code と Claude アカウント。** Claude Manager は Claude Code を動かすもので、置き換えるものではありません。各サンドボックスが Anthropic から Claude Code をインストールし、そこであなた自身の Claude アカウントにサインインします。
- **Claude Manager のサインイン。** メールに届くコードでサインインするか、`cmc.moe` を通じて GitHub、Google、パスキーでサインインします。このアカウントサービスは別に運営されており、このリポジトリには含まれていません。
- **プロキシサーバ**：アカウントごとに 1 つ必要です。複数のアカウントで共有できます。
- **インターネット接続**：サインイン、Linux のベースイメージのダウンロード、アップデートに必要です。

## ソースからビルドする

正式版は Apple シリコンの Mac でビルドし、Windows 版も同じ Mac でクロスコンパイルします。

必要なもの：

- Xcode コマンドラインツール。
- [rustup](https://rustup.rs) でインストールした Rust。ツールチェーン（rustfmt と clippy を含む Rust 1.99.0）は `rust-toolchain.toml` が選びます。
- Node.js 22.22.2 以降と pnpm 11.20.0。`apps/desktop/package.json` が指定するバージョンです（`corepack enable` で pnpm のバージョンがそこから選ばれます）。
- [just](https://github.com/casey/just)。
- [Zig](https://ziglang.org) と [cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild)。各アカウントの Linux で動くプログラムのビルドに使います。
- Go。Xray-core のビルドに使います（バンドルするときだけ）。`scripts/xray/build.py` がさらに、固定された Go のバージョンを取得します。

| コマンド | 内容 |
|---|---|
| `cd apps/desktop && pnpm install && pnpm dev` | 画面だけをブラウザの <http://localhost:1420> で開きます。バックグラウンドサービスは内蔵のモックが代わりを務めます。実際には何も動かず、アカウントサーバも不要です。 |
| `just dev` | 開発モードのデスクトップ App。バックグラウンドサービスはシミュレートされた実行環境で動きます。初回は QEMU をソースからビルドするため、数分かかります。 |
| `just check` | ワークスペース全体の rustfmt と clippy。 |
| `just test` | Rust のテスト。 |
| `cd apps/desktop && pnpm check` | 画面側の lint、型チェック、テスト。 |
| `just bundle` | `target/release/bundle/macos/` に `Claude Manager.app` をビルドします。 |
| `just bundle-production` | 同じものを、本番のアカウントサービス `cmc.moe` 向けにビルドします。 |

知っておくこと：

- `just dev` と `just bundle` は、ローカルの開発用アカウントサーバ `http://127.0.0.1:58080` を使います。これはこのリポジトリに含まれていません。`cmc.moe` でサインインするには `just bundle-production` を使ってください。組み込まれるのはその公開鍵だけです。
- `just bundle` には Chromium ベースのブラウザコアが必要です。`scripts/browser/` からビルドし、`apps/desktop/src-tauri/binaries/browser/` に置きます。Chromium のビルドには何時間もかかり、約 100 GB のディスクが必要です。`scripts/browser/build/README.md` をご覧ください。
- Windows 版は `cargo xwin` でビルドし、`scripts/windows/package.py` でパッケージにします。`docs/windows/BUILD.md` をご覧ください。インストーラ内の実行環境のファイル一覧は、公開鍵が Windows の実行環境サービスに組み込まれた鍵で署名されるため、Windows 版を自分でビルドするには自分の鍵ペアが必要です。
- 正式版は、メンテナだけが持つ鍵で署名されています。macOS のコード署名証明書、Windows の実行環境の鍵、そしてアップデートと Linux イメージの一覧に署名するオフラインのリリース鍵です。自分でビルドしたものはアドホック署名（または `CM_SIGN_IDENTITY` で指定した ID）になり、`CM_BUILD_UPDATE_REPO=<owner>/<repo>` を設定してビルドしない限りアップデートを確認しません。設定する場合は、`CM_BUILD_RELEASE_KEYS` で自分のリリース鍵も指定してください。

## 構成

バックグラウンドサービス `cm-daemon` が、設定、アカウント、その仮想マシン、ネットワーク、ブラウザといったすべての状態を持ちます。デスクトップ App と `cm` コマンドはそのクライアントです。各アカウントの Linux は QEMU で動き（macOS は Hypervisor.framework、Windows は Windows Hypervisor Platform）、ユーザー空間のネットワークゲートウェイが、その通信をアカウントのプロキシサーバ経由でだけ外に出します。

| パス | 内容 |
|---|---|
| `apps/desktop` | デスクトップ App：React の画面（`src/`）と Tauri のシェル（`src-tauri/`、crate `cm-desktop`）。`guest/claude-gui` は、セッションを App の会話画面につなぐ Claude Code プラグインです。 |
| `crates/cm-daemon` | バックグラウンドサービス。 |
| `crates/cm-cli` | `cm` コマンドラインツールと `claudeN` コマンド。 |
| `crates/cm-client` | バックグラウンドサービスへのローカル接続のクライアント側：必要ならサービスを起動し、呼び出し、イベント、ストリームを扱います。 |
| `crates/cm-proto` | サービスとクライアントの間のプロトコル：フレーミング、メソッド、イベント、エラーコード、TypeScript の型。 |
| `crates/cm-model` | ドメインの型と検証。I/O はしません。 |
| `crates/cm-store` | 設定を保存する SQLite。 |
| `crates/cm-platform` | パス、プロセスの補助、システムのキーチェーンなど、OS との連携。 |
| `crates/cm-instance` | 1 つのアカウントを動かします：仮想マシン、ネットワークゲートウェイ、Linux へのアクセス、ライフサイクル。 |
| `crates/cm-vm` | ハイパーバイザの抽象化、ベースイメージ、ディスク、cloud-init seed、QEMU のバックエンド。 |
| `crates/cm-vmhelper` | macOS でアカウントごとにサンドボックス内で QEMU を起動するヘルパーと、そのプロトコル。 |
| `crates/cm-virtiofs` | macOS で共有フォルダを提供する virtio-fs デバイス。 |
| `crates/cm-runtime-service` | Windows で QEMU を起動するサービス。ローカルのプロトコルとリリースの検証を含みます。 |
| `crates/cm-netstack` | Linux の通信をアカウントのプロキシ経由でだけ外に出す、ユーザー空間のネットワークゲートウェイ。 |
| `crates/cm-proxy-link` | プロキシの共有リンク、WireGuard のプロファイル、Xray の設定を読み込みます。 |
| `crates/cm-guest-bridge` | virtio-serial で各アカウントの Linux に通じる管理チャネルと、Windows の共有フォルダ。 |
| `crates/cm-guest` | 各アカウントの Linux での SSH セッション、サインインリンクの処理、マウントの計画。 |
| `crates/cm-ssh` | App に登録した SSH サーバーにつなぐクライアント。 |
| `crates/cm-gitguard` | 共有フォルダ内の git リポジトリを、サンドボックスが仕込んだ設定や hook から守ります。 |
| `crates/cm-hostctl` | Claude がこのコンピュータを操作するための内蔵 MCP サーバ。 |
| `crates/cm-conversations` | アカウントの会話を会話ライブラリでどう共有するか。 |
| `crates/cm-chat`、`cm-chat-proto`、`cm-chat-screen` | サービス側の会話エンジン、App やスマートフォンとの取り決め、ターミナル画面の読み取り。 |
| `crates/cm-desktop-display`、`cm-desktop-wire` | Claude Desktop の Linux のウインドウをこのコンピュータに表示するディスプレイサーバと、その通信形式。 |
| `crates/cm-remote` | このコンピュータとスマートフォンの App とのペアリングとエンドツーエンド暗号化。 |
| `scripts/` | QEMU、ブラウザコア、Xray-core、ファームウェア、Linux パッケージのビルドと、リリース用スクリプト。 |
| `vendor/russh` | 変更を加えた russh SSH ライブラリ（[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) を参照）。 |

設計ドキュメントは [`docs/`](docs/) にあり、繁体字中国語で書かれています。まず [`docs/architecture.md`](docs/architecture.md) から読むのがおすすめです。

## プライバシー

各アカウントのサンドボックス、ファイル、会話、ブラウザのデータはあなたのコンピュータに残り、パスワードと鍵は macOS のキーチェーンまたは Windows の資格情報マネージャーに保存されます。バックグラウンドサービスは、サインインとその維持のために Claude Manager のアカウントサービス `cmc.moe` と通信し、メールアドレスとサインインコード、設定した名前と画像、このコンピュータのランダムな ID、App のバージョン、プラットフォーム、表示言語、各アカウントの ID と名前を送ります。あなたが送るレポート、Claude が共有リンクとして公開するページ、スマートフォン連携のメッセージ（エンドツーエンドで暗号化）は、それらの機能を使うときだけこのサービスを経由します。アカウントの Claude が、アカウントサービスに監視対象として登録された Claude の席（たとえば提供元から渡された Team の席）でサインインした場合、App はその席の状態と使用量も報告します。会話やファイルは決して報告せず、App に案内を表示します（[`docs/monitoring.md`](docs/monitoring.md)）。会話、プロンプト、ファイル、コードがアカウントサービスに送られることはありません。各アカウントは自分のプロキシサーバを経由して Anthropic に接続します。アップデートと Linux のベースイメージは GitHub から届きます。詳しくは[プライバシーとデータ](https://cmc.moe/ja/docs/help/privacy/)をご覧ください。

## セキュリティ

脆弱性は非公開で報告してください。[SECURITY.md](SECURITY.md) をご覧ください。

## 商標

Claude Manager は独立したプロジェクトで、Anthropic との提携関係はなく、Anthropic の後援や承認も受けていません。Claude と Claude Code は Anthropic, PBC の商標です。App に表示されるその他の製品名やロゴは、それぞれの所有者に帰属します。

## ライセンス

Claude Manager は [Apache License 2.0](LICENSE) のもとで提供されています。[NOTICE](NOTICE) もご覧ください。サードパーティのコンポーネントにはそれぞれのライセンスが適用されます。[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) をご覧ください。GitHub の各リリースには、アプリに含まれる QEMU、Rust クレート、npm パッケージのライセンス全文（`THIRD-PARTY-LICENSES.txt`。アプリの「設定 › 情報と診断」からも開けます）と、アプリに同梱する QEMU の完全なソースコードも添付しています。
