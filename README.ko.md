<h2 align="center">
  csp — Code Search Please<br/>
  에이전트를 위한 빠르고 정확한 코드 검색<br/>
  <sub>grep+read 대비 약 98% 적은 토큰 사용</sub>
</h2>

<div align="center">
  <h2>
    <a href="https://www.npmjs.com/package/@pleaseai/csp"><img src="https://img.shields.io/npm/v/@pleaseai/csp?color=%23007ec6&label=npm" alt="npm version"></a>
    <a href="https://crates.io/crates/code-search-please"><img src="https://img.shields.io/crates/v/code-search-please?color=%23dea584&label=crates.io" alt="crates.io version"></a>
    <a href="https://codecov.io/gh/pleaseai/code-search"><img src="https://img.shields.io/codecov/c/github/pleaseai/code-search?label=coverage" alt="Coverage"></a>
    <a href="https://app.codspeed.io/pleaseai/code-search?utm_source=badge"><img src="https://img.shields.io/endpoint?url=https://app.codspeed.io/badge.json" alt="CodSpeed"/></a>
    <a href="https://sonarcloud.io/summary/new_code?id=pleaseai_code-search"><img src="https://sonarcloud.io/api/project_badges/measure?project=pleaseai_code-search&metric=alert_status" alt="Quality Gate Status"></a>
    <a href="https://socket.dev/npm/package/@pleaseai/csp"><img src="https://socket.dev/api/badge/npm/package/@pleaseai/csp" alt="Socket Badge"></a>
    <a href="https://socket.dev/cargo/package/code-search-please"><img src="https://socket.dev/api/badge/cargo/package/code-search-please" alt="Socket Badge"></a>
    <a href="https://github.com/pleaseai/code-search/blob/main/LICENSE">
      <img src="https://img.shields.io/badge/license-MIT-green" alt="License - MIT">
    </a>
  </h2>

[English](./README.md) | 한국어

[퀵스타트](#퀵스타트) •
[MCP 서버](#mcp-서버) •
[AGENTS.md](#agentsmd) •
[CLI](#cli) •
[동작 원리](#동작-원리)

</div>

> **Rust 포트.** `csp`는 Python으로 작성된 [MinishLab/semble](https://github.com/MinishLab/semble)의 Rust 포트입니다. 알고리즘과 설계의 모든 공로는 원저자에게 있습니다. Rust 바이너리는 Homebrew와 npm으로 배포되는 자체 완결형 실행 파일입니다(Homebrew 빌드는 런타임이 필요 없음).

`csp`는 에이전트를 위해 설계된 코드 검색 라이브러리입니다. 필요한 코드 스니펫을 즉시 반환하며, `grep` + `read` 조합 대비 약 **98% 적은 토큰**만 사용합니다. 전체 코드베이스의 인덱싱과 검색이 1초 이내에 끝나며, API 키, GPU, 외부 서비스 없이 CPU 위에서만 동작합니다. [MCP 서버](#mcp-서버)로 실행하거나 [AGENTS.md](#agentsmd) 안내로 셸에서 호출하면 Claude Code, Cursor, Codex, OpenCode 등 어떤 에이전트라도 임의의 리포지토리에 즉시 접근할 수 있습니다.

## 퀵스타트

에이전트는 `"인증은 어떻게 처리되나요?"` 같은 자연어로 `csp`에 질의하고, 관련 코드 스니펫만 받아봅니다. grep 하거나 전체 파일을 읽을 필요가 없습니다.

`csp`는 세 가지 보완적인 사용 방법을 제공합니다. 셋 다 함께 쓰는 것을 권장하지만, 필요에 따라 골라 쓰셔도 됩니다.

- **[MCP 서버](#mcp-서버)**: 에이전트가 호출할 수 있는 MCP 서버.
- **[AGENTS.md](#agentsmd)**: CLI 호출 지침을 담은 `AGENTS.md` 스니펫.
- **[서브 에이전트](#서브-에이전트-설정)**: 지원 하니스를 위한 전용 `csp-search` 서브 에이전트. `csp init --skill`로 `csp-search` [스킬](#스킬)을 설치할 수도 있습니다.

### MCP

`csp`를 MCP 네이티브 도구로 노출시켜 에이전트가 직접 호출하게 합니다. Claude Code에 다음과 같이 추가합니다.

```bash
claude mcp add csp -s user -- bunx @pleaseai/csp mcp
```

다른 하니스(Cursor, Codex, OpenCode 등)는 아래 [MCP 서버](#mcp-서버) 섹션을 참고하세요.

### 플러그인 (Claude Code & Codex)

`csp`를 설정하는 가장 빠른 방법은 플러그인입니다. `csp-search` 헬퍼를 등록하고, 원하면 MCP 서버도 함께 등록할 수 있습니다. Claude Code와 Codex 양쪽을 지원합니다.

Claude Code에서는 두 기능이 별도 플러그인으로 나뉘어 있어 MCP 서버를 빼고 설치할 수 있습니다.

```text
/plugin marketplace add pleaseai/claude-code-plugins
/plugin install csp@pleaseai       # csp-search 서브에이전트 + 스킬 (CLI)
/plugin install csp-mcp@pleaseai   # 선택: csp MCP 서버
```

Codex:

```bash
codex plugin marketplace add pleaseai/claude-code-plugins
codex plugin add csp@pleaseai
```

Claude Code에서 `csp`는 `csp` CLI를 호출하는 `csp-search` 서브에이전트와 스킬을 추가하고, `csp-mcp`는 `csp` MCP 서버(`search`, `find_related`, `def`, `neighbors`, `impact`)를 등록합니다. Codex 플러그인은 MCP 서버와 `csp-search` 스킬을 함께 번들합니다. 서버를 `bunx`로 실행하려면 `PATH`에 [Bun](https://bun.sh)이 있어야 합니다(헬퍼는 Homebrew로 설치한 `csp`로도 동작합니다). 자세한 내용은 [plugins/csp](plugins/csp/README.md)와 [plugins/csp-mcp](plugins/csp-mcp/README.md)를 참고하세요.

### AGENTS.md

에이전트의 컨텍스트에 `csp` 사용법을 추가해 언제 어떻게 CLI를 호출할지 알 수 있도록 합니다. 먼저 `csp` CLI를 설치한 뒤, 아래 스니펫을 `AGENTS.md` 또는 `CLAUDE.md`에 추가하세요.

```bash
# Homebrew (macOS / Linux) — Node/Bun 없이 동작하는 독립 실행 바이너리
brew install pleaseai/tap/csp

# 또는 독립 실행 바이너리를 직접 내려받기 (패키지 매니저 불필요)
curl -fsSL https://raw.githubusercontent.com/pleaseai/code-search/main/scripts/install.sh | bash

# 또는 JavaScript 패키지 매니저로 설치 (PATH에 Bun 또는 Node 22+ 필요)
bun add -g @pleaseai/csp     # bun으로 설치 (권장)
npm install -g @pleaseai/csp # 또는 npm
pnpm add -g @pleaseai/csp    # 또는 pnpm

# 또는 Cargo로 소스에서 설치 (standalone 바이너리를 로컬에서 컴파일)
cargo install code-search-please
```

> Homebrew formula는 독립 실행형 Rust 바이너리를 제공하므로(`cargo build --release`) 런타임에 Node/Bun이 필요 없습니다. 다만 tree-sitter 문법은 바이너리에 들어 있지 않습니다. glibc·macOS·Windows 빌드는 어떤 언어를 처음 청킹할 때 그 문법을 `tree-sitter-language-pack` GitHub 릴리스에서 내려받아 OS 캐시 디렉터리에 저장합니다(Linux는 `~/.cache`, macOS는 `~/Library/Caches`, Windows는 `%LOCALAPPDATA%` 아래의 `tree-sitter-language-pack/`). 오프라인이면 문법이 캐시되기 전까지 그 언어는 줄 단위 청킹으로 대체됩니다([ADR 0004](.please/docs/decisions/0004-rust-grammar-coverage-language-pack.md) 참고). 임베딩 모델과 Shimmer 모델도 내장되어 있지 않고 처음 쓸 때 Hugging Face Hub에서 내려받습니다(오프라인일 때의 동작은 [CLI](#cli) 참고). `install.sh` 스크립트는 플랫폼에 맞는 동일한 독립 실행 바이너리를 GitHub 릴리스에서 내려받아 체크섬을 검증한 뒤 `~/.local/bin`에 설치합니다(`CSP_INSTALL_DIR`로 경로 변경, `bash -s -- --version v0.1.7`로 버전 고정 가능). npm 패키지는 동일한 바이너리를 작은 Node 런처 뒤에 담아 배포하므로, `npm`/`bun`/`pnpm` 설치 경로는 `PATH`에 Bun 또는 Node 22+가 필요합니다. 인덱스는 `~/.csp/`에 캐시됩니다([ADR 0002](.please/docs/decisions/0002-index-storage-cache-model.md) 참고).

> **musl Linux 바이너리는 구문 단위로 청킹하는 언어가 더 적습니다.** `csp-linux-x64-musl`은 Alpine 같은 musl 배포판에서 `install.sh`와 npm이 고르는 바이너리이고, glibc가 오래되어 gnu 빌드를 실행할 수 없는 호스트(예: Ubuntu 22.04)에서도 쓸 수 있습니다. 이 바이너리는 완전 정적 링크라서 실행 중에 라이브러리를 불러올 수 없으므로, 문법 약 55개를 바이너리에 직접 넣었습니다. TypeScript/JavaScript, Python, Rust, Go, Java, Kotlin, C/C++, C#, Ruby, PHP, Swift 같은 주요 언어와 Markdown, YAML, JSON, TOML, HTML, CSS, Dockerfile, HCL입니다. 이 바이너리에서 그 밖의 언어는 경고를 출력하고 줄 단위 청킹으로 대체됩니다. 전체 목록은 [`scripts/build-musl.sh`](scripts/build-musl.sh)에 있습니다([ADR 0007](.please/docs/decisions/0007-static-grammars-in-musl-binary.md) 참고).

<details>
<summary>AGENTS.md / CLAUDE.md 스니펫</summary>

````markdown
## Code Search

코드를 grep 으로 찾기 전에 `csp search`를 사용하세요. 동작을 자연어로 설명하거나 심볼/식별자명을 입력하면 됩니다.

```bash
csp search "authentication flow" ./my-project --max-snippet-lines 10  # 처음 10줄만, 간결하게
csp search "saveCheckpoint" ./my-project                              # 전체 청크 콘텐츠
csp search "save model to disk" ./my-project --top-k 10               # 더 많은 결과
```

결과는 첫 실행 때 자동으로 캐시됩니다. 로컬 경로는 파일이 바뀌면 다시 인덱싱되지만, git URL 인덱스는 URL과 `--ref`를 키로 캐시되어 갱신되지 않으므로 원격의 새 커밋을 반영하려면 `csp clear index`를 실행하세요.

`--content docs`로 문서와 산문을, `--content config`로 yaml/toml 등 설정 파일을, `--content all`로 모두 검색할 수 있습니다.

```bash
csp search "deployment guide" ./my-project --content docs
csp search "database host port" ./my-project --content config
csp search "authentication" ./my-project --content all
```

`--max-snippet-lines N`으로 결과당 반환되는 코드를 제한할 수 있습니다. `10`은 시그니처+본문 앞부분 미리보기, `0`은 파일 경로와 라인 범위만 반환하며, 기본값은 전체 청크입니다. 파일을 열기 전 위치를 확인하는 데는 짧은 미리보기로 충분한 경우가 많아, 약간의 맥락을 토큰 절감과 맞바꿉니다.

```bash
csp search "authentication" ./my-project --max-snippet-lines 10
```

`csp search` 또는 `csp find-related`에 `--signals`를 붙이면 결과가 그 순위에 오른 이유를 볼 수 있습니다. 각 결과에 점수를 바꾼 순위 조정을 나열한 `signals` 목록이 추가됩니다(이름은 MCP 서버의 도구 항목에 있습니다). 기본값은 꺼짐이며 기본 출력은 달라지지 않고, 순위는 켜든 끄든 같습니다.

```bash
csp search "rerank_top_k" ./my-project --signals
```

`csp find-related`로 기존 위치와 비슷한 코드를 찾을 수 있습니다 (이전 검색 결과의 `file_path`와 `start_line`을 사용).

```bash
csp find-related src/auth.ts 42 ./my-project
```

질문이 의도를 설명하는 대신 심볼 이름을 짚을 때는 그래프 명령을 사용하세요. 이름은 정확히, 대소문자를 구분해 일치합니다.

```bash
csp def CspIndex ./my-project                                    # CspIndex가 어디에 정의되어 있는지
csp neighbors --name search ./my-project                         # 직접 호출자, 피호출자, 테스트 호출자, 파일 import와 importer
csp impact --file src/auth.ts --line 42 ./my-project --depth 2   # 무엇이 깨질 수 있는지: 간접 호출자, 테스트 호출자 표시
```

`neighbors`와 `impact`는 `--name`, 또는 이전 결과의 `--file`과 `--line`을 받습니다. `impact`는 `--depth`(기본 3)까지 호출자를 따라가고 `--min-confidence`(기본 0.8) 미만의 간선은 건너뜁니다. 간선은 타입 없이 이름으로 해석하므로 호출을 놓치거나 과하게 일치시킬 수 있고, 코드만 다룹니다. 의도에 관한 질문에는 `csp search`를 사용하세요.

`path`를 생략하면 현재 디렉터리를 사용합니다. git URL도 받습니다. 이 프로젝트가 형제 리포지토리에 정의된 서비스를 호출하는 경우처럼 관련 리포지토리를 함께 찾으려면 경로나 URL을 여러 개 넘기세요. 그러면 결과 경로 앞에 리포지토리 이름이 붙고, 출력에는 이름에서 위치로 가는 `repos` 맵이 들어갑니다.

```bash
csp search "invoice endpoint" ./service-a ../service-b
```

결과 파일을 열 때는 경로 앞의 이름을 `repos`에 있는 그 리포지토리 위치로 바꾸세요. 그 위치에서 `find-related`를 실행하려면 이름이 붙은 경로와 함께 같은 경로들을 넘기세요.

`csp`가 `$PATH`에 없다면 `bunx @pleaseai/csp`로 대체하세요.

### Workflow

1. `csp search`로 관련 청크를 찾기. 인덱스는 자동으로 빌드되고 캐시됩니다.
2. 질문이 심볼을 짚는다면 `csp def`로 정의 위치를, `csp neighbors`로 직접 호출자와 피호출자를, `csp impact`로 변경 시 깨질 수 있는 곳을 확인.
3. 문서는 `--content docs`, 설정 파일은 `--content config`, 전부는 `--content all`.
4. 반환된 `file_path`의 `start_line`으로 바로 이동하세요. `file_path`는 검색한 경로 기준의 상대 경로입니다(예: `./my-project/<file_path>`). git URL 결과는 로컬 체크아웃이 남지 않으므로 직접 클론하거나 원격에서 여세요. 같은 내용을 다시 검색하거나 grep 하지 마세요.
5. 유망한 결과의 `file_path`와 `start_line`으로 `csp find-related`를 사용해 비슷한 구현을 추가 탐색(선택).
6. 답이 의존하는 리포지토리나 형제 리포지토리에 있을 수 있다면, 관련 리포지토리 경로를 모두 한 번의 `csp search` 호출에 넘기기.
7. 리포지토리 전체에서 리터럴 문자열의 모든 출현 위치가 필요할 때만 grep 사용 (예: 이름이 바뀐 함수의 모든 호출처).
````

</details>

### 서브 에이전트

서브 에이전트를 지원하는 하니스에서는 `csp-search` 전용 서브 에이전트를 설치해 검색이 별도 컨텍스트에서 동작하도록 할 수 있습니다 (CLI 필요).

```bash
csp init   # Claude Code → .claude/agents/csp-search.md
```

다른 하니스(Cursor, Codex, OpenCode 등)는 아래 [서브 에이전트 설정](#서브-에이전트-설정) 섹션을 참고하세요.

<details>
<summary>csp 업데이트</summary>

```bash
bun update -g @pleaseai/csp     # bun
npm update -g @pleaseai/csp     # npm
pnpm update -g @pleaseai/csp    # pnpm
```

</details>

## 주요 기능

- **빠름**: 평균적인 리포지토리를 1초 이내에 인덱싱하고, 쿼리는 밀리초 단위로 응답합니다. 전부 CPU에서 동작합니다.
- **정확함**: 하이브리드 검색(밀집 임베딩 + 학습형 희소 검색)과 코드 인지형 리랭킹을 결합합니다.
- **토큰 효율적**: 관련 청크만 반환하므로 grep+read 대비 약 98% 적은 토큰을 사용합니다.
- **제로 셋업**: API 키, GPU, 외부 서비스 없이 CPU에서 동작합니다.
- **MCP 서버**: Claude Code, Cursor, Codex, OpenCode, VS Code 등 MCP 호환 에이전트와 함께 사용 가능합니다.
- **로컬 / 원격**: 로컬 경로 또는 git URL을 모두 받고, 여러 개를 넘겨 관련 리포지토리를 함께 검색할 수도 있습니다.
- **단일 바이너리**: 자체 완결형 [Rust](https://www.rust-lang.org/) 실행 파일 — Homebrew로는 런타임 없이 설치하거나, npm/bun/pnpm으로 설치(`PATH`에 Node 22+ 또는 Bun 필요).

## MCP 서버

`csp`는 MCP 서버로 동작할 수 있어 에이전트가 어떤 코드베이스든 직접 검색할 수 있습니다. 리포지토리는 필요할 때 클론되어 인덱싱됩니다. 서버는 세션 동안 인메모리 핫 캐시를 유지하며, CLI와 동일한 디스크 캐시 `~/.csp/index/`를 공유하므로 한 번 만든 인덱스는 양쪽에서 재사용됩니다. 로컬 경로는 파일 변경을 감시해 자동으로 재인덱싱하며, 디스크 캐시 재사용은 소스 콘텐츠 해시로 무효화됩니다.

### 설정

<details>
<summary>Claude Code</summary>

```bash
claude mcp add csp -s user -- bunx @pleaseai/csp mcp
```

</details>

<details>
<summary>Cursor</summary>

`~/.cursor/mcp.json` (또는 프로젝트 내 `.cursor/mcp.json`)에 추가:

```json
{
  "mcpServers": {
    "csp": {
      "command": "bunx",
      "args": ["@pleaseai/csp", "mcp"]
    }
  }
}
```

</details>

<details>
<summary>Codex</summary>

`~/.codex/config.toml`에 추가:

```toml
[mcp_servers.csp]
command = "bunx"
args = [
  "@pleaseai/csp",
  "mcp"
]
```

</details>

<details>
<summary>OpenCode</summary>

`~/.opencode/config.json`에 추가:

```json
{
  "mcp": {
    "csp": {
      "type": "local",
      "command": ["bunx", "@pleaseai/csp", "mcp"]
    }
  }
}
```

</details>

<details>
<summary>VS Code</summary>

프로젝트의 `.vscode/mcp.json` (또는 사용자 프로필의 `mcp.json`)에 추가:

```json
{
  "servers": {
    "csp": {
      "command": "bunx",
      "args": ["@pleaseai/csp", "mcp"]
    }
  }
}
```

</details>

<details>
<summary>GitHub Copilot CLI</summary>

`~/.copilot/mcp-config.json`에 추가:

```json
{
  "mcpServers": {
    "csp": {
      "command": "bunx",
      "args": ["@pleaseai/csp", "mcp"]
    }
  }
}
```

</details>

<details>
<summary>Windsurf</summary>

`~/.codeium/windsurf/mcp_config.json`에 추가:

```json
{
  "mcpServers": {
    "csp": {
      "command": "bunx",
      "args": ["@pleaseai/csp", "mcp"]
    }
  }
}
```

</details>

<details>
<summary>Gemini CLI</summary>

`~/.gemini/settings.json`에 추가:

```json
{
  "mcpServers": {
    "csp": {
      "command": "bunx",
      "args": ["@pleaseai/csp", "mcp"]
    }
  }
}
```

</details>

<details>
<summary>Zed</summary>

`~/.config/zed/settings.json` (또는 프로젝트 내 `.zed/settings.json`)에 추가:

```json
{
  "context_servers": {
    "csp": {
      "command": "bunx",
      "args": ["@pleaseai/csp", "mcp"]
    }
  }
}
```

</details>

### 도구

| 도구 | 설명 |
|------|------|
| `search` | 자연어 또는 코드 쿼리로 코드베이스를 검색. `repo`는 로컬 디렉터리 경로 또는 https:// git URL이며, 목록으로 넘기면 여러 리포지토리를 함께 검색. |
| `find_related` | 파일 경로와 라인 번호를 받아, 해당 위치의 코드와 의미적으로 유사한 청크를 반환. |
| `def` | 심볼 이름(정확히 일치, 대소문자 구분)의 모든 정의를 파일, 라인, 종류와 함께 반환. `name`을 받음. |
| `neighbors` | 심볼 하나의 직접 호출자, 피호출자, 테스트 호출자, 파일 import를 반환. `name` 또는 `file_path`와 `line`을 받고, `limit`은 선택. |
| `impact` | 심볼 하나의 간접 호출자를 가까운 순으로 반환하며 각 항목에 테스트 여부를 표시. `name` 또는 `file_path`와 `line`을 받고, `depth`, `min_confidence`, `limit`은 선택. |

`repo`를 목록으로 넘기면 여러 리포지토리를 하나의 코퍼스로 검색합니다. 리포지토리마다 따로 인덱싱·캐시하고, 가장 최근에 합친 인덱스는 그 안의 인덱스가 다시 빌드되거나 캐시에서 빠질 때까지 재사용합니다. 로컬 경로는 파일이 바뀌면 다시 빌드하지만, git URL은 다시 가져오지 않습니다. 결과 경로 앞에는 리포지토리 이름이 붙고(`service-b/src/invoices.ts`), 출력에는 이름에서 절대 경로나 URL로 가는 `repos` 맵이 들어갑니다. `find_related`에는 같은 목록과 이름이 붙은 경로를 넘기세요. 중복 항목은 무시하며 같은 리포지토리를 다르게 쓴 경우(`./r`와 `r/`, 끝의 `/`나 `.git` 유무만 다른 git URL)도 중복으로 봅니다. 빈 목록은 오류입니다. 서버의 `--ref`는 `repo`를 생략했을 때만 적용되므로 목록 항목에는 적용되지 않습니다.

`search`와 `find_related`는 결과당 반환 코드를 제한하는 `max_snippet_lines`를 받습니다. 기본값은 `10`으로, 시그니처+본문 앞부분 미리보기라 에이전트가 위치를 싸게 확인한 뒤 전체 맥락은 파일로 이동해 봅니다. 위치만 필요하면 `0`, 미리보기로 부족하면 `null`로 전체 청크를 받습니다.

각 결과에는 `file_path`, `start_line`, `end_line`, `score`가 들어 있고, `max_snippet_lines`가 `0`이 아니면 `content`도 함께 옵니다. 신뢰도 0.8 이상인 호출 그래프 간선을 따라 어떤 테스트가 그 결과에 닿으면 `covering_test`도 붙습니다. 결과의 함수를 직접, 또는 다른 함수 하나를 거쳐 호출하는 그런 테스트 중 가장 가까운 것의 `file_path`, `start_line`, `end_line`입니다. 그렇게 닿는 테스트가 없으면 이 키는 아예 빠지고, 테스트 파일 안에 있는 결과에는 붙지 않습니다. 순위에는 영향을 주지 않습니다.

`search`나 `find_related`에 `signals: true`를 넘기면 결과가 그 순위에 오른 이유를 알려 줍니다. 각 결과에는 `covering_test` 뒤에, 점수를 바꾼 순위 조정이 파이프라인 순서대로 나열된 `signals` 목록이 붙습니다. 기본값은 꺼짐이며 기본 출력은 달라지지 않고, 순위는 켜든 끄든 같습니다. 벤치마크의 `search` 쿼리(`top_k` 10, 전체 코드)에서는 쿼리당 토큰이 평균 약 89개 늘었습니다. `find_related`는 순위 조정을 하지 않으므로 `signals`를 켜도 각 결과에 빈 목록이 붙습니다.

| 신호 | 의미 |
|------|------|
| `file_coherence` | 청크가 해당 파일에서 점수가 가장 높은 후보여서 파일 일관성 부스트를 받았습니다. 부스트는 파일 전체가 얼마나 강하게 일치했는지에 비례합니다. |
| `definition` | 청크가 쿼리에 나온 심볼을 정의합니다. |
| `stem_match` | 파일 이름(stem)이나 바로 위 디렉터리 이름이 쿼리 단어와 일치합니다. |
| `embedded_symbol` | 쿼리 문장에 들어 있는 심볼이 청크에서 정의됩니다. |
| `test_file_penalty` | 청크가 테스트 파일이나 테스트 디렉터리에 있어 점수가 낮아졌습니다. |
| `reexport_penalty` | 청크가 재수출 파일(`__init__.py`나 `package-info.java`)에 있어 점수가 낮아졌습니다. |
| `compat_example_penalty` | 청크가 compat 또는 examples 디렉터리에 있어 점수가 낮아졌습니다. |
| `declaration_file_penalty` | 청크가 `.d.ts` 선언 파일에 있어 점수가 낮아졌습니다. |
| `file_saturation_decay` | 같은 파일의 앞선 결과가 이미 있어 이 결과의 점수가 감쇠되었습니다. |

`file_coherence`는 대부분의 결과에 나타나므로 그것만으로는 정보가 적습니다. 경로 페널티는 쿼리에서 희소(sparse) 검색이 기여할 때만 적용되며, 그때만 나타납니다. `find_related`는 순위 조정을 실행하지 않으므로 `signals: true`여도 각 결과는 `[]`를 가집니다.

또한 모든 도구가 호출 단위로 검색 대상을 고르는 `content`(`code`, `docs`, `config`, `all`)를 받습니다. 예를 들어 서버가 코드만 인덱싱하는 저장소에서 가이드 문서를 찾고 싶다면 `content: "docs"`를 넘기면 됩니다. 생략하면 아래의 서버 설정 값을 따르며, 서로 다른 `content` 선택은 세션 안에서 각각 별도로 인덱싱·캐시됩니다.

기본적으로 MCP 서버는 코드 파일만 인덱싱합니다. 문서/설정/전체를 함께 인덱싱하려면 명령에 `--content docs`, `--content config`, `--content all` 또는 조합(예: `--content code docs`)을 추가하세요. 예를 들어 Claude Code에서는 `claude mcp add csp -s user -- bunx @pleaseai/csp mcp --content all`.

#### 그래프 도구

`def`, `neighbors`, `impact`는 `csp`가 코드를 인덱싱하면서 만든 호출 그래프를 읽습니다. `search`처럼 `repo`와 `content`를 받고 같은 인덱스 캐시를 쓰므로 다시 빌드할 필요가 없습니다. repo를 여러 개 주면 `search`처럼 출력에 접두사별 소스를 담은 `repos` 맵이 포함됩니다. 호출 그래프 쿼리가 있는 언어의 파일만 그래프 정보를 가지며, 줄 단위로 청킹한 파일과 그 밖의 언어에는 없습니다. 그러니 이런 파일에서 결과가 비어 있어도 호출이 없다는 뜻은 아닙니다.

- **대상.** `neighbors`와 `impact`는 `name`, 또는 `file_path`와 `line` 중 하나만 받으며 둘을 함께 쓸 수 없습니다. 이름은 정확히, 대소문자를 구분해 일치합니다. 라인은 그 라인을 정의 범위로 가진 가장 안쪽 심볼을 고르므로, 메서드 안의 라인은 클래스가 아니라 메서드를 가리킵니다. 두 형태 중 어느 쪽도 아니거나 섞어 쓰면 `Pass either name, or file_path and line.` 메시지를 돌려줍니다.
- **정의가 여럿일 때.** 이름에 정의가 둘 이상이면 정의마다 그룹 하나를 반환하고, 각 그룹이 자기 결과를 가집니다.
- **`neighbors`**는 `callers`(테스트 제외), `callees`, `tests`(테스트 호출자), 그리고 그 파일의 `imports`와 `imported_by` 경로를 반환합니다. 호출 항목마다 위치, `call_line`, `call_lines`, `confidence`가 있습니다. `call_lines`는 그 호출자가 같은 대상을 부른 모든 줄을 오름차순으로 담고, `call_line`은 그중 첫 줄입니다. 파일 최상위에서 일어난 호출은 `name`과 `kind`가 null입니다. 목록은 각각 최대 `limit`개(기본 50)이고, 잘린 목록은 `omitted` 객체에 빠진 개수를 알려줍니다.
- **`impact`**는 간접 호출자를 너비 우선으로 나열합니다. 호출자마다 가장 짧은 `distance`에서 한 번만 나오며, 그 호출자에 닿은 간선의 `confidence`, `test` 플래그, 그리고 호출 대상 심볼인 `via`가 붙습니다. `min_confidence`(0~1, 기본 0.8) 이상인 간선만 `depth`(1~10, 기본 3)단계까지 따라가고, 가까운 호출자부터 `limit`개(기본 50)를 보여 주며 나머지는 `omitted`에 셉니다. 파일 최상위 호출자는 목록에는 나오지만 더 따라가지 않습니다. 모호한 이름 일치(후보가 k개면 1/k)를 포함하려면 `min_confidence`를 낮추세요.
- **순서.** 항목은 거리, 경로, 라인, 이름 순으로 정렬되므로 같은 인덱스에 두 번 호출해도 결과가 같습니다.
- **일치하는 게 없어도 오류가 아닙니다.** 모르는 이름이나 어떤 심볼에도 속하지 않는 라인은 `message`가 붙은 빈 결과를 돌려줍니다. 심볼에 속하지 않는 라인이면 `neighbors`는 `file` 객체에 그 파일의 import를 그대로 담아 줍니다. 깊이, 신뢰도, 한도가 범위를 벗어나면 허용 범위를 알려 주는 메시지와 함께 거부됩니다.
- **여러 리포지토리.** 경로에는 리포지토리 이름이 붙고, 간선은 리포지토리를 넘나들지 않습니다.

간선은 타입 정보 없이 이름으로 해석하므로 동적 호출을 놓치거나 흔한 이름을 의도보다 넓게 일치시킬 수 있습니다. 이 도구들은 코드만 다루며, bash, haskell, php, zig에는 심볼이 없습니다. 검색 순위에는 영향을 주지 않습니다.

예를 들어 `{"name": "authenticate", "depth": 2}`로 `impact`를 호출하면 다음을 반환합니다.

```json
{
  "target": { "name": "authenticate" },
  "depth": 2,
  "min_confidence": 0.8,
  "limit": 50,
  "groups": [
    {
      "definition": {
        "name": "authenticate",
        "kind": "function",
        "file_path": "src/auth.ts",
        "line": 12,
        "start_line": 12,
        "end_line": 30
      },
      "callers": [
        {
          "name": "login",
          "kind": "function",
          "file_path": "src/routes.ts",
          "line": 8,
          "start_line": 8,
          "end_line": 20,
          "call_line": 11,
          "call_lines": [11, 14],
          "confidence": 1.0,
          "distance": 1,
          "test": false,
          "via": { "name": "authenticate", "file_path": "src/auth.ts", "line": 12 }
        },
        {
          "name": "loginTest",
          "kind": "function",
          "file_path": "tests/routes.test.ts",
          "line": 4,
          "start_line": 4,
          "end_line": 9,
          "call_line": 6,
          "call_lines": [6],
          "confidence": 1.0,
          "distance": 2,
          "test": true,
          "via": { "name": "login", "file_path": "src/routes.ts", "line": 8 }
        }
      ]
    }
  ]
}
```

### 공유 서버 (HTTP)

`csp mcp`는 기본적으로 stdio로 MCP를 주고받기 때문에 에이전트 세션마다 서버가 하나씩 뜹니다. 여러 에이전트가 서버 하나를 같이 쓰게 하려면 streamable HTTP로 실행하세요.

```bash
export CSP_MCP_TOKEN=$(openssl rand -hex 32)
csp mcp --http              # http://127.0.0.1:8000/mcp 에서 서비스
csp mcp --http --port 9000  # 다른 포트 사용
```

이렇게 하면 모든 클라이언트가 한 프로세스를 공유합니다. 임베딩 모델도 한 번만 올라가고 인덱스 캐시도 메모리에 하나만 있어서, 한 에이전트가 인덱싱한 저장소를 다음 에이전트가 바로 씁니다. 각 에이전트에는 URL과 토큰을 등록하면 됩니다. 서버는 포그라운드에서 계속 실행되므로, 클라이언트 등록은 같은 `CSP_MCP_TOKEN`을 export한 다른 터미널에서 하세요. Claude Code라면:

```bash
claude mcp add --transport http csp http://127.0.0.1:8000/mcp \
  --header "Authorization: Bearer $CSP_MCP_TOKEN"
```

모든 요청에는 `Authorization: Bearer <token>` 헤더가 있어야 하고, 없거나 틀리면 `401`을 돌려줍니다. 토큰은 서버를 띄우기 전에 `CSP_MCP_TOKEN` 환경 변수로 정해 두세요(예: `export CSP_MCP_TOKEN=$(openssl rand -hex 32)`). 이 변수와 아래의 `CSP_MCP_TOKEN_FILE`을 모두 비워 두면 서버가 시작할 때마다 무작위 토큰을 만들어 stderr에 출력하므로, 재시작할 때마다 클라이언트 설정을 바꿔야 합니다. 서버가 토큰(또는 아래에서 설명할 토큰 파일 경로)을 플래그가 아니라 환경 변수로 받는 이유는, 서버의 명령줄을 통해 토큰이 다른 사용자의 프로세스 목록에 노출되지 않게 하기 위해서입니다. 다만 아래처럼 `--header`로 클라이언트를 등록하면 잠깐 실행되는 `claude mcp add` 명령줄에는 토큰이 드러납니다. 여러 사람이 쓰는 머신이라면 클라이언트 설정 파일에 헤더를 직접 넣으세요.

서버를 재시작하지 않고 토큰을 바꾸려면(재시작하면 메모리에 올라간 모델과 인덱스 캐시를 잃습니다) 토큰을 파일에 넣고, `CSP_MCP_TOKEN` 대신 `CSP_MCP_TOKEN_FILE`에 그 파일 경로를 지정하세요. 두 변수를 함께 설정하면 오류입니다. 서버는 시작할 때 파일을 읽고(파일이 없거나 비어 있으면 오류), 이후에는 요청이 올 때마다 파일이 바뀌었는지 확인해 다시 읽습니다. 시그널을 보내거나 재시작할 필요가 없습니다. 서버가 반쯤 쓰인 파일을 읽지 않도록, 새 토큰은 같은 디렉터리의 임시 파일에 먼저 쓴 다음 원래 파일 이름으로 rename 하세요.

```bash
mkdir -p ~/.csp
# umask는 새로 만드는 파일에만 적용되므로(기존 파일에 리다이렉트하면 권한이 그대로) 먼저 지웁니다.
rm -f ~/.csp/mcp-token && (umask 077 && openssl rand -hex 32 > ~/.csp/mcp-token)
unset CSP_MCP_TOKEN   # 두 변수를 함께 설정하면 오류
CSP_MCP_TOKEN_FILE=~/.csp/mcp-token csp mcp --http

# 클라이언트 등록: 토큰은 파일에서 읽어 넘깁니다.
claude mcp add --transport http csp http://127.0.0.1:8000/mcp \
  --header "Authorization: Bearer $(cat ~/.csp/mcp-token)"

# 교체: 권한이 제한된 새 파일을 쓴 뒤 기존 파일 위로 rename
rm -f ~/.csp/mcp-token.new && (umask 077 && openssl rand -hex 32 > ~/.csp/mcp-token.new) \
  && mv ~/.csp/mcp-token.new ~/.csp/mcp-token
```

이전 토큰과 새 토큰을 함께 받아 주는 유예 기간은 없습니다. 교체 직후 요청부터 이전 토큰은 `401`을 받으므로, 교체하자마자 클라이언트의 `Authorization` 헤더도 바꿔 주세요. 파일을 다시 읽다가 실패하거나 파일이 비어 있으면, 서버는 경고를 남기고 마지막으로 읽은 정상 토큰을 계속 씁니다.

서버는 `127.0.0.1`에만 바인딩하고, `Host` 헤더가 루프백 이름이 아닌 요청은 거부하므로 다른 머신에서는 접근할 수 없습니다. 같은 머신의 다른 계정은 루프백에 접근할 수 있으니, 이들은 토큰으로 막습니다. `--port`(기본값 `8000`)는 `--http`와 함께일 때만 쓸 수 있습니다. `--content`, `--ref`, 기본 `path`는 stdio와 똑같이 동작합니다. 서버는 Ctrl-C나 SIGTERM으로 종료합니다.

## 서브 에이전트 설정

Claude Code, Gemini CLI, Cursor, OpenCode, GitHub Copilot CLI, Kiro, Antigravity, Command Code, Pi, Reasonix, Grok Build, Qwen Code, Kilo Code는 모두 전용 `csp` 검색 서브 에이전트를 지원합니다. 프로젝트 루트에서 `csp init`을 한 번 실행하세요.

```bash
csp init                      # Claude Code  → .claude/agents/csp-search.md
csp init --agent gemini       # Gemini CLI   → .gemini/agents/csp-search.md
csp init --agent cursor       # Cursor       → .cursor/agents/csp-search.md
csp init --agent opencode     # OpenCode     → .opencode/agents/csp-search.md
csp init --agent copilot      # Copilot CLI  → .github/agents/csp-search.md
csp init --agent kiro         # Kiro         → .kiro/agents/csp-search.md
csp init --agent antigravity  # Antigravity  → .antigravity/agents/csp-search.md
csp init --agent commandcode  # Command Code → .commandcode/agents/csp-search.md
csp init --agent pi           # Pi           → .pi/agents/csp-search.md
csp init --agent reasonix     # Reasonix     → .reasonix/agents/csp-search.md
csp init --agent grok         # Grok Build   → .grok/agents/csp-search.md
csp init --agent qwen         # Qwen Code    → .qwen/agents/csp-search.md
csp init --agent kilo         # Kilo Code    → .kilo/agents/csp-search.md
```

`csp`가 `$PATH`에 없다면 명령 앞에 `bunx @pleaseai/csp`를 붙이세요.

### 스킬

[Agent Skills](https://agentskills.io)를 지원하는 에이전트라면 서브 에이전트 대신 `csp init --skill`로 `csp-search` 스킬을 설치할 수 있습니다. [플러그인](#플러그인-claude-code--codex)에 들어 있는 것과 같은 `SKILL.md`입니다.

```bash
csp init --skill                 # → .agents/skills/csp-search/SKILL.md
csp init --skill --agent claude  # → .agents/skills/csp-search/SKILL.md, .claude/skills/csp-search/SKILL.md
```

`.agents/skills/`는 Codex, Cursor, Gemini CLI, GitHub Copilot, OpenCode, Pi가 함께 읽는 스킬 디렉터리입니다. Claude Code는 `.claude/skills/`를 읽기 때문에 `--agent claude`를 주면 두 곳에 모두 씁니다. 다른 `--agent` 값은 `.agents/skills/` 외에 따로 쓰는 파일이 없습니다. 쓴 경로는 한 줄에 하나씩 출력합니다. 이미 파일이 있으면 `--force` 없이는 덮어쓰지 않으며, 쓰기 전에 모든 대상을 먼저 확인하므로 거부될 때는 아무 파일도 쓰지 않습니다.

#### 사용자 단위 설치

`--global`을 주면 같은 파일을 프로젝트가 아니라 홈 디렉터리 아래에 씁니다. 한 번 설치하면 모든 리포지토리에서 쓸 수 있습니다.

```bash
csp init --skill --global                 # → ~/.agents/skills/csp-search/SKILL.md
csp init --skill --global --agent claude  # → ~/.agents/skills/csp-search/SKILL.md, ~/.claude/skills/csp-search/SKILL.md
```

쓴 파일은 절대 경로로 출력하고, `--force` 규칙도 같습니다. `~/.agents/skills/`는 여러 에이전트가 함께 쓰는 디렉터리입니다. 이 디렉터리를 읽는 에이전트는 모두 스킬을 쓰게 되고, `~/.agents/skills/csp-search/`를 지우면 모든 에이전트에서 함께 사라집니다.

#### 지침 파일 포인터

에이전트는 스킬을 스스로 불러오는 일이 드뭅니다. `--pointer`를 주면 에이전트 지침 파일에 스킬을 가리키는 한 줄을 마커로 감싸 넣습니다.

```markdown
<!-- CSP_START -->
Use the `csp-search` skill for code search instead of Grep or Glob.
<!-- CSP_END -->
```

```bash
csp init --skill --pointer                          # → AGENTS.md
csp init --skill --pointer --agent claude           # → AGENTS.md, CLAUDE.md
csp init --skill --global --pointer --agent claude  # → ~/.claude/CLAUDE.md
```

`--global`이 없으면 프로젝트의 `AGENTS.md`에, `--agent claude`면 `CLAUDE.md`에도 넣습니다. `--global`을 주면 에이전트마다 다른 사용자 단위 지침 파일에 넣기 때문에 `--agent`가 꼭 필요합니다.

| `--agent` | 사용자 단위 지침 파일 |
| --- | --- |
| `claude` | `~/.claude/CLAUDE.md` |
| `gemini`, `antigravity` | `~/.gemini/GEMINI.md` |
| `opencode` | `$XDG_CONFIG_HOME/opencode/AGENTS.md` (기본값 `~/.config/opencode/AGENTS.md`) |
| `kiro` | `~/.kiro/steering/csp.md` |
| `commandcode` | `~/.commandcode/AGENTS.md` |
| `reasonix` | `~/.config/reasonix/REASONIX.md` |
| `grok` | `~/.grok/AGENTS.md` |
| `qwen` | `~/.qwen/QWEN.md` |
| `kilo` | `$XDG_CONFIG_HOME/kilo/AGENTS.md` (기본값 `~/.config/kilo/AGENTS.md`) |

Cursor, GitHub Copilot, Pi는 사용자 단위 지침 파일이 없어서 `--global --pointer`를 주면 오류로 끝납니다. 파일이 없으면 새로 만들고, 있으면 블록을 끝에 덧붙입니다. 다시 실행해도 블록은 하나만 남고, 마커 바깥의 내용은 건드리지 않습니다. 마커 사이에 포인터가 아닌 다른 내용이 있으면 경고만 하고 파일은 그대로 둡니다. 포인터 블록 자체는 `--force`가 필요 없지만, 스킬 파일이 이미 있으면 명령 전체가 거부되므로 기존 설치에 포인터만 더하려면 `--force`를 함께 주세요. 지우려면 `<!-- CSP_START -->`부터 `<!-- CSP_END -->`까지 줄을 삭제하세요.

## CLI

`csp`는 독립 실행형 CLI로도 제공됩니다. 스크립트나 MCP 세션 없이 검색 결과를 받고 싶을 때 유용합니다.

```bash
# 로컬 리포지토리 검색
csp search "authentication flow" ./my-project

# 반복 검색을 빠르게 하려면 먼저 인덱싱 (--index는 아래 모든 명령과 호환)
csp index ./my-project -o my-index
csp search "authentication flow" --index my-index

# 원격 리포지토리 검색 (필요할 때 클론)
csp search "save model to disk" https://github.com/MinishLab/model2vec

# 여러 리포지토리를 한 번에 검색 (결과 경로 앞에 리포지토리 이름이 붙음)
csp search "invoice endpoint" ./service-a ./service-b

# 결과 개수 제한
csp search "save model to disk" ./my-project --top-k 10

# 코드 대신 docs/config/전체 검색
csp search "deployment guide" ./my-project --content docs   # 또는 config, all

# 특정 위치와 비슷한 코드 찾기
csp find-related src/auth.ts 42 ./my-project

# 이름이 어디에 정의되어 있는지
csp def authenticate ./my-project

# 심볼의 직접 호출자, 피호출자, 테스트, import (이름 또는 파일과 라인으로 지정)
csp neighbors --name authenticate ./my-project
csp neighbors --file src/auth.ts --line 42 ./my-project --limit 20

# 심볼이 바뀔 때 깨질 수 있는 간접 호출자
csp impact --name authenticate ./my-project --depth 2 --min-confidence 0.5
```

`--content`는 `code` (기본), `docs`, `config`, `all`을 받습니다. `path`를 생략하면 현재 디렉터리를 사용합니다. git URL도 받습니다. `csp`가 `$PATH`에 없다면 `bunx @pleaseai/csp`로 대체하세요.

`csp search`와 `csp find-related`는 MCP 도구와 같은 결과 필드를 JSON으로 출력합니다. 테스트가 닿는 결과에는 `covering_test`도 포함됩니다([도구](#도구) 참고). `--signals`를 붙이면 `signals` 목록도 포함됩니다.

`csp def`, `csp neighbors`, `csp impact`는 같은 이름의 MCP 도구와 바이트까지 똑같이 보기 좋게 정렬한 JSON을 출력하므로, [그래프 도구](#그래프-도구)의 예시가 둘 다에 적용됩니다. `find-related`처럼 `--content`, `--index`, `--ref`를 받고, 경로를 여러 개 넘기면 같은 방식으로 하나의 코퍼스로 합칩니다. `neighbors`와 `impact`에는 `--name`, 또는 `--file`과 `--line`이 필요하고, `impact`는 `--depth`(1~10), `--min-confidence`(0~1), `--limit`도 받습니다. 깊이가 범위를 벗어나는 것처럼 잘못된 요청이면 CLI는 메시지를 stderr에 출력합니다. `--depth`가 범위를 벗어나는 것 같은 라이브러리 검증 실패는 종료 코드 1로, `--file`만 주고 `--line`을 빼는 것 같은 인자 파싱 오류는 종료 코드 2로 끝납니다. 경로를 여러 개 주면 `search`처럼 출력에 접두사별 소스를 담은 `repos` 맵이 포함됩니다. 일치하는 이름이나 라인이 없는 것은 오류가 아니며, `message`가 붙은 빈 결과를 출력합니다.

예를 들어 `csp def authenticate ./my-project`는 다음을 출력합니다.

```json
{
  "name": "authenticate",
  "definitions": [
    {
      "name": "authenticate",
      "kind": "function",
      "file_path": "src/auth.ts",
      "line": 12,
      "start_line": 12,
      "end_line": 30
    }
  ]
}
```

경로나 URL을 여러 개 넘기면 하나의 코퍼스로 검색하므로, A 리포지토리에서 던진 쿼리로 B 리포지토리에 정의된 엔드포인트를 찾을 수 있습니다. 인덱스는 리포지토리마다 따로 캐시하고 검색할 때 합치며, 합친 인덱스는 저장하지 않습니다. 결과 경로 앞에는 리포지토리 이름이 붙고(`service-b/src/invoices.ts`, 이름이 겹치면 `service-b-2`), 출력에는 이름에서 절대 경로나 URL로 가는 `repos` 맵이 들어갑니다. 알려진 위치에서 출발해 모든 리포지토리를 검색하려면 이름이 붙은 경로와 함께 같은 경로들을 `find-related`에 넘기세요(`csp find-related service-b/src/invoices.ts 12 ./service-a ./service-b`). 같은 리포지토리를 다르게 쓴 경로(`./r`와 `r/`, 끝의 `/`나 `.git` 유무만 다른 git URL)는 처음 쓴 표기로 한 번만 검색합니다. `--index`와 `--ref`는 각각 소스 하나만 가리키므로, 경로 여러 개와 함께 쓰면 오류입니다.

`csp search`나 `csp find-related`를 `--index` 없이 실행하면, `csp`는 소스와 콘텐츠 선택을 키로 하여 글로벌 캐시 `~/.csp/index/`에 자동으로 인덱싱·캐시합니다. 다음 실행 때 캐시를 재사용하며, 소스 파일이 바뀌면 콘텐츠 해시로 자동 무효화되므로 수동으로 다시 인덱싱할 필요가 없습니다. 무효화된 캐시는 증분으로 다시 만들어집니다. 내용이 바뀐 파일만 다시 청킹·임베딩하고, 바뀌지 않은 파일은 기존 청크·벡터·희소 포스팅을 그대로 유지합니다. 청킹 방식(청커나 tree-sitter 문법)이 달라지는 업그레이드 뒤에는 캐시 전체를 다시 만들고, 문법을 불러올 수 없어서(예: 문법을 내려받기 전 오프라인 상태) 줄 단위로 나눴던 파일은 그 문법을 불러올 수 있게 되면 다시 청킹합니다. 정적 musl 바이너리에서는 바이너리에 포함된 문법만 불러올 수 있으므로, 내려받은 문법은 여기에 해당하지 않습니다. `--index <경로>`를 지정하면 그 경로를 그대로 사용하고 자동 캐시를 우회합니다. `csp index -o <경로>`는 명시적 영속화 전용(`-o` 필수)이며 자동 캐시와는 독립적입니다. 같은 `<경로>`로 다시 실행하면 그곳에 있는 인덱스를 바탕으로, 위에서 설명한 자동 캐시와 같은 규칙에 따라 증분으로 다시 만듭니다. 그 인덱스를 만들 때와 모델, 검색기, 청커, `--content` 선택 중 하나라도 다르면 전체를 다시 만들고, git URL 소스는 항상 처음부터 만듭니다.

인덱스를 가볍게 유지하기 위해 1 MB보다 큰 파일은 인덱싱에서 제외됩니다. 제외된 파일은 인덱싱 시점에 stderr 경고로 앞쪽 몇 개의 경로와 함께 보고됩니다. 생성된 대용량 문서나 수집 문서를 다뤄야 한다면 `CSP_MAX_FILE_BYTES` 환경 변수(바이트 단위)로 이 한도를 올리거나 내릴 수 있습니다. 값이 잘못됐거나 0 이하이면 경고 후 기본값 1 MB로 돌아갑니다.

인덱싱 중 파일 읽기, 해시 계산, 청킹, 토큰화는 병렬로 처리되며, 기본적으로 CPU 하나당 워커 하나를 씁니다. 워커 수를 바꾸려면 `CSP_INDEX_WORKERS`에 양의 정수를 지정하세요. `CSP_INDEX_WORKERS=1`로 두면 순차적으로 인덱싱합니다. 워커 수와 상관없이 만들어지는 인덱스는 같습니다.

어휘 매칭에는 [Shimmer](https://huggingface.co/minishlab/shimmer) 학습형 희소(learned sparse) 모델을 씁니다. 이 모델은 Hugging Face Hub에서 한 번 내려받은 뒤 임베딩 모델처럼 캐시됩니다. 다른 Shimmer 모델을 쓰려면 `CSP_SPARSE_MODEL_NAME`에 Hub ID나 로컬 모델 디렉터리를 지정하세요. 첫 실행 때 오프라인이라 모델을 불러오지 못하는 경우처럼 인덱스를 만들 때 모델을 쓸 수 없으면, `csp`는 경고를 출력하고 어휘 매칭을 BM25로 대신합니다. 이렇게 만든 자동 캐시 인덱스는 이후 모델을 쓸 수 있게 된 실행에서 Shimmer로 다시 만들어집니다. `csp index -o`로 저장한 인덱스는 만들 때 쓴 검색기를 그대로 유지합니다. Shimmer 인덱스를 `--index`로 불러오려면 그 모델이 있어야 하고 없으면 실패하며, BM25 인덱스는 다시 만들기 전까지 BM25로 남습니다.

임베딩 모델도 같은 방식으로 대체됩니다. 모델을 불러오지 못하면 `csp`는 경고를 출력하고 결정적(deterministic) 스텁으로 임베딩하며, 이렇게 만든 자동 캐시 인덱스는 실제 모델을 불러온 뒤 그 모델로 다시 만들어집니다. 모델 로드에 실패하면 5분 뒤에 다시 시도하므로, 오래 실행 중인 `csp mcp`도 대체 모델로 만든 인덱스를 모델이 로드되면 재시작이나 소스 변경 없이 다시 만듭니다. `csp index -o`로 저장한 인덱스에는 어떤 임베더로 만들었는지가 기록되고, `--index`로 불러올 때 쿼리 모델의 종류가 다르면 실패합니다(실제 모델을 불러온 뒤의 스텁 인덱스, 또는 오프라인 상태의 실제 모델 인덱스). 오류 메시지에 두 임베더가 모두 나오며, `csp index`로 인덱스를 다시 만들라고 안내합니다.

<details>
<summary>인덱싱 대상 확장자 보기</summary>

`csp file-types`는 콘텐츠 유형별로 `csp`가 인덱싱하는 파일 확장자를 JSON으로 출력합니다. 특정 `--content`에서 어떤 파일이 왜 인덱싱되었는지, 또는 왜 빠졌는지 확인할 때 쓰세요.

```bash
csp file-types                        # {"code": [...], "docs": [...], "config": [...]}
csp file-types --content docs         # {"docs": [...]}
csp file-types --content code config  # {"code": [...], "config": [...]}
```

`--content`에는 `search`, `index`와 같은 값을 쓰지만 기본값은 `all`입니다. 키는 소문자 콘텐츠 유형 이름이고, 각 목록에는 그 유형의 확장자가 앞에 점이 붙은 형태(`".rs"`)로 들어 있습니다. 인덱서가 파일을 고를 때 쓰는 목록과 같습니다.

</details>

<details>
<summary>토큰 절약량 보기</summary>

`csp savings`는 모든 검색에서 `csp`가 절약한 토큰량을 보여줍니다.

```bash
csp savings           # 기간별 요약
csp savings --verbose # 호출 유형별 분해 포함
```

```
  Csp Token Savings
  ════════════════════════════════════════════════════════════════════════

  Total saved:  ~1.2M tokens  (89%)
  Total calls:  1.4k
  Efficiency:  █████████████████████░░░  89%

  By Period
  ────────────────────────────────────────────────────────────────────────
  Period             Calls           Saved  Ratio
  ────────────────────────────────────────────────────────────────────────
  Today                 42    ~58.4k tokens  ███████████████████████░  95%
  Last 7 days          287   ~312.4k tokens  █████████████████████░░░  90%
  All time             1.4k     ~1.2M tokens  █████████████████████░░░  89%
```

절약량 계산: 각 호출마다 반환된 청크가 속한 파일들의 총 문자 수와 반환된 스니펫의 문자 수를 기록합니다. 절약된 토큰 추정치는 `(파일 문자 수 − 스니펫 문자 수) / 4` (1토큰 ≈ 4문자). 이는 보수적인 추정으로, 기준선은 "에이전트가 매칭된 파일을 통째로 읽는다"는 일반적인 코딩 에이전트 동작입니다.

stdout이 컬러를 지원하는 TTY일 때 출력에 색이 입혀집니다(`NO_COLOR`, `dumb` 터미널, 파이프 연결 시에는 비활성화). `--verbose`를 주면 "By Call Type" 분해가 추가됩니다.

통계는 `~/.csp/savings.jsonl`에 저장됩니다.

</details>

<details>
<summary>캐시 비우기</summary>

`csp clear`는 캐시된 데이터를 삭제합니다.

```bash
csp clear savings  # ~/.csp/savings.jsonl 삭제
csp clear index    # 글로벌 인덱스 캐시 ~/.csp/index/ 삭제
csp clear all      # 인덱스 캐시와 savings 모두 삭제
csp clear orphans  # 소스가 사라졌거나 캐시 키가 낡은 캐시 인덱스만 삭제
```

`clear index`는 글로벌 인덱스 캐시 `~/.csp/index/`(여기에 `csp search`/`find-related`가 인덱스를 자동 캐시합니다)를 삭제하고 제거된 캐시 엔트리 수를 보고합니다. `~/.csp/savings.jsonl`은 보존됩니다. `clear all`은 `~/.csp/index/`와 `~/.csp/savings.jsonl`을 각각 독립적으로 삭제합니다.

`clear orphans`는 `~/.csp/index/`를 순회하며 두 종류의 엔트리를 제거합니다. 하나는 기록된 로컬 소스 경로가 더 이상 존재하지 않는 엔트리(예: 삭제했거나 옮긴 저장소)이고, 다른 하나는 지금의 csp가 그 소스에 대해 더는 계산하지 않는 캐시 키 아래에 남은 엔트리로, "stale key"로 보고됩니다(예: 업그레이드로 심볼릭 링크 경로나 git URL의 키 계산 방식이 바뀌면서 남은 엔트리. 소스는 새 키로 다시 인덱싱되고, 옛 사본은 다시 읽히지 않습니다). stale key 검사는 소스의 현재 키 아래에 있는 엔트리를 지우지 않으며, 키를 확실히 다시 계산할 수 없는 엔트리도 남겨 둡니다. 현재 인덱스 형식이지만 csp가 키 입력값을 기록하기 전에 만든 엔트리, 더 새로운 csp가 만든 엔트리, 지금 당장 소스 경로를 확인할 수 없는 엔트리가 여기에 해당합니다. git URL로 만든 인덱스는 소스가 사라진 것으로 보지 않고 키가 낡았는지만 확인하며, 지금 당장 읽을 수 없을 뿐인 소스(예: 권한 오류)도 그대로 둡니다. 다만 마운트 해제되거나 연결이 끊긴 볼륨 위의 소스는 삭제된 소스와 구분할 수 없어 삭제 대상이 되므로, `clear orphans`를 실행하기 전에 다시 마운트하세요. `clear orphans`는 별도의 선택지이며 `clear all`에는 포함되지 않습니다.

`csp index -o <경로>`로 명시적으로 기록한 인덱스 경로는 자동 캐시 대상이 아니므로 `clear`가 건드리지 않습니다. 해당 디렉터리는 직접 삭제하세요.

</details>

<details>
<summary>라이브러리 사용</summary>

`csp`는 두 가지 방식으로 라이브러리로 쓸 수 있습니다. **Rust 크레이트**, 또는 같은 코어를 napi-rs로 네이티브 바인딩한 **JavaScript/TypeScript SDK**(`@pleaseai/csp-sdk`)입니다.

**Rust** — 짧은 이름 `csp`가 이미 선점되어 있어 crates.io에는 [**`code-search-please`**](https://crates.io/crates/code-search-please)로 배포됩니다. 라이브러리 이름은 `csp` 그대로이므로 의존성은 `code-search-please`로 추가하되 코드에서는 `use csp::...`를 씁니다. `CspIndex`(`from_path` / `from_git` / `search` / `find_related` / `definitions` / `neighbors` / `impact`)와 `ContentType` enum, 랭킹 파이프라인을 노출합니다.

이 크레이트는 `csp` CLI도 함께 담고 있습니다(기본 활성화된 `cli` 피처). **라이브러리**로 의존할 때는 기본 피처를 끄면 CLI 스택(`clap` / `tokio` / `rmcp`)을 건너뜁니다:

```toml
[dependencies]
code-search-please = { version = "0.1", default-features = false }
```

```rust
use std::path::Path;
use csp::indexing::index::{CspIndex, LoadOptions, QueryOptions};

// 로컬 디렉터리를 인덱싱하고 검색
let index = CspIndex::from_path(Path::new("./my-project"), &LoadOptions::default())?;
let results = index.search("save model to disk", &QueryOptions { top_k: Some(3), ..Default::default() });

for r in &results {
    println!("{}:{}-{}", r.chunk.file_path, r.chunk.start_line, r.chunk.end_line);
}
```

`CspIndex::definitions(name)`, `neighbors(&SymbolTarget, limit)`, `impact(&SymbolTarget, &ImpactOptions)`는 같은 인덱스에서 그래프 쿼리에 답하며, 직렬화 가능한 구조체(`csp::graph::DefResult`, `NeighborsResult`, `ImpactResult`)를 반환합니다. `SymbolTarget`은 `Name(String)` 또는 `Location { file_path, line }`입니다. `neighbors`와 `impact`는 옵션이 범위를 벗어나면 허용 범위를 알려 주는 메시지와 함께 `Err`를 반환합니다. `@pleaseai/csp-sdk` 바인딩도 같은 세 쿼리를 (동기로) 노출하며 필드는 camelCase입니다. 대상은 `{ name }` 또는 `{ filePath, line }`이고, `impact`는 `{ depth, minConfidence, limit }`을 받습니다.

`CspIndex::from_path_incremental(path, &options, index_dir)`는 같은 인덱스를 만들되, `save`로 `index_dir`에 저장해 둔 인덱스에서 바뀌지 않은 파일을 재사용합니다. 문법을 불러올 수 없어 줄 단위로만 나눴던 파일은 그 문법을 불러올 수 있게 되면 다시 청킹합니다. `index_dir`에 인덱스가 없거나 다른 설정으로 만든 인덱스가 있으면 전체를 새로 만듭니다.

**JavaScript / TypeScript** — [`@pleaseai/csp-sdk`](https://www.npmjs.com/package/@pleaseai/csp-sdk)는 동일한 Rust 검색 엔진을 **인프로세스**로 실행하는 네이티브(napi-rs) 애드온입니다. 서브프로세스도, JSON 왕복도 없습니다. 빌드 진입점은 비동기, 쿼리 호출은 동기입니다.

```ts
import { ContentType, CspIndex } from '@pleaseai/csp-sdk'

const index = await CspIndex.fromPath('./my-project', { content: [ContentType.Code] })
const results = index.search('save model to disk', { topK: 3 })

for (const { chunk, score } of results) {
  console.log(score.toFixed(3), chunk.location) // 예: 0.871 src/index.ts:42-58
}

// 저장해 두었다가, 나중에 바뀌지 않은 파일은 재사용해 다시 빌드
index.save('./.csp-index')
const updated = await CspIndex.fromPath('./my-project', { content: [ContentType.Code], indexDir: './.csp-index' })
updated.save('./.csp-index')
```

`indexDir`는 읽기만 합니다. 거기 있는 인덱스가 다른 설정으로 만들어졌다면 무시하고 전체를 새로 만들며, `save`를 호출하기 전까지는 아무것도 쓰지 않습니다. `fromGit`에 `indexDir`를 넘기면 거부됩니다.

> 두 npm 패키지는 별개입니다. **`@pleaseai/csp`**는 `csp` **CLI + MCP 서버**를 런처 뒤에 담아 배포하며(JS API는 노출하지 않음), **`@pleaseai/csp-sdk`**는 인프로세스 **라이브러리** SDK입니다. 둘 다 하나의 Rust 코어에서 빌드됩니다. 크레이트는 crates.io에 [`code-search-please`](https://crates.io/crates/code-search-please)로 배포되며 라이브러리 이름은 `csp`입니다.

</details>

## 동작 원리

`csp`는 [tree-sitter](https://tree-sitter.github.io/)로 각 파일을 코드 인지형 청크로 분할한 뒤, 두 개의 상호 보완적인 검색기로 쿼리를 모든 청크와 점수화합니다. 의미 유사도를 위한 정적 [Model2Vec](https://github.com/MinishLab/model2vec) 임베딩(코드 특화 [`blink-code-16M-int8`](https://huggingface.co/minishlab/blink-code-16M-int8) 모델 사용)과, 식별자/API명 등 어휘 매칭을 위한 [Shimmer](https://huggingface.co/minishlab/shimmer) 학습형 희소 모델입니다(Shimmer를 불러올 수 없으면 BM25를 씁니다). 두 점수 리스트는 Reciprocal Rank Fusion(RRF)으로 결합됩니다.

결합 후에는 코드 인지형 신호들로 결과를 재정렬합니다.

<details>
<summary><b>랭킹 신호</b></summary>

- **적응형 가중치.** `Foo::bar`, `_private`, `getUserById` 같은 심볼형 쿼리는 어휘 가중치를 더 받고, 자연어 쿼리는 의미/어휘 검색기 사이에서 균형을 유지합니다.
- **정의 부스트.** 쿼리된 심볼을 *정의*하는 청크(`class`, `function`, `interface` 등)는 단순 *참조*하는 청크보다 상위에 위치합니다.
- **식별자 스템.** 쿼리 토큰을 스템 처리해 청크 내 식별자 스템과 매칭하고, 매칭된 청크에 추가 가중치를 부여합니다. 예: `parse config` 쿼리는 `parseConfig`, `ConfigParser`, `config_parser`가 포함된 청크를 부스트합니다.
- **파일 일관성.** 같은 파일의 여러 청크가 쿼리에 매칭되면 해당 파일을 부스트해, 단일 청크가 아닌 파일 수준의 관련성이 상위에 반영되도록 합니다.
- **노이즈 페널티.** 테스트 파일, `compat/`/`legacy/` 셰임, 예제 코드, `.d.ts` 선언 스텁은 순위가 낮아져 정규 구현이 먼저 노출됩니다.

</details>

임베딩 모델이 정적이라 쿼리 시점에 트랜스포머 forward pass가 없으므로, 위 모든 과정이 CPU에서 밀리초 단위로 동작합니다.

## 개발

라이브러리와 `csp` 바이너리는 Cargo 워크스페이스입니다(`crates/csp`에 라이브러리와 `csp` 바이너리가 함께 있고, `csp` 바이너리는 기본 활성화된 `cli` 피처 뒤에 있습니다):

```bash
cargo build --release          # csp 바이너리 빌드
cargo test --workspace         # 테스트 실행
cargo fmt --all                # 포맷
cargo clippy --all-targets --all-features -- -D warnings   # 린트
```

랭킹 변경은 검색 품질 벤치마크를 통과해야 합니다. 이 벤치마크는 고정된 63개 저장소에서 semble이 주석을 단 쿼리 1,251개로 NDCG@10을 잽니다. `mise run bench:quality`를 실행하면 코퍼스를 `~/.csp/bench`로 받아 와서 현재 랭킹을 채점합니다(기준선 0.8500). 자세한 내용은 [`benchmarks/README.md`](benchmarks/README.md)를 참고하세요.

## 크레딧

`csp`는 [MinishLab](https://github.com/MinishLab)의 [Thomas van Dongen](https://github.com/Pringled)과 [Stéphan Tulkens](https://github.com/stephantul)가 만든 [Semble](https://github.com/MinishLab/semble)의 Rust 포트입니다. 알고리즘, 랭킹 신호, 전체 아키텍처의 공로는 모두 원저자에게 있으며, 본 프로젝트는 이를 Rust로 이식한 것입니다.

연구에서 핵심 아이디어를 인용하시려면 원본 Semble 논문을 인용해 주세요.

```bibtex
@software{minishlab2026semble,
  author       = {{van Dongen}, Thomas and Stephan Tulkens},
  title        = {Semble: Fast and Accurate Code Search for Agents},
  year         = {2026},
  publisher    = {Zenodo},
  doi          = {10.5281/zenodo.19785932},
  url          = {https://github.com/MinishLab/semble},
  license      = {MIT}
}
```

## 라이선스

[MIT](./LICENSE) © [이민수](https://github.com/amondnet)

`csp`는 동일하게 MIT 라이선스인 [MinishLab/semble](https://github.com/MinishLab/semble)의 파생 저작물입니다.
