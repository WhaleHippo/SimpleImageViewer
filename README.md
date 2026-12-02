# Simple Image Viewer

Tauri 2 + Rust로 만든 Windows용 이미지 뷰어입니다. UI 리소스와 Rust 이미지 디코더를 실행 파일에 포함하므로 배포 파일은 `SimpleImageViewer.exe` 하나입니다.

**실행 PC에는 Microsoft Edge WebView2 Runtime이 필요합니다.** Tauri의 Windows 렌더링 엔진이므로 완전히 제거할 수 있는 의존성이 아닙니다. 시스템 DLL과 설치된 WebView2를 사용하며, 별도 이미지 코덱 DLL이나 Visual C++ Redistributable 배포를 요구하지 않도록 정적 CRT로 빌드합니다. 앱 옆에 WebView2 Runtime을 풀어 넣는 구성은 사용하지 않습니다. WebView2가 없는 PC에는 [Microsoft 공식 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/)을 한 번 설치해야 합니다.

## 기능

- 파일 열기, 드래그 앤 드롭, 탐색기 파일 연결/명령줄로 이미지 열기
- 이미 앱이 실행 중일 때 다른 이미지를 열면 기존 창에 표시
- 선택한 이미지와 **같은 폴더만** 탐색; 하위 폴더 및 폴더 내 심볼릭 링크 자동 탐색 제외
- 대소문자를 구분하지 않는 확장자 검사와 자연 정렬 (`photo2` → `photo10`)
- 커서 위치를 기준으로 휠 확대·축소, 드래그 이동, 화면 맞춤, 실제 크기, 전체 화면
- EXIF 회전 적용, 투명도 표시, 손상/삭제된 파일 오류 처리
- 원본 파일은 읽기만 하며 수정하지 않음

지원 확장자: `jpg`, `jpeg`, `jfif`, `png`, `webp`, `gif`, `bmp`, `ico`, `tif`, `tiff`, `tga`, `pnm`, `ppm`, `pgm`, `pbm`, `pam`, `qoi`, `dds`, `hdr`, `ff`, `farbfeld`.

움직이는 GIF/WebP/APNG와 다중 페이지 TIFF/ICO는 첫 프레임/대표 이미지를 표시합니다. AVIF, HEIC, SVG, 카메라 RAW는 현재 지원하지 않습니다. HDR/고비트 심도 파일은 8비트 RGBA로 표시합니다. 메모리 보호를 위해 입력 파일 256 MiB, 한 변 32,768픽셀, 전체 67,108,864픽셀, 원본 디코딩 데이터 256 MiB 상한이 있습니다. 디코더 중간 버퍼, PNG 변환 및 WebView 메모리까지 합친 프로세스 전체 사용량의 상한을 뜻하지는 않습니다.

## Windows 빌드

Windows 10/11 x64에서 다음 빌드 도구가 필요합니다. 실행 PC에는 이 도구들이 필요하지 않습니다.

1. Rust stable (1.95 이상), `x86_64-pc-windows-msvc` 타깃
2. Visual Studio Build Tools의 **Desktop development with C++** 및 Windows SDK
3. Node.js 22.12 이상과 npm
4. WebView2 Runtime (개발 실행/실행 테스트용)

PowerShell에서:

```powershell
./scripts/build-windows.ps1
```

결과는 `release/SimpleImageViewer.exe`입니다. 이 파일만 원하는 폴더로 복사하면 됩니다. 스크립트는 잠금 파일로 의존성을 설치하고 프런트엔드를 EXE에 포함한 뒤, 직접/지연 DLL imports를 검사합니다. `WebView2Loader.dll`, 동적 VC CRT, 외부 코덱 DLL 등 예상 밖의 의존성이 있으면 내보내기를 중단합니다. 검사 보고서와 SHA-256은 `target/portable-verification/`에 저장합니다. 동적으로 `LoadLibrary`하는 시스템 WebView2 Runtime까지 PE imports만으로 검증할 수는 없습니다.

직접 빌드할 경우:

```powershell
npm ci
npm run tauri -- build --no-bundle --target x86_64-pc-windows-msvc -- --locked
```

원본 산출물은 `target/x86_64-pc-windows-msvc/release/simple-image-viewer.exe`입니다. `.cargo/config.toml`의 `+crt-static`은 앱과 의존성에 적용됩니다. Tauri의 `build.windows.staticVCRuntime`은 `false`로 설정했습니다. 이 옵션의 기본 helper는 UCRT를 동적으로 연결하므로, 이를 끄고 Cargo에서 전체 CRT를 정적으로 연결합니다. 설치 프로그램과 sidecar DLL은 만들지 않습니다.

개발 실행:

```powershell
npm ci
npm run tauri -- dev
```

`npm run dev`만 실행하면 브라우저에서 UI 미리보기를 볼 수 있습니다. 파일 접근과 네이티브 기능은 Tauri로 실행해야 동작합니다.

## 이미지 더블 클릭 연결

1. EXE를 계속 사용할 위치에 둡니다 (예: `C:\Tools\SimpleImageViewer\SimpleImageViewer.exe`).
2. 이미지 우클릭 → **연결 프로그램** → **다른 앱 선택** → **PC에서 앱 선택**으로 EXE를 선택합니다.
3. 해당 확장자의 기본 앱으로 사용할 옵션을 선택합니다. 다른 확장자도 필요한 만큼 반복합니다.

Windows 기본 앱 목록에 지원 확장자를 한꺼번에 등록하고 싶다면 아래 선택적 명령을 실행합니다. 관리자 권한은 필요하지 않습니다.

```powershell
$p = Start-Process 'C:\Tools\SimpleImageViewer\SimpleImageViewer.exe' -ArgumentList '--register-app' -Wait -PassThru
$p.ExitCode # 0이면 성공
```

이 명령은 현재 사용자의 `RegisteredApplications`, 앱 `Capabilities`, `OpenWithProgids`를 등록합니다. 기존 기본 앱 및 `UserChoice`는 변경하지 않습니다. **설정 → 앱 → 기본 앱 → Simple Image Viewer**에서 사용자가 선택합니다. EXE를 이동했다면 새 위치에서 다시 등록하세요.

등록을 제거한 뒤 EXE를 삭제하려면:

```powershell
Start-Process 'C:\Tools\SimpleImageViewer\SimpleImageViewer.exe' -ArgumentList '--unregister-app' -Wait
```

명령줄로 직접 열 수도 있습니다. 공백/한글 경로는 따옴표로 감쌉니다.

```powershell
& 'C:\Tools\SimpleImageViewer\SimpleImageViewer.exe' 'D:\사진 모음\여름 사진.jpg'
```

## 조작

| 입력 | 동작 |
| --- | --- |
| 휠 | 커서 위치를 기준으로 확대·축소 |
| 마우스 드래그 | 이미지 이동 |
| `←` / `↑` | 이전 이미지 |
| `→` / `↓` | 다음 이미지 |
| `Ctrl+O` | 파일 열기 |
| `0` / `1` | 화면에 맞춤 / 100% |
| `+` / `-` | 확대 / 축소 |
| 이미지 더블 클릭 | 화면 맞춤과 100% 전환 |
| `F11` / `Esc` | 전체 화면 전환 / 종료 |
| `?` | 단축키 안내 |

처음/마지막 이미지에서 더 이동하면 현재 이미지에 머무릅니다. 폴더 목록은 파일을 열 때 읽으며, 폴더에 파일을 추가했다면 다시 열어 목록을 갱신합니다.

## 검증

```powershell
npm run check
npm test
npm run build
node --test scripts/check-pe-imports.test-node.mjs
cargo fmt --all -- --check
cargo test --workspace --locked --target x86_64-pc-windows-msvc
cargo clippy --workspace --all-targets --locked --target x86_64-pc-windows-msvc -- -D warnings
./scripts/smoke-windows.ps1
node scripts/test-native-webview.mjs
```

Windows smoke test는 EXE 하나만 임시 폴더에 복사한 뒤, 공백/한글 이미지 경로 실행과 두 번째 실행의 기존 창 전달을 확인합니다. 창 제목은 이미지 디코딩/화면 준비가 성공한 뒤에만 바뀝니다. 테스트 동안 다른 Simple Image Viewer 창은 닫아 두세요.

`test-native-webview.mjs`는 실제 EXE의 WebView2에 연결해 Rust IPC를 통한 디코딩, 같은 폴더 탐색, 방향키, 휠 확대, 드래그, 오류 복구를 검증합니다. 이 테스트에서만 임시 로컬 디버깅 포트를 사용하며, 일반 앱 실행에서는 포트를 열지 않습니다. 화면 캡처와 실행 보고서도 `target/portable-verification/`에 저장합니다. 등록 테스트는 기존 앱 등록이 있으면 건너뛰고, 새 등록을 검사한 경우 제거합니다.

브라우저 UI 회귀 테스트는 아래처럼 실행합니다. 이 테스트는 IPC를 모의하므로 Windows 네이티브 실행 테스트와 구분됩니다.

```sh
npx playwright install chromium
npm run test:e2e
```

`.github/workflows/windows.yml`은 Windows runner에서 테스트·빌드·DLL 검사·실행 검증을 수행하고 EXE를 artifact로 제공합니다. 워크플로 파일을 작성한 것과 원격 CI 실행 성공은 별개입니다.

Rust 이미지 코어는 Linux에서도 독립적으로 검증할 수 있습니다:

```sh
cargo test -p viewer-core --locked
cargo clippy -p viewer-core --all-targets --locked -- -D warnings
```

## 구조

- `crates/viewer-core`: 같은 폴더 스캔, 정렬, 이미지 디코딩/안전 제한
- `src-tauri`: Tauri IPC, 파일 실행/단일 인스턴스, 선택적 Windows 앱 등록
- `src`: TypeScript UI, 확대·이동 좌표 계산, 최신 요청만 반영하는 로딩 큐
- `scripts`: 단일 EXE 빌드, PE DLL 분석, Windows 실행 테스트

설계 참고: [Tauri Windows 배포](https://v2.tauri.app/distribute/windows-installer/), [Single Instance](https://v2.tauri.app/plugin/single-instance/), [Tauri 설정](https://v2.tauri.app/reference/config/).
