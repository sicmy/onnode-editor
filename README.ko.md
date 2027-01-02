# OnNode Editor

[![CI](https://github.com/sicmy/onnode-editor/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/sicmy/onnode-editor/actions/workflows/ci.yml)
[![Version](https://img.shields.io/github/v/tag/sicmy/onnode-editor?label=version)](https://github.com/sicmy/onnode-editor/tags)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue)](LICENSE)
![Rust 1.100.1+](https://img.shields.io/badge/Rust-1.100.1%2B-b7410e?logo=rust)
![GPUI 0.3.0](https://img.shields.io/badge/GPUI-0.3.0-4b5563)
![Windows](https://img.shields.io/badge/platform-Windows-0078d4)

![TypeScript](https://img.shields.io/badge/TypeScript-3178c6?logo=typescript&logoColor=white)
![JavaScript](https://img.shields.io/badge/JavaScript-f7df1e?logo=javascript&logoColor=black)
![HTML](https://img.shields.io/badge/HTML-e34f26?logo=html5&logoColor=white)
![CSS](https://img.shields.io/badge/CSS-663399?logo=css&logoColor=white)

[English](README.md) · **한국어**

[GPUI](https://crates.io/crates/gpui)로 만드는 Rust 데스크톱 애플리케이션용 코드 편집기 라이브러리입니다. 웹 페이지에 Monaco Editor를 넣듯이, 자기 애플리케이션의 창 안에 넣어 씁니다.

![저장된 글과 고친 글을 비교하는 데모 화면](docs/screenshot.ko.png)

> 초기 버전입니다. Windows에서만 시험했고, 1.0 전에는 API가 바뀔 수 있습니다.

## 기능

| | |
|---|---|
| **편집** | 다중 커서, 세로 선택, 접기, 자동 줄바꿈, 찾기와 바꾸기, 스니펫, 템플릿, Windows 입력기의 한글 조합 |
| **언어** | TypeScript, JavaScript, HTML, CSS. HTML 안의 스크립트와 스타일도 지원합니다 |
| **언어 서비스** | 자동 완성, 인자 도움말, 설명, 정의 이동, 참조, 이름 바꾸기, 빠른 수정, 서식, 인라인 힌트, 의미 강조, 코드 렌즈, 인라인 제안 |
| **비교** | 나란히 보기와 한 화면 보기. 바뀐 곳을 하나씩 되돌릴 수 있습니다 |
| **창 나누기** | 한 문서를 두 창으로 봅니다. 본문과 실행 취소 이력은 하나입니다 |
| **여러 문서 변경** | 먼저 미리 보고, 모두 적용하거나 전혀 적용하지 않습니다 |
| **디버깅 표시** | 중단점, 실행 중인 줄, 줄 옆의 값 |
| **설정** | 단축키, 글꼴, 탭 크기, 테마. 편집기의 글은 영어와 한국어로 나옵니다 |

편집은 편집기가 맡습니다. 파일, 언어 서버, 디버거는 애플리케이션에 두고, 편집기가 묻는 것에는 트레이트 `LanguageHost` 하나로 답합니다.

## 설치

```toml
[dependencies]
onnode-editor = { git = "https://github.com/sicmy/onnode-editor", tag = "v0.4.3" }
gpui = "=0.3.0"
gpui_platform = "=0.3.0"
gpui-component = "=1.2.0"
```

- Rust 1.100.1 이상. Windows에서는 Visual Studio C++ 빌드 도구도 필요합니다
- GPUI와 gpui-component는 위와 같은 버전이어야 합니다. GPUI가 버전마다 달라지기 때문입니다

## 사용법

```rust
// 애플리케이션을 시작할 때 한 번 호출합니다.
onnode_editor::init(cx);

// 창을 여는 함수 안에서 편집기를 만듭니다.
let document = Document {
    key: DocumentKey { id: "hello.ts".into(), generation: 1 },
    text: "const greeting = 'hello';\n".into(),
    language: Language::TypeScript,
    read_only: false,
};
let editor = cx.new(|cx| CodeEditor::new(document, window, cx));

// 창의 내용은 gpui-component의 Root 안에 있어야 합니다.
cx.new(|cx| Root::new(editor, window, cx))
```

전체 코드는 [`editor/examples/minimal.rs`](editor/examples/minimal.rs)에 있습니다. 저장, 언어 서비스, 늦게 온 답을 다루는 방법은 [연동 안내(영어)](docs/INTEGRATION.md)를 보세요.

편집기의 글은 영어가 기본입니다. 한국어로 쓰려면 편집기를 열기 전에 `gpui_component::set_locale("ko")`를 호출하세요.

## 데모

```powershell
git clone https://github.com/sicmy/onnode-editor
cd onnode-editor
cargo run -p onnode-editor-demo
```

첫 빌드는 몇 분 걸립니다. 데모에는 메모리에 있는 문서와 언어 서비스 흉내가 들어 있습니다.

- `app.`을 치면 완성 목록이 뜹니다.
- `trim`에서 F12를 누르면 정의로 가고, F2를 누르면 이름을 바꿉니다.
- Ctrl+K Ctrl+D는 저장된 글과 비교하고, Ctrl+\는 창을 둘로 나눕니다.

## 단축키

| 키 | 명령 |
|---|---|
| Ctrl+Space / Ctrl+Shift+Space | 자동 완성 / 인자 도움말 |
| F12 / Alt+F12 / Shift+F12 | 정의로 이동 / 미리 보기 / 참조 |
| F2 / Ctrl+. | 이름 바꾸기 / 빠른 수정 |
| F8 / F9 | 다음 문제 / 중단점 |
| Ctrl+D / Ctrl+Shift+L | 같은 글자를 하나 더 / 모두 선택 |
| Ctrl+Alt+Shift+화살표 | 세로 선택 |
| Alt+Enter | 찾은 곳 모두 선택. 선택한 영역이 있으면 그 안에서만 |
| Ctrl+/ / Shift+Alt+A | 줄 주석 / 블록 주석 |
| Ctrl+Shift+\\ | 짝 괄호로 이동 |
| Ctrl+K Ctrl+0 / Ctrl+K Ctrl+J | 모두 접기 / 모두 펼치기 |
| Ctrl+Shift+O / Ctrl+G | 심벌로 이동 / 줄로 이동 |
| Ctrl+\\ / Shift+F6 | 창 나누기 / 다른 창 |

찾기 창이 열려 있는 동안 찾은 위치가 스크롤바에 파란색으로 표시됩니다. Alt+Enter는 찾은 곳을 모두 선택합니다. 더 넓은 영역을 선택해 두면 그 안에서 찾은 곳만 선택합니다. 이어서 입력하면 선택한 곳이 모두 바뀝니다. 찾기 창의 모두 바꾸기 단추는 언제나 문서 전체를 바꿉니다.

모든 명령은 `keys`로 보고 `set_keys`로 바꿉니다.

## 기여하기

이슈와 풀 리퀘스트를 환영합니다. 보내기 전에 CI와 같은 검사를 돌려 주세요.

```powershell
cargo test --workspace
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
```

라이브러리는 [`editor`](editor), 데모는 [`demo`](demo)에 있습니다. 버전마다 바뀐 점은 [변경 기록(영어)](CHANGELOG.md)에 있습니다.

## 라이선스

Copyright 2026-2027 OnNode. [Apache License 2.0](LICENSE)으로 배포합니다.

의존성에는 각자의 라이선스가 있으며 대부분 MIT나 Apache-2.0입니다. 그중 `option-ext`는 MPL-2.0이라, 이것이 든 프로그램을 배포할 때는 소스를 얻을 수 있는 곳을 알려야 합니다.
