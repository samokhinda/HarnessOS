# HarnessOS

[English](README.md) | **Русский**

> Документация в эту публичную сборку не включена.

[![ci](../../actions/workflows/ci.yml/badge.svg)](../../actions/workflows/ci.yml)
[![arm64](../../actions/workflows/arm64.yml/badge.svg)](../../actions/workflows/arm64.yml)
![status: beta](https://img.shields.io/badge/status-beta-orange)
![license: MIT](https://img.shields.io/badge/license-MIT-blue)

**Операционная система, в которой харнес — системный слой.** Модель работает как сервис, инструменты ставятся пакетами, права и бюджеты обеспечиваются ядром, действия агентов аудируются и воспроизводятся.

**Статус:** v1.12.6-beta.1 — **AIOS research prototype / beta**: x86_64 и ARM64, UEFI/GPT, A/B-слоты с откатом, установщик ISO/USB, local/cloud LLM, native tools, SSH, веб-UI. API/ABI и раскладка могут меняться; это не production-ОС.

## Скриншоты

| Mission Control | A2UI-виджет |
|---|---|
| ![Mission Control](tests/ui/screenshots/p1-1440x900.png) | ![A2UI-виджет](tests/ui/screenshots/widgets-live-1440x900.png) |

## Как это работает

1. `pid1` монтирует `/proc`, `/sys`, `/dev`, cgroup2, общий state-слой и слой моделей, запускает `harnessd`, собирает дочерние процессы и фиксирует успешную загрузку в `grubenv`; при неудачных загрузках происходит откат на другой A/B-слот.
2. `harnessd` разбирает `harness.toml`, supervises `llama-server`, `llmgw`, `webgw`, `toold`, `harnessui`, `sshd` и системных агентов, владеет control-сокетом и жизненным циклом агентов.
3. Каждый агент — ACB с подписанным manifest `harness/v2`. Manifest явно выдаёт path-, tool-, network- и model-capabilities; дочерние агенты аттенюируются от родителя, а `agent.define`/установка приложений требуют approval.
4. `agentd` выполняет цикл: диалог → `llama-server` или облачный `llmgw` → native tool calls → policy и approval → `toold` в песочнице → observation. Сессии, бюджеты, иерархическая память и hash-chain аудита живут на общем state-слое.
5. `harnessui` рисует окна агентов, A2UI-поверхности и MCP Apps; app-manager устанавливает и обновляет приложения-агенты и OCI-пакеты. CLI и веб-UI — клиенты одной control-плоскости.

## Быстрый старт

Требования: Docker (для образа), Rust ≥ 1.74, Python ≥ 3.9, GNU make.

```bash
make validate
cargo test --workspace        # Linux/CI; на macOS Linux-only крейты не собираются
make bootstrap
make docker-build
make docker-smoke
```

Бинарники харнеса собираются статически (`crt-static`). На Linux с `nasm`,
`qemu-system-x86`, `e2fsprogs`, `rustc` те же шаги можно выполнить напрямую:
`make _build && make smoke`.

## Структура

```
.
├── crates/                     # Rust workspace: pid1, harnessd, agentd, toold,
│                               # harnessui, agent-core, packages, memory, llm...
├── installer/                  # x86_64 UEFI installer + TUI
├── harness.toml                # конфигурация по умолчанию
├── schemas/                    # JSON Schema: harness, agent, tool, audit, session...
├── tools/                      # .tool-инструменты
├── image/
│   ├── build/                  # kernel, llama, model, rootfs, image, qemu, smoke
│   ├── kernel/config.fragment
│   └── rootfs/
├── scripts/validate-config.py
├── tests/                      # agent, ui, sandbox, eval, qemu, arm64, remote...
└── .github/workflows/ci.yml
```

## Компоненты

- `pid1` — mounts, cgroup2, reaping, watchdog, консоль, health-commit и A/B-откат.
- `harnessd` — супервизор сервисов, health, лимиты, control-сокет, AgentManager.
- `agentd` — ReAct-цикл, native tools, SQLite-сессии, бюджеты, approvals.
- `toold` — реестр `.tool`, песочница: landlock, seccomp, uid-drop, rlimits, cgroup.
- `harnessui` — веб-UI, A2UI/MCP Apps, окна, виджеты, access modes.
- `llmgw` и `webgw` — локальный/облачный LLM gateway и web-search gateway.
- `harnessctl` — CLI управления, диагностики, A/B-слотов и установки пакетов.
- `agent-core` и `packages` — manifest `harness/v2`, capabilities и аттенюация, PackageStore и подписи пакетов.
- `harnessos-memory` — иерархическая память, embedding rerank, compaction.

## Запуск

```bash
make console                  # ARM64 на Apple Silicon, x86 на Intel
make console ARCH=x86_64
make docker-run
```

- Консоль: `harnessos:/#`; выход из QEMU — `Ctrl-A`, затем `x`; выключение — `poweroff -f`.
- Веб-UI: <http://127.0.0.1:8090/>, токен — `cat /run/harness/ui.token` в гостевой консоли.
- SSH: ARM64 — `127.0.0.1:2223`, x86/Docker — `127.0.0.1:2222` (key-only; ключ добавляется через `harnessctl remote add-key`).

### Запуск UI

1. Запустите гостя: `make console` или `make docker-run`.
2. Возьмите токен в гостевой консоли: `cat /run/harness/ui.token`.
3. Откройте `http://127.0.0.1:8090/?token=<token>` в браузере на хосте. Если порт UI менялся, используйте его.

## ARM64

```bash
make arm64-build-image
make arm64-stage1             # ядро, llama.cpp, Rust, initramfs
make arm64-stage2             # boot manager + rootfs + GPT + UEFI smoke
make arm64-console
make arm64-console-test
make arm64-rollback-test
make arm64-luks-test
make arm64-gates
make arm64-ci
```

QEMU для ARM64 запускается на хосте (HVF/KVM). Веб-UI доступен на
`http://127.0.0.1:8090/` (другой порт: `UI_PORT=8091 make arm64-console`).
Установщик:

```bash
make arm64-installer-iso
AUTO=1 make arm64-installer-iso
make arm64-installer-media
make arm64-installer-test
make arm64-installer-media-test
```

## LLM

```bash
harnessctl llm list                 # local, deepseek + пользовательские
harnessctl llm status
harnessctl llm test deepseek
harnessctl llm use deepseek
harnessctl llm set-key deepseek /path/to/key
harnessctl llm usage
```

`llama-server` слушает `127.0.0.1:8081`, `llmgw` — `127.0.0.1:8080`, embedding-сервис — `127.0.0.1:8082`. Локальная модель работает без сети. Облако требует `data_egress=true` и ключ в файле `0600`; у новых облачных профилей `data_egress=false` по умолчанию.

## Агенты и инструменты

```bash
harnessctl agent-status
harnessctl ask "What is the capital of France?"
harnessctl ask --stream "…"
harnessctl chat
harnessctl tools
harnessctl tool-call calc '{"expression":"17*23"}'
toold install /path/to/calc.tool
toold list
```

Сессии хранятся в SQLite (`sessions.db`, WAL), переживают перезагрузку. Инструменты
запускаются в песочнице; при отсутствии landlock/seccomp вызов отклоняется
(fail-closed). Для разработки доступен `TOOLD_ALLOW_UNSANDBOXED=1`.

### Видимый scope инструментов и гранты MCP

По умолчанию модель видит только `tool.search`, `tool.load`, `ask_user` и список
`pinned` от оператора. Глобальный дефолт задаётся `[tools] pinned` в `harness.toml`
(`["todo_write"]`); `harnessctl agent pin <id> <tool...>` пишет
`<agent-state>/pinned.json`, который заменяет глобальный список для этого агента.
`pinned` вне capability агента отбрасывается и пишется событием
`tool.scope reason=invalid`.

Остальные инструменты загружаются по требованию: `tool.search` возвращает имена,
summary и компактные параметры и загружает найденное в следующий шаг модели (`load=false` — только показать), `tool.load` предзагружает
1–8 имён, а вызов разрешённого capability, но невидимого инструмента
авто-промотится после валидации схемы. Видимость — только оптимизация промпта;
граница прав — capability (`tools.enabled` ∩ cap-токен). `[tools] max_on_demand` (8)
и `scope_budget_bytes` (6000) ограничивают on-demand набор: вытесняется самый старый
on-demand, но не core/pinned. On-demand состояние сбрасывается при смене digest
манифеста или cap-токена.

MCP-инструменты по умолчанию не выдаются. Оператор выдаёт `mcp.*`,
`mcp.<server>.*` или `mcp.<server>.<tool>` (например в `tools.override.json` /
настройках агента). В диалоге настроек агента инструменты сгруппированы по
группам, есть отдельный список `pinned` (всегда виден модели), список
установленных MCP-серверов с инструментами и чекбоксами и кнопка подключения
всех установленных в систему MCP. На рабочем столе есть папка-каталог MCP со
всеми установленными серверами и инструментами; в образ предустановлен
`mcp-demo` с инструментами `echo` и офлайн-демо `weather`; драфт агента может повторить только подмножество грантов
родителя. `toold tools/list` принимает фильтр `mcp_servers` и поднимает только
запрошенные серверы; `harnessctl tools` по-прежнему показывает глобальный каталог
MCP. `tools/tool_scope_report.py` считает tools/шаг, КБ/шаг и изменения scope по
транскриптам; эталонные сценарии — в `tests/eval/tool_scope_scenarios.toml`.

## Аудит

```bash
harnessctl logs --verify
harnessctl logs --tail 20
harnessctl replay <session>
harnessctl eval --limit 3
```

Журнал `/var/lib/harness/audit.jsonl` — append-only JSONL с hash-chain. `stop`/`start` управляют сервисами без перезапуска `harnessd`.

## Сборка и релиз

```bash
make model                    # Qwen3-0.6B Q4_K_M + embedding
make model MODEL=multi        # + Qwen3.5-0.8B
make slots
make run SLOT=a
make ab-deploy SLOT=b
make rollback
make sbom
make soak ITER=200
make release
make installer-media
make installer-iso
make installer-media-test
```

`state.img` — общий ext4 для сессий, аудита и пользовательских инструментов.
`models.img` содержит `model.gguf`, `embedding.gguf` и `manifest.json`.

```bash
make arm64-release
make arm64-release-test
```

## Безопасность

- deny-by-default: действия вне политики отклоняются;
- инструменты — отдельные процессы с uid, cgroup, seccomp и landlock;
- у агента нет ambient root; необратимые действия требуют approval;
- действия агентов пишутся в append-only журнал с hash-chain и поддерживают replay.

## Участие и лицензия

Issues и PR приветствуются. Перед публикацией артефактов — `bash scripts/prepublish-check.sh`.

MIT — см. [LICENSE](LICENSE).

## Stage 1 — AIOS Core Runtime
- `/work` is a dedicated GPT partition (survives A/B and reboot); `storage.*` checkpoints/restore/cleanup plus a work quota live in `harnessd`.
- `spec.services` run under `AppServiceManager` with per-app uid 60100–60999, cgroup, health-check, restart policy and logs; `servicegw` publishes them at `/api/apps/<agent>/<service>/<port>/...`.
- The runtime layer `/usr/lib/harness/runtimes/<name>/<version>` is resolved by `harnessd` and exposed on the sandbox `PATH`; Rust/C toolchain binaries are supplied as Stage 3 runtime packages.
- Per-agent network enforcement derives the egress allowlist from `Capability::Net` ∩ `policies.allow_net`.
- Recurring `schedule.*` prompts are persisted per agent and advanced by `harnessd`.

## Stage 2 — Install and First Boot
- Установщик создаёт GPT ESP + A/B + state + model + work (`--work-mb`) и ставит HarnessBoot для A/B-выбора на установленной системе.
- `--dry-run` печатает план без изменения target; проверки размера, смонтированных устройств и таблицы разделов защищают от случайной перезаписи.
- ISO/USB-носители x86_64 и ARM64 поддерживают unattended (`AUTO=1`) и TUI-установку; offline-модели и online-загрузка проверяются по sha256.
- На установленной системе `/work` и state сохраняются через OTA apply, две неудачные загрузки и rollback; перед миграцией старого agent-state делается backup.
- Опциональный LUKS2 state: `--state-luks-image` устанавливает заранее собранный зашифрованный state, ключ передаётся через fw_cfg.
- Подпись релизов и проверка SBOM (M5) выполняются после Stage 3.

## Stage 3 — Signed Packages
- Единый trust store (`/etc/harness/trust`) сопоставляет `key_id` с Ed25519-ключом, проверяет kind (`agent`/`tool`/`runtime`) и поддерживает revoke/rotate, разделение dev/prod.
- Команды `pkg verify/sign/pubkey`, `trust list/status/add/rotate/revoke/unrevoke` и типизированные ошибки (`missing_signature`, `unknown_key`, `wrong_kind`, `revoked_key`, `digest_mismatch`, `bad_signature`).
- Архивы `.tool` требуют отсоединённую подпись `<file>.sig`, проверяемую до распаковки; verified install/update/rollback сохраняет предыдущую версию в скрытом backup.
- Runtime-пакеты (`runtime.json` + подписанный архив) ставятся в `/var/lib/harness/runtimes` только после проверки и попадают в `PATH` песочницы; удаление запрещено, пока runtime нужен установленному агенту.
- OCI install/update агента разрешает `dependencies` (version constraints, детект циклов) и автоматически ставит agent-зависимости из локального каталога; tool/runtime требования проверяются по установленным пакетам.
- Пакетные операции пишут в audit `package.verify`, `package.install`, `package.update`, `package.rollback`, `package.remove`, `package.denied`; `pkg list/search/show` показывает key_id/digest/trust.

## Release
- Production-релизы используют `HARNESSOS_PRODUCTION=1` и отдельный `HARNESSOS_TRUST_DIR` (не dev-ключи из `image/agents`); `scripts/check-production-trust.sh` отклоняет dev-ключи и seed-материалы.
- SBOM и release-архивы воспроизводимы (`SOURCE_DATE_EPOCH`); `make release` и `make arm64-release` создают `.tar.gz`, `.sha256` и Ed25519 `.sig` при заданном `SIGNING_KEY`.
- Проверка: `verify-release-signature.sh`, `verify.sh` и release-гейты (`tests/release/x86_release.sh`, `tests/release/arm64_release.sh`). См. [RELEASE-CHECKLIST.md](RELEASE-CHECKLIST.md).

## Stage 4 UI
- Вход по токену (`?token=` или экран входа; HttpOnly cookie, выход) и onboarding с проверкой health/готовности модели.
- Паритет чата: живой статус/таймер хода, reasoning и preview вызовов, серверная отмена, статистика/контекст сессии, Goal bar, effort/team опции модели, подтверждение полного доступа с `acknowledge:true`, slash-команды и `@файлы`.
- Системные экраны: Пакеты и доверие (список, verify/install/remove/rollback), Сервисы (приложения, логи, start/stop/restart), Расписания (создание/включение/удаление/run-now), Диагностика/проверка audit, Настройки (SSH публичные ключи, egress, trust roots, язык).
- В настройках агента есть сетевой allowlist (`host:port` или `*` для всех хостов/портов), применяемый через root-owned override и новый capability token; для `a-assistant` и `a-app-manager` по умолчанию действует `*`, если override не задан; bash остаётся без сети.
- Подписанные пакетные/встроенные агенты сохраняют проверенный манифест как основу доверия; изменения оператора (цель, лимиты, пути, доступ, окно, модель/инструменты) хранятся как root-owned override в state (`agent-overrides`, `agent-network`) с audit и применяются после перезапуска.
- Каталоги RU/EN проверяются `scripts/check-i18n.py`; Playwright-гейт: `make ui-stage4-test`; guest-гейт API-контрактов: `tests/arm64/run_gate.sh tests/release/ui_api.py` (или `make arm64-ui-api-test` / `make docker-ui-api-test`).


## Stage 5 — Разработка приложений и навыки
- Per-agent allowlist навыков (`/var/lib/harness/agent-skills/<agent>.json`, API/UI `/api/agents/skills`) фильтрует `skill.list`/`skill` через capability-token; `[]` скрывает все навыки, `*` разрешает все.
- Пользовательские навыки хранятся в `/var/lib/harness/skills` (API `/api/skills`, UI «Система → Навыки»); навыки — только инструкции и не выдают capabilities.
- Явная developer-политика (`/var/lib/harness/agent-policy/<agent>.json`, `/api/agents/policy`) включает `dev.build`, `pkg.sign` и `dev.install`; Full Access снимает подтверждения, но не выдаёт эти права.
- `dev.build` выполняется в toold-песочнице с полной сетью, UID 60042, Landlock, лимитами и read-only runtime-деревьями; `pkg.sign` использует root-owned scoped-ключ (`tool-<agent>`/`runtime-<agent>`/`agent-<agent>`), зарегистрированный в trust store; `dev.install` ставит подписанные tool/runtime/agent только в `/var/lib/harness`.
- `mcp_servers` в developer-политике — явный операторский каталог (по умолчанию пустой) для MCP grants независимым приложениям; импорт `.deb`/`.rpm`/`.apk` и `apt`/`dpkg` остаются вне scope.
- Шаблоны проектов ставятся в `/usr/share/harness/templates/developer`; `scripts/package-runtime.sh` подписывает подготовленный runtime payload. Guest-гейт: `tests/release/skills_api.py`.
