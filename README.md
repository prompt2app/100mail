<p align="center">
  <img src="apps/desktop/public/app-icon.svg" width="128" alt="100mail">
</p>

<h1 align="center">100mail 百邮</h1>

<p align="center"><b>中文</b> · <a href="README.en.md">English</a> · <a href="README.ja.md">日本語</a> · <a href="README.ko.md">한국어</a></p>

<p align="center">
  开源、本地优先的 Mac / Windows 邮件客户端 · 统一收件箱 · 秒级收信 · 黑名单与收件规则 · 给 AI 用的命令行
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0-blue" alt="AGPL-3.0"></a>
  <img src="https://img.shields.io/badge/platform-macOS%2011%2B%20%7C%20Windows%2010%2F11-lightgrey" alt="macOS 11+ | Windows 10/11">
  <img src="https://img.shields.io/badge/built%20with-Tauri%202%20%2B%20Rust%20%2B%20React-orange" alt="Tauri 2 + Rust + React">
  <a href="https://prompt2app.dev"><img src="https://img.shields.io/badge/by-Prompt2App-0053ce" alt="Prompt2App"></a>
</p>

<p align="center">
  <img src="screenshots/light.png" width="860" alt="100mail 百邮 浅色界面">
</p>
<p align="center">
  <img src="screenshots/dark.png" width="860" alt="100mail 百邮 深色界面">
</p>
<p align="center"><sub>截图使用内置演示数据，人名与邮箱均为虚构。</sub></p>

100mail（百邮）是一个开源的桌面邮箱客户端，支持 macOS 和 Windows，用 Tauri 2 + Rust + React 构建，体积小、启动快。支持 QQ 邮箱、163/126、腾讯企业邮、Gmail、iCloud、Outlook 等常见 IMAP/SMTP 邮箱。所有邮件只存在你自己的电脑上，没有云端中转、没有统计上报。

> **English**: 100mail is an open-source, local-first email client for macOS and Windows built with Tauri 2, Rust and React. Unified inbox, fast IMAP sync (tuned for QQ Mail / NetEase / Tencent Exmail), sender blocklist, inbox rules, snooze, undo send, full-text search (Chinese supported), and a CLI so AI agents can read and send mail. Licensed under AGPL-3.0.

**关键词**：邮件客户端 · 邮箱客户端 · macOS 邮件 · Windows 邮件 · IMAP · SMTP · QQ 邮箱 · 163 邮箱 · 腾讯企业邮 · Gmail · 统一收件箱 · 本地优先 · 开源 · Tauri · Rust · React · AI 命令行 · email client · mail app · open source

> ✨ 本项目通过 **[Prompt2App](https://prompt2app.dev)** 在线生成：一句话描述想要的软件，AI 自动写出完整工程并打包。想要类似的软件？[一句话生成一个 →](https://prompt2app.dev/create)
> <br/>
> Generated online with **[Prompt2App](https://prompt2app.dev)** — describe the app you want in one sentence and AI builds it.

<!-- guide:start -->
## 使用说明

### 统一收件箱
**多个邮箱，放进一个收件箱。** `收件箱` `置顶` `归档`

![统一收件箱](screenshots/light.png)

QQ、163、Gmail、iCloud、Outlook 等邮箱都能加进来。邮件按收件箱、置顶、草稿、已发送、归档分类，也能只看某一个账号。

1. 在 Mac 上下载 dmg，把 100mail 拖进「应用程序」；在 Windows 上下载 setup.exe 运行即可
2. 添加邮箱：QQ、163 等用授权码登录，添加账号页有获取授权码的说明
3. 左侧点账号或分类，就能切换着看

### 深色主题
**夜里看邮件，不刺眼。** `⇧⌘L`

![深色主题](screenshots/dark.png)

深色和浅色两套界面，跟着系统也行，手动切换也行。按 ⇧⌘L 可以马上切换。

1. 按 ⇧⌘L 切换深色和浅色
2. 或点左下角的月亮、太阳图标切换

## 更多实用功能

| 功能 | 怎么用 | 快捷键 |
|---|---|---|
| 键盘一键处理邮件 | 在列表里按 j、k 上下选邮件，按 e 归档，按 r 回复、c 写新邮件。常用单键都可以在「设置 → 快捷键」里改成自己顺手的键。 | `j` `k` `e` `r` `c` |
| 搜索和收件规则 | 按 / 或 ⌘F 搜索，支持 from:、subject:、has:attachments 等写法，常用条件一点就能填好。按 ! 可以拦截发件人，黑名单和收件规则在设置里管理。 | `/` `⌘F` `!` |
| 新邮件秒到，通知提醒 | 收件箱有变化会马上收取，也可以按 ⌘R 立即收取。关掉窗口后还在后台收信，程序坞图标显示未读数。 | `⌘R` |
| 命令面板 | 按 ⌘K 打开命令面板，输入功能名就能直接执行。 | `⌘K` |
| 界面大小 | 用快捷键放大、缩小界面，⌘0 恢复默认大小。 | `⌘+` `⌘-` `⌘0` |
| 给 AI 用的命令行 | 自带 100mail 命令，Claude Code 等 AI 助手可以查看、搜索、发送邮件。默认关闭，只能访问你勾选的账号。 | `设置` |
| 中文、英文、日文、韩文 | 默认跟随系统语言，按 ⌘, 打开设置就能切换，菜单、通知和日期也一起翻译。 | `⌘,` |

## 快捷键一览

| 操作 | 快捷键 |
|---|---|
| 下一封 / 上一封 | `j` / `k` |
| 打开邮件 | `回车` / `o` |
| 归档 | `e` |
| 删除 | `#` |
| 拦截发件人 | `!` |
| 星标 | `s` |
| 置顶 | `p` |
| 标为未读 | `u` |
| 稍后提醒 | `h` |
| 回复 / 全部回复 / 转发 | `r` / `a` / `f` |
| 写新邮件 | `c` / `⌘N` |
| 搜索 | `/` / `⌘F` |
| 命令面板 | `⌘K` |
| 立即收取 | `⌘R` |
| 打印 | `⌘P` |
| 发送草稿 | `⌘回车` |
| 切换深色和浅色 | `⇧⌘L` |
| 显示或隐藏侧栏 | `⌥⌘S` |
| 收件箱 / 置顶 / 草稿 / 已发送 / 归档 | `⌘1 - ⌘5` |
| 设置 | `⌘,` |
| 放大 / 缩小 / 恢复大小 | `⌘+` / `⌘-` / `⌘0` |
| 关闭窗口（后台继续收信） | `⌘W` |
| 退出 | `⌘Q` |

<!-- guide:end -->

## 功能

**收信快、不漏信**
- **统一收件箱**：所有账号的收件箱合并显示；侧栏按类别（收件箱、置顶、草稿、已发送、归档）展开各账号。
- **秒级收信**：保持连接、每 10 秒核对一次收件箱，服务器有推送时立即收取；针对 QQ / 网易服务器「数量已变、编号未到」的情况，按序号补拉，不用等它一分钟后才对上。电脑睡眠唤醒后立即重新收取。
- **立即收取**：工具栏刷新或右键账号即可立刻收取；正在进行的同步卡住时会自动放弃并重来。
- **新邮件通知与角标**：系统通知横幅（多封合并）、程序坞（Windows 为任务栏）未读数角标。
- **后台运行**：关闭窗口后继续收信。macOS 点程序坞图标恢复、⌘Q 才真正退出；Windows 从任务栏右下角的托盘图标恢复或退出。
- **正文预取**：收件箱最新邮件的正文提前下载，第一次点开不用等。

**处理邮件**
- **归档 = 处理完了**：悬停邮件行左侧的 ✓ 即归档，5 秒内可撤销。没有归档文件夹的服务器（如 QQ 邮箱）会自动在服务器上创建「归档」。
- **置顶、星标、稍后提醒**：置顶邮件在列表顶部以橙色图钉标记；稍后提醒到点后回到收件箱顶部并标为未读。
- **会话视图**：按 Message-ID、In-Reply-To、References 归并回复链，会话里有未读整行显示未读。
- **快速回复**：阅读区底部直接回复，不用打开写信窗口。
- **右键菜单**：置顶、归档、标为已读/未读、移到文件夹、星标、屏蔽发件人。
- **垃圾邮件**：标为垃圾邮件前有确认；在垃圾邮件、废纸篓中可一键移回收件箱。

**过滤与规则**
- **黑名单**：按邮箱地址或整个域名拉黑发件人，可全局或按账号生效；命中的邮件不进收件箱、不弹通知、不计未读，按设置移到废纸篓 / 垃圾邮件或彻底删除。保留拦截记录，误拦一键恢复，支持批量导入。
- **收件规则**：按发件人地址、发件人域名、主题关键词，把新邮件自动移到文件夹、归档、标为已读或移到废纸篓；可从任意一封邮件快速创建。

**写信与发送**
- 联系人补全、抄送密送、富文本、附件（支持拖入）、签名、回复与转发带原附件。
- 草稿自动保存并同步到服务器草稿箱；支持定时发送；可选撤回发送窗口（默认直接发送）。

**阅读与搜索**
- **安全阅读**：HTML 邮件经过清洗，远程图片默认不加载，链接用系统浏览器打开。
- **全文搜索**：基于 SQLite FTS5，支持中文；支持 `from:` `to:` `subject:` `has:attachments` `in:` `is:unread` `since:` `last week` 等语法与最近搜索。
- **导出与打印**：复制为 Markdown / 纯文本 / 邮件链接，导出 .eml、.html 或 PDF。

**账号**
- **一键授权**：Gmail 使用 Google 官方 OAuth2（PKCE）；QQ 邮箱提供「快捷授权码」向导，自动识别剪贴板中的授权码。
- **账号停用**：暂时不收某个账号的邮件，不用删除。
- **授权码只存系统密钥库**（macOS 钥匙串 / Windows 凭据管理器），不写入数据库和日志。

**界面**
- 浅色 / 深色（中性炭灰）一键切换，跟随系统；小 / 标准 / 大三档界面大小。
- 完整的 macOS 菜单栏（Windows 用 Ctrl 组合键）、⌘K / Ctrl+K 指令中心、可自定义的单键快捷键（`j/k` 移动、`e` 归档、`r` 回复、`c` 写信、`/` 搜索……）。
- 发件人网站图标作头像（可关闭）；中文 / 英文 / 日文 / 韩文界面，首次打开跟随系统语言。

**给 AI 用的命令行**
- 自带命令行工具 `100mail`（设置 → AI 智能体 中安装并选择可访问的账号），供 Claude Code、Codex 等 AI 智能体和终端查看、搜索、发送邮件：`accounts`、`list`、`search`、`show`、`send`、`reply`、`archive`、`mark-read`、`sync` 等。默认关闭，开启后只能访问你勾选的账号。

## 安装

从 [Releases](https://github.com/prompt2app/100mail/releases) 下载对应的安装包。

**macOS**（11 及以上，Apple 芯片）
1. 下载 `100mail_*_aarch64.dmg`，打开后把 100mail 拖入「应用程序」文件夹。
2. 首次打开如果提示「无法验证开发者」，在「系统设置 → 隐私与安全性」中点击「仍要打开」。

**Windows**（10 / 11，64 位）
1. 下载 `100mail_*_x64-setup.exe` 并运行，装在当前用户下，不需要管理员权限。
2. 安装包还没有做代码签名，如果弹出「Windows 已保护你的电脑」，点「更多信息 → 仍要运行」。
3. 关闭窗口后百邮在后台继续收信，从任务栏右下角的托盘图标打开或退出。

## 如何获取授权码

百邮使用邮箱服务商提供的 **授权码**（或应用专用密码）登录，而不是邮箱的登录密码。添加账号时，输入邮箱地址后会自动显示对应服务商的获取方法。

- **QQ 邮箱**：网页版 → 设置 → 账户 → 找到「POP3/IMAP/SMTP/Exchange/CardDAV/CalDAV 服务」→ 开启 IMAP/SMTP 服务 → 按提示发送短信后生成授权码。
- **163 / 126 / yeah.net**：网页版 → 设置 → POP3/SMTP/IMAP → 开启 IMAP/SMTP 服务 → 新增授权密码。
- **Gmail**：推荐使用「一键授权」（OAuth2），需要先按下文配置 Google Client ID；未配置时添加账号页会显示说明。若不想配置，也可以用旧方式：Google 账号开启两步验证 → 在「应用专用密码」页面生成一个应用专用密码，并在 Gmail 设置的「转发和 POP/IMAP」中开启 IMAP 访问，然后在添加账号时按密码方式登录。
- **QQ 邮箱**：添加账号时选择 QQ 邮箱，按分步向导打开设置页生成授权码，复制后回到百邮会自动识别剪贴板中的授权码并测试连接。

其他服务商（腾讯企业邮、阿里企业邮、新浪、Outlook、iCloud、Yahoo、Foxmail 等）同样需要授权码，具体入口见添加账号页面的说明与链接。若自动识别失败，可展开「手动填写服务器」并输入 IMAP/SMTP 地址与端口。

## 配置 Google Client ID

「一键授权」登录 Gmail 需要一个 Google OAuth 客户端 ID。它由开发者在 Google Cloud 中创建，不随百邮提供。

**在 Google Cloud 建立桌面客户端**

1. 打开 [Google Cloud Console](https://console.cloud.google.com/)，新建一个项目。
2. 「API 和服务」→「库」中搜索并启用 **Gmail API**。
3. 「API 和服务」→「OAuth 同意屏幕」：用户类型选「外部」，填写应用名称和邮箱；在「范围」中添加 `https://mail.google.com/`、`openid`、`.../auth/userinfo.email`、`.../auth/userinfo.profile`（即 email 与 profile）；在「测试用户」中添加要登录的 Gmail 地址。
4. 「API 和服务」→「凭据」→「创建凭据」→「OAuth 客户端 ID」，应用类型选 **桌面应用**，创建后复制客户端 ID（Client ID）。如果页面同时显示客户端密钥（Client Secret），一并复制。桌面应用不需要配置重定向 URI，百邮使用本机随机端口回环。

**把配置交给百邮（二选一）**

- **运行时配置（推荐，不必重新打包）**：在百邮的数据目录新建 `oauth.json`：

  ```json
  {"google":{"clientId":"你的客户端ID.apps.googleusercontent.com","clientSecret":"可选，没有就省略"}}
  ```

  路径为 `~/Library/Application Support/com.prompt2app.100mail/oauth.json`（Windows 为 `%APPDATA%\com.prompt2app.100mail\oauth.json`）。文件存在且 `clientId` 非空时优先使用。

- **编译期配置**：打包前设置环境变量，例如
  `P2A_GOOGLE_CLIENT_ID=你的客户端ID P2A_GOOGLE_CLIENT_SECRET=可选 pnpm tauri build --bundles app`。
  注意这两个变量在编译时读取，改完需要重新编译。`oauth.json` 不存在时才使用它。

配置完成后重新打开百邮，添加账号时选择 Gmail 即可进入一键授权。客户端 ID 和密钥只在本机使用，不会写入数据库或日志。

**测试模式的限制**

- Google 新建的 OAuth 应用默认处于「测试中」状态：只有「测试用户」列表中的地址（最多 100 个）能授权。
- 测试中应用的刷新令牌（refresh token）**7 天后过期**，届时百邮会提示「请重新授权」，需要在添加账号页重新点击一键授权。
- 要长期使用、不限用户，需要在 OAuth 同意屏幕中把应用发布为「正式版」。由于使用了 `https://mail.google.com/` 这一受限范围，发布前通常要经过 Google 的应用验证。

## 隐私

- 所有邮件数据只保存在本机：macOS 为 `~/Library/Application Support/com.prompt2app.100mail/`，Windows 为 `%APPDATA%\com.prompt2app.100mail\`（数据库 `mail.db`，附件缓存 `attachments/`）。
- 百邮不包含任何统计、广告或第三方上报。应用只直接连接你添加的邮箱服务器；只有点「反馈问题」并提交时，才会把你填写的内容发送到 prompt2app.cn。
- 授权码只保存在 macOS 钥匙串 / Windows 凭据管理器中（服务名 `com.prompt2app.100mail`），不写入数据库，也不写入日志。
- 删除账号会同时删除本地数据和系统密钥库中的授权码。

## 开发

环境要求：Rust（stable）、Node.js 24、pnpm。macOS 上的 Xcode 命令行工具也需要已安装。

```bash
# 安装前端依赖
cd apps/desktop && pnpm install

# 运行 Rust 单元测试与集成测试（集成测试内置假 IMAP/SMTP 服务器）
cd ../.. && cargo test --workspace

# 浏览器中预览界面（使用内置模拟数据，不连接真实邮箱）
cd apps/desktop && pnpm dev     # http://localhost:1430

# 启动桌面应用（开发模式）
cd apps/desktop && pnpm tauri dev

# 打包 .app
cd apps/desktop && pnpm tauri build --bundles app

# 打包 Windows 安装包：在 Windows 上直接 pnpm tauri build；
# 在 macOS 上交叉打包（需要 cargo-xwin、makensis 和 x86_64-pc-windows-msvc 目标）
cd apps/desktop && ./scripts/build-windows.sh
```

项目结构：

```
crates/mail-core/        纯 Rust 邮件内核（IMAP/SMTP、MIME、存储、同步引擎），不依赖 Tauri
apps/desktop/src/        React 前端；api.ts 是唯一的后端入口，浏览器中自动使用 mock.ts
apps/desktop/src-tauri/  Tauri 外壳，把内核命令暴露给前端，授权码存钥匙串 / 凭据管理器
crates/mail-cli/         命令行工具 100mail（供 AI 智能体查看和发送邮件）
```

## 已知限制

- 除 Gmail 外仍使用密码（授权码）登录；Outlook / Microsoft 365 的 OAuth 登录尚未支持。
- Gmail 一键授权需要自行配置 Google Client ID；测试模式下刷新令牌 7 天过期，需重新授权（见上文）。
- 界面大小调整时，侧栏宽度与列表行高等部分尺寸仍为固定像素，极端档位下个别位置可能需要留意截断。
- 正文搜索只对已下载过正文的邮件生效；未打开的邮件按主题和发件人搜索。
- 附件缓存目录超过一天的会在打开附件时清理，其余情况不会自动清理。
- 归档在本地没有归档文件夹时需先访问服务器创建，首次归档会慢几秒。
- Windows 版是预览：安装包未签名；任务栏未读数用叠加图标显示（1–9、9+）；只有 x64 安装包。macOS 只有 Apple 芯片版本。
- 黑名单按 From、Sender、Reply-To 地址匹配，可能误拦正常的回复地址，误拦的邮件可在设置的黑名单页恢复。

## 许可证

[AGPL-3.0-only](LICENSE)
