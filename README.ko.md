<p align="center">
  <img src="apps/desktop/public/app-icon.svg" width="128" alt="100mail">
</p>

<h1 align="center">100mail (百邮)</h1>

<p align="center"><a href="README.md">中文</a> · <a href="README.en.md">English</a> · <a href="README.ja.md">日本語</a> · <b>한국어</b></p>

<p align="center">
  오픈소스이며 로컬 우선인 Mac / Windows 메일 클라이언트 · 통합 받은편지함 · 거의 즉시 동기화 · 차단 목록과 수신 규칙 · AI를 위한 명령줄
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0-blue" alt="AGPL-3.0"></a>
  <img src="https://img.shields.io/badge/platform-macOS%2011%2B%20%7C%20Windows%2010%2F11-lightgrey" alt="macOS 11+ | Windows 10/11">
  <img src="https://img.shields.io/badge/built%20with-Tauri%202%20%2B%20Rust%20%2B%20React-orange" alt="Tauri 2 + Rust + React">
  <a href="https://prompt2app.dev"><img src="https://img.shields.io/badge/by-Prompt2App-0053ce" alt="Prompt2App"></a>
</p>

<p align="center">
  <img src="screenshots/light.ko.png" width="860" alt="100mail 라이트 모드">
</p>
<p align="center">
  <img src="screenshots/dark.ko.png" width="860" alt="100mail 다크 모드">
</p>
<p align="center"><sub>스크린샷은 내장 데모 데이터를 사용합니다. 등장하는 이름과 이메일 주소는 모두 가상입니다.</sub></p>

100mail(百邮)은 macOS와 Windows를 지원하는 오픈소스 데스크톱 메일 클라이언트입니다. Tauri 2, Rust, React로 만들어졌으며 가볍고 실행이 빠릅니다. QQ 메일, 163/126, Tencent Exmail, Gmail, iCloud, Outlook 등 흔히 쓰는 IMAP/SMTP 메일을 지원합니다. 모든 메일은 사용자의 컴퓨터에만 저장되며, 클라우드 중계나 사용 통계 전송은 없습니다.

**키워드**: 이메일 클라이언트 · 메일 클라이언트 · macOS 메일 · Windows 메일 · IMAP · SMTP · QQ 메일 · 163 메일 · Tencent Exmail · Gmail · 통합 받은편지함 · 로컬 우선 · 오픈소스 · Tauri · Rust · React · AI 명령줄 · email client · mail app · open source

> ✨ 이 프로젝트는 **[Prompt2App](https://prompt2app.dev)**으로 온라인에서 생성되었습니다. 원하는 소프트웨어를 한 문장으로 설명하면 AI가 완전한 프로젝트를 작성하고 패키징합니다. 비슷한 소프트웨어가 필요하신가요? [한 문장으로 생성하기 →](https://prompt2app.dev/create)
> <br/>
> Generated online with **[Prompt2App](https://prompt2app.dev)** — describe the app you want in one sentence and AI builds it.

<!-- guide:start -->
## 사용 방법

### 통합 받은편지함
**여러 메일함을 하나의 받은편지함으로.** `받은편지함` `고정` `보관`

![통합 받은편지함](screenshots/light.ko.png)

QQ, 163, Gmail, iCloud, Outlook 등을 모두 추가할 수 있습니다. 메일은 받은편지함, 고정, 임시보관, 보낸편지함, 보관으로 나뉘며, 계정 하나만 따로 볼 수도 있습니다.

1. Mac에서는 dmg를 내려받아 100mail을 "응용 프로그램"으로 끌어다 놓고, Windows에서는 setup.exe를 내려받아 실행합니다
2. 메일함 추가: QQ, 163 등은 인증 코드로 로그인합니다. 인증 코드를 얻는 방법은 계정 추가 화면에 안내되어 있습니다
3. 왼쪽에서 계정이나 분류를 눌러 전환합니다

### 다크 테마
**밤에도 눈부심 없이 메일을 읽으세요.** `⇧⌘L`

![다크 테마](screenshots/dark.ko.png)

다크와 라이트 화면을 시스템에 따라 자동으로, 또는 직접 전환할 수 있습니다. ⇧⌘L을 누르면 바로 바뀝니다.

1. ⇧⌘L을 눌러 다크와 라이트를 전환합니다
2. 또는 왼쪽 아래의 달 또는 해 아이콘을 눌러 전환합니다

## 더 유용한 기능

| 기능 | 사용법 | 단축키 |
|---|---|---|
| 키보드로 메일을 한 번에 처리 | 목록에서 j, k로 메일을 위아래로 선택하고, e로 보관, r로 답장, c로 새 메일 쓰기를 합니다. 자주 쓰는 단일 키는 모두 "설정 → 단축키"에서 바꿀 수 있습니다. | `j` `k` `e` `r` `c` |
| 검색과 받은편지함 규칙 | /나 ⌘F로 검색합니다. from:, subject:, has:attachments 등을 지원하며, 자주 쓰는 필터는 한 번에 채울 수 있습니다. !를 누르면 보낸 사람을 차단하고, 차단 목록과 받은편지함 규칙은 설정에서 관리합니다. | `/` `⌘F` `!` |
| 새 메일 즉시 수신과 알림 | 받은편지함의 새 메일을 바로 가져오며, ⌘R로 즉시 가져올 수도 있습니다. 창을 닫아도 백그라운드에서 계속 수신하고, Dock 아이콘에 읽지 않은 수가 표시됩니다. | `⌘R` |
| 명령 팔레트 | ⌘K로 명령 팔레트를 열고 기능 이름을 입력하면 바로 실행됩니다. | `⌘K` |
| 화면 크기 | 단축키로 화면을 확대·축소하고, ⌘0으로 기본 크기로 되돌립니다. | `⌘+` `⌘-` `⌘0` |
| AI용 명령줄 | 100mail 명령이 함께 제공되어 Claude Code 같은 AI 어시스턴트가 메일을 보고, 검색하고, 보낼 수 있습니다. 기본값은 꺼짐이며, 체크한 계정에만 접근할 수 있습니다. | `설정` |
| 중국어, 영어, 일본어, 한국어 | 기본값은 시스템 언어를 따릅니다. ⌘,로 설정을 열어 전환하며, 메뉴, 알림, 날짜도 함께 번역됩니다. | `⌘,` |

## 단축키 목록

| 동작 | 단축키 |
|---|---|
| 다음 / 이전 메일 | `j` / `k` |
| 메일 열기 | `Return` / `o` |
| 보관 | `e` |
| 삭제 | `#` |
| 보낸 사람 차단 | `!` |
| 별표 | `s` |
| 고정 | `p` |
| 읽지 않음으로 표시 | `u` |
| 나중에 다시 알림 | `h` |
| 답장 / 전체 답장 / 전달 | `r` / `a` / `f` |
| 새 메일 쓰기 | `c` / `⌘N` |
| 검색 | `/` / `⌘F` |
| 명령 팔레트 | `⌘K` |
| 지금 가져오기 | `⌘R` |
| 인쇄 | `⌘P` |
| 임시보관 메일 보내기 | `⌘Return` |
| 다크와 라이트 전환 | `⇧⌘L` |
| 사이드바 표시 또는 숨기기 | `⌥⌘S` |
| 받은편지함 / 고정 / 임시보관 / 보낸편지함 / 보관 | `⌘1 - ⌘5` |
| 설정 | `⌘,` |
| 확대 / 축소 / 크기 초기화 | `⌘+` / `⌘-` / `⌘0` |
| 창 닫기 (백그라운드에서 계속 수신) | `⌘W` |
| 종료 | `⌘Q` |

<!-- guide:end -->

## 기능

**수신이 빠르고, 놓치지 않습니다**
- **통합 받은편지함**: 모든 계정의 받은편지함을 하나로 합쳐 보여 줍니다. 사이드바에서는 카테고리(받은편지함, 고정, 임시 보관함, 보낸편지함, 보관)별로 각 계정을 펼쳐 볼 수 있습니다.
- **거의 즉시 수신**: 연결을 유지한 채 10초마다 받은편지함을 확인하며, 서버에서 푸시가 오면 바로 가져옵니다. QQ, NetEase 서버처럼 메일 개수는 바뀌었지만 새 메일 번호가 아직 맞지 않는 경우에는 번호 순서대로 빠진 메일을 보충해 가져오므로, 약 1분을 기다릴 필요가 없습니다. 컴퓨터가 절전에서 깨어나면 곧바로 다시 수신합니다.
- **지금 동기화**: 도구 모음의 새로 고침 버튼을 누르거나 계정을 우클릭하면 즉시 수신합니다. 멈춰 있는 동기화는 자동으로 중단한 뒤 다시 시도합니다.
- **새 메일 알림과 배지**: 시스템 알림 배너(여러 통은 묶어서 표시)와 Dock(Windows에서는 작업 표시줄)의 읽지 않은 메일 수 배지를 표시합니다.
- **백그라운드 실행**: 창을 닫은 뒤에도 수신을 계속합니다. macOS에서는 Dock 아이콘을 눌러 창을 되살리고, ⌘Q를 눌러야 완전히 종료됩니다. Windows에서는 작업 표시줄 오른쪽 아래의 트레이 아이콘에서 복원하거나 종료합니다.
- **본문 미리 받기**: 받은편지함 최신 메일의 본문을 미리 내려받으므로, 처음 열 때도 기다리지 않아도 됩니다.

**메일 처리**
- **보관 = 처리 완료**: 메일 줄 왼쪽에 마우스를 올리면 나타나는 ✓를 누르면 보관되며, 5초 안에 실행 취소할 수 있습니다. 보관 폴더가 없는 서버(예: QQ 메일)에서는 서버에 「보관」 폴더가 자동으로 만들어집니다.
- **고정, 별표, 다시 알림**: 고정한 메일은 목록 맨 위에 주황색 압정 표시와 함께 나타납니다. 다시 알림 시간이 되면 메일이 받은편지함 맨 위로 돌아오고 읽지 않음으로 표시됩니다.
- **대화 보기**: Message-ID, In-Reply-To, References를 기준으로 답장 흐름을 하나로 묶습니다. 대화에 읽지 않은 메일이 있으면 그 줄 전체가 읽지 않음으로 표시됩니다.
- **빠른 답장**: 읽기 영역 하단에서 작성 창을 열지 않고 바로 답장할 수 있습니다.
- **우클릭 메뉴**: 고정, 보관, 읽음/읽지 않음 표시, 폴더로 이동, 별표, 발신자 차단.
- **스팸**: 스팸으로 표시하기 전에 확인을 받습니다. 스팸 또는 휴지통에 있는 메일은 한 번의 클릭으로 받은편지함에 되돌릴 수 있습니다.

**필터와 규칙**
- **차단 목록**: 이메일 주소 또는 도메인 전체로 발신자를 차단할 수 있으며, 전체 계정에 적용하거나 계정별로 적용할 수 있습니다. 차단된 메일은 받은편지함에 들어가지 않고, 알림을 울리지 않으며, 읽지 않은 메일로 세지도 않습니다. 설정에 따라 휴지통이나 스팸으로 옮기거나 영구 삭제합니다. 차단 기록은 남기고, 잘못 차단된 메일은 한 번에 복구할 수 있으며, 일괄 가져오기도 지원합니다.
- **수신 규칙**: 발신자 주소, 발신자 도메인, 제목 키워드를 기준으로 새 메일을 폴더로 옮기거나, 보관하거나, 읽음으로 표시하거나, 휴지통으로 자동 이동합니다. 아무 메일에서나 바로 규칙을 만들 수 있습니다.

**작성과 발송**
- 연락처 자동 완성, 참조/숨은 참조, 서식 있는 텍스트, 첨부 파일(끌어다 놓기 지원), 서명을 지원합니다. 답장과 전달에는 원본 첨부 파일이 함께 포함됩니다.
- 임시 보관함은 자동으로 저장되고 서버의 임시 보관함과 동기화됩니다. 예약 발송을 지원하며, 발송 취소 시간을 설정할 수 있습니다(기본값은 즉시 발송).

**읽기와 검색**
- **안전한 읽기**: HTML 메일은 정리한 뒤 표시하며, 원격 이미지는 기본적으로 불러오지 않고, 링크는 시스템 브라우저에서 엽니다.
- **전체 텍스트 검색**: SQLite FTS5 기반이며 중국어 검색을 지원합니다. `from:` `to:` `subject:` `has:attachments` `in:` `is:unread` `since:` `last week` 등의 검색 문법과 최근 검색어를 지원합니다.
- **내보내기와 인쇄**: Markdown, 일반 텍스트, 메일 링크로 복사할 수 있으며, .eml, .html, PDF로 내보낼 수 있습니다.

**계정**
- **원클릭 인증**: Gmail은 Google 공식 OAuth2(PKCE)를 사용합니다. QQ 메일은 「인증 코드」 빠른 설정 마법사를 제공하며, 클립보드에 있는 인증 코드를 자동으로 인식합니다.
- **계정 사용 중지**: 계정을 삭제하지 않고 잠시 메일 수신을 멈출 수 있습니다.
- **인증 코드는 시스템 키체인에만 저장**(macOS 키체인 / Windows 자격 증명 관리자)되며, 데이터베이스와 로그에는 기록되지 않습니다.

**화면**
- 라이트/다크(중성 차콜) 모드를 한 번에 전환할 수 있으며 시스템 설정을 따릅니다. 화면 크기는 작게 / 표준 / 크게 세 단계 중에서 고를 수 있습니다.
- 완전한 macOS 메뉴 막대(Windows에서는 Ctrl 조합 키), ⌘K / Ctrl+K 명령 센터, 한 키로 누르는 사용자 지정 단축키(`j/k` 이동, `e` 보관, `r` 답장, `c` 새 메일, `/` 검색 …)를 제공합니다.
- 발신자 웹사이트의 아이콘을 아바타로 사용할 수 있습니다(끌 수 있음). 중국어, 영어, 일본어, 한국어 화면을 지원하며, 처음 실행할 때는 시스템 언어를 따릅니다.

**AI를 위한 명령줄**
- 명령줄 도구 `100mail`을 기본으로 제공합니다. 설정 → AI 에이전트에서 설치하고 접근을 허용할 계정을 고르면, Claude Code, Codex 같은 AI 에이전트와 터미널에서 메일을 보고, 검색하고, 보낼 수 있습니다: `accounts`, `list`, `search`, `show`, `send`, `reply`, `archive`, `mark-read`, `sync` 등. 기본값은 꺼짐이며, 켜더라도 체크한 계정만 접근할 수 있습니다.

## 설치

[Releases](https://github.com/prompt2app/100mail/releases)에서 해당 플랫폼의 설치 파일을 내려받으세요.

**macOS** (11 이상, Apple 실리콘)
1. `100mail_*_aarch64.dmg`를 내려받아 열고, 100mail을 「응용 프로그램」 폴더로 끌어다 놓습니다.
2. 처음 실행할 때 「개발자를 확인할 수 없습니다」라는 메시지가 나오면 「시스템 설정 → 개인정보 보호 및 보안」에서 「그래도 열기」를 클릭하세요.

**Windows** (10 / 11, 64비트)
1. `100mail_*_x64-setup.exe`를 내려받아 실행합니다. 현재 사용자에게 설치되며 관리자 권한은 필요 없습니다.
2. 설치 파일은 아직 코드 서명이 되어 있지 않습니다. 「Windows가 PC를 보호했습니다」 창이 나오면 「추가 정보 → 실행」을 클릭하세요.
3. 창을 닫은 뒤에도 100mail은 백그라운드에서 계속 수신합니다. 작업 표시줄 오른쪽 아래의 트레이 아이콘에서 열거나 종료할 수 있습니다.

## 인증 코드 받는 방법

100mail은 메일 서비스 제공업체가 발급한 **인증 코드**(또는 앱 비밀번호)로 로그인하며, 메일 계정의 로그인 비밀번호는 사용하지 않습니다. 계정을 추가할 때 이메일 주소를 입력하면 해당 제공업체의 발급 방법이 자동으로 표시됩니다.

- **QQ 메일**: 웹 버전 → 설정 → 계정 → 「POP3/IMAP/SMTP/Exchange/CardDAV/CalDAV 서비스」 찾기 → IMAP/SMTP 서비스 켜기 → 안내에 따라 문자 메시지를 보낸 뒤 인증 코드를 생성합니다.
- **163 / 126 / yeah.net**: 웹 버전 → 설정 → POP3/SMTP/IMAP → IMAP/SMTP 서비스 켜기 → 클라이언트 인증 비밀번호 추가.
- **Gmail**: 「원클릭 인증」(OAuth2)을 권장합니다. 이 방법을 쓰려면 아래 설명대로 Google Client ID를 설정해야 하며, 설정하지 않았다면 계정 추가 화면에 안내가 표시됩니다. 설정하지 않으려면 기존 방식을 쓸 수도 있습니다. Google 계정에서 2단계 인증을 켜고, 「앱 비밀번호」 페이지에서 앱 비밀번호를 만든 뒤, Gmail 설정의 「전달 및 POP/IMAP」에서 IMAP 액세스를 켜고, 계정을 추가할 때 비밀번호 방식으로 로그인합니다.
- **QQ 메일**: 계정을 추가할 때 QQ 메일을 선택하면 단계별 마법사가 설정 페이지를 열어 인증 코드를 생성하도록 안내합니다. 복사한 뒤 100mail로 돌아오면 클립보드의 인증 코드를 자동으로 인식하고 연결을 테스트합니다.

Tencent Exmail, Alibaba Exmail, Sina, Outlook, iCloud, Yahoo, Foxmail 등 다른 제공업체도 인증 코드가 필요합니다. 정확한 방법은 계정 추가 화면의 안내와 링크를 참고하세요. 자동 인식에 실패하면 「서버 정보 직접 입력」을 펼쳐 IMAP/SMTP 주소와 포트를 직접 입력하세요.

## Google Client ID 설정

「원클릭 인증」으로 Gmail에 로그인하려면 Google OAuth 클라이언트 ID가 필요합니다. 이것은 개발자가 Google Cloud에서 직접 만드는 것이며, 100mail과 함께 제공되지 않습니다.

**Google Cloud에서 데스크톱 클라이언트 만들기**

1. [Google Cloud Console](https://console.cloud.google.com/)을 열고 새 프로젝트를 만듭니다.
2. 「API 및 서비스」→「라이브러리」에서 **Gmail API**를 검색해 사용 설정합니다.
3. 「API 및 서비스」→「OAuth 동의 화면」: 사용자 유형에서 「외부」를 선택하고 앱 이름과 이메일을 입력합니다. 「범위」에 `https://mail.google.com/`, `openid`, `.../auth/userinfo.email`, `.../auth/userinfo.profile`(즉 email과 profile)을 추가합니다. 「테스트 사용자」에는 로그인할 Gmail 주소를 추가합니다.
4. 「API 및 서비스」→「사용자 인증 정보」→「사용자 인증 정보 만들기」→「OAuth 클라이언트 ID」에서 애플리케이션 유형으로 **데스크톱 앱**을 선택합니다. 만든 뒤 클라이언트 ID를 복사합니다. 클라이언트 보안 비밀(Client Secret)도 함께 표시되면 그것도 복사하세요. 데스크톱 앱은 리디렉션 URI를 설정할 필요가 없으며, 100mail은 로컬 루프백 주소의 임의 포트를 사용합니다.

**100mail에 설정 전달하기(둘 중 하나 선택)**

- **실행 시 설정(권장, 다시 빌드할 필요 없음)**: 100mail 데이터 디렉터리에 `oauth.json` 파일을 만듭니다.

  ```json
  {"google":{"clientId":"your-client-id.apps.googleusercontent.com","clientSecret":"optional, omit if none"}}
  ```

  경로는 `~/Library/Application Support/com.prompt2app.100mail/oauth.json`입니다(Windows는 `%APPDATA%\com.prompt2app.100mail\oauth.json`). 파일이 있고 `clientId`가 비어 있지 않으면 이 설정이 우선 사용됩니다.

- **빌드 시 설정**: 패키징하기 전에 환경 변수를 설정합니다. 예:
  `P2A_GOOGLE_CLIENT_ID=your-client-id P2A_GOOGLE_CLIENT_SECRET=optional pnpm tauri build --bundles app`
  이 두 변수는 컴파일할 때 읽히므로, 값을 바꾸면 다시 빌드해야 합니다. `oauth.json` 파일이 없을 때만 사용됩니다.

설정을 마친 뒤 100mail을 다시 열고, 계정 추가에서 Gmail을 선택하면 원클릭 인증이 시작됩니다. 클라이언트 ID와 보안 비밀은 이 컴퓨터에서만 사용되며, 데이터베이스나 로그에는 기록되지 않습니다.

**테스트 모드의 제한**

- Google에서 새로 만든 OAuth 앱은 기본적으로 「테스트 중」 상태입니다. 「테스트 사용자」 목록(최대 100명)에 있는 주소만 인증할 수 있습니다.
- 테스트 중인 앱의 새로 고침 토큰(refresh token)은 **7일 후 만료**됩니다. 그때 100mail이 「다시 인증하세요」라고 알려 주면, 계정 추가 화면에서 원클릭 인증을 다시 해야 합니다.
- 사용자 제한 없이 장기간 사용하려면 OAuth 동의 화면에서 앱을 「프로덕션」으로 게시해야 합니다. 제한된 범위 `https://mail.google.com/`을 사용하므로, 게시하려면 보통 Google의 앱 검증을 거쳐야 합니다.

## 개인정보 보호

- 모든 메일 데이터는 이 컴퓨터에만 저장됩니다. macOS에서는 `~/Library/Application Support/com.prompt2app.100mail/`, Windows에서는 `%APPDATA%\com.prompt2app.100mail\`입니다(데이터베이스 `mail.db`, 첨부 파일 캐시 `attachments/`).
- 100mail에는 통계, 광고, 제3자 전송 기능이 없습니다. 앱은 사용자가 추가한 메일 서버에만 직접 연결합니다. '피드백 보내기'에 입력한 내용은 보내기를 누를 때만 prompt2app.cn으로 전송됩니다.
- 인증 코드는 macOS 키체인 / Windows 자격 증명 관리자(서비스 이름 `com.prompt2app.100mail`)에만 저장되며, 데이터베이스나 로그에는 기록되지 않습니다.
- 계정을 삭제하면 해당 계정의 로컬 데이터와 시스템 키체인에 저장된 인증 코드도 함께 삭제됩니다.

## 개발

요구 사항: Rust(stable), Node.js 24, pnpm. macOS에서는 Xcode 명령줄 도구도 설치되어 있어야 합니다.

```bash
# Install frontend dependencies
cd apps/desktop && pnpm install

# Run Rust unit tests and integration tests (the integration tests include a fake IMAP/SMTP server)
cd ../.. && cargo test --workspace

# Preview the UI in a browser (uses built-in mock data, does not connect to a real mailbox)
cd apps/desktop && pnpm dev     # http://localhost:1430

# Start the desktop app (development mode)
cd apps/desktop && pnpm tauri dev

# Package the .app
cd apps/desktop && pnpm tauri build --bundles app

# Package the Windows installer: on Windows, run pnpm tauri build directly;
# on macOS, cross-compile (requires cargo-xwin, makensis and the x86_64-pc-windows-msvc target)
cd apps/desktop && ./scripts/build-windows.sh
```

프로젝트 구조:

```
crates/mail-core/        Pure Rust mail core (IMAP/SMTP, MIME, storage, sync engine), does not depend on Tauri
apps/desktop/src/        React frontend; api.ts is the only backend entry point, and mock.ts is used automatically in the browser
apps/desktop/src-tauri/  Tauri shell that exposes core commands to the frontend; authorization codes are stored in the keychain / Credential Manager
crates/mail-cli/         Command-line tool 100mail (lets AI agents view and send mail)
```

## 알려진 제한 사항

- Gmail을 제외하면 여전히 비밀번호(인증 코드)로 로그인합니다. Outlook / Microsoft 365의 OAuth 로그인은 아직 지원하지 않습니다.
- Gmail 원클릭 인증에는 직접 Google Client ID를 설정해야 합니다. 테스트 모드에서는 새로 고침 토큰이 7일 후 만료되어 다시 인증해야 합니다(위 참고).
- 화면 크기를 바꿔도 사이드바 너비와 목록 행 높이 등 일부 크기는 고정 픽셀 값으로 남아 있습니다. 극단적인 크기에서는 일부 위치에서 글자가 잘릴 수 있습니다.
- 본문 검색은 본문을 이미 내려받은 메일에만 적용됩니다. 열지 않은 메일은 제목과 발신자로 검색됩니다.
- 첨부 파일 캐시 폴더는 하루가 지난 경우에 한해 첨부 파일을 열 때 정리됩니다. 그 밖의 경우에는 자동으로 정리되지 않습니다.
- 로컬에 보관 폴더가 없으면 먼저 서버에 접속해 폴더를 만들어야 하므로, 처음 보관할 때는 몇 초 더 걸립니다.
- Windows 버전은 미리 보기 버전입니다. 설치 파일에 서명이 없고, 작업 표시줄의 읽지 않은 메일 수는 겹쳐진 아이콘(1–9, 9+)으로 표시되며, x64 설치 파일만 제공합니다. macOS는 Apple 실리콘 버전만 제공합니다.
- 차단 목록은 From, Sender, Reply-To 주소를 기준으로 일치 여부를 판단하므로, 정상적인 회신 주소를 잘못 차단할 수 있습니다. 잘못 차단된 메일은 설정의 차단 목록 탭에서 복구할 수 있습니다.

## 라이선스

[AGPL-3.0-only](LICENSE)
