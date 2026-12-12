# VoxForge-RS v2.1 단일 통합 최종 마스터 설계 명세서 (Unified Single Source of Truth)

> **AI 코딩 에이전트 및 개발자 구현 지시서 (v2.0 검토 보정판 · Windows 실전 운영 완결판)**
> 이 문서 **단 1개**는 Windows 10/11 전용 설치형 다화자 오디오북 제작 앱 **VoxForge-RS v2.1**의 백엔드(Rust 9개 크레이트), 가변형 추론 계약(CPU-First + GPU 자동 가속, LLM/TTS/ASR/Speaker), 배포·자동 업데이트(`Tauri v2` + `NSIS` + `GitHub Actions`), 그리고 프론트엔드 GUI·UX·IPC(`React 19` + `TypeScript` + `Tailwind CSS v4`)를 **100% 통합한 단일 진실 공급원(Single Source of Truth)**이다.
> * **프로젝트 성격:** 개인·연구용 로컬 데스크톱 프로그램이되, **상용 1티어 소프트웨어 수준의 직관성(초등학생도 3분 만에 완성)·안정성(Windows 실전 결함 방어)·하드웨어 가변 운영(저사양 CPU-only PC부터 고사양 GPU PC까지 자동 맞춤)·연구 확장성(전문가 커스터마이징)**을 구현한다.
> * **v2.0 → v2.1 핵심 보정 내역:**
>   1. **CPU-First + GPU 자동 가속 5티어 가변 운영 (`Tier S / A / B / C / D`):** GPU 없는 저사양·구형 PC에서도 느리더라도 100% CPU로 안정 구동하며, GPU(NVIDIA CUDA / AMD·Intel Vulkan)가 있으면 자동 감지·추천하고 VRAM 부족 시 무중단 CPU 폴백을 수행한다.
>   2. **실제 모델·런타임 계약 정정:** `Cohere Transcribe 2`는 **1순위 `CrispASR` 사이드카(GGUF, CPU/CUDA/Vulkan, verbatim + 타임스탬프 내장)** 채택(ONNX 선택 시 128-bin NeMo Fbank와 WeSpeaker 80-bin Kaldi `* 32768` Fbank 분리), `Qwen3-TTS`는 **2-GGUF + `tts-server` 상주 서버**, `Qwen4-35B-A3B`는 **분할 샤드 + `--ple` + `--no-mmproj`**, `Supertonic 3`는 **44.1 kHz + 멀티 ONNX** 계약 반영.
>   3. **Windows 런타임·보안 결함 수정:** `ort 2.0.0-rc.15+` 명시 DLL 로딩(`System32` 충돌 및 non-AVX2 크래시 차단), `Tauri v2` `capabilities/default.json` 및 동적 `assetProtocol`, `CreateProcessW` `CREATE_NO_WINDOW` 플래그, Win32 에러코드 `225/5/126` 감지, EPUB 폰트 난독화 오탐 제거, 한국어 PDF 파서 `unpdf` 교체, `.part` 경로 충돌 및 자식 프로세스 기반 스왑 감지 수정.
>   4. **단계적 수직 슬라이스 로드맵 및 Windows CI/CD 파이프라인 신설.**

---

# Part I. 시스템 목표, 15대 절대 불변 규칙, 가변 하드웨어 운영 및 배포 체계

## 1. 시스템 목표 및 15대 절대 불변 규칙 (Non-Negotiable Invariants)

1. **순수 Rust + Tauri v2 Windows 설치형 GUI (Zero Python):**
   * 백엔드는 100% Rust Cargo Workspace, 프론트엔드는 `Tauri v2` + `React 19` + `TypeScript` + `Tailwind CSS v4`로 구성한다. **Python 런타임 의존성을 완전히 배제**한다.
   * 배포 패키지는 NSIS 기반 단일 설치 마법사(`VoxForge_Setup_x64.exe`)로 빌드하며, 기본 설치본에는 **범용 CPU 호환 경량 사이드카**(`ffmpeg.exe`, `ffprobe.exe`, `llama-server.exe`, `tts-server.exe`, `crispasr-server.exe`)와 필수 C++ 런타임 DLL을 동봉한다.
   * 수 GB 규모 AI 모델 가중치와 선택적 GPU 가속 백엔드팩(CUDA / Vulkan)은 설치 후 내장 다운로더가 PC 환경에 맞게 자동 추천·관리한다.
2. **가변형 하드웨어 예산 & CPU-First + GPU 자동 가속 운영:**
   * **절대 원칙:** GPU가 없는 저사양 Windows PC에서도 **느리더라도 CPU만으로 100% 안정 완주**할 수 있어야 하며, GPU·고RAM·NVMe가 있는 PC에서는 **환경에 맞는 최적 모델·디바이스·파이프라인을 자동 추천하고 가변 운영**한다.
   * 총 RAM이 아니라 **실행 시점의 즉시 가용 RAM(Available RAM)**과 **실측 가용 VRAM**을 기준으로 실행 가능 여부를 판별한다.
   * CPU 전용 안전 메모리 상한은 $19.0\text{ GB}$로 고정한다. `Qwen4-35B-A3B` (`UD-IQ3_XXS`, `--ple` SSD 오프로딩)는 `(가용 RAM ≥ 19.0 GB 또는 VRAM+RAM 합산 충분)` & Direct I/O 검증 NVMe & 여유 디스크 $\ge 35\text{ GB}$ & `AVX2` 지원 시에만 활성화한다. 미달 시 `UD-IQ2_XXS` ($\ge 14.5\text{ GB}$) → `Qwen3.5-9B` ($\ge 8.0\text{ GB}$) → `Qwen3.5-4B` ($\ge 4.5\text{ GB}$) → 규칙 기반 분석기(초저사양)로 자동 강등한다.
   * `n_ctx`는 $4,096 \sim 8,192$ 토큰으로 상한을 두고 KV 캐시 양자화(`-ctk q8_0 -ctv q8_0`)를 기본 강제한다.
   * CPU 스레드 상한은 소음 모드에 따라 동적 제어한다: `조용 모드`(물리 코어의 50%), `보통 모드`($\max(2,\ \text{물리 코어} - 2)$), `최대 속도`($\text{물리 코어} - 1$).
   * **GPU OOM / 드라이버 장애 자동 CPU 폴백:** CUDA 또는 Vulkan 가속 실행 중 메모리 부족(OOM)이나 장치 오류가 발생하면 작업을 중단하지 않고 해당 사이드카를 즉시 CPU 모드(`-ngl 0` / `--device cpu`)로 재시작해 현재 체크포인트부터 이어서 수행한다.
   * **non-AVX2 구형 CPU 보호:** 앱 기동 최전단에서 CPUID(`AVX2`)를 검사한다. `AVX2` 미지원 시 AVX2 전용 `onnxruntime.dll` 및 AVX2 빌드 사이드카 로딩을 원천 차단(`0xc000001d` 무음 크래시 방지)하고, 자동으로 `Tier D` 안전 모드(SSE4.2 호환 빌드 또는 규칙 기반 + 경량 엔진)로 안내·운영한다.
3. **상호 배타적 메모리 운영 & 벤치마크 회수 게이트:**
   * `Qwen4-35B-A3B` 선택 또는 가용 RAM $< 12.0\text{ GB}$일 때는 **Strict Exclusive** 모드를 강제한다(Phase 1 LLM 사이드카 완전 종료 및 OS RAM 반환 확인 후 Phase 2 TTS 로드).
   * 경량 스택(`Supertonic 3` / `Qwen3-TTS 0.6B` + `Transcribe 2 Nano`) 및 가용 RAM $\ge 12.0\text{ GB}$ (또는 GPU+CPU 분산 가능 시)일 때만 **Split Pipeline** 모드(TTS 60% / ASR 40% 코어 분할, `tokio::mpsc` 채널 연동)를 허용한다.
   * 벤치마크에서 모델 A → 모델 B 전환 시 명시적 `drop` + 사이드카 종료 + 가용 RAM 회복 폴링(최대 5초) + 3초 쿨다운 후 다음 모델을 로드한다.
4. **OS 커널 프로세스 가드, 콘솔 창 차단, 동적 포트 & Defender/런타임 점검:**
   * 모든 사이드카는 Windows `CreateProcessW(CREATE_SUSPENDED | CREATE_NO_WINDOW)` → `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` 바인딩 → `ResumeThread`로 실행해 부모 비정상 종료 시 좀비 프로세스를 0건으로 차단하고, **검은 콘솔(cmd) 창 깜빡임을 원천 제거**한다. (Linux 개발 환경은 `PR_SET_PDEATHSIG(SIGKILL)` 적용)
   * 상주 HTTP 사이드카(`llama-server`, `tts-server`, `crispasr-server`)는 OS 동적 가용 포트(`127.0.0.1:<ephemeral>`) + 프로세스 수명 단위 랜덤 Bearer 토큰으로 실행해 포트 충돌(Ollama 등)과 로컬 무단 접근을 차단한다.
   * 사이드카 실행 직전 파일 존재·권한을 점검하고, 실행 실패 시 Win32 오류코드 **`225 (ERROR_VIRUS_INFECTED)` / `5 (ERROR_ACCESS_DENIED)`**(Defender 차단)와 **`126 (ERROR_MOD_NOT_FOUND)` / `0xc0000135`**(VC++ 런타임 누락)를 정확히 판별해 원클릭 복구 카드를 띄운다.
5. **OneDrive 충돌 원천 격리 & 다중 드라이브 지원:**
   * SQLite WAL DB(`.sqlite`, `-wal`, `-shm`), 다운로드된 AI 모델, 임시 청크 WAV, 챕터 캐시는 **OneDrive 동기화 제외 경로인 `%LOCALAPPDATA%\VoxForge\`**에 고정 저장한다. (다중 로컬 드라이브 스캔 시 C드라이브 여유가 $40\text{ GB}$ 미만이면 가장 여유로운 로컬 드라이브를 기본값으로 제안하며, OneDrive 하위 경로 지정 시 경고 및 자동 우회 제공)
   * 데이터 루트를 다른 드라이브(`D:\VoxForgeData` 등)로 지정·이주하면 런타임에 `app.asset_protocol_scope().allow_directory(&data_root, true)`로 해당 경로만 안전하게 WebView2에 개방한다.
   * 최종 완성 오디오북(`M4B`/`MP3`/`SRT`/`LRC`/HTML 패키지)만 사용자 출력 폴더로 복사하며, 프로젝트 삭제 시 OS 휴지통 이동(`trash` 크레이트)을 기본 사용한다.
6. **단일 인스턴스 · 배터리 보호 · 절전 방지:**
   * `tauri-plugin-single-instance`로 더블클릭 연타 중복 실행을 차단하고 기존 창을 포커스한다.
   * 장시간 제작 중 `SetThreadExecutionState`로 Windows 자동 절전을 방지하고, `GetSystemPowerStatus`로 노트북 전원 상태를 감시한다. 배터리 구동 전환 시 자동으로 `조용 모드`(및 GPU 전력 절감) 전환을 제안하고, **배터리 잔량 $\le 20\%$ 도달 시 현재 청크 완료 후 자동 일시정지 + 안전 체크포인트 저장**을 수행한다.
7. **3중 텍스트 불변성 & 실전 문서 전처리 (EPUB 폰트 난독화 오탐 방지 · CJK PDF 강화):**
   * 모든 청크는 `display_text`(원문/자막), `tts_input_text`(발음 사전·수식 한국어화·조사 교정 적용), `verify_ref_text`(역검증 동의어 통합 발음열) 3개 필드를 독립 보존한다.
   * `.epub`의 `META-INF/encryption.xml`은 **XML 내부 `<EncryptedData>`를 파싱**하여 폰트 난독화(IDPF/Adobe `.ttf`/`.otf`/`.woff`)는 정상 통과시키고, **본문(`.xhtml`/`.html`/`.opf`)이 암호화된 경우에만** `ERR_DRM_PROTECTED_EPUB`를 반환한다.
   * 텍스트 레이어가 있는 `.pdf`는 한국어 Adobe CMap과 한글 줄바꿈 단어 복원을 지원하는 순수 Rust **`unpdf`** 크레이트로 추출하며(페이지당 평균 20자 미만 스캔 PDF는 미지원 안내), 텍스트 PDF는 2단계 확인 경고 배너를 띄운다.
   * 웹소설 전처리 프리셋(반복 장식선 → 1.5초 무음, 이모지 제거, `ㅋㅋㅋ` 정규화, `[상태창]` → `SystemVoice` 분리), `.epub` `<table>` 제외, 위첨자 각주(`<sup>`, `[숫자]`) 제거, 다중 `.txt` 자연 정렬 합본, 목차/판권 자동 감지를 지원한다.
8. **샘플레이트 계약:**
   * 엔진별 고유 출력 샘플레이트(`Supertonic 3`: $44.1\text{ kHz}$, `Qwen3-TTS`: $24\text{ kHz}$, `Kokoro`: $24\text{ kHz}$)를 모두 `rubato`로 통일해 내부 합성·편집·마스터링 표준을 **$24\text{ kHz}$ float32 모노**로 유지한다.
   * 역검증 및 벤치마크 입력(`ab-verifier`, `ab-bench`): **반드시 $16\text{ kHz}$ float32 모노**로 리샘플링 후 전달한다.
9. **다화자 목소리 고정 3중 방어 & 80명+ 인물 폭증 방지:**
   * **텍스트 고정:** 누적 `characters` 레지스트리를 관리하되, 프롬프트 주입은 **Active Cast Pruning(대사량 상위 주연 15명 + 직전 2챕터 등장인물 15명 = 최대 30명 상한)**으로 `n_ctx` 폭발을 막고 30명 밖 재등장 인물은 DB 전체 `display_name`/`aliases` 매칭으로 재연결한다. `speaker_confidence < 0.75`는 `AmbiguousSpeaker` 격리, 5문장 미만 단역은 공용 풀 배정, `character_merge_history`로 1클릭 병합 취소를 지원한다.
   * **음색 고정:** `Qwen3-TTS 1.7B VoiceDesign` 1회 창조 → VAD 트리밍 → $-18\text{ LUFS}$ 정규화 → `Transcribe 2` 자체 검증(CER $\le 3\%$) 통과 앵커만 등록 → 전편 `Qwen3-TTS Base`(`tts-server`) 클로닝. 주연은 `neutral`/`intense`/`soft` 3중 앵커를 보유하며 5종 감정을 결정론적으로 라우팅한다. 프리셋 엔진(`Supertonic 3`/`Kokoro`)은 결정론적 `VoiceSlotMapper`를 사용하고, 자주 쓰는 음색은 **글로벌 성우 보관함(`global_voices`)**으로 영구 공유한다.
   * **음색 감시:** `WeSpeaker ResNet34` ONNX(256차원 임베딩, Kaldi `* 32768` 80-bin Fbank + CMN)의 **상대 마진 코사인 유사도**로 3음절 이상 대사의 `VoiceDrift`를 자동 차단한다.
10. **2축 계층형 역검증 (`Cohere Transcribe 2` + `WeSpeaker` + `DSP`):**
    * **1차 전수 검사:** `Cohere Transcribe 2 Nano (450M)` (`CrispASR` GGUF 기본 / 선택적 `ort` 128-bin NeMo ONNX).
    * **2차 정밀 심판:** 의심 구간(5~10%)만 `Cohere Transcribe 2 (2B)` (`CrispASR` GGUF, $10\text{ ms}$ 단어 타임스탬프 추출).
    * 두 모델 모두 **반드시 `verbatim` 모드 고정 + 명시적 언어 코드(`ko`/`en`/`ja`) 강제 주입**한다(`clean` 모드 및 단문 `auto` 언어 감지 금지).
    * 저사양 `Tier D` PC에서는 ASR을 선택적 끄기(DSP 단독 고속 검수)로 가변 운영할 수 있다.
    * 양쪽 텍스트에 **수식 동의어 통합 → 한영 혼용 음차 보정(라틴 비중 $\ge 10\%$ 시) → 한국어 6단 G2P → 자모 NFD CER + 말꼬리 4음절 검사**를 수행하고, 3단계 에스컬레이션 재시도(시드/온도 조정 → 절 2분할 → 보조 엔진 폴백 또는 `NeedsManualFix` 격리)를 적용한다.
11. **수식·기호 한국어 변환(`ab-math`) 및 이미지 제외:**
    * 일반 삽화는 제거(무음 생략 또는 `"그림 생략"` 선택). `.epub` `<img>`는 `alt` LaTeX 우선, 부재 시 높이 $\le 110\text{ px}$ 및 단색 비율 $\ge 88\%$ 인라인 수식 이미지만 선택적 ONNX 수식 OCR(`RapidLaTeXOCR`)로 분기한다.
    * 분수 어순 반전($\frac{b}{a} \rightarrow$ `"에이 분의, 비"`), 다자리 한자어 수(`만`/`일억`/`일조`/`경` 보정)·음수·소수점·천 단위 콤마·계수+변수 연쇄 치환(`2x` → `"이 엑스"`), 종성 기반 조사 교정, 상세도 3단계(`Precision`/`Natural`/`Summary`)를 지원한다.
12. **스튜디오급 마스터링, 진정한 증분 내보내기, 윈도우 파일 잠금 차단 & 스냅샷 보호:**
    * 모든 청크 WAV는 불변 해시 파일명(`ch{c}_seq{s}_{hash8}_{seed}.wav`)으로 저장해 Windows `OS Error 32` 잠금을 차단하고, 수정 전 경로(`prev_wav_path`)를 보존해 **전/후(A/B) 즉시 비교 듣기**를 지원한다.
    * 경계 $10\text{ ms}$ 코사인 페이드, 호흡 구간 $-68\text{ dBFS}$ 컴포트 노이즈, 감정 게인(`Soft` $-3\text{ dB}$, `Intense` $+2\text{ dB}$), 독백 공간감 필터, 챕터 시작 차임벨(선택), 배속(`atempo`), **진정한 2-Pass 선형 `loudnorm`($-18\text{ LUFS}$, $-1.5\text{ dBTP}$, 10초 미만 단문 안전 가드 포함)**을 적용한다.
    * `chapter_cache`에 `cues_json`과 `ffprobe` 실측 `duration_ms`를 함께 캐싱해 **변경 없는 챕터는 WAV 디스크 읽기 0회**로 건너뛰고 FFmpeg `-c copy`로 5초 이내 M4B와 자막을 출력한다.
    * 고아 WAV GC는 `chunks.wav_path`, `chunks.prev_wav_path`, **`edit_snapshots` 참조 WAV**를 보호하며, 스냅샷 복원 시 이미 정리된 WAV가 있으면 자동 `Pending` 마킹으로 재합성을 안내한다.
13. **3계층 자동·수동 업데이트 체계:**
    * **앱 본체:** `tauri-plugin-updater` + GitHub Releases `latest.json` + Ed25519 서명 검증. 앱 시작 시 자동 확인 + 사용자 수동 `[🔄 지금 업데이트 확인]` / `[⬇ 지금 업데이트]` / `[작업 끝나고 적용]` 버튼 제공. 작업 중 강제 재시작 금지. (개인 로컬 빌드 시 업데이터 미설정 상태를 오류 없이 정상 처리)
    * **원격 모델 카탈로그 OTA:** `models_manifest.json` 원격 갱신 및 `[🔄 새 모델 목록 확인]` 버튼으로 신규 모델·GPU 백엔드팩을 앱 재설치 없이 반영한다.
    * **DB 마이그레이션:** 앱 시작 시 `PRAGMA user_version` 검증 및 업그레이드 직전 `.sqlite.v{N}.bak` 자동 백업을 강제한다.
14. **자체 성능 분석, 3단계 통합 비교 & 초보자·전문가 2중 UX:**
    * `ab-profiler`는 CPU/SIMD(`AVX2`), 가용 RAM/대역폭, Direct I/O NVMe, 다중 드라이브 여유 공간, **GPU(CUDA/Vulkan/DirectML 및 가용 VRAM)**를 통합 측정한다.
    * `ab-bench`는 골든 테스트팩 및 **사용자 책 문장 직접 테스트**로 TTS/LLM/ASR 3단계를 비교하며, 1회 워밍업 + 3회 중앙값 + **자식 프로세스 실제 스왑 압박(PDH `Pages Input/sec` + WorkingSet/PrivateUsage)** + 고정 심판(`Transcribe 2 2B`) 기반 실질 속도(`Effective RTF`)를 산출한다.
      $$\text{Effective RTF} = \text{Raw RTF} \times \left(1 + \text{avg\_retries}\right)$$
    * **기본 모드**는 전문 용어 0%, `[30초 체험 동화]`, `소리 말풍선(? 🔊)`, 도형+텍스트 병기(색약 보호)를 제공하고, **`[🔬 전문가·연구 모드]`**에서 커스텀 `.gguf`/`.onnx`(1초 드라이런), `Ollama`/`LM Studio` 로컬 API, 연산 디바이스(CPU/Vulkan/CUDA) 수동 지정, 하이퍼파라미터·임계치 제어 및 `.voxpreset.json` 공유를 전면 개방한다.
15. **ONNX Runtime DLL 격리 & Windows 10/11 클린 설치 보장:**
    * `ort`는 `load-dynamic`으로 앱 설치 디렉터리 내 전용 `runtime/onnxruntime.dll`을 절대경로 명시 로드하여 `C:\Windows\System32\onnxruntime.dll` 구버전 충돌을 원천 차단한다.
    * Windows 10 구버전 호환을 위해 `webviewInstallMode` 부트스트래퍼를 활성화하고, 카라오케 플레이어는 한국어에서 **문장(청크) 단위 하이라이트를 기본**, 단어 타임스탬프는 신뢰도 통과 시 보조 표시한다.

---

## 2. 디렉터리 구조, Workspace `Cargo.toml`, Windows/Tauri v2 보안·권한 설정

### 2.1 전체 저장소 디렉터리 트리

```text
voxforge-rs/
├── .github/workflows/
│   └── windows-release.yml           # GitHub Actions windows-latest 자동 빌드 · NSIS · latest.json 발행
├── rust-toolchain.toml               # 검증된 Rust 안정판 고정 (Cargo 레이아웃 호환 보장)
├── Cargo.toml                        # Workspace 루트
├── config/
│   └── models_manifest.json          # 기본 내장 모델·백엔드 카탈로그 (원격 OTA와 동일 스키마)
├── scripts/
│   └── fetch-sidecars.ps1            # Windows 사이드카(ffmpeg/llama-server/tts-server/crispasr) + ORT DLL 수집
├── crates/
│   ├── ab-core/                      # 2-DB(Global/Project), 마이그레이션, 프로세스(CREATE_NO_WINDOW+Job)/배터리/원드라이브/스왑 가드
│   ├── ab-profiler/                  # CPU/SIMD(AVX2)/가용RAM/대역폭/Direct I/O NVMe/다중드라이브/GPU(CUDA·Vulkan·VRAM) 진단 & 5티어 추천
│   ├── ab-downloader/                # 멀티파일 HTTP Range 이어받기(.part 안전 접미사, 1.5배 디스크 체크), 미러/프록시, SHA-256, 1초 드라이런
│   ├── ab-math/                      # LaTeX/유니코드 → 한국어 구어체, 다자리 수(만/일억/경)·음수·콤마·2x 연쇄 치환, 조사 보정
│   ├── ab-parser/                    # 인코딩/Reflow/EPUB(폰트 난독화 제외 DRM)/unpdf(CJK PDF)/웹소설/표·각주/발음사전 + Phase 1 4단 JSON 복구
│   ├── ab-tts/                       # TTSEngine Trait, 앵커 매니저, 5감정→3앵커 라우터, 슬롯 매퍼, qwentts(tts-server)/Supertonic 3/Kokoro/Custom
│   ├── ab-verifier/                  # CrispASR(Cohere Transcribe 2 GGUF) + 선택 ONNX(128-bin NeMo), WeSpeaker(80-bin Kaldi *32768), G2P+혼용 보정, DSP
│   ├── ab-audio/                     # rubato(44.1k/24k/16k), 페이드, 룸톤, 독백 필터, 2-Pass loudnorm(단문 가드), 4종 내보내기, 스냅샷 보호 고아 GC
│   └── ab-bench/                     # TTS/LLM/ASR 3단계 비교, Effective RTF, 자식 프로세스 스왑 감지, RAM 회수 게이트, CSV/JSON/MD
├── src-tauri/                        # Tauri v2 데스크톱 호스트
│   ├── Cargo.toml
│   ├── build.rs                      # app.manifest 임베딩
│   ├── tauri.conf.json
│   ├── capabilities/
│   │   └── default.json              # Tauri v2 필수 ACL 권한(창 제어, 다이얼로그, 업데이터, 트레이 등)
│   ├── app.manifest                  # Windows UTF-8 / LongPath / PerMonitorV2 DPI 매니페스트
│   ├── binaries/                     # Sidecar (*-x86_64-pc-windows-msvc.exe: ffmpeg, ffprobe, llama-server, tts-server, crispasr-server)
│   ├── runtime/                      # 동봉 DLL (onnxruntime.dll, 필요 시 VC++ 런타임 DLL)
│   └── src/
│       ├── main.rs
│       ├── state.rs                  # AppState (GlobalDb, ActiveProjectDb, ComputePolicy, EngineLease, CancelToken)
│       └── commands/                 # mod.rs, updater.rs, models.rs, wizard.rs, editor.rs, bench.rs, doctor.rs
└── src-ui/                           # React 19 + TypeScript + Tailwind CSS v4 프론트엔드
    ├── package.json                  # react 19, typescript, tailwindcss v4, zustand, @tanstack/react-virtual, lucide-react
    └── src/
        ├── styles/tokens.css
        ├── types/ipc.ts
        ├── stores/                   # appStore, modelStore, projectStore, playerStore, benchStore
        ├── components/               # TitleBar, SidebarRail, WizardStepper, SoundTooltip, ErrorRecoveryCard,
        │                             # RamTrafficPill, ComputeModeBadge, UpdateModal, DownloadQueueBar, MiniPlayer, KaraokeDrawer
        └── pages/                    # OnboardingPage, DashboardPage, Step1ImportPage, Step2ScriptPage,
                                      # Step3VoicesPage, Step4BuildPage, Step5StudioPage, ModelHubPage,
                                      # BenchLabPage, VoiceLibraryPage, DoctorPage, SettingsPage
```

### 2.2 루트 `Cargo.toml` (v2.1 보정)

```toml
[workspace]
resolver = "2"
members = [
    "crates/ab-core",
    "crates/ab-profiler",
    "crates/ab-downloader",
    "crates/ab-math",
    "crates/ab-parser",
    "crates/ab-tts",
    "crates/ab-verifier",
    "crates/ab-audio",
    "crates/ab-bench",
    "src-tauri",
]

[workspace.package]
version = "2.1.0"
edition = "2021"
license = "Apache-2.0"

[workspace.dependencies]
anyhow = "1.0"
thiserror = "2.0"
serde = { version = "1.0", features = ["derive"] }
serde_json = "1.0"
tokio = { version = "1.42", features = ["full"] }
tokio-util = "0.7"
async-trait = "0.1"
tracing = "0.1"
tracing-subscriber = { version = "0.3", features = ["env-filter"] }
rusqlite = { version = "0.32", features = ["bundled"] }
sha2 = "0.10"
hex = "0.4"
regex = "1.11"
once_cell = "1.20"
sysinfo = "0.33"
reqwest = { version = "0.12", features = ["json", "stream", "socks"] }
futures-util = "0.3"
# load-dynamic 강제: System32 구버전 onnxruntime.dll 충돌 차단 및 non-AVX2 사전 게이트 지원
ort = { version = "2.0.0-rc.15", default-features = false, features = ["ndarray", "load-dynamic"] }
ndarray = "0.16"
rustfft = "6.2"
hound = "3.5"
rubato = "0.16"
chardetng = "0.1"
encoding_rs = "0.8"
quick-xml = "0.37"
zip = "2.2"
# pdf-extract 0.7 대체: Adobe CMap 및 한국어 줄바꿈 단어 복원 지원 순수 Rust PDF 파서
unpdf = "0.56"
trash = "5.2"
chrono = { version = "0.4", features = ["serde"] }
uuid = { version = "1.11", features = ["v4"] }
libc = "0.2"
windows-sys = { version = "0.59", features = [
    "Win32_Foundation",
    "Win32_System_JobObjects",
    "Win32_System_Threading",
    "Win32_System_Power",
    "Win32_System_ProcessStatus",
    "Win32_Storage_FileSystem",
    "Win32_System_LibraryLoader",
    "Win32_Graphics_Dxgi",
] }
```

### 2.3 Tauri v2 배포·보안·업데이터 설정 (`src-tauri/tauri.conf.json`)

```json
{
  "$schema": "https://schema.tauri.app/config/2",
  "productName": "VoxForge",
  "version": "2.1.0",
  "identifier": "org.voxforge.desktop",
  "build": {
    "beforeDevCommand": "npm --prefix src-ui run dev",
    "devUrl": "http://localhost:1420",
    "beforeBuildCommand": "npm --prefix src-ui run build",
    "frontendDist": "../src-ui/dist"
  },
  "app": {
    "windows": [
      {
        "label": "main",
        "title": "VoxForge",
        "width": 1280,
        "height": 800,
        "minWidth": 1024,
        "minHeight": 680,
        "decorations": false,
        "resizable": true,
        "center": true
      }
    ],
    "security": {
      "csp": "default-src 'self' asset: http://asset.localhost https://asset.localhost; media-src 'self' asset: http://asset.localhost https://asset.localhost blob:; img-src 'self' asset: http://asset.localhost https://asset.localhost data:; style-src 'self' 'unsafe-inline';",
      "assetProtocol": {
        "enable": true,
        "scope": ["$LOCALAPPDATA/VoxForge/**", "$APPDATA/VoxForge/**"]
      }
    }
  },
  "bundle": {
    "active": true,
    "targets": ["nsis"],
    "createUpdaterArtifacts": true,
    "externalBin": [
      "binaries/ffmpeg",
      "binaries/ffprobe",
      "binaries/llama-server",
      "binaries/tts-server",
      "binaries/crispasr-server"
    ],
    "resources": [
      "runtime/*",
      "../config/models_manifest.json"
    ],
    "windows": {
      "webviewInstallMode": {
        "type": "downloadBootstrapper"
      },
      "nsis": {
        "displayLanguageSelector": false,
        "languages": ["Korean", "English"],
        "installMode": "currentUser",
        "compression": "lzma"
      }
    }
  },
  "plugins": {
    "updater": {
      "pubkey": "",
      "endpoints": []
    }
  }
}
```

> [!NOTE]
> * **동적 다중 드라이브 권한:** `assetProtocol.scope`에 위험한 `"**"`를 넣지 않고, 앱 기동 및 `migrate_data_directory` 실행 시 Rust에서 `app.asset_protocol_scope().allow_directory(&data_root, true)`로 실제 데이터 폴더만 개방한다.
> * **데모 오디오 CSP 준수:** 모델 허브의 3초 미리듣기는 프론트엔드에서 원격 URL을 직접 `<audio>`에 넣지 않고, Rust가 `%LOCALAPPDATA%\VoxForge\cache\demos\`에 캐싱한 뒤 `convertFileSrc(local_path)`(`asset:`)로 재생한다.
> * **업데이터 안전 기본값:** GitHub Releases 파이프라인 연결 전 로컬 개발 빌드에서는 `pubkey`/`endpoints`가 비어 있어도 오류가 나지 않고 `"로컬 빌드 모드 (업데이트 서버 미연결)"` 상태로 우아하게 동작한다. CI 릴리스 시 `TAURI_SIGNING_PRIVATE_KEY`와 `tauri.release.conf.json` 오버레이로 주입한다.

### 2.4 Tauri v2 필수 ACL 권한 파일 (`src-tauri/capabilities/default.json`)

```json
{
  "$schema": "../gen/schemas/desktop-schema.json",
  "identifier": "default",
  "description": "VoxForge 메인 창 기본 권한 (커스텀 타이틀바, 다이얼로그, 업데이터, 이벤트)",
  "windows": ["main"],
  "permissions": [
    "core:default",
    "core:window:allow-minimize",
    "core:window:allow-toggle-maximize",
    "core:window:allow-close",
    "core:window:allow-hide",
    "core:window:allow-show",
    "core:window:allow-set-focus",
    "core:window:allow-start-dragging",
    "core:window:allow-is-maximized",
    "dialog:allow-open",
    "dialog:allow-save",
    "updater:default"
  ]
}
```

### 2.5 Windows UTF-8 및 긴 경로 매니페스트 (`src-tauri/app.manifest`)

`src-tauri/build.rs`에서 `tauri_build::WindowsAttributes::new().app_manifest(include_str!("app.manifest"))`로 임베딩하여 한글 경로 인코딩 깨짐과 260자 경로 제한을 원천 차단한다.

```xml
<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0"
          xmlns:asmv3="urn:schemas-microsoft-com:asm.v3">
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <activeCodePage xmlns="http://schemas.microsoft.com/SMI/2019/WindowsSettings">UTF-8</activeCodePage>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
</assembly>
```

---

## 3. 가변형 PC 하드웨어 티어, 자동 추천 & 동적 모델 카탈로그 (`config/models_manifest.json`)

### 3.1 5단계 적응형 하드웨어 티어 및 가변 운영 매트릭스 (`ab-profiler`)

앱 최초 실행 및 작업 시작 전 PC의 **CPU(`AVX2`, 코어) · 가용 RAM · NVMe · GPU(CUDA/Vulkan/DirectML 및 가용 VRAM)**를 자동 측정해 아래 5개 티어 중 하나를 배정하고, **기본 실행 장치(`ComputeDevice`: `Auto` / `CpuOnly` / `Vulkan` / `Cuda`)**와 **최적 AI 조합**을 추천한다.

| 티어 | 감지 조건 | 기본 연산 장치 | 자동 추천 AI 조합 (책 분석 · 목소리 · 검수) | 파이프라인 & 가변 안전 정책 |
| :--- | :--- | :--- | :--- | :--- |
| **Tier S (`GPU 고성능 PC`)** | NVIDIA CUDA 또는 AMD/Intel Vulkan GPU (가용 VRAM $\ge 8\text{ GB}$) & 가용 RAM $\ge 16\text{ GB}$ | `GPU 가속 (CUDA/Vulkan)` + OOM 시 CPU 자동 폴백 | `Qwen3.5-9B` 또는 `Qwen4-35B-A3B` + `Qwen3-TTS 1.7B/0.6B` + `Transcribe 2 (Nano/2B)` | `SplitPipeline` 허용, GPU 오프로딩(`-ngl auto`), 배터리 구동 시 절전 자동 축소 |
| **Tier A (`CPU 대용량·NVMe PC`)** | GPU 없음(또는 VRAM $< 6\text{ GB}$) & 가용 RAM $\ge 19.0\text{ GB}$ & NVMe & 여유 디스크 $\ge 35\text{ GB}$ & `AVX2` | `CPU 전용` (선택적 엔트리 GPU 부분 오프로드) | `Qwen4-35B-A3B (UD-IQ3_XXS + --ple SSD)` + `Qwen3-TTS 0.6B` + `Transcribe 2 (Nano/2B)` | `StrictExclusive` 강제 (Phase 전환 시 LLM 완전 해제 후 TTS 기동) |
| **Tier B (`표준 균형 PC`)** | 가용 RAM $10.0 \sim 18.9\text{ GB}$ & `AVX2` (GPU 없음 또는 VRAM $4 \sim 6\text{ GB}$) | GPU 있으면 `부분 GPU`, 없으면 `CPU 전용` | `Qwen3.5-9B (Q4)` (또는 NVMe+$14.5\text{ GB}$ 시 `Qwen4 IQ2_XXS`) + `Qwen3-TTS 0.6B` + `Transcribe 2 Nano` | RAM $\ge 12\text{ GB}$ & 경량 스택 시 `SplitPipeline`, 미만 시 `StrictExclusive` |
| **Tier C (`저사양 CPU PC`)** | GPU 없음 & 가용 RAM $6.0 \sim 9.9\text{ GB}$ & `AVX2` | `CPU 전용` | `Qwen3.5-4B (Q4)` + `Supertonic 3 ONNX (44.1kHz)` + `Transcribe 2 Nano (Q4)` | `StrictExclusive` 강제, 소음 `보통`/`조용` 권장, 1챕터 우선 체험 유도 |
| **Tier D (`초저사양·구형 PC`)** | 가용 RAM $< 6.0\text{ GB}$ **또는 `AVX2` 미지원 CPU** | `CPU 안전 모드 (SSE4.2)` | **규칙 기반 대본 분석기**(또는 4B 경량) + `Supertonic 3` (no-AVX2 호환 시) / Windows SAPI5 폴백 + **DSP 단독 검수**(ASR 선택적 ON) | `StrictExclusive` 강제, **AVX2 전용 `onnxruntime.dll` 로딩 원천 차단**, 크래시 0% 보장 |

* **가변 운영 3대 실시간 룰:**
  1. **GPU 백엔드팩 온디맨드 확장:** 기본 설치본은 모든 Windows PC에서 켜지는 **CPU 엔진**을 내장한다. `Tier S`/`Tier B(GPU)`가 감지되면 온보딩·모델 허브에 **`[⚡ 내 GPU(NVIDIA/Vulkan) 가속팩 설치 (~120 MB)]`** 추천 배너를 띄워 1클릭으로 3~10배 속도 향상을 활성화할 수 있게 한다. (원하지 않거나 GPU가 없으면 설치 없이 CPU로 그대로 운영)
  2. **런타임 자동 강등(Graceful Degradation):** 제작 시작 시점에 다른 앱(크롬 등) 때문에 실제 가용 RAM이 선택한 모델 최소치 아래로 떨어지면, 크래시 대신 **`[다른 앱 닫고 다시 확인]`** 또는 **`[지금 메모리에 맞는 경량 모델로 즉시 실행]`** 선택 카드를 띄운다.
  3. **GPU → CPU 무중단 폴백:** GPU 백엔드 실행 중 VRAM 부족(OOM) 또는 장치 리셋이 감지되면, `EngineLease`가 해당 사이드카를 안전 종료하고 `-ngl 0` / `--device cpu`로 자동 재기동한 뒤 현재 청크부터 이어서 합성한다.

### 3.2 3계층 자동·수동 업데이트 계약 (`src-tauri/src/commands/updater.rs`)

* **앱 시작 시 자동 확인:** `app_settings.auto_check_updates == true`이고 업데이터 엔드포인트가 구성된 경우 백그라운드로 1회 조회한다. 오프라인이거나 로컬 빌드(엔드포인트 미설정)면 에러 없이 조용히 통과한다.
* **사용자 수동 확인 (`check_app_update_manual`):** 타이틀바 `[🔄]` 또는 설정 **`[🔄 지금 업데이트 확인]`** 클릭 시 `UpToDate` / `UpdateAvailable` / `Offline` / `LocalBuildUnconfigured` / `Error` 상태를 반환한다.
* **업데이트 실행 (`install_app_update`):** 유휴 상태면 Ed25519 서명 검증 후 안전 재시작, 제작/다운로드 중이면 `pending_after_job = true` 예약 후 현재 작업 완료 직후 적용.
* **원격 모델 카탈로그 OTA (`sync_remote_model_manifest`):** `[🔄 새 모델 목록 확인]`으로 `models_manifest.json` 최신본을 동기화해 신규 모델·GPU 가속팩에 `[✨ NEW]` 배지를 즉시 노출한다.

### 3.3 보정된 모델 카탈로그 스키마 (`config/models_manifest.json`)

기본 탑재 11종 모델(+ 선택 수식 OCR 1종 + 선택 GPU 백엔드팩):
* **1. 책 분석 AI (LLM 4종 + 규칙 기반 0GB 내장):** `qwen4_35b_iq3` ($\ge 19.0\text{ GB}$ + NVMe + `--ple`), `qwen4_35b_iq2` ($\ge 14.5\text{ GB}$ + NVMe + `--ple`), `qwen35_9b_q4` ($\ge 8.0\text{ GB}$), `qwen35_4b_q4` ($\ge 4.5\text{ GB}$), *(내장)* `rule_based_parser` ($0\text{ GB}$, Tier D 안전망).
* **2. 목소리 AI (TTS 4종):** `qwen3_17b_anchor` ($\ge 5.0\text{ GB}$, Talker + Tokenizer 2-GGUF, VoiceDesign), `qwen3_06b_base` ($\ge 2.5\text{ GB}$, Talker + Tokenizer 2-GGUF, 본편 클로닝), `supertonic3_onnx` ($\ge 0.6\text{ GB}$, **44.1 kHz**, 초고속 CPU 다국어 31언어), `kokoro_82m_en` ($\ge 0.8\text{ GB}$, 영어 원서 전용).
* **3. 발음·음색 검수 AI (QA 3종 + 선택 수식 OCR 1종):** `cohere_transcribe2_nano` ($\ge 0.8\text{ GB}$, **`CrispASR` GGUF**, `verbatim` 1차), `cohere_transcribe2_2b` ($\ge 3.0\text{ GB}$, **`CrispASR` GGUF**, `verbatim` 2차 + 10ms 정렬), `wespeaker_resnet34` ($\ge 0.2\text{ GB}$, ONNX 화자 임베딩), *(선택)* `rapid_latex_ocr_onnx`.

```json
{
  "manifest_version": "2026.12.2",
  "updated_at": "2026-12-12T12:00:00Z",
  "models": [
    {
      "model_id": "qwen4_35b_iq3",
      "display_name": "Qwen4-35B-A3B (3-bit + NVMe PLE)",
      "role": "LlmAnalysis",
      "backend": "llama_server",
      "supported_devices": ["cpu", "vulkan", "cuda"],
      "is_new": true,
      "min_available_ram_gb": 19.0,
      "min_vram_gb_for_gpu": 8.0,
      "requires_nvme": true,
      "min_free_disk_gb": 38.0,
      "requires_avx2": true,
      "default_ctx": 6144,
      "extra_args": ["--mmap", "--no-mmproj", "--no-mlock", "-ctk", "q8_0", "-ctv", "q8_0"],
      "ple_relative_path": "llm/qwen4-35b-a3b/Qwen4-35B-A3B-engram-Q8_0.gguf",
      "supported_langs": ["ko", "en", "ja"],
      "scores": { "speed": 2, "quality": 5, "ram_burden": 5 },
      "tags": ["최상급 대본분석", "복잡한 장편", "NVMe 필수"],
      "short_guide": "등장인물이 많은 장편 소설의 문맥과 별칭을 가장 정확하게 정리합니다.",
      "demo_audio_url": null,
      "files": [
        {
          "relative_path": "llm/qwen4-35b-a3b/Qwen4-35B-A3B-UD-IQ3_XXS-00001-of-00002.gguf",
          "role_tag": "model_primary",
          "size_bytes": 10000000000,
          "sha256": "PIN_ON_RELEASE",
          "urls": ["https://huggingface.co/unsloth/Qwen4-35B-A3B-GGUF/resolve/main/..."]
        },
        {
          "relative_path": "llm/qwen4-35b-a3b/Qwen4-35B-A3B-UD-IQ3_XXS-00002-of-00002.gguf",
          "role_tag": "model_shard",
          "size_bytes": 8790481920,
          "sha256": "PIN_ON_RELEASE",
          "urls": ["https://huggingface.co/unsloth/Qwen4-35B-A3B-GGUF/resolve/main/..."]
        },
        {
          "relative_path": "llm/qwen4-35b-a3b/Qwen4-35B-A3B-engram-Q8_0.gguf",
          "role_tag": "ple_table",
          "size_bytes": 15000000000,
          "sha256": "PIN_ON_RELEASE",
          "urls": ["https://huggingface.co/unsloth/Qwen4-35B-A3B-GGUF/resolve/main/engram/..."]
        }
      ]
    },
    {
      "model_id": "qwen3_06b_base",
      "display_name": "Qwen3-TTS 0.6B (본편 클로닝 추천)",
      "role": "TtsMain",
      "backend": "qwentts_server",
      "supported_devices": ["cpu", "vulkan", "cuda"],
      "is_new": false,
      "min_available_ram_gb": 2.5,
      "min_vram_gb_for_gpu": 4.0,
      "requires_nvme": false,
      "min_free_disk_gb": 2.5,
      "requires_avx2": true,
      "sample_rate": 24000,
      "supports_cloning": true,
      "supports_voice_design": false,
      "supported_langs": ["ko", "en", "ja"],
      "scores": { "speed": 3, "quality": 4, "ram_burden": 2 },
      "tags": ["다화자 추천", "목소리 고정", "한국어 자연스러움"],
      "short_guide": "고정해 둔 캐릭터 목소리로 장편 소설 전체를 일관되게 낭독합니다.",
      "demo_audio_url": null,
      "files": [
        {
          "relative_path": "tts/qwen3-06b/qwen-talker-0.6b-base-q8_0.gguf",
          "role_tag": "talker",
          "size_bytes": 950000000,
          "sha256": "PIN_ON_RELEASE",
          "urls": ["https://huggingface.co/Serveurperso/Qwen3-TTS-GGUF/resolve/main/..."]
        },
        {
          "relative_path": "tts/qwen3-shared/qwen-tokenizer-12hz-f32.gguf",
          "role_tag": "tokenizer",
          "size_bytes": 380000000,
          "sha256": "PIN_ON_RELEASE",
          "urls": ["https://huggingface.co/Serveurperso/Qwen3-TTS-GGUF/resolve/main/..."]
        }
      ]
    },
    {
      "model_id": "supertonic3_onnx",
      "display_name": "Supertonic 3 (초고속 저사양 CPU 추천)",
      "role": "TtsMain",
      "backend": "supertonic_ort",
      "supported_devices": ["cpu", "directml"],
      "is_new": true,
      "min_available_ram_gb": 1.2,
      "min_vram_gb_for_gpu": null,
      "requires_nvme": false,
      "min_free_disk_gb": 0.8,
      "requires_avx2": true,
      "sample_rate": 44100,
      "supports_cloning": false,
      "supports_voice_design": false,
      "supported_langs": ["ko", "en", "ja"],
      "scores": { "speed": 5, "quality": 4, "ram_burden": 1 },
      "tags": ["초고속", "저사양 추천", "한국어 44.1kHz"],
      "short_guide": "GPU 없는 저사양 PC에서도 매우 빠르고 또렷하게 한국어를 읽는 경량 엔진입니다.",
      "demo_audio_url": null,
      "files": [
        { "relative_path": "tts/supertonic3/text_encoder.onnx", "role_tag": "onnx", "size_bytes": 120000000, "sha256": "PIN_ON_RELEASE", "urls": ["https://huggingface.co/Supertone/supertonic-3/resolve/main/..."] },
        { "relative_path": "tts/supertonic3/latent_denoiser.onnx", "role_tag": "onnx", "size_bytes": 180000000, "sha256": "PIN_ON_RELEASE", "urls": ["https://huggingface.co/Supertone/supertonic-3/resolve/main/..."] },
        { "relative_path": "tts/supertonic3/voice_decoder.onnx", "role_tag": "onnx", "size_bytes": 110000000, "sha256": "PIN_ON_RELEASE", "urls": ["https://huggingface.co/Supertone/supertonic-3/resolve/main/..."] },
        { "relative_path": "tts/supertonic3/tts.json", "role_tag": "config", "size_bytes": 16000, "sha256": "PIN_ON_RELEASE", "urls": ["https://huggingface.co/Supertone/supertonic-3/resolve/main/..."] },
        { "relative_path": "tts/supertonic3/voice_styles_bundle.zip", "role_tag": "styles", "size_bytes": 25000000, "sha256": "PIN_ON_RELEASE", "urls": ["https://huggingface.co/Supertone/supertonic-3/resolve/main/..."] }
      ]
    },
    {
      "model_id": "cohere_transcribe2_nano",
      "display_name": "Cohere Transcribe 2 Nano (450M 고속 검수)",
      "role": "AsrVerifier",
      "backend": "crispasr_gguf",
      "supported_devices": ["cpu", "vulkan", "cuda"],
      "asr_tier": 1,
      "forced_mode": "verbatim",
      "min_available_ram_gb": 0.8,
      "min_vram_gb_for_gpu": 2.0,
      "requires_nvme": false,
      "min_free_disk_gb": 1.0,
      "requires_avx2": false,
      "sample_rate": 16000,
      "supported_langs": ["ko", "en", "ja"],
      "scores": { "speed": 5, "quality": 4, "ram_burden": 1 },
      "tags": ["필수 1차 검수", "초경량", "단일 GGUF", "CPU/GPU 겸용"],
      "short_guide": "모든 문장의 발음 누락과 말꼬리 잘림을 초고속으로 1차 검사합니다.",
      "files": [
        {
          "relative_path": "asr/transcribe2-nano/cohere-transcribe-2.0-nano-q8_0.gguf",
          "role_tag": "gguf",
          "size_bytes": 520000000,
          "sha256": "PIN_ON_RELEASE",
          "urls": ["https://huggingface.co/cstr/cohere-transcribe-2.0-nano-GGUF/resolve/main/..."]
        }
      ]
    }
  ]
}
```

---

# Part II. Rust 백엔드 & 가변형 AI 엔진 상세 설계

## 4. `ab-core`: 2-DB 아키텍처, 안전 마이그레이션, OS 시스템 가드

단일 DB에 모든 것을 몰아넣지 않고 **글로벌 DB(앱·모델·성우함·벤치마크)**와 **프로젝트별 DB(책 1권 단위)**로 완전히 분리한다.

### 4.1 안전 스키마 마이그레이션 (`crates/ab-core/src/db.rs`)

모든 SQLite 연결은 `Arc<tokio::sync::Mutex<Connection>>` 래퍼(`DbHandle`)로 감싸 안전하게 공유하며, 업그레이드 직전 `.sqlite.v{N}.bak` 자동 백업을 수행한다.

```rust
pub const CURRENT_GLOBAL_DB_VERSION: i32 = 1;
pub const CURRENT_PROJECT_DB_VERSION: i32 = 1;

pub fn open_with_safe_migration(
    db_path: &std::path::Path,
    target_version: i32,
    migrate_fn: impl FnOnce(&rusqlite::Connection, i32) -> anyhow::Result<()>,
) -> anyhow::Result<rusqlite::Connection> {
    let existed = db_path.exists();
    let conn = rusqlite::Connection::open(db_path)?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA busy_timeout = 5000;
         PRAGMA foreign_keys = ON;",
    )?;
    let cur_ver: i32 = conn.query_row("PRAGMA user_version;", [], |r| r.get(0))?;
    if cur_ver < target_version {
        if existed && cur_ver > 0 {
            let bak = db_path.with_extension(format!("sqlite.v{}.bak", cur_ver));
            let _ = std::fs::copy(db_path, bak);
        }
        migrate_fn(&conn, cur_ver)?;
        conn.execute_batch(&format!("PRAGMA user_version = {};", target_version))?;
    }
    Ok(conn)
}
```

### 4.2 글로벌 DB 스키마 (`%LOCALAPPDATA%\VoxForge\global.sqlite`)

```sql
CREATE TABLE IF NOT EXISTS app_settings (
    key TEXT PRIMARY KEY,
    value_json TEXT NOT NULL
);
-- 주요 키: data_root_dir, default_output_dir, theme, font_scale, expert_mode,
--         auto_check_updates, cpu_noise_mode, compute_device_policy ("Auto"|"CpuOnly"|"Vulkan"|"Cuda"),
--         proxy_url, default_llm_id, default_tts_id, default_asr_id

CREATE TABLE IF NOT EXISTS projects_index (
    project_id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    author TEXT NOT NULL,
    book_mode TEXT NOT NULL,           -- "SingleNarrator" | "MultiSpeakerDrama"
    workspace_dir TEXT NOT NULL,       -- OneDrive 제외 영역
    cover_path TEXT,
    current_step INTEGER NOT NULL,     -- 1..5
    progress_ratio REAL NOT NULL DEFAULT 0.0,
    total_duration_ms INTEGER NOT NULL DEFAULT 0,
    last_output_path TEXT,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS global_voices (
    voice_id TEXT PRIMARY KEY,
    display_name TEXT NOT NULL,
    tags_json TEXT NOT NULL,
    gender TEXT NOT NULL,
    age_band TEXT NOT NULL,
    voice_prompt TEXT NOT NULL,
    anchor_wav_path TEXT NOT NULL,
    anchor_transcript TEXT NOT NULL,
    anchor_embedding BLOB NOT NULL,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS installed_models (
    model_id TEXT PRIMARY KEY,
    is_custom INTEGER NOT NULL DEFAULT 0,
    role TEXT NOT NULL,
    backend TEXT NOT NULL,
    local_root_dir TEXT NOT NULL,
    total_size_bytes INTEGER NOT NULL,
    verified_sha256 INTEGER NOT NULL DEFAULT 1,
    custom_endpoint_url TEXT,
    installed_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS benchmark_history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    hardware_fingerprint TEXT NOT NULL,
    compute_device TEXT NOT NULL,      -- "cpu" | "vulkan" | "cuda" | "directml"
    stage TEXT NOT NULL,               -- "tts" | "llm" | "asr"
    model_id TEXT NOT NULL,
    dataset_kind TEXT NOT NULL,        -- "golden" | "user_book"
    raw_rtf REAL,
    effective_rtf REAL,
    avg_retries REAL,
    tokens_per_sec REAL,
    peak_ram_mb REAL NOT NULL,
    swap_pressure_events INTEGER NOT NULL,
    cer_score REAL,
    speaker_sim_score REAL,
    json_pass_rate REAL,
    user_blind_votes INTEGER NOT NULL DEFAULT 0,
    measured_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS night_queue (
    queue_id INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id TEXT NOT NULL,
    status TEXT NOT NULL,              -- "Queued" | "Running" | "Done" | "PausedBattery" | "Failed"
    post_action TEXT NOT NULL,         -- "None" | "Sleep" | "Shutdown"
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS experiment_presets (
    preset_id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    config_json TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
```

### 4.3 프로젝트별 DB 스키마 (`workspaces/{project_id}/project.sqlite`)

```sql
CREATE TABLE IF NOT EXISTS project_meta (
    key TEXT PRIMARY KEY,
    value_json TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS chapters (
    chapter_idx INTEGER PRIMARY KEY,
    title TEXT NOT NULL,
    is_included INTEGER NOT NULL DEFAULT 1,
    source_filename TEXT
);

CREATE TABLE IF NOT EXISTS characters (
    canonical_id TEXT PRIMARY KEY,
    display_name TEXT NOT NULL,
    aliases_json TEXT NOT NULL,
    role_type TEXT NOT NULL,           -- "Narrator" | "Main" | "Supporting" | "ExtraPool" | "SystemVoice"
    gender TEXT NOT NULL,
    age_band TEXT NOT NULL,
    color_hex TEXT NOT NULL,
    voice_prompt TEXT NOT NULL,
    anchor_wav_path TEXT NOT NULL,
    anchor_transcript TEXT NOT NULL,
    anchor_embedding BLOB,
    intense_anchor_path TEXT,
    soft_anchor_path TEXT,
    preset_fallback TEXT,
    fixed_seed INTEGER NOT NULL,
    is_locked INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS character_merge_history (
    merge_id INTEGER PRIMARY KEY AUTOINCREMENT,
    target_id TEXT NOT NULL,
    merged_character_json TEXT NOT NULL,
    affected_chunk_ids_json TEXT NOT NULL,
    merged_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS pronunciation_dict (
    source_term TEXT PRIMARY KEY,
    spoken_form TEXT NOT NULL,
    is_regex INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS chunks (
    chunk_id TEXT PRIMARY KEY,
    chapter_idx INTEGER NOT NULL,
    seq_idx INTEGER NOT NULL,
    lang TEXT NOT NULL,                -- "ko" | "en" | "ja"
    speaker_id TEXT NOT NULL,
    speaker_confidence REAL NOT NULL,
    emotion TEXT NOT NULL,             -- "Neutral" | "Soft" | "Intense" | "Joyful" | "Tense"
    is_monologue INTEGER NOT NULL DEFAULT 0,
    continuation INTEGER NOT NULL DEFAULT 0,
    speed_rate REAL NOT NULL DEFAULT 1.0,
    pause_after_ms INTEGER NOT NULL DEFAULT 300,
    display_text TEXT NOT NULL,
    tts_input_text TEXT NOT NULL,
    verify_ref_text TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    status TEXT NOT NULL,              -- Pending | AmbiguousSpeaker | Synthesized | Passed | Warning | RetryScheduled | NeedsManualFix
    retry_count INTEGER NOT NULL DEFAULT 0,
    last_cer REAL,
    last_speaker_sim REAL,
    last_reason TEXT,
    wav_path TEXT,
    prev_wav_path TEXT,
    actual_duration_ms INTEGER,
    word_timestamps_json TEXT,
    FOREIGN KEY(chapter_idx) REFERENCES chapters(chapter_idx),
    FOREIGN KEY(speaker_id) REFERENCES characters(canonical_id)
);
CREATE INDEX IF NOT EXISTS idx_chunks_chapter_seq ON chunks(chapter_idx, seq_idx);
CREATE INDEX IF NOT EXISTS idx_chunks_status ON chunks(status);

CREATE TABLE IF NOT EXISTS chapter_cache (
    chapter_idx INTEGER PRIMARY KEY,
    chapter_title TEXT NOT NULL,
    aggregate_hash TEXT NOT NULL,
    m4a_path TEXT NOT NULL,
    duration_ms INTEGER NOT NULL,
    cues_json TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS edit_snapshots (
    snapshot_id INTEGER PRIMARY KEY AUTOINCREMENT,
    label TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    referenced_wavs_json TEXT NOT NULL DEFAULT '[]', -- 고아 WAV GC 보호 목록
    created_at TEXT NOT NULL
);
```

### 4.4 OS 시스템 가드 (`crates/ab-core/src/system_guards.rs` & `process_guard.rs`)

```rust
// crates/ab-core/src/system_guards.rs
use anyhow::{bail, Result};
use std::path::Path;

/// 1. OneDrive 동기화 경로 감지
pub fn is_onedrive_managed_path(path: &Path) -> bool {
    let lower = path.to_string_lossy().to_lowercase();
    if lower.contains("onedrive") { return true; }
    for env_key in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
        if let Ok(od) = std::env::var(env_key) {
            if !od.is_empty() && lower.starts_with(&od.to_lowercase()) { return true; }
        }
    }
    false
}

/// 2. 사이드카 실행 전 파일 존재 검증 + Win32 실행 실패 코드 분류
pub fn verify_sidecar_alive(binary_path: &Path) -> Result<()> {
    if !binary_path.exists() {
        bail!(
            "ERR_DEFENDER_QUARANTINED: 엔진 파일({})을 찾을 수 없습니다. Windows 보안(Defender) 격리 여부를 확인해 주세요.",
            binary_path.display()
        );
    }
    Ok(())
}

pub fn classify_sidecar_spawn_error(err: &std::io::Error, binary_path: &Path) -> anyhow::Error {
    match err.raw_os_error() {
        Some(225) | Some(5) => anyhow::anyhow!(
            "ERR_DEFENDER_QUARANTINED: Windows 보안이 {} 실행을 차단했습니다 (OS 오류 {:?}).",
            binary_path.display(), err.raw_os_error()
        ),
        Some(126) | Some(-1073741515) => anyhow::anyhow!(
            "ERR_RUNTIME_DLL_MISSING: 필수 C++ 런타임 DLL이 누락되어 {}를 실행할 수 없습니다.",
            binary_path.display()
        ),
        _ => anyhow::anyhow!("사이드카 실행 실패 ({}): {}", binary_path.display(), err),
    }
}

/// 3. 노트북 전원·배터리 상태 조회 (20% 이하 시 자동 일시정지)
#[derive(Debug, Clone, Copy)]
pub struct PowerStatus {
    pub on_ac_power: bool,
    pub battery_percent: Option<u8>,
}

pub fn query_power_status() -> PowerStatus {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
        let mut s: SYSTEM_POWER_STATUS = std::mem::zeroed();
        if GetSystemPowerStatus(&mut s) != 0 {
            return PowerStatus {
                on_ac_power: s.ACLineStatus == 1,
                battery_percent: if s.BatteryLifePercent <= 100 { Some(s.BatteryLifePercent) } else { None },
            };
        }
    }
    PowerStatus { on_ac_power: true, battery_percent: None }
}

/// 4. 장시간 합성 중 Windows 자동 절전 방지 가드 (RAII)
pub struct SleepInhibitGuard;

impl SleepInhibitGuard {
    pub fn acquire() -> Self {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::System::Power::{
                SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED,
            };
            SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
        }
        Self
    }
}

impl Drop for SleepInhibitGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS};
            SetThreadExecutionState(ES_CONTINUOUS);
        }
    }
}

/// 5. 대상 프로세스(자식 엔진 포함) 메모리·스왑 압박 계측 (v2.1 수정)
#[derive(Debug, Clone, Copy, Default)]
pub struct ProcessMemorySnapshot {
    pub working_set_mb: f64,
    pub private_usage_mb: f64,
    pub swap_backed_mb: f64, // PrivateUsage > WorkingSet일 때 페이지파일 스왑 압박 추정치
}

#[cfg(windows)]
pub fn query_target_process_memory(process_handle: isize) -> ProcessMemorySnapshot {
    use std::mem::{size_of, zeroed};
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX,
    };
    unsafe {
        let mut pmc: PROCESS_MEMORY_COUNTERS_EX = zeroed();
        pmc.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        if K32GetProcessMemoryInfo(
            process_handle as *mut _,
            (&mut pmc as *mut PROCESS_MEMORY_COUNTERS_EX) as *mut _,
            pmc.cb,
        ) != 0
        {
            let ws = pmc.WorkingSetSize as f64 / (1024.0 * 1024.0);
            let priv_mb = pmc.PrivateUsage as f64 / (1024.0 * 1024.0);
            return ProcessMemorySnapshot {
                working_set_mb: ws,
                private_usage_mb: priv_mb,
                swap_backed_mb: (priv_mb - ws).max(0.0),
            };
        }
    }
    ProcessMemorySnapshot::default()
}
```

* **`process_guard.rs` 구현 규약 (v2.1 보정):**
  * Windows에서는 `CreateProcessW`에 **`CREATE_SUSPENDED | CREATE_NO_WINDOW (0x08000000)`**를 전달해 검은 콘솔 창 없이 정지 상태로 생성 → `CreateJobObjectW` + `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` + `AssignProcessToJobObject` → `ResumeThread`.
  * `Drop` 시 `TerminateProcess` + `WaitForSingleObject` + `CloseHandle`로 Phase 전환 메모리(최대 18 GB)를 즉시 OS로 회수한다.
  * 상주 HTTP 서버(`llama-server`, `tts-server`, `crispasr-server`)는 `TcpListener::bind("127.0.0.1:0")`로 가용 포트를 선점·해제한 직후 해당 포트와 랜덤 Bearer API 키를 전달하고 `/health` 폴링(타임아웃 60초) 완료 후 준비 완료로 전환한다.

---

## 5. `ab-downloader`: 멀티파일·미러·프록시·이어받기 & 커스텀 1초 드라이런

```rust
// crates/ab-downloader/src/lib.rs (v2.1 보정: .part 접미사 충돌 해결 + 디스크 1.5배 여유 검사 구현)
use anyhow::{bail, Context, Result};
use futures_util::StreamExt;
use reqwest::header::RANGE;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use tokio::fs::OpenOptions;
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadFileSpec {
    pub relative_path: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub urls: Vec<String>,
}

/// 확장자 교체가 아닌 ".part" 접미사 추가로 encoder.onnx / encoder.onnx_data 충돌 방지
pub fn make_part_path(final_path: &Path) -> PathBuf {
    let mut os: OsString = final_path.as_os_str().to_os_string();
    os.push(".part");
    PathBuf::from(os)
}

pub fn check_free_disk_space(dest_root: &Path, required_bytes: u64) -> Result<()> {
    let safety_bytes = (required_bytes as f64 * 1.5) as u64;
    let disks = sysinfo::Disks::new_with_refreshed_list();
    let canonical = dest_root.canonicalize().unwrap_or_else(|_| dest_root.to_path_buf());
    if let Some(disk) = disks
        .iter()
        .filter(|d| canonical.starts_with(d.mount_point()))
        .max_by_key(|d| d.mount_point().as_os_str().len())
    {
        if disk.available_space() < safety_bytes {
            bail!(
                "ERR_DISK_LOW: 필요 안전 여유 공간 {:.2} GB (현재 {:.2} GB)",
                safety_bytes as f64 / 1e9,
                disk.available_space() as f64 / 1e9
            );
        }
    }
    Ok(())
}

pub async fn download_file_resumable(
    client: &reqwest::Client,
    spec: &DownloadFileSpec,
    dest_root: &Path,
    cancel: &CancellationToken,
    mut on_bytes: impl FnMut(u64, u64),
) -> Result<PathBuf> {
    let final_path = dest_root.join(&spec.relative_path);
    if let Some(parent) = final_path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    check_free_disk_space(dest_root, spec.size_bytes)?;

    let part_path = make_part_path(&final_path);
    let mut existing_len = tokio::fs::metadata(&part_path).await.map(|m| m.len()).unwrap_or(0);

    let mut last_err = None;
    for url in &spec.urls {
        let mut req = client.get(url);
        if existing_len > 0 {
            req = req.header(RANGE, format!("bytes={}-", existing_len));
        }
        let resp = match req.send().await {
            Ok(r) if r.status().is_success() || r.status().as_u16() == 206 => r,
            Ok(r) => { last_err = Some(anyhow::anyhow!("HTTP {} from {}", r.status(), url)); continue; }
            Err(e) => { last_err = Some(e.into()); continue; }
        };

        let append = resp.status().as_u16() == 206;
        if !append { existing_len = 0; }
        let mut file = OpenOptions::new().create(true).write(true).append(append).truncate(!append).open(&part_path).await?;

        let mut stream = resp.bytes_stream();
        let mut downloaded = existing_len;
        while let Some(chunk) = stream.next().await {
            if cancel.is_cancelled() { file.flush().await?; bail!("ERR_DOWNLOAD_PAUSED"); }
            let data = chunk?;
            file.write_all(&data).await?;
            downloaded += data.len() as u64;
            on_bytes(downloaded, spec.size_bytes);
        }
        file.flush().await?;
        drop(file);

        if !spec.sha256.is_empty() && !spec.sha256.starts_with("PIN_") {
            let actual = compute_file_sha256(&part_path).await?;
            if !actual.eq_ignore_ascii_case(&spec.sha256) {
                let _ = tokio::fs::remove_file(&part_path).await;
                last_err = Some(anyhow::anyhow!("SHA-256 불일치: 기대 {}, 실제 {}", spec.sha256, actual));
                existing_len = 0;
                continue;
            }
        }
        tokio::fs::rename(&part_path, &final_path).await?;
        return Ok(final_path);
    }
    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("모든 다운로드 미러 실패"))).context("ERR_DOWNLOAD_NETWORK")
}
```

* **커스텀 `.gguf` / `.onnx` 1초 드라이런:** `.gguf`는 `GGUF` 매직 헤더 및 버전·아키텍처 메타데이터 검사, `.onnx`는 `has_avx2` 확인 후 앱 전용 `onnxruntime.dll`로 세션 로드하여 입출력 텐서 이름/shape 요약 반환.

---

## 6. `ab-profiler` & `ab-bench`: 가변 PC 진단 및 3단계 통합 비교실

### 6.1 하드웨어 진단 (`ab-profiler` — GPU + CPU 통합 프로파일)

* **측정 항목:**
  1. **CPU/SIMD:** `physical_cores`, `safe_inference_threads`, `has_avx2`, `has_avx512`, `avx2_warning`.
  2. **메모리:** `total_ram_gb`, `available_ram_gb`, RAM 대역폭($64\text{ MB} \times 8$ 복사 실측 $\text{GB/s}$).
  3. **GPU (신규):** Windows DXGI 어댑터 열거(`CreateDXGIFactory1` → `EnumAdapters1`)로 외장/내장 GPU 이름, 전용 VRAM(`DedicatedVideoMemory`), 벤더 ID(`0x10DE` NVIDIA / `0x1002` AMD / `0x8086` Intel) 판별 + `nvcuda.dll` 및 `vulkan-1.dll` 로드 가능 여부 검사.
  4. **다중 로컬 드라이브 & NVMe:** 모든 고정 로컬 드라이브의 `free_gb` 및 `DiskKind::SSD` 수집 + Windows `FILE_FLAG_NO_BUFFERING`(4KB 정렬 버퍼) Direct I/O 4KB 랜덤 읽기 IOPS 실측. `C:\` 여유 $< 40\text{ GB}$면 최대 여유 드라이브 추천.
* **결과 산출:** `SystemProfile`에 `tier (TierS|TierA|TierB|TierC|TierD)`, `recommended_device (CpuOnly|Vulkan|Cuda)`, `recommended_preset`, `gpu_accel_pack_available`을 포함해 온보딩·설정·실행 엔진 전체가 동일한 추천 정책을 공유한다.

### 6.2 3단계 통합 비교 엔진 & 메모리 회수 게이트 (`ab-bench`)

* **3개 비교 탭:** TTS 비교(골든 5문장 또는 내 책 3~5문장) · LLM 비교(핑퐁 대화·별칭·수식 5문단) · ASR 비교(정상 5건 + 훼손 불량 5건).
* **CPU vs GPU 교차 비교 지원:** GPU 보유 PC에서는 같은 모델의 `CPU` vs `GPU(Vulkan/CUDA)` 속도와 RAM/VRAM 점유율도 나란히 비교할 수 있다.
* **자식 프로세스 기준 스왑 감지:** `query_target_process_memory(child_handle)`로 실제 추론 엔진의 `WorkingSetSize` 대비 `PrivateUsage` 초과분(`swap_backed_mb > 512 MB`) 및 Windows PDH `Memory\Pages Input/sec` 급증을 스왑 압박(`swap_pressure_events`)으로 기록한다.
* **메모리 회수 게이트 (`wait_for_ram_recovery`):** 모델 A 종료 → 사이드카 `Drop` → `sysinfo` 500 ms 폴링(최대 5초) → 3초 쿨다운 후 모델 B 로드.
* **블라인드 A/B 청취 & 내보내기:** 투표 결과를 `benchmark_history`에 기록하고 `CSV` / `JSON` / `Markdown` 표 파일로 내보낸다.

---

## 7. `ab-math` & `ab-parser`: 수식 변환, 실전 문서 전처리, Phase 1 LLM 4단 복구

### 7.1 `ab-math` (v2.1 한국어 수 읽기 버그 수정 반영)

* **수정된 `korean_sino_number` 규칙:**
  * `big_units = ["", "만", "억", "조", "경"]` (u64 전 범위 안전 커버).
  * `chunk == 1`일 때 `big_idx == 1`(`10,000`)은 `"만"`(자연스러운 구어), `big_idx >= 2`(`100,000,000` 이상)은 `"일억"`, `"일조"`, `"일경"`으로 정확히 출력한다.
  * 음수(`-3.14` → `"마이너스 삼 점 일 사"`), 천 단위 콤마(`1,200` → `"천 이백"`), 계수+변수 연쇄 변환(`2x` → `"이 엑스"`, `3\pi` → `"삼 파이"`), 종성 기반 조사 교정(`$x^2$은` → `"엑스 제곱은"`, `$\pi$가` → `"파이가"`), 분수 어순 반전(`\frac{b}{a}` → `"에이 분의, 비"`), 상세도 3단계(`Precision`/`Natural`/`Summary`) 및 역검증 동의어 통합(`normalize_math_for_verification`)을 모두 지원한다.

### 7.2 `ab-parser` (EPUB 폰트 난독화 오탐 방지 · `unpdf` CJK PDF · 규칙 기반 안전망)

1. **`.txt` 다중 합본:** 파일명 숫자 자연 정렬(`1화`, `2화`, ..., `10화`) + `chardetng`/`encoding_rs` 인코딩 복구 + 40자 강제 개행 Reflow.
2. **`.epub` 파싱 (DRM 정확 판별):**
   * `META-INF/encryption.xml`이 존재하면 `quick-xml`로 `<EncryptedData>` 항목을 순회한다.
   * `<EncryptionMethod Algorithm="..."/>`가 IDPF(`http://www.idpf.org/2008/embedding`) 또는 Adobe 폰트 난독화(`http://ns.adobe.com/pdf/enc#RC`)이고 대상 URI가 폰트(`.ttf`, `.otf`, `.woff`, `.woff2`)면 **정상 파일로 통과**한다.
   * 본문(`.xhtml`, `.html`, `.htm`, `.opf`)이 암호화된 경우에만 `ERR_DRM_PROTECTED_EPUB`를 반환한다.
   * `<table>` 제외, `<sup>`/`[12]` 각주 제거, `<img>`는 `alt` LaTeX 우선 및 소형 단색 인라인 수식만 선택적 OCR, 앞뒤 `목차`/`판권`/`ISBN`/`작가의 말` 자동 체크 해제 제안.
3. **`.pdf` 한국어 텍스트 추출 (`unpdf`):**
   * Adobe CMap 및 한글 줄바꿈 단어 복원을 지원하는 `unpdf`로 추출한다.
   * 페이지당 평균 유효 문자가 20자 미만이면 `ERR_SCANNED_PDF_UNSUPPORTED` 반환. 텍스트 PDF는 2단계 확인 경고 배너 표시.
4. **웹소설 전처리 프리셋 (기본 ON):** 장식선 → 1,500 ms 무음, 이모지 제거, `ㅋㅋㅋ`/`ㅎㅎ`/`ㅠㅠ` 정규화, `[상태창]`/`〈시스템〉`/`【알림】` → `RoleType::SystemVoice` 분리.
5. **Phase 1 대본 분석 (LLM 4단 무중단 복구 + Tier D 규칙 기반 모드):**
   * `Tier S ~ C`: Active Cast Pruning(최대 30명: 주연 15 + 최근 2챕터 15) + 4단 JSON 복구(① GBNF/`json_object` 강제 → ② 코드펜스·괄호 자동 봉합 → ③ 문단 절반 분할 최대 2회 재요청 → ④ 규칙 기반 따옴표 분리기 폴백).
   * `Tier D` (초저사양·RAM < 6GB 또는 사용자 "초고속 규칙 분석" 선택): LLM을 로드하지 않고 **내장 규칙 기반 따옴표·문맥 화자 분리기**로 즉시 2단계 진입(단일 낭독은 100% 정확, 다화자는 `AmbiguousSpeaker` 표시 후 사용자 빠른 지정).

---

## 8. `ab-tts` & `ab-verifier`: 보이스 고정, 분리형 Fbank, `CrispASR` + `WeSpeaker` 2축 역검증

### 8.1 보이스 앵커 고정, 5감정→3앵커 라우팅, `tts-server` 상주 계약 (`ab-tts`)

* **`Qwen3-TTS` 상주 서버 (`tts-server.exe`):**
  * 앵커 창조(`VoiceDesign` 1.7B): `qwen-talker-1.7b-voicedesign-q8_0.gguf` + `qwen-tokenizer-12hz-f32.gguf` → 5~10초 기준 음성 생성 → VAD 트리밍 → $-18\text{ LUFS}$ 정규화 → `Transcribe 2` 자체 검증(CER $\le 3\%$) → `WeSpeaker` 256차원 임베딩 저장.
  * 본편 합성(`Base` 0.6B/1.7B): `tts-server`를 1회 기동해 로컬 HTTP API로 클론 보이스 레지스트리를 유지하며 수천 문장을 콜드 스타트 없이 연속 합성한다.
* **5종 감정 → 3종 앵커 + DSP 결정론적 매핑:**

| 대본 감정 (`EmotionTag`) | Qwen3-TTS Base 선택 앵커 | 보조 DSP/파라미터 보정 |
| :--- | :--- | :--- |
| `Neutral` | `anchor_wav_path` (기본) | 게인 `0 dB`, 배속 `1.00x` |
| `Soft` | `soft_anchor_path` (없으면 기본) | 게인 `-3 dB`, 배속 `0.96x` |
| `Intense` | `intense_anchor_path` (없으면 기본) | 게인 `+2 dB`, 배속 `1.03x` |
| `Joyful` | `anchor_wav_path` (기본) | 게인 `+0.5 dB`, 배속 `1.04x`, temperature `+0.05` |
| `Tense` | `intense_anchor_path` (없으면 기본) | 게인 `+1 dB`, 배속 `1.05x`, 문장 뒤 호흡 `-80 ms` |

* **`Supertonic 3` ONNX (`supertonic_ort`):** `44.1 kHz` 출력 직후 `rubato`로 $24\text{ kHz}$ 정규화. `VoiceSlotMapper`가 성별·연령별 사전 학습 스타일(`.bin`/`.json`)을 결정론적으로 배정한다.
* **3단계 에스컬레이션 재시도:** Attempt 0(`temp=0.7`) → Attempt 1(시드 변경, `temp=0.45`) → Attempt 2(중앙 쉼표/공백 절 2분할 합성, `temp=0.4`) → Attempt 3 실패 시 보조 엔진 폴백 또는 `NeedsManualFix` 격리.

### 8.2 `CrispASR` 기본 역검증 & 분리형 Fbank 계약 (`ab-verifier`)

* **1순위 ASR 백엔드 — `CrispASR` (`crispasr-server.exe`, `cohere_v2` GGUF):**
  * `Cohere Transcribe 2 Nano` 및 `2B`를 단일 GGUF 파일로 구동하며 CPU / Vulkan / CUDA를 모두 지원한다.
  * HTTP 요청에 `mode=verbatim`, `language=ko|en|ja`, `word_timestamps=(tier == 2)`를 명시 전달한다.
* **커스텀/선택 ONNX 백엔드 (`ort` — 반드시 Fbank 분리):**
  * **`WeSpeaker ResNet34` ONNX (`fbank_kaldi.rs`):** 16 kHz PCM을 **`pcm * 32768.0` 16-bit 스케일링** → Pre-emphasis `0.97` → 25 ms 프레임 / 10 ms 홉 / Hamming 윈도우 → **80-bin Kaldi Log-Mel** → 발화별 채널 평균 차감(CMN) → `[1, T, 80]` 입력 → `[1, 256]` L2 정규화 임베딩.
  * **`Cohere Transcribe 2` 선택 ONNX (`fbank_nemo.rs`):** 16 kHz `[-1.0, 1.0]` PCM → Hann 윈도우 / `n_fft=512` → **128-bin NeMo Log-Mel** (채널별 평균·표준편차 정규화 또는 번들 `frontend.f32` 테이블 로드) → `encoder` + `cache_initializer` + `decoder` KV-캐시 루프 실행.
* **VAD 선행 DSP + 한영 혼용 보정 + 6단 한국어 G2P 자모 CER:**
  * v2.0의 DSP 6대 체크(무음 `-48 dBFS`, 클리핑 `> 2%`, 음절 대비 길이, 유효 구간 내부 무음 `> 1.25 s`, 말꼬리 급단절, 고주파 ZCR `> 0.42`) + 라틴 비중 $\ge 10\%$ 음차 보정 + 한국어 6단 G2P + 2축 판정(`VoiceDriftFail`, `Pass`/`Warning`/`Fail`)을 그대로 유지한다.

---

## 9. `ab-audio`: 리샘플링, 2-Pass 마스터링, 0-WAV-Read 증분 내보내기, 4종 저장, 스냅샷 보호 고아 GC

* **리샘플링:** `44.1 kHz` (`Supertonic 3`) / `24 kHz` (`Qwen3-TTS`) → 내부 표준 `24 kHz` 통일, 역검증용 `16 kHz` 생성(`rubato`).
* **0-WAV-Read 증분 빌드:** `chapter_cache`의 `aggregate_hash` 일치 && `m4a_path` 존재 시 WAV 읽기 0회로 `duration_ms`와 `cues_json` 재사용.
* **2-Pass 선형 `loudnorm` 단문 가드:** 1-Pass 측정값(`input_i`, `input_tp`, `input_lra`, `input_thresh`)이 유효하고 챕터 길이가 $\ge 10\text{ 초}$일 때 2-Pass `linear=true` 적용, 10초 미만 초단편(예: 30초 체험 동화 짧은 챕터)에서 FFmpeg 측정값이 `-inf` 또는 비정상 오프셋을 반환하면 안전하게 단순 RMS/피크 리미터(`-18 LUFS` 근사 + `-1.5 dBTP` 클램프)로 폴백한다.
* **4종 목적별 저장 + 경량 백업:** `M4B(+SRT/LRC)` · `범용 MP3` · `영상 편집용 WAV+SRT` · `오프라인 HTML 패키지` · `경량 백업(.voxproj.zip)`.
* **스냅샷 보호 고아 GC:** `chunks.wav_path`, `chunks.prev_wav_path`뿐 아니라 `edit_snapshots.referenced_wavs_json`에 기록된 파일도 보존한다.

---

# Part III. Windows GUI · UX · 컴포넌트 · IPC 완전 명세

## 10. 디자인 시스템, 접근성 및 Windows 실전 규약

* **테마·접근성:** Warm Dark Studio(기본) / Paper Light, `--font-scale` 3단계(`보통 1.0` / `크게 1.15` / `아주 크게 1.3`), 적록 색약 보호(도형 아이콘 `✓` / `▲` / `✕` / `🔒` + 텍스트 필수 병기).
* **Windows 창·IME·가상 스크롤:** 기본 `1280×800`, 최소 `1024×680`, DPI 125%/150% 대응(`min-h`/`flex-wrap`), 멀티모니터 좌표 복구, 한글 IME 조합 중(`e.isComposing || e.keyCode === 229`) 단축키 무시, `@tanstack/react-virtual` + 챕터 페이징(20,000청크 60fps), 작업 중 `[X]` 클릭 시 트레이/안전저장 보호 모달.
* **카라오케 플레이어 싱크 정책:** 한국어 단어 타임스탬프 편차를 고려해 **문장(청크) 단위 자동 스크롤·하이라이트를 기본**으로 보장하고, 단어 타임스탬프가 존재하고 신뢰도를 통과한 구간만 단어별 추가 하이라이트를 활성화한다.

## 11. 전역 앱 셸, 가변 연산 배지, 업데이트 버튼 & 원클릭 자가 복구 코드북

```text
+----------------------------------------------------------------------------------------------------------+
| [VF] VoxForge | 은하철도의 밤  [⚡ GPU/CPU 자동▾] [🔔 업데이트] [🔇 조용▾] [✓ 여유 15.8GB] [🔄] [—] [□] [X] | <- 36px
+-------------------+--------------------------------------------------------------------------------------+
|  [🏠 내 책장]      |  (5단계 위자드 진입 시 표시되는 56px 스텝 바)                                         |
|  [✨ 새 만들기]    |  (✓ 1.책 열기) ─ (✓ 2.대본) ─ (● 3.목소리) ─ (4.제작·검수) ─ (5.편집·저장)            |
|  [🎭 성우 보관함]  +--------------------------------------------------------------------------------------+
|  [📦 모델 허브]    |                                                                                      |
|  [🧪 모델 비교실]  |                              메인 작업 영역 (Scrollable)                              |
|  [🩺 자가 진단]    |                                                                                      |
|  ───────────────  |                                                                                      |
|  [⚙ 설정·업데이트] |                                                                                      |
|  [🔬 전문가 OFF]   |                                                                                      |
|  PC: 표준 (Tier B) |  ← 클릭 시 PC 진단 요약 & CPU/GPU 가변 추천 팝오버                                    |
+-------------------+--------------------------------------------------------------------------------------+
| [▶] 00:02/00:07 김철수·3장14번  ━━━━━━●──────── [▁▃▆▂ 레벨] [🔊 75%] [안 들려요?] [🎬 카라오케]            | <- 64px
+----------------------------------------------------------------------------------------------------------+
```

* **타이틀바 `[⚡ GPU/CPU 자동▾]` 알약 (신규):** 현재 실행 중인 연산 모드(`CPU 전용` / `GPU 가속(CUDA)` / `GPU 가속(Vulkan)` / `GPU→CPU 자동 전환됨`)를 표시하고, 클릭 시 `자동 맞춤(추천)` / `CPU만 쓰기(저전력·안정)` / `GPU 가속 쓰기`를 즉시 전환한다.
* **원클릭 자가 복구 에러 코드북 (v2.1 추가 코드 포함):**
  * 기존 9종(`ERR_ONEDRIVE_PATH`, `ERR_DISK_LOW`, `ERR_DRM_PROTECTED_EPUB`, `ERR_SCANNED_PDF_UNSUPPORTED`, `ERR_DEFENDER_QUARANTINED`, `ERR_RAM_SHORTAGE`, `ERR_BATTERY_LOW_PAUSED`, `ERR_DOWNLOAD_NETWORK`, `ERR_CUSTOM_MODEL_INVALID`) 유지.
  * **신규 3종:**
    * `ERR_RUNTIME_DLL_MISSING` — *"Windows 필수 실행 파일(C++ 런타임)이 필요해요."* → `[공식 런타임 설치 열기]`
    * `ERR_GPU_OOM_FALLBACK` — *"그래픽카드 메모리가 부족해 CPU 안전 모드로 자동 전환해 계속 진행해요."* → `[확인]` `[경량 모델 보기]`
    * `ERR_NO_AVX2_LEGACY_CPU` — *"구형 CPU가 감지되어 안전 경량 모드(Tier D)로 자동 맞춤했어요."* → `[경량 모드로 계속]`

## 12. 화면별 구성 (Screen 0 ~ Screen 11)

v2.0의 12개 화면 구성을 모두 유지하되, 다음 3곳에 가변 하드웨어 운영 UI를 반영한다:
* **Screen 0 (온보딩):** 5초 자동 진단 카드에 GPU 유무·VRAM 및 추천 연산 장치(`CPU 전용` vs `GPU 가속`)를 명시. 저사양(`Tier C/D`)에서는 `[🚀 1분 먼저 체험 (Supertonic 초경량)]`을 최우선 강조, GPU 감지 시 `[⚡ GPU 가속팩 함께 받기]` 체크박스 제안.
* **Screen 7 (모델 허브):** 상단 드림팀 3슬롯 옆에 `[연산 장치: 자동(GPU/CPU)]` 표시, GPU 보유 PC용 `GPU 가속팩(CUDA/Vulkan)` 설치·제거 카드 제공.
* **Screen 10 (자가 진단 닥터):** 기존 7대 점검 + **8번 `C++ 런타임·ONNX DLL·GPU 드라이버 정상 여부`** 추가 + `Defender 제외 폴더 PowerShell 1줄 복사` 버튼 제공.

## 13. TypeScript IPC 계약 보강 (`src-ui/src/types/ipc.ts`)

v2.0의 전체 IPC 계약에 다음 가변 컴퓨트 타입 및 커맨드를 추가한다:

```ts
export type HardwareTier = "TierS" | "TierA" | "TierB" | "TierC" | "TierD";
export type ComputeDevicePolicy = "Auto" | "CpuOnly" | "Vulkan" | "Cuda";
export type ActiveComputeDevice = "Cpu" | "Vulkan" | "Cuda" | "DirectMl";

export interface GpuInfo {
  vendor: "Nvidia" | "Amd" | "Intel" | "Other" | "None";
  name: string | null;
  vram_gb: number;
  supports_cuda: boolean;
  supports_vulkan: boolean;
}

export interface SystemProfile {
  tier: HardwareTier;
  physical_cores: number;
  safe_inference_threads: number;
  has_avx2: boolean;
  total_ram_gb: number;
  available_ram_gb: number;
  ram_bandwidth_gbps: number;
  is_nvme: boolean;
  gpu: GpuInfo;
  recommended_policy: ComputeDevicePolicy;
  recommended_models: { llm_id: string; tts_id: string; asr_id: string | null };
  drives: Array<{ mount: string; free_gb: number; is_ssd: boolean; recommended: boolean }>;
}

// AppEvent 추가 항목:
// | { kind: "ComputeFallbackToCpu"; stage: string; reason: string }
//
// Invoke 커맨드 추가 항목:
// - set_compute_device_policy(policy: ComputeDevicePolicy) -> void
// - install_gpu_accel_pack(backend: "cuda" | "vulkan") -> void
// - get_defender_exclusion_powershell_cmd() -> string
```

## 14. 키보드 단축키 규약 (한글 IME 조합 중 자동 무시)

`Space`(재생/일시정지), `Ctrl+Enter`(현재 문장 재합성), `Alt+A`(통과 후 다음 이동), `Alt+↑/↓`(확인 필요 이동), `Ctrl+Z/Y`(편집 실행취소/다시실행), `Ctrl+F`(대사 검색) — v2.0과 동일.

---

# Part IV. 단계적 수직 슬라이스 구현 로드맵 & Windows CI/CD 배포 체계

## 15. 3단계 수직 슬라이스 출시 전략 (M1 → M6 재편)

방대한 기능을 한 번에 구현하다 추론 브리지에서 멈추는 위험을 막기 위해, **매 단계마다 실제 Windows에서 설치·실행 가능한 빌드 산출물**을 만든다.

| 단계 | 마일스톤 포함 범위 | Windows 실행 가능 산출물 & 필수 합격 기준 |
| :--- | :--- | :--- |
| **Phase 1: 동작하는 Windows MVP (`v0.2`)** | **M1** (`ab-core`, `ab-profiler` 5티어+GPU/CPU 감지, `ab-downloader`, `app.manifest`, `capabilities`) + **M2** (`ab-parser` TXT/EPUB-DRM수정/`unpdf`/웹소설, `ab-math`) + **M3-Lite** (`Supertonic 3` CPU ONNX + `Qwen3.5-4B/9B` 또는 규칙 기반 + `FFmpeg` M4B/MP3 + 기본 5단계 GUI + GitHub Actions `windows-latest` NSIS 빌드) | ① 클린 Windows 10/11(GPU 없는 저사양 포함, Python 미설치)에서 `VoxForge_Setup_x64.exe` 설치 → **`30초 체험 동화` 및 실제 `.txt`/`.epub` 1권 완주 → M4B/MP3 재생 성공**.<br>② 검은 콘솔 창 깜빡임 0건, 부모 강제종료 시 좀비 프로세스 0건.<br>③ EPUB 폰트 난독화 정상 통과 + 진짜 DRM만 차단, 한글 PDF 추출 통과. |
| **Phase 2: 다화자 클로닝 & 2축 품질 검수 (`v0.6`)** | **M3-Full** (`qwentts.cpp` `tts-server` 2-GGUF + 2-Pass `loudnorm` 단문 가드 + `chapter_cache` 0-WAV-Read 증분 빌드) + **M4** (`CrispASR` `Transcribe 2 Nano/2B` GGUF + `WeSpeaker` Kaldi `* 32768` + 6단 G2P CER + Active Cast 30명 + 4단 JSON 복구 + 5단계 스튜디오 A/B 편집 + 카라오케) | ① 80명 대하소설 모의 입력 시 프롬프트 $\le 30$명 유지 및 깨진 JSON 크래시 0건.<br>② 타 화자 WAV 주입 시 `VoiceDriftFail`, 말꼬리 절단 시 `Fail` + 2분할 에스컬레이션 통과.<br>③ 20챕터 중 1문장 수정 시 19챕터 WAV 읽기 0회 및 5초 이내 M4B 재조립.<br>④ GPU OOM 모의 시 CPU 자동 폴백 완주. |
| **Phase 3: 고성능 확장 · 비교실 · 운영 완결 (`v2.1`)** | **M5** (`Qwen4-35B-A3B` `--ple` SSD, GPU 가속팩 CUDA/Vulkan 온디맨드, `ab-bench` 3단계 비교실 + 자식 프로세스 스왑 감지, `tauri-plugin-updater` + OTA 카탈로그, 스냅샷 보호 고아 GC) + **M6** (Screen 0~11 완결, 20,000청크 60fps 가상 스크롤, 4종 내보내기, 야간 예약 큐, 자가 진단 닥터 8항목) | ① Tier S(GPU) / Tier B(표준 CPU) / Tier D(저사양·non-AVX2 모의) 3환경 모두 정상 기동·추천·완주.<br>② 수동/자동 업데이트 흐름 및 작업 중 강제 재시작 차단 검증.<br>③ 배터리 20% 자동 일시정지, 한글/긴 경로, 색약 모드 100% 통과. |

## 16. Windows 빌드 및 GitHub Actions 자동 배포 파이프라인

* **로컬 Windows 빌드 환경:** Visual Studio 2022 Build Tools (Desktop C++), Rust (`rust-toolchain.toml` 고정, `x86_64-pc-windows-msvc`), Node.js 22, `scripts/fetch-sidecars.ps1` 실행 후 `npm run tauri build`.
* **GitHub Actions 자동 빌드 (`.github/workflows/windows-release.yml`):**
  1. `ubuntu-latest` 잡: 매 푸시/PR마다 `cargo test --workspace` (코어/파서/수식/G2P/오디오 단위 테스트) + `src-ui` TypeScript/Vite 빌드 검증.
  2. `windows-latest` 잡: 사이드카 바이너리 수집(SHA-256 검증) → `cargo test --workspace` (Windows Job Object / Direct I/O / OneDrive 가드 포함) → `tauri-apps/tauri-action`으로 `VoxForge_Setup_x64.exe` NSIS 인스톨러 + `.sig` 서명 + `latest.json` 생성 → GitHub Releases(초안 또는 정식) 자동 업로드.
