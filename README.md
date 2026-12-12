# VoxForge-RS (Vof) — Windows 로컬 다화자 오디오북 스튜디오

Windows 10/11 전용 설치형 **순수 Rust + Tauri v2 + React 19** 로컬 다화자 오디오북 제작 앱입니다.  
**Python 런타임 의존성 0%**, **GPU가 없는 저사양 PC(CPU 전용)부터 고사양 GPU PC(CUDA/Vulkan)까지 PC 환경을 자동 진단·추천·가변 운영**하도록 설계되었습니다.

- 마스터 설계 명세서: [`docs/voxforge_rs_v2_1.md`](docs/voxforge_rs_v2_1.md)

---

## 핵심 특징 (v2.1 아키텍처 · Phase 2 실엔진 연동 `v0.3.0`)

1. **5단계 적응형 하드웨어 진단 & 가변 운영 (`Tier S ~ Tier D`)**
   - `ab-profiler`가 CPU(`AVX2`/코어), **실시간 가용 RAM**, RAM 대역폭, Direct I/O NVMe, 다중 드라이브 여유 공간, **GPU(NVIDIA CUDA / AMD·Intel Vulkan / VRAM)**를 자동 진단합니다.
   - GPU가 없어도 CPU 전용으로 안정 완주하며, GPU 보유 PC에서는 **모델 허브 1클릭 Vulkan/CUDA 가속팩**을 설치할 수 있고 VRAM 부족(OOM) 시 무중단 CPU 폴백을 수행합니다.
   - `AVX2` 미지원 구형 CPU(`Tier D`)에서는 AVX2 ONNX DLL 로딩을 차단하고 `crispasr-cpu-legacy`(SSE2) 및 규칙 기반 대본 분석으로 크래시 없이 실행합니다.
2. **Phase 2 실엔진 전체 연동 (Zero Python)**
   - **모델 허브 실다운로드:** HTTP Range 이어받기(`.part` 충돌 방지), `huggingface.co` → `hf-mirror.com` 자동 폴백, 1.5x 디스크 여유 검증, 공유 파일 보존 삭제
   - **실 LLM 대본 분석 (`llama-server`):** `Qwen3.5-4B/9B` · `Qwen4-35B-A3B` 상주 HTTP 추론 + 4단계 JSON 복구 + 파싱 실패 시 규칙 기반 무중단 폴백
   - **실 TTS 음성 합성 (`CrispASR` 통합 C++ 서버):** `Supertonic 3` (200MB 단일 GGUF · 10성우 `F1..F5/M1..M5` · 44.1kHz 초고속 CPU), `Qwen3-TTS 0.6B/1.7B VoiceDesign`, `Kokoro 82M` + 미설치 시 내장 보이스 즉시 체험
   - **실 발음·음색 역검증 (`CrispASR` + `WeSpeaker` ONNX):** `Cohere Transcribe 2 Nano/2B` 단어 타임스탬프 + 6단 한국어 G2P CER + 3단계 자동 에스컬레이션 재합성 + 256D 화자 음색 일관성 감시
3. **Windows 실전 방어 설계**
   - OneDrive 경로 충돌 자동 감지 및 `%LOCALAPPDATA%\VoxForge\` 격리 (C드라이브 여유 부족 시 타 로컬 드라이브 자동 제안)
   - `CreateProcessW(CREATE_SUSPENDED | CREATE_NO_WINDOW)` + Windows `JobObject(KILL_ON_JOB_CLOSE)`: 검은 콘솔 창 깜빡임 0건 · 좀비 프로세스 0건
   - 엔진별 독립 디렉터리(`resources/engines/{ffmpeg,llama-cpu,crispasr-cpu,ort}`) 격리로 `ggml.dll` / `System32\onnxruntime.dll` 충돌 원천 차단
   - 배터리 ≤ 20% 자동 안전 저장·일시정지, 작업 중 Windows 자동 절전 방지, 단일 인스턴스 실행 보호
4. **스튜디오급 편집 · 0-WAV-Read 증분 내보내기 · 4종 포맷**
   - 불변 해시 WAV(Windows `OS Error 32` 차단) + 수정 전(A)/수정 후(B) 비교 듣기 + 휴지·속도 인라인 조절 + 스냅샷 보호 고아 GC
   - `chapter_cache` 기반 변경 없는 챕터 WAV 읽기 0회 증분 조립 + 2-Pass 선형 `loudnorm`(10초 미만 단문 가드)
   - M4B(챕터/표지/SRT/LRC) · MP3 · 무손실 WAV+SRT · 오프라인 HTML 카라오케 패키지 · 3단계 실측 벤치마크(CSV/Markdown 내보내기)

---

## Windows 설치 및 실행 방법

### 1) GitHub Releases에서 공식 설치 파일 사용 (가장 간편)
1. 이 저장소의 **[Releases](https://github.com/elleena3/Vof/releases)** 페이지에서 최신 `VoxForge_*_x64-setup.exe`를 내려받습니다.
2. 실행 시 미서명 앱 SmartScreen 경고가 뜨면 **추가 정보 → 실행**을 클릭해 설치합니다.
3. 최초 실행 시 5초 PC 자동 진단 후 **[30초 체험 동화]**로 즉시 동작을 확인하거나, **[모델 허브]**에서 `Supertonic 3 (200MB)` 등 원하는 AI 모델과 GPU 가속팩을 1클릭 설치해 실제작을 시작합니다.

### 2) Windows PC에서 직접 로컬 빌드
**필수 도구:** Windows 10/11 (x64), Visual Studio 2022 Build Tools (Desktop C++), Rust (`x86_64-pc-windows-msvc`), Node.js 22+

```powershell
# 1. Windows 엔진 사이드카 및 ONNX Runtime DLL 수집
.\scripts\fetch-sidecars.ps1

# 2. 프론트엔드 의존성 설치
Push-Location src-ui; npm install; Pop-Location

# 3. 개발 모드 실행
.\src-ui\node_modules\.bin\tauri.cmd dev

# 4. Windows NSIS 설치 마법사(VoxForge_*_x64-setup.exe) 빌드
.\src-ui\node_modules\.bin\tauri.cmd build --bundles nsis
```

---

## 워크스페이스 구조

- `crates/ab-core`: 2-DB SQLite WAL + 안전 마이그레이션, Windows OS 가드(JobObject, Power, OneDrive, Defender, Swap)
- `crates/ab-profiler`: 5티어(`Tier S ~ D`) 하드웨어 진단(CPU/AVX2/RAM/NVMe/Multi-Drive/GPU DXGI·Vulkan·CUDA)
- `crates/ab-downloader`: HTTP Range 이어받기(`.part` 안전 접미사, 1.5x 디스크 여유 검증), SHA-256, 커스텀 모델 1초 드라이런
- `crates/ab-math`: 한국어 수식 구어체 변환, 다자리 수·소수점·음수·계수 결합, 종성 조사 교정
- `crates/ab-parser`: TXT/EPUB/PDF(`unpdf`)/웹소설 파서, 발음 사전, Active Cast Pruning(30명), 4단 JSON 복구 + Tier D 규칙 분석기
- `crates/ab-tts`: `TTSEngine` 트레이트, 5감정→3앵커 라우터, `VoiceSlotMapper`, `Supertonic 3` / `qwentts` `tts-server` / 내장 오프라인 데모 신스
- `crates/ab-verifier`: VAD DSP 6대 검사, 6단 한국어 G2P + 한영 혼용 CER, 분리형 Kaldi(80-bin `* 32768`) / NeMo(128-bin) Fbank, `CrispASR` + `WeSpeaker`
- `crates/ab-audio`: `rubato` 리샘플링, 페이드/룸톤/독백/감정 게인, 2-Pass `loudnorm`, 0-WAV-Read 증분 내보내기, 스냅샷 보호 GC
- `crates/ab-bench`: TTS/LLM/ASR 3단계 비교, `Effective RTF`, RAM 회수 게이트, CSV/JSON/Markdown 내보내기
- `src-tauri`: Tauri v2 데스크톱 호스트, 동적 `assetProtocol`, `capabilities`, IPC 커맨드
- `src-ui`: React 19 + TypeScript + Tailwind CSS v4 + Zustand + `@tanstack/react-virtual` GUI
