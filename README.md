# Simple Image Viewer

Rust와 egui/eframe으로 만든 Windows용 이미지 뷰어입니다. v0.2부터 화면과 이미지 디코더를 모두 Rust로 빌드하며, 배포 파일은 **`SimpleImageViewer.exe` 하나**입니다. 빌드·개발·검증·실행에 Node.js, npm, WebView2가 필요하지 않습니다.

실행 대상은 Windows 10/11입니다. 화면은 wgpu의 Direct3D 12 백엔드와 Windows에 포함된 FXC(`d3dcompiler_47.dll`)를 사용합니다. 별도 `dxcompiler.dll`, 이미지 코덱 DLL, Visual C++ Redistributable을 배포하지 않습니다. Direct3D 12를 사용할 수 있는 Windows 그래픽 환경이 필요합니다.

## 기능

- 파일 열기, 드래그 앤 드롭, 탐색기 파일 연결/명령줄로 이미지 열기
- Windows에서 이미 실행 중인 앱에 새 이미지를 전달하고 기존 창 사용
- 선택한 이미지와 **같은 폴더만** 탐색; 하위 폴더 및 폴더 내 심볼릭 링크 자동 탐색 제외
- 대소문자를 구분하지 않는 확장자 검사와 자연 정렬 (`photo2` → `photo10`)
- 커서 위치를 기준으로 휠 확대·축소, 드래그 이동, 화면 맞춤, 실제 크기, 전체 화면
- EXIF 회전 적용, 투명도 체크무늬, 손상/삭제된 파일 오류 처리
- 백그라운드 디코딩과 최신 요청 반영; 원본 파일은 읽기만 하고 수정하지 않음

지원 확장자 21개: `jpg`, `jpeg`, `jfif`, `png`, `webp`, `gif`, `bmp`, `ico`, `tif`, `tiff`, `tga`, `pnm`, `ppm`, `pgm`, `pbm`, `pam`, `qoi`, `dds`, `hdr`, `ff`, `farbfeld`.

움직이는 GIF/WebP/APNG와 다중 페이지 TIFF/ICO는 첫 프레임/대표 이미지를 표시합니다. AVIF, HEIC, SVG, 카메라 RAW는 현재 지원하지 않습니다. HDR/고비트 심도 파일은 8비트 RGBA로 표시합니다.

메모리 보호를 위해 입력 파일 256 MiB, 한 변 32,768픽셀, 전체 67,108,864픽셀, 원본 디코딩 데이터 256 MiB 상한이 있습니다. 디코더 중간 버퍼, RGBA 변환, GPU 텍스처까지 합친 전체 메모리 사용량의 상한은 아닙니다. 큰 이미지는 GPU 텍스처 크기에 맞춰 나누어 표시합니다.

## Windows 빌드

Windows 10/11 x64에서 다음 도구를 설치합니다. 실행 PC에는 빌드 도구가 필요하지 않습니다.

1. Rust 1.95 이상 및 `x86_64-pc-windows-msvc` 타깃
2. Visual Studio Build Tools의 **Desktop development with C++** 워크로드 및 Windows SDK

프로젝트 루트에서 Cargo만 실행하면 됩니다. 화면을 별도로 빌드하거나 미리 만든 웹 리소스를 준비할 필요가 없습니다.

```powershell
cargo build --release --locked
```

결과는 `target/release/simple-image-viewer.exe`입니다. 이 EXE 하나만 복사하면 됩니다. `cargo build`만 실행하면 개발용 `target/debug/simple-image-viewer.exe`를 만듭니다.

DLL 의존성까지 검사하고 배포 파일명을 정리하려면:

```powershell
./scripts/build-windows.ps1
```

| 산출물 | 경로 |
| --- | --- |
| 배포용 EXE | `release/SimpleImageViewer.exe` |
| SHA-256 | `target/portable-verification/SHA256SUMS.txt` |
| DLL import 검사 결과 | `target/portable-verification/imports.json` |

스크립트는 x64 타깃을 명시하므로 원본 EXE는 `target/x86_64-pc-windows-msvc/release/simple-image-viewer.exe`에 생성됩니다. ARM64를 빌드하려면 해당 MSVC 빌드 도구를 설치하고 `./scripts/build-windows.ps1 -Target aarch64-pc-windows-msvc`를 사용합니다. CI의 실행 검증 대상은 x64입니다.

`.cargo/config.toml`의 `+crt-static`이 앱과 의존성에 적용됩니다. 보조 스크립트는 Rust `pe-audit`로 일반·지연 DLL imports를 검사한 뒤에만 EXE를 복사합니다. 동적 VC CRT, WebView2 Loader, 외부 코덱, 별도 DXC DLL 등 허용되지 않은 의존성이 있으면 실패합니다. 일반 `cargo build`는 이 검사를 실행하지 않습니다. PE imports 검사만으로 실행 중 동적으로 로드하는 Windows/GPU 드라이버 구성 요소까지 확인할 수는 없습니다.

## 개발

화면과 네이티브 기능 모두 Rust 코드입니다. 변경 후 Cargo로 빌드하거나 실행합니다.

```powershell
cargo run --locked
cargo run --locked -- 'D:\사진 모음\여름 사진.jpg'
```

Linux에서는 X11/OpenGL 백엔드로 개발 및 테스트할 수 있습니다. Linux 실행 결과는 Windows의 Direct3D 12 렌더링·파일 연결·단일 인스턴스 검증을 대신하지 않습니다.

## 이미지 더블 클릭 연결

1. EXE를 계속 사용할 위치에 둡니다 (예: `C:\Tools\SimpleImageViewer\SimpleImageViewer.exe`).
2. 이미지 우클릭 → **연결 프로그램** → **다른 앱 선택** → **PC에서 앱 선택**으로 EXE를 선택합니다.
3. 해당 확장자의 기본 앱으로 사용할 옵션을 선택합니다. 다른 확장자도 필요한 만큼 반복합니다.

Windows 기본 앱 목록에 지원 확장자를 한꺼번에 등록하려면 아래 선택적 명령을 실행합니다. 관리자 권한은 필요하지 않습니다.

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
| 마우스 왼쪽 버튼 드래그 | 이미지 이동 |
| `←` / `↑` | 이전 이미지 |
| `→` / `↓` | 다음 이미지 |
| `Ctrl+O` | 파일 열기 |
| `0` / `1` | 화면에 맞춤 / 100% |
| `+` / `=` / `-` | 확대 / 확대 / 축소 |
| 이미지 더블 클릭 | 화면 맞춤과 100% 전환 |
| `F11` | 전체 화면 전환 |
| `Esc` | 단축키 안내 닫기 또는 전체 화면 종료 |
| `F1` 또는 화면의 `?` 버튼 | 단축키 안내 |

100%는 화면 배율과 관계없이 이미지 1픽셀을 화면의 물리적 1픽셀로 표시합니다. 화면 맞춤은 작은 이미지를 원본보다 크게 확대하지 않습니다.

처음/마지막 이미지에서 더 이동하면 현재 이미지에 머무릅니다. 폴더 목록은 파일을 열 때 읽으며, 폴더에 파일을 추가했다면 다시 열어 목록을 갱신합니다.

## 검증

Windows에서 다음 명령으로 검사합니다. Node.js나 브라우저 자동화 도구는 사용하지 않습니다.

```powershell
cargo fmt --all -- --check
cargo test --workspace --locked --target x86_64-pc-windows-msvc
cargo clippy --workspace --all-targets --locked --target x86_64-pc-windows-msvc -- -D warnings
./scripts/build-windows.ps1
./scripts/smoke-windows.ps1
```

Windows smoke test는 EXE 하나만 임시 폴더에 복사한 뒤, 공백/한글 이미지 경로, 네 방향키와 폴더 경계, 휠 확대·축소, 100% 복귀, 상대 경로를 사용한 두 번째 실행의 기존 창 전달을 확인합니다. 실제 앱 창에 Windows 키·마우스 메시지를 보내며, 이미지 디코딩과 텍스처 준비 후 갱신되는 제목으로 상태를 확인합니다. 테스트 동안 다른 Simple Image Viewer 창은 닫아 두세요.

등록 테스트는 현재 사용자 등록/해제와 기존 기본 연결 보존을 검사합니다. 기존 앱 등록이 있으면 건너뛰며, 테스트가 만든 등록은 제거합니다. 네이티브 실행 보고서는 `target/portable-verification/native-smoke.json`에 저장합니다.

`.github/workflows/windows.yml`은 위 Rust 검사, 단일 EXE 빌드, DLL 검사, Windows 실행 검증을 수행한 뒤 EXE와 검증 보고서를 artifact로 제공합니다. 이 egui 전환 작업에서는 Windows 네이티브 실행 테스트와 원격 CI를 실행하지 않았습니다. 실제 Windows에서 검증을 완료하기 전까지 실행 성공을 확인한 것으로 간주하지 않습니다.

이미지 코어와 PE 검사기는 Linux에서도 독립적으로 검증할 수 있습니다:

```sh
cargo test -p viewer-core -p pe-audit --locked
cargo clippy -p viewer-core -p pe-audit --all-targets --locked -- -D warnings
```

## 구조

- `src/app.rs`, `src/view.rs`: egui 화면, 키·마우스 조작, 확대·이동 좌표 계산
- `src/loader.rs`: 백그라운드 디코딩과 최신 요청 관리
- `src/platform`: 명령줄 파일 경로, Windows 단일 인스턴스, 선택적 사용자별 앱 등록
- `crates/viewer-core`: 같은 폴더 스캔, 정렬, 이미지 RGBA 디코딩/안전 제한
- `crates/pe-audit`: 일반·지연 PE DLL import 검사기와 테스트
- `assets`, `build.rs`: Windows 아이콘·매니페스트 포함
- `scripts`: 단일 EXE 빌드와 Windows 실행/등록 테스트
