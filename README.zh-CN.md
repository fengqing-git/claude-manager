# Claude Manager

[English](README.md) · [繁體中文](README.zh-TW.md) · **简体中文** · [日本語](README.ja.md)

Claude Manager 让一台 Mac 或 Windows 电脑同时使用多个 Claude Code 账号。每个账号在自己的 Linux 沙箱里运行，有自己的网络出口、自己的浏览器，只看得到你共享给它的文件夹。你可以在应用里和 Claude 对话，也可以在任何终端输入 `claude1`、`claude2`，以那个账号开始工作。

Claude Manager 是独立的项目，与 Anthropic 没有关联，也未经 Anthropic 认可。每个账号运行未经修改的 Claude Code，由账号在自己的沙箱里从 Anthropic 安装，并由你用自己的 Claude 账号登录。

## 功能

- **账号与沙箱**：每个 Claude 账号在自己的 Linux 虚拟机里运行，文件、设置和登录状态彼此分开。所有账号在同一个列表里启动、停止和管理。
- **Claude 对话**：在应用里和每个账号的 Claude Code 对话。工具的进度、文件的更改和权限请求都看得清楚，需要时一键切换到终端。
- **终端命令**：`claude1`、`claude2` 在当前文件夹打开对应账号的 Claude Code；`cm` 用来管理账号、文件夹和代理服务器。
- **共享文件夹**：决定每个文件夹给哪些账号、能不能修改，其他的沙箱都看不到。在 Mac 上，共享文件夹在沙箱里的路径和这台电脑完全一样。
- **网络出口**：每个账号只经过你指定的代理服务器上网，DNS 查询也一样。SOCKS5 直接连接；HTTP(S)、Shadowsocks、VMess、VLESS、Trojan、Hysteria 2 和 WireGuard 经由内置的 Xray-core。
- **账号浏览器**：每个账号都有自己基于 Chromium 的浏览器，Cookie、登录信息和历史记录分开保存，连接只经过账号的网络出口。
- **桌面版**：一键在账号的沙箱里安装 Anthropic 的 Linux 版 Claude Desktop，每个窗口都是这台电脑上的原生窗口。
- **MCP 服务器**：这台电脑和各账号沙箱里配置的 MCP 服务器全部列在同一页，逐一决定哪些账号可以使用。
- **控制这台电脑**：账号里的 Claude 可以在这台电脑上运行命令、截图、读取界面、点击和输入，适合开发和测试 Mac 与 Windows 软件。随时一键全部停止。
- **SSH 服务器**：登记一次服务器并授权给账号，密码和私钥只留在这台电脑的钥匙串里。
- **协作**：把账号和这台电脑上的 agent 组成角色团队，每位成员有自己的模型和推理强度。监工把目标拆成任务，交给最合适的成员；每个任务在自己的分支完成，有风险的由另一种 AI 审查，再依次合并到这个目标的整合分支，从不推送。
- **同步对话**：共享文件夹里的对话只有一份，任何账号和这台电脑上的 Claude Code 都能接着聊。
- **手机遥控**：用手机上的 Agent Manager 查看和操作这台电脑上的对话，全程端到端加密。手机 App 目前暂停提供下载，之后会再推出。
- **分享链接、备份与迁移**：把 Claude 做的页面发布成链接；把设置存成加密备份，或把账号迁移到另一台电脑。
- **更新**：新版本来自本仓库的 GitHub Releases，签名验证无误才会安装。

## 下载

从 [GitHub Releases](https://github.com/zoefix/claude-manager/releases/latest) 下载最新版本：

- **macOS**：`Claude-Manager-<版本>-macos-arm64.zip`。解压后把 Claude Manager 移到“应用程序”文件夹。应用还没有经过 Apple 公证，第一次打开时要在“系统设置 › 隐私与安全性”里允许它（[步骤](https://cmc.moe/zh-hans/docs/start/install-mac/)）。
- **Windows**：`Claude-Manager-<版本>-windows-x64-setup.exe`。安装程序还没有代码签名，SmartScreen 可能会拦下它，点击“更多信息 › 仍要运行”即可（[步骤](https://cmc.moe/zh-hans/docs/start/install-windows/)）。

每个版本都在 `SHA256SUMS` 里列出各文件的 SHA-256。之后应用会自行更新。

## 社区

有问题、想分享用法，或想第一时间知道新版本，欢迎加入群组。

<table>
  <tr>
    <td align="center" width="33%">
      <b>微信群</b><br>
      群二维码每周更新，请到 <a href="https://cmc.moe/zh-hans/community/#wechat">cmc.moe 的社区页面</a>扫描最新的。
    </td>
    <td align="center" width="33%">
      <a href="https://qm.qq.com/q/jXX6M6zBu2"><img src="docs/images/community/qq.png" width="180" alt="QQ 群的二维码"></a><br>
      <b>QQ 群</b><br>
      <a href="https://qm.qq.com/q/jXX6M6zBu2">群号 1138315552</a>
    </td>
    <td align="center" width="33%">
      <a href="https://t.me/claude_manager_group"><img src="docs/images/community/telegram.png" width="180" alt="Telegram 群组的二维码"></a><br>
      <b>Telegram 群组</b><br>
      <a href="https://t.me/claude_manager_group">@claude_manager_group</a>
    </td>
  </tr>
</table>

## 系统要求

| | Mac | Windows |
|---|---|---|
| 处理器 | Apple 芯片（M1 或更新） | 64 位 Intel 或 AMD，并开启硬件虚拟化（Intel VT-x 或 AMD-V） |
| 系统 | macOS 26 或更高版本 | Windows 10 22H2（内部版本 19045）或更高版本，或 Windows 11 |
| 其他 | 从“应用程序”文件夹打开 | 安装需要管理员权限；安装程序会开启 Windows Hypervisor Platform |

不支持 Intel 处理器的 Mac 和 Arm 处理器的 Windows 电脑。每个运行中的账号都会使用内存和磁盘空间：默认 4 个 CPU 核心、4 GB 内存上限和 32 GB 磁盘，内存和磁盘都是用多少占多少。存放账号的磁盘建议至少保留 30 GB 可用空间。详见[系统要求](https://cmc.moe/zh-hans/docs/start/requirements/)。

另外需要：

- **每个账号各需要 Claude Code 和一个 Claude 账号。** Claude Manager 运行 Claude Code，并不取代它。每个沙箱会从 Anthropic 安装 Claude Code，你在那里登录自己的 Claude 账号。
- **Claude Manager 登录。** 用发到邮箱的验证码登录，或通过 `cmc.moe` 以 GitHub、Google 或通行密钥登录。这个账号服务另行运营，不属于本仓库。
- **代理服务器**：每个账号都需要一个，多个账号可以共用。
- **网络连接**：登录、下载 Linux 基础镜像和获取更新时都需要。

## 从源代码构建

正式版在 Apple 芯片的 Mac 上构建，Windows 版也在这台 Mac 上交叉编译。

需要：

- Xcode 命令行工具。
- 通过 [rustup](https://rustup.rs) 安装的 Rust。`rust-toolchain.toml` 会选定工具链（Rust 1.99.0，含 rustfmt 和 clippy）。
- Node.js 22.22.2 或更高版本和 pnpm 11.20.0，即 `apps/desktop/package.json` 指定的版本（`corepack enable` 会按它选用 pnpm 的版本）。
- [just](https://github.com/casey/just)。
- [Zig](https://ziglang.org) 和 [cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild)，用来构建在每个账号 Linux 里运行的程序。
- Go，用来构建 Xray-core（只有打包时需要）。`scripts/xray/build.py` 会再下载它锁定的 Go 版本。

| 命令 | 作用 |
|---|---|
| `cd apps/desktop && pnpm install && pnpm dev` | 只有界面，在浏览器打开 <http://localhost:1420>，后台服务由内置的模拟环境代替。不运行任何真实的东西，也不需要账号服务器。 |
| `just dev` | 开发模式的桌面应用，后台服务使用模拟的运行环境。第一次运行会从源代码构建 QEMU，约需几分钟。 |
| `just check` | 整个 workspace 的 rustfmt 和 clippy。 |
| `just test` | Rust 测试。 |
| `cd apps/desktop && pnpm check` | 界面的 lint、类型检查和测试。 |
| `just bundle` | 在 `target/release/bundle/macos/` 构建 `Claude Manager.app`。 |
| `just bundle-production` | 同上，但连接正式的账号服务 `cmc.moe`。 |

注意事项：

- `just dev` 和 `just bundle` 使用本机的开发用账号服务器 `http://127.0.0.1:58080`，它不属于本仓库。要用 `cmc.moe` 登录，请用 `just bundle-production`；构建时只放入它的公钥。
- `just bundle` 需要基于 Chromium 的浏览器内核：从 `scripts/browser/` 构建，放在 `apps/desktop/src-tauri/binaries/browser/`。构建 Chromium 需要好几个小时和约 100 GB 磁盘空间，见 `scripts/browser/build/README.md`。
- Windows 版用 `cargo xwin` 构建、由 `scripts/windows/package.py` 打包，见 `docs/windows/BUILD.md`。安装程序里的运行环境文件清单用一把密钥签名，它的公钥内置在 Windows 的运行环境服务里，所以自己构建 Windows 版需要自己的密钥对。
- 正式版用只有维护者持有的密钥签名：macOS 的代码签名证书、Windows 运行环境的密钥，以及签署更新和 Linux 镜像清单的离线发布密钥。自己构建的版本使用 ad hoc 签名（或用 `CM_SIGN_IDENTITY` 指定的身份），除非构建时设置 `CM_BUILD_UPDATE_REPO=<owner>/<repo>`，否则不检查更新；设置时还要用 `CM_BUILD_RELEASE_KEYS` 指定自己的发布密钥。

## 架构

后台服务 `cm-daemon` 拥有所有状态：设置、账号、账号的虚拟机、网络和浏览器。桌面应用和 `cm` 命令都是它的客户端。每个账号的 Linux 在 QEMU 里运行（macOS 用 Hypervisor.framework，Windows 用 Windows Hypervisor Platform），用户态的网络网关只让它的流量经由账号的代理服务器出去。

| 路径 | 内容 |
|---|---|
| `apps/desktop` | 桌面应用：React 界面（`src/`）和 Tauri 外壳（`src-tauri/`，crate `cm-desktop`）；`guest/claude-gui` 是把会话接到应用对话界面的 Claude Code 插件。 |
| `crates/cm-daemon` | 后台服务。 |
| `crates/cm-cli` | `cm` 命令行工具和 `claudeN` 命令。 |
| `crates/cm-client` | 后台服务本机连接的客户端：必要时启动服务、调用、事件、流。 |
| `crates/cm-proto` | 后台服务与客户端之间的协议：帧、方法、事件、错误码、TypeScript 类型。 |
| `crates/cm-model` | 领域类型与验证，不做 I/O。 |
| `crates/cm-store` | 存放设置的 SQLite。 |
| `crates/cm-platform` | 路径、进程辅助、系统钥匙串和其他操作系统集成。 |
| `crates/cm-instance` | 运行单个账号：虚拟机、网络网关、访问 Linux 和生命周期。 |
| `crates/cm-vm` | Hypervisor 接口、基础镜像、磁盘、cloud-init seed 和 QEMU 后端。 |
| `crates/cm-vmhelper` | macOS 上为每个账号在沙箱里启动 QEMU 的辅助程序及其协议。 |
| `crates/cm-virtiofs` | macOS 上提供共享文件夹的 virtio-fs 设备。 |
| `crates/cm-runtime-service` | Windows 上启动 QEMU 的服务，含本机协议和发布版验证。 |
| `crates/cm-netstack` | 用户态网络网关，只让 Linux 的流量经由账号的代理出去。 |
| `crates/cm-proxy-link` | 读取代理分享链接、WireGuard 配置文件和 Xray 配置。 |
| `crates/cm-guest-bridge` | 经 virtio-serial 通往每个账号 Linux 的管理通道，以及 Windows 的共享文件夹。 |
| `crates/cm-guest` | 每个账号 Linux 里的 SSH 会话、登录链接处理和挂载规划。 |
| `crates/cm-ssh` | 连接你在应用里登记的 SSH 服务器的客户端。 |
| `crates/cm-gitguard` | 保护共享文件夹里的 git 仓库，不让沙箱埋入的配置或 hook 在这台电脑上运行。 |
| `crates/cm-hostctl` | 让 Claude 控制这台电脑的内置 MCP 服务器。 |
| `crates/cm-conversations` | 账号的对话如何经由对话库共享。 |
| `crates/cm-chat`、`cm-chat-proto`、`cm-chat-screen` | 后台服务的对话引擎、它与应用和手机之间的约定，以及它的终端画面读取。 |
| `crates/cm-desktop-display`、`cm-desktop-wire` | 把 Claude Desktop 的 Linux 窗口显示在这台电脑上的显示服务器，以及它的传输格式。 |
| `crates/cm-remote` | 这台电脑与手机应用之间的配对和端到端加密。 |
| `scripts/` | QEMU、浏览器内核、Xray-core、固件和 Linux 软件包的构建，以及发布脚本。 |
| `vendor/russh` | 修改过的 russh SSH 库（见 [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)）。 |

设计文档在 [`docs/`](docs/)，用繁体中文撰写，建议从 [`docs/architecture.md`](docs/architecture.md) 开始看。

## 隐私

每个账号的沙箱、文件、对话和浏览器数据都留在你的电脑上，密码和密钥存放在 macOS 的钥匙串或 Windows 凭据管理器。后台服务会连接 Claude Manager 账号服务 `cmc.moe`，让你登录并保持登录：发送你的邮箱和验证码、你设置的名称和头像、这台电脑的随机 ID、应用版本、平台和界面语言，以及每个账号的 ID 和名称。你发送的报告、Claude 发布成分享链接的页面，以及手机遥控的消息（端到端加密），只有在你使用这些功能时才会经过它。如果账号里的 Claude 登录的是账号服务登记要监控的 Claude 席位（例如提供方给的 Team 席位），应用也会报告那个席位的状态和用量，绝不报告对话或文件，并在应用里显示提示（[`docs/monitoring.md`](docs/monitoring.md)）。你的对话、提示、文件和代码从不发送到账号服务；每个账号经由自己的代理服务器连接 Anthropic。更新和 Linux 基础镜像来自 GitHub。详见[隐私与数据](https://cmc.moe/zh-hans/docs/help/privacy/)。

## 安全

请私下报告安全漏洞，见 [SECURITY.md](SECURITY.md)。

## 商标

Claude Manager 是独立的项目，与 Anthropic 没有关联，也未受其赞助或认可。Claude 和 Claude Code 是 Anthropic, PBC 的商标。应用里出现的其他产品名称和标志属于各自的所有者。

## 许可证

Claude Manager 以 [Apache License 2.0](LICENSE) 授权，另见 [NOTICE](NOTICE)。第三方组件保留各自的许可证，见 [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)。GitHub 上的每个发行版另附应用所含 QEMU、Rust crate 与 npm 包的许可证全文（`THIRD-PARTY-LICENSES.txt`，也可在应用的“设置 › 关于与诊断”中打开），以及应用所附 QEMU 的完整源代码。
