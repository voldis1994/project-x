# PROJECT X — LOCAL AI

Lokāls autonomais AI aģents Capital.com vizuālai vadībai Windows 11 datorā (Intel GPU/NPU, bez NVIDIA/CUDA un bez mākoņa AI).

## Kas šī sistēma ir

Hibrīda arhitektūra, kur **Rust CORE** vada ciklu, bet **ātrā datorredze + OCR** lasa cenas un UI, savukārt **Qwen3-VL (OpenVINO INT4)** spriež asinhroni un **nekad** nekontrolē galveno izpildes cilpu.

Tirgus informācijas avots: **tikai** tas, kas redzams Capital.com mājaslapas logā. Brokera API, WebSocket, DOM/tirgus datu izgūšana un ārējie cenu feedi **nav** atļauti.

## Moduļi

| Modulis | Krātuve | Loma |
|--------|---------|------|
| CORE | `core/` | Stāvoklis, notikumi, prioritātes, paralēlā orķestrācija |
| VISION | `vision/` | Ekrāna uztveršana, reģioni, sveces |
| OCR | `ocr/` | Skaitļi/teksts no mērķētām zonām |
| AI | `reasoning/` + `ai_worker/` | OpenVINO Qwen3-VL IPC |
| MEMORY | `memory/` | SQLite pastāvīgā atmiņa |
| EXECUTION | `execution/` | Pele/tastatūra (viens īpašnieks) |
| SCALPING | `scalping/` | Lietotāja 5s / 10 punktu US100 stratēģija |
| POSITIONS | `positions/` | Neatkarīga pozīciju uzraudzība |
| VERIFICATION | `verification/` | Novērot → izpildīt → pārbaudīt |
| RECOVERY | `recovery/` | Tehnisko kļūdu plāni |
| DIAGNOSTICS | `diagnostics/` | 20 pārbaudes + P50/P95/max |
| UI | `interface/` | Pilnekrāna termināļa panelis |

## Mērķa aparatūra

- Windows 11 x64
- MSI Prestige 14 AI Evo C1MG (Intel Core Ultra 5 135H, Intel GPU, NPU, 16 GB)

## Ātrā instalācija (Windows)

```bat
INSTALL.bat
START.bat
```

`START.bat` / `OPEN_WORKSPACE.bat` **paši atver** aģenta Capital.com darba logu (atsevišķs Edge/Chrome profils `data/browser-profile/projectx-capital`). Tas nav lietotāja personīgais pārlūks — tur aģents strādā brīvi ar DEMO/LIVE. Pirmo reizi tajā logā jāpiesakās Capital.com.

`INSTALL.bat` ir atkārtoti palaižams: meklē jau lejupielādēto `OpenVINO/Qwen3-VL-8B-Instruct-int4-ov`, **neizdzēš** lietotāja modeļus, sagatavo vidi, kompilē un dzen sākotnējo diagnostiku.

**Modelis (obligāts LONGER TRADE / AI):**
```bat
FETCH_MODEL.bat
INSTALL.bat
START.bat
```
`FETCH_MODEL.bat` izveido `ai_worker\.venv`, uzliek `huggingface_hub`, tad lejupielādē ~5.5 GB uz `models\Qwen3-VL-8B-Instruct-int4-ov`.  
Avots: https://huggingface.co/OpenVINO/Qwen3-VL-8B-Instruct-int4-ov  
Qwen3-VL prasa **OpenVINO GenAI 2026.x** (2025.x neder). Bez modeļa vision/OCR/scalping var darboties; AI paliek `missing-model`.

## Vadība

Termināļa panelis: **PROJECT X — LOCAL AI**

- **Burti (ieteicams Windows CMD):** `S` START · `X` STOP · `A` ANALYSIS · `D` DEMO · `L` LIVE · `K` SCALPING · `T` LONGER · `G` DIAG · `+`/`-` LOT
- **Komandas rindā:** `/start` `/stop` `/demo` `/live` `/analysis` `/scalping` `/longer` `/diag` (Enter)
- F1–F10 joprojām atbalstīti, bet daudzos Windows termināļos / ar Fn lock **nestrādā**
- Dabiskās valodas komandas LV/EN apakšējā rindā
- LIVE darījumiem vajag Y/N autorizāciju
- **STOP** aptur jaunās darbības; **neaizver** pozīcijas

## Stratēģija

### SCALPING (vienīgā iepriekš definētā)

- Instruments: US100
- Grafiks: **5 sekundes** (ja nav pieejams — tehnisks ierobežojums, bez klusas aizvietošanas)
- Ieeja pēc lietotāja **N punktu** (noklusējums 10) režģa izlaušanās
- BUY un SELL
- Robota iniciētai aizvēršanai vajag **pozitīvu** ekrāna P&L
- Bez RSI/MACD/EMA/ATR, cooldown, daily loss, fiksēta R:R, TP1/TP2 u.c.

### LONGER TRADE

AI pats izvēlas analīzes metodi, intervālus, grafiskos instrumentus un plānu. Nav ieprogrammētu indikatoru.

## Drošības noteikumi

- Nav automātiskas DEMO → LIVE pārslēgšanas
- Nav fiksētu peles koordinātu / ierakstītu klikšķu makro
- Nav izdomātu cenu: `Missing` paliek `Missing`
- Chart Long/Short zīmējums ≠ brokera pozīcija
- Dubulti darījumi tiek bloķēti, kamēr rezultāts nav verificēts

## Testi

```bat
TEST.bat
```

20 iebūvētās diagnostikas. Statusi: `PASS` / `FAIL` / `NOT TESTED` / `BLOCKED`.

GitHub Actions Windows CI kompilē, dzen unit/integration testus un publicē ZIP artefaktu. **CI nav pierādījums**, ka Capital.com vizuālā vadība strādā lietotāja datorā.

DEMO tehniskie cikli (≥10) jāizpilda lokāli. Tie **nepierāda** stratēģijas rentabilitāti.

## Izstrāde

```bash
cargo build -p projectx-core
cargo test --workspace
cargo run -p projectx-core -- doctor
cargo run -p projectx-core -- diagnostics
```

## Tehniskie ierobežojumi

- Multimodālais LLM nav paredzēts katras sveces/cenas apstrādei (iepriekšējie testi: Qwen3-VL ~17–43s; FastVLM pārāk neprecīzs)
- Veiktspējas mērķi (capture 16–50ms, OCR ≤250ms, fast loop &lt;500ms, reakcija &lt;1s) ir **izstrādes mērķi**, ne garantija
- Bez Tesseract Windows OCR precizitāte balstās uz instalētu OCR / reģionu hinnām
- Bez lokāla OpenVINO modeļa AI darbojas drošā stub režīmā; CORE un ātrie moduļi turpina darbu
