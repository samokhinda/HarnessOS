# Инструменты HarnessOS

Инструмент — отдельный процесс, общающийся с `toold` по JSON-RPC 2.0 (MCP-подобный
протокол). Минимальный инструмент состоит из:

```
<name>.tool                 # gzip-compressed tar
<name>.tool.sig             # detached PackageSignature (key_id = tool)
├── tool.toml               # манифест, см. schemas/tool.schema.json
├── <binary>                # статический бинарник (exec из манифеста)
└── args.schema.json        # JSON Schema аргументов tools/call
```

## `http.fetch`

`http-fetch/` — HTTP(S)-клиент (GET) с двойной проверкой allowlist:
`toold` сверяет `host:port` из `url` с `policies.allow_net`, инструмент повторяет
проверку через общий `net-client`. TLS проверяется по публичным корням Mozilla
и опциональному `/etc/harness/tls/ca.pem`; same-origin редиректы ограничены.
Ответ ограничен 5 000 000 байт / 100 000 символов; toold сохраняет полный
ограниченный результат в spill, а модель получает превью и путь.

```bash
cd tools/http-fetch
cargo build --release
printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"http.fetch","arguments":{"url":"https://example.com/"}}}' | ./target/release/http-fetch
```

## `http.download`

`http-download/` — потоковая загрузка allowlisted URL в `/work` с квотой
`max_bytes` (64 МиБ по умолчанию, 256 МиБ hard cap), SHA-256, атомарной записью
и запретом `..`/symlink. Содержимое файла не возвращается в модель. Сборка:

```bash
cd tools/http-download
cargo build --release
```

## `git.fetch`

`git-fetch/` — получение снимка репозитория (GitHub/GitLab archive URL или
прямой tar/tar.gz) в `/work` с безопасной распаковкой: без `..`, абсолютных
путей, symlink/hardlink и специальных файлов, с лимитами файлов/размера.
Полная Git-история не поддерживается (отдельный этап). Сборка:

```bash
cd tools/git-fetch
cargo build --release
```

## Пример: `fs.read`

`example-fs-read/` — компактный рабочий сервер, который:

- читает построчный JSON-RPC со stdin и отвечает построчно;
- поддерживает `initialize`, `tools/list`, `tools/call`;
- канонизирует путь и не выпускает за пределы `/work`;
- ограничивает размер файла 1 МиБ.

Сборка:

```bash
cd tools/example-fs-read
cargo build --release          # требует сети для serde_json
printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"tools/list"}' | ./target/release/fs-read
```

Упаковка:

```bash
tar -czf fs.read.tool tool.toml args.schema.json fs-read
```

В образе инструмент ставится в `/usr/lib/harness/tools/fs.read/`, а `toold`
запускает его как отдельный процесс с правами из манифеста.


## `net.ping`

`net-ping/` — TCP-пинг allowlisted `host:port` (без raw ICMP). В песочнице
использует CONNECT-прокси toold, поэтому не требует прямого сетевого доступа.
Аргумент `url` обязателен (host:port берётся из него), `count` 1–5.

```bash
harnessctl tool-call net.ping '{"url":"https://api.deepseek.com","count":3}'
```

## ToolScope и progressive disclosure

Встроенные инструменты сгруппированы в `crates/toolhub` (web, files, shell,
git, agents, apps, ui, skills, ...). `agentd` выбирает релевантные группы
детерминированным роутером, всегда добавляя core `tool.search`/`tool.load`;
полные JSON-схемы уходят модели только через native `tools`. Активный набор
сессии ограничен и переживает рестарт; `tool.load` не может выйти за
`tools.enabled`/capabilities/token caps. Skill может объявить в frontmatter
`groups: files,web` или `tools: fs.read,web.search` — после загрузки skill
эти инструменты появляются в следующем `ToolStep`. См. `docs/PLAN-TOOL-SCOPES.md`.
