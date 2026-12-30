/* HarnessOS UI i18n: Russian is the source language, English is a catalog.
 *
 * Source strings are the keys: `I18N.t('Агенты')` returns the Russian string
 * in ru and the English translation from EN in en. Static HTML text nodes and
 * placeholder/title/aria-label attributes are translated by apply() from the
 * same catalog, so HTML needs no per-string attributes.
 *
 * The UI is small enough that source keys stay readable and cannot drift from
 * the markup; scripts/check-i18n.py verifies that every source string used in
 * app.js/index.html has a translation and vice versa.
 */
(function () {
  'use strict';

  // English catalog: Russian source string -> English text.
  const EN = {
  " (egress не разрешён)": " (egress not allowed)",
  " (egress разрешён)": " (egress allowed)",
  " (модель загружается)": " (model loading)",
  " · выполняется": " · running",
  " · доступ: ": " · access: ",
  " · ещё ": " · more ",
  " · история": " · history",
  " · родитель: ": " · parent: ",
  " · клик — список и отзыв": " · click — list and revoke",
  " · показаны только последние": " · showing only the latest",
  " · шаг ": " · step ",
  " для OpenAI-совместимых профилей. Перезапустите агента, если он уже запущен.": " for OpenAI-compatible profiles. Restart the agent if it is already running.",
  " добавлен": " added",
  " из ": " of ",
  " мин": " min",
  " перезапущен: профиль модели перечитан.": " restarted: model profile reloaded.",
  " требует подтверждения в консоли: ": " requires confirmation in the console: ",
  " шагов · ": " steps · ",
  "(пусто)": "(empty)",
  ". Выбор активирует его как локальную модель (llama-server).": ". Selecting it activates it as a local model (llama-server).",
  ". Манифест подписан локальным T3-ключом.": ". Manifest signed with the local T3 key.",
  ". Перезапустите агента, чтобы применить профиль.": ". Restart the agent to apply the profile.",
  ". Проверьте Runtime/Models.": ". Check Runtime/Models.",
  "; манифест получит egress=allowlist": "; the manifest will get egress=allowlist",
  "Bash-консоль": "Bash console",
  "Enter — отправить · Shift+Enter — новая строка · approvals — кнопкой в карточке или из консоли": "Enter — send · Shift+Enter — new line · approvals — via the card button or the console",
  "GGUF-файл уже должен лежать в": "The GGUF file must already be in",
  "system.status недоступен: ": "system.status unavailable: ",
  "«Для сессии»: инструмент будет выполняться без подтверждения до конца сессии (24 ч) или до отзыва. Решение пишется в audit.": "“For session”: the tool will run without confirmation until the end of the session (24 h) or until revoked. The decision is written to audit.",
  "» системной моделью?": "” as the system model?",
  "Агент ": "Agent ",
  "Агент ·": "Agent ·",
  "Агент готов к работе": "Agent is ready",
  "Менеджер приложений готов": "Application manager is ready",
  "Опишите приложение — app-manager создаст манифест, проверит и установит его, а на опасные шаги запросит подтверждение.": "Describe an application — app-manager will create the manifest, verify and install it, and ask for confirmation before risky steps.",
  "Добавить приложение": "Add application",
  "Создай приложение для заметок с окном и списком": "Create a notes app with a window and list",
  "Установи приложение из каталога": "Install an application from the catalog",
  "Проверь обновления установленных приложений": "Check updates for installed applications",
  "Агент запущен: ": "Agent started: ",
  "Агент не завершил действие: ": "Agent did not complete the action: ",
  "Агент создан: ": "Agent created: ",
  "Агент удалён: ": "Agent deleted: ",
  "агент: все": "agent: all",
  "агентов нет": "no agents",
  "все агенты": "all agents",
  "Агенты": "Agents",
  "активация…": "activating…",
  "активных разрешений нет": "no active permissions",
  "Аргументы JSON": "JSON arguments",
  "Аргументы — не JSON: ": "Arguments are not JSON: ",
  "Аудит": "Audit",
  "аудит недоступен: ": "audit unavailable: ",
  "без сессии": "no session",
  "в /models нет .gguf": "no .gguf in /models",
  "В этом диалоге нет сообщений.": "No messages in this chat.",
  "включён": "on",
  "Вопрос агента": "Agent question",
  "Ответ…": "Answer…",
  "Ответ на вопрос агента": "Answer the agent's question",
  "Ответить": "Answer",
  "Нет session для ответа.": "No session for the answer.",
  "Ответ отправлен агенту.": "Answer sent to the agent.",
  "Контекст модели превышен. Сократите диалог или начните новый чат.": "The model context window is exceeded. Shorten the conversation or start a new chat.",
  "Не удалось отправить ответ: ": "Could not send the answer: ",
  "Выберите хотя бы один инструмент.": "Select at least one tool.",
  "Вызов инструмента не удался: ": "Tool call failed: ",
  "выключен": "off",
  "выполнить": "run",
  "выполняется…": "running…",
  "Глобальный флаг thinking для OpenAI-совместимых профилей": "Global thinking flag for OpenAI-compatible profiles",
  "гранты": "grants",
  "гранты: ": "grants: ",
  "данных нет": "no data",
  "Действие отклонено.": "Action denied.",
  "Действие подтверждено.": "Action confirmed.",
  "Действия": "Actions",
  "Диалог с агентом": "Chat with agent",
  "Диалоги": "Chats",
  "Свернуть панель": "Collapse sidebar",
  "Развернуть панель": "Expand sidebar",
  "Закрепить панель": "Pin sidebar",
  "Открепить панель": "Unpin sidebar",
  "Добавить модель": "Add model",
  "Добавить профиль": "Add profile",
  "добавление…": "adding…",
  "Закрыть": "Close",
  "закрыть": "close",
  "записей нет": "no records",
  "Запись в рабочей области": "Write to workspace",
  "Заполните имя, base URL и model.": "Fill in name, base URL and model.",
  "Запросы уйдут провайдеру ": "Requests will go to provider ",
  "запустить": "start",
  "Имя": "Name",
  "Имя и цель обязательны.": "Name and goal are required.",
  "Имя профиля": "Profile name",
  "Инструмент": "Tool",
  "Инструмент ": "Tool ",
  "Инструмент разрешён для этой сессии.": "Tool allowed for this session.",
  "Инструмент: ": "Tool: ",
  "Инструменты": "Tools",
  "инструменты недоступны: ": "tools unavailable: ",
  "Использовать локальную": "Use local",
  "история": "history",
  "История диалога": "Chat history",
  "история недоступна: ": "history unavailable: ",
  "источник": "source",
  "Каталог": "Catalog",
  "каталог недоступен: ": "catalog unavailable: ",
  "Ключ не указан — профиль будет добавлен, но не станет installed.": "No key specified — the profile will be added but will not become installed.",
  "ключ подписи не найден": "signing key not found",
  "ключ: ": "key: ",
  "Команда bash": "Bash command",
  "Конфиг": "Config",
  "конфиг недоступен: ": "config unavailable: ",
  "Лог": "Log",
  "Логи": "Logs",
  "логи недоступны: ": "logs unavailable: ",
  "логов нет": "no logs",
  "Локальная из /models": "Local from /models",
  "Локальная модель активирована: ": "Local model activated: ",
  "Локальная модель, egress не нужен": "Local model, no egress needed",
  "Модели": "Models",
  "Модели не добавлены. Добавьте профиль: harnessctl llm add-profile <name> --protocol … --base-url … --model …": "No models added. Add a profile: harnessctl llm add-profile <name> --protocol … --base-url … --model …",
  "Модели не добавлены: harnessctl llm add-profile <name> --protocol … --base-url … --model …": "No models added: harnessctl llm add-profile <name> --protocol … --base-url … --model …",
  "модели не заданы": "no models set",
  "Модель": "Model",
  "навигация": "navigation",
  "Настройки": "Settings",
  "Не удалось ": "Failed to ",
  "Не удалось запустить агента: ": "Failed to start agent: ",
  "Не удалось открыть ": "Failed to open ",
  "Не удалось отозвать: ": "Failed to revoke: ",
  "Не удалось перезапустить ": "Failed to restart ",
  "Не удалось переключить thinking: ": "Failed to toggle thinking: ",
  "Не удалось подключить агента: ": "Failed to connect agent: ",
  "Не удалось получить ответ: ": "Failed to get a response: ",
  "не удалось прочитать ": "failed to read ",
  "Не удалось сменить модель: ": "Failed to switch model: ",
  "Не удалось удалить агента: ": "Failed to delete agent: ",
  "Не удалось: ": "Failed: ",
  "недоступны. Манифест подписывается локальным T3-ключом ОС.": "unavailable. The manifest is signed with the local OS T3 key.",
  "нет": "no",
  "Нет session/state_digest — обновите approval.": "No session/state_digest — refresh the approval.",
  "нет доступных инструментов": "no tools available",
  "Нет установленных manifests": "No installed manifests",
  "новая сессия": "new session",
  "Новый диалог": "New chat",
  "Обновить": "Refresh",
  "обновить": "refresh",
  "Обновить ": "Refresh ",
  "ожидание": "waiting",
  "Опишите задачу — агент покажет план, вызовы инструментов и попросит подтверждение на опасные шаги.": "Describe a task — the agent will show a plan, tool calls and ask for confirmation on risky steps.",
  "Основной агент: ": "Main agent: ",
  "Остановить": "Stop",
  "остановить и запустить агента заново: перечитывает профиль модели": "stop and restart the agent: reloads the model profile",
  "откатить": "roll back",
  "Откатить ": "Roll back ",
  "Отклонить": "Deny",
  "отклонить": "deny",
  "открыть диалог": "open chat",
  "Отображение остановлено. Агент продолжает работу на сервере, результат останется в журнале сессии.": "Display stopped. The agent keeps working on the server; the result stays in the session log.",
  "Отозвать": "Revoke",
  "Отправить": "Send",
  "Отправьте задачу, /команды, @файлы или сеансы": "Send a task, /commands, @files or sessions",
  "очистить": "clear",
  "ОШИБКА": "ERROR",
  "ошибка": "error",
  "ошибка без текста": "error with no text",
  "Ошибка выполнения: ": "Execution error: ",
  "Ошибка: ": "Error: ",
  "ошибка: ": "error: ",
  "ошибок ": "errors ",
  "пакеты в ": "packages in ",
  "перезапустить": "restart",
  "переключить основной агент чата": "switch the primary chat agent",
  "переключить системный профиль: его получат агенты без персональной настройки": "switch the system profile: agents without a personal one will get it",
  "План:\n": "Plan:\n",
  "повысить + основным": "raise + make main",
  "подтвердить": "confirm",
  "Подтвердить действие": "Confirm action",
  "Поколение": "Generation",
  "показан хвост": "tail shown",
  "Показаны последние события (история обрезана).": "Showing the latest events (history truncated).",
  "полностью": "full",
  "Полный доступ": "Full access",
  "Права": "Permissions",
  "Права ограничиваются политикой ОС:": "Permissions are limited by OS policy:",
  "применить": "apply",
  "Провайдер / облако": "Provider / cloud",
  "Проверь здоровье системы": "Check system health",
  "Проверь здоровье системы и расскажи, что работает": "Check system health and tell me what's working",
  "Профили моделей недоступны — будет использован local": "Model profiles unavailable — local will be used",
  "Профиль ": "Profile ",
  "Пути (через запятую)": "Paths (comma-separated)",
  "Разрешения для сессии": "Session permissions",
  "Разрешения для сессии (24 ч): ": "Session permissions (24 h): ",
  "разрешить egress (облако)": "allow egress (cloud)",
  "Разрешить для сессии": "Allow for session",
  "Режим": "Mode",
  "Решение будет записано в audit и выполнено в песочнице.": "The decision will be written to audit and executed in the sandbox.",
  "ручной вызов": "manual call",
  "Сделать «": "Make “",
  "сделать основным": "make main",
  "сделать системной": "make system",
  "сделать системной после добавления": "make system after adding",
  "Сессия": "Session",
  "сессия": "session",
  "Сессия не найдена — начат новый диалог, повторите сообщение.": "Session not found — a new chat was started, please resend your message.",
  "сессия: ": "session: ",
  "сессия: все": "session: all",
  "Система": "System",
  "Система HarnessOS": "HarnessOS System",
  "Система →": "System →",
  "системная": "system",
  "Системная модель": "System model",
  "Сколько времени в Москве?": "What time is it in Moscow?",
  "Скопировано": "Copied",
  "Скопировать команду approve": "Copy approve command",
  "Скрыть": "Hide",
  "событий": "events",
  "Создай файл /work/note.txt с текстом hello": "Create the file /work/note.txt with the text hello",
  "создание и подпись…": "creating and signing…",
  "Создать агента": "Create agent",
  "Создать и подписать": "Create and sign",
  "Создать файл в /work": "Create a file in /work",
  "Сообщение агенту": "Message to agent",
  "Состояние": "State",
  "Спросите что угодно или начните с готового сценария. Все действия будут видны в диалоге.": "Ask anything or start with a ready-made scenario. All actions will be visible in the chat.",
  "Строк": "Lines",
  "Тип модели": "Model type",
  "токены: ": "tokens: ",
  "токены: —": "tokens: —",
  "только tool.call": "tool.call only",
  "только ошибки": "errors only",
  "Только чтение": "Read-only",
  "Требуется подтверждение": "Confirmation required",
  "Ожидает подтверждения": "Waiting for confirmation",
  "боковая панель": "sidebar",
  "чат": "chat",
  "Виджет": "Widget",
  "Виджет правого дока": "Right-dock widget",
  "Действие отклонено": "Action denied",
  "Действие: ": "Action: ",
  "требуется подтверждение: ": "confirmation required: ",
  "трейсов нет": "no traces",
  "Трейсы": "Traces",
  "трейсы недоступны: ": "traces unavailable: ",
  "удалить": "delete",
  "Удалить агента ": "Delete agent ",
  "установить": "install",
  "Установить ": "Install ",
  "установленных агентов нет": "no installed agents",
  "Файл модели": "Model file",
  "Хост llama-server (URL)": "llama-server host (URL)",
  "внешний сервер (не запускать локальный llama-server)": "external server (do not launch local llama-server)",
  " добавлена": " added",
  "использовать": "use",
  "DMR-модель ": "DMR model ",
  "Docker Model Runner": "Docker Model Runner",
  "Docker Model Runner на macOS-хосте использует Metal и отдаёт OpenAI-совместимый API. Модель должна быть загружена через": "Docker Model Runner on the macOS host uses Metal and exposes an OpenAI-compatible API. The model must be pulled with",
  "Добавить DMR": "Add DMR",
  "Заполните имя, URL DMR и Model ID": "Fill in name, DMR URL and Model ID",
  "заполните URL DMR и Model ID": "fill in DMR URL and Model ID",
  "Фильтр по агенту": "Filter by agent",
  "Фильтр по сессии": "Filter by session",
  "Цель": "Goal",
  "Чат": "Chat",
  "Что сделать?": "What should it do?",
  "шагов ": "steps ",
  "шагов: ": "steps: ",
  "шагов: 0 · токены: —": "steps: 0 · tokens: —",
  "＋ Новый диалог": "＋ New chat",
  "＋ создать": "＋ create",
  "Переключить на английский": "Switch to English",
  "EN — Переключить на английский": "EN — Switch to English",
  "Время жизни": "Lifecycle",
  "Доступ": "Exposure",
  "одноразовый (ephemeral)": "ephemeral (one-shot)",
  "постоянный (persistent)": "persistent",
  "скрытый — только по задаче (none)": "hidden — task only (none)",
  "основной": "default",
  "основной агент чата (user)": "primary chat agent (user)",
  "Панели системы": "System panels",
  "Сервисы": "Services",
  "Агент": "Agent",
  "Память": "Memory",
  "score": "score",
  "агент": "agent",
  "область": "scope",
  "все": "all",
  "поиск по памяти": "search memory",
  "Ячеек: ": "Cells: ",
  "артефактов: ": "artifacts: ",
  "Память пуста": "Memory is empty",
  "Память недоступна: ": "Memory unavailable: ",
  "Отладка": "Debug",
  "Профиль модели": "Model profile",
  "Системные агенты": "System agents",
  "JSON: ": "JSON: ",
  "Интерфейс": "Interface",
  "Приложения": "Applications",
  "Шаблон": "Template",
  "пустой": "empty",
  "форма": "form",
  "дашборд": "dashboard",
  "проверить": "validate",
  "интерфейс корректен": "interface is valid",
  "ошибка UI: ": "UI error: ",
  "проверка недоступна: ": "validation unavailable: ",
  "манифест без интерфейса": "manifest has no interface",
  "неизвестный протокол UI: ": "unknown UI protocol: ",
  "нет capability: ": "no capability: ",
  "действие отклонено: ": "action rejected: ",
  "готово: ": "done: ",
  "ошибка действия: ": "action error: ",
  "требуется подтверждение: подтвердите в чате или консоли": "approval required: confirm in chat or console",
  "настроить": "configure",
  "Настроить модель": "Configure model",
  "изменить параметры модели": "edit model parameters",
  "по умолчанию": "default",
  "оставить текущий": "keep current",
  "Контекст (ctx)": "Context (ctx)",
  "Потоки (threads)": "Threads",
  "Память, MB": "Memory, MB",
  "сохранить": "save",
  "отметить все": "select all",
  "снять все": "clear all",
  "сохранение…": "saving…",
  "выберите файл модели": "select a model file",
  "заполните Base URL и Model ID": "fill in Base URL and Model ID",
  "Модель настроена: ": "Model configured: ",
  " (применится после перезапуска)": " (applies after restart)",
  "Не удалось настроить модель: ": "Could not configure the model: ",
  "локальная llama.cpp": "local llama.cpp",
  "облачный профиль": "cloud profile",
  "Размышление": "Reasoning",
  "размышляет…": "thinking…",
  "осталось ": "remaining ",
  " вызовов": " calls",
  "бюджет ": "budget ",
  "Режим доступа": "Access mode",
  "Режим доступа: ": "Access mode: ",
  "без подтверждений (sandbox сохраняется)": "no confirmations (sandbox remains)",
  "запись в /work без подтверждения; остальное — approval": "writes in /work without approval; the rest asks",
  "только чтение; запись и выполнение запрещены": "read-only; writes and execution are denied",
  "Отозвать всё": "Revoke all",
  "Режим применён локально; сервер ответит при следующем сообщении: ": "Mode applied locally; the server will apply it on the next message: ",
  "Завершено в ": "Completed in ",
  "Не удалось": "Failed",
  "Остановлено": "Stopped",
  "Не удалось запустить: ": "Could not start: ",
  "Поиск по пакетам": "Search packages",
  "поиск по пакетам": "search packages",
  "Удалить ": "Delete ",
  "доступно": "available",
  "инструменты": "tools",
  "недействительный пакет": "invalid package",
  "обновления": "updates",
  "описание": "description",
  "пути": "paths",
  "установлено": "installed",
  " · клик — открыть или скрыть": " · click to open or hide",
  "Агенты:": "Agents:",
  "Жизненный цикл": "Lifecycle",
  "Запущенные агенты": "Running agents",
  "Окно агента": "Agent window",
  "Рабочий стол": "Desktop",
  "Родитель": "Parent",
  "Сессий пока нет": "No sessions yet",
  "Система → Агенты": "System → Agents",
  "Свернуть": "Minimize",
  "Развернуть на весь экран": "Maximize to full screen",
  "Восстановить размер": "Restore size",
  "Закрыть приложение": "Close application",
  "Приложение закрыто: ": "Application closed: ",
  "Не удалось закрыть приложение: ": "Could not close application: ",
  "Список запущенных агентов": "Running agents list",
  "загрузка…": "loading…",
  "сессии недоступны": "sessions unavailable",
  "Установленные приложения": "Installed applications",
  "Виджеты": "Widgets",
  "Открыть окно": "Open window",
  "Закрепить виджет": "Pin widget",
  "Открепить виджет": "Unpin widget",
  "Загрузка HarnessOS": "Loading HarnessOS",
  "Загрузка системы": "Loading system",
  "Подключение к harnessd…": "Connecting to harnessd…",
  "Запуск harnessd…": "Starting harnessd…",
  "Запуск сервисов…": "Starting services…",
  "Загрузка локальной модели…": "Loading local model…",
  "Загрузка профилей моделей…": "Loading model profiles…",
  "Проверка облачной модели…": "Checking cloud model…",
  "Система готова": "System ready",
  "Нет связи с harnessd — повторяем…": "harnessd unreachable — retrying…",
  "Открыть приложение": "Open application",
  "Агенты на рабочем столе": "Agents on the desktop",
  "Закрепить": "Pin",
  "Открепить": "Unpin",
  "Показать приложения": "Show applications",
  "Скрыть приложения": "Hide applications",
  "Установленных агентов пока нет — откройте «Система → Агенты» и создайте первого.": "No agents are installed — open “System → Agents” and create the first one.",
  "Двойной клик — открыть окно": "Double-click to open the window",
  "Двойной клик — запустить и открыть": "Double-click to start and open",
  "настройки агента": "agent settings",
  "Настроить агента": "Configure agent",
  "Настройки агента": "Agent settings",
  "Остановить агента": "Stop agent",
  "Запустить агента": "Start agent",
  "Закрыть окно": "Close window",
  "Окно закрыто: ": "Window closed: ",
  "агент продолжает работать": "agent keeps running",
  "Агент остановлен: ": "Agent stopped: ",
  "Не удалось остановить агента: ": "Failed to stop agent: ",
  "запущен": "running",
  "остановлен": "stopped",
  "сохранено": "saved",
  " · агент перезапущен": " · agent restarted",
  "Настройки сохранены: ": "Settings saved: ",
  "Не удалось загрузить настройки: ": "Could not load settings: ",
  "Не удалось сохранить: ": "Could not save: ",
  "Лимиты": "Limits",
  "Вызовы tools": "Tool calls",
  "Токены in": "Tokens in",
  "Токены out": "Tokens out",
  "скрытый (none)": "hidden (none)",
  "основной агент (user)": "primary chat agent (user)",
  "изменить": "edit",
  " · модель по умолчанию ": " · default model ",
  ". Новые чаты используют её; текущие сессии сохраняют свой выбор.": ". New chats use it; current sessions keep their own selection.",
  ". Уже настроенные агенты сохраняют свою модель.": ". Already configured agents keep their model.",
  ": модель по умолчанию ": ": default model ",
  "Встроенный или пакетный агент подписан release-ключом. Его манифест доступен только для чтения; модель по умолчанию при этом можно менять отдельно.": "A built-in or packaged agent is signed with the release key. Its manifest is read-only; the default model can still be changed separately.",
  "Модель для первичной привязки предустановленных агентов при первом запуске и для новых установок. Смена не меняет уже настроенных агентов и их открытые сессии.": "Model used for initial binding of preinstalled agents on first boot and for new installations. Changing it does not affect configured agents or their open sessions.",
  "Модель по умолчанию": "Default model",
  "Модель по умолчанию агента: ": "Agent default model: ",
  "Модель по умолчанию хранится в": "The default model is stored in",
  "Модель сессии: ": "Session model: ",
  "Не удалось изменить модель ": "Could not change model for ",
  "Не удалось сменить модель сессии: ": "Could not change session model: ",
  "Системная модель для новых агентов: ": "System model for new agents: ",
  "Сохранение пересобирает манифест, пересчитывает digest, подписывает его локальным T3-ключом и автоматически перезапускает запущенного агента. Для встроенных и пакетных агентов обычные инструменты редактируются, критические остаются под подписью манифеста.": "Saving rebuilds the manifest, recomputes its digest, signs it with the local T3 key and automatically restarts a running agent. Regular tools of built-in and packaged agents are editable; critical tools remain covered by the signed manifest.",
  "и подставляется в новые чаты. Выбор модели в чате хранится в сессии и не меняет паспорт агента. Смена по умолчанию не перезапускает агента и не меняет уже открытые сессии. Уровень thinking задаётся в подписанном манифесте и здесь только отображается.": "and is used for new chats. The model chosen in a chat belongs to the session and does not change the agent passport. Changing the default neither restarts the agent nor changes already open sessions. Thinking is defined by the signed manifest and is read-only here.",
  "модель по умолчанию для ": "default model for ",
  "модель по умолчанию для новых чатов; текущие сессии сохраняют свой выбор": "default model for new chats; current sessions keep their own selection",
  "сделать моделью по умолчанию для новых чатов агента": "make default for the agent's new chats",
  "Доп. параметры провайдера (JSON)": "Provider extra parameters (JSON)",
  "нужен JSON-объект": "a JSON object is required",
  "Неверный JSON доп. параметров: ": "Invalid extra-parameters JSON: ",
  "Режим мышления": "Thinking mode",
  "Температура": "Temperature",
  "Штраф повторов": "Repeat penalty",
  "Повторять последние N": "Repeat last N",
  "Размер батча": "Batch size",
  "Микробатч": "Micro-batch",
  "Параллельные слоты": "Parallel slots",
  "Потоки батча": "Threads batch",
  "Модель приложения:": "Application model:",
  "Уровень доступа приложения:": "Application access level:",
  "Уровень доступа": "Access level",
  "по умолчанию": "default",
  "Дополнительный контекст для app-manager (необязательно)": "Additional context for app-manager (optional)",
  "Загрузка превью…": "Loading preview…",
  "Редактировать:": "Edit:",
  "Пустая боковая панель": "Empty sidebar",
  "Диалог с агентом": "Chat with agent",
  "Добавьте хотя бы один блок": "Add at least one block",
  "Конструктор приложения": "Application builder",
  "Приложение": "Application",
  "Новое приложение": "New application",
  "Окно:": "Window:",
  "Боковая панель": "Sidebar",
  "Заголовок и область приложения обязательны": "Titlebar and application area are mandatory",
  "Блоки": "Blocks",
  "Собранное окно": "Assembled window",
  "Превью": "Preview",
  "Свойства": "Properties",
  "Создать через app-manager": "Create via app-manager",
  "Обновить через app-manager": "Update via app-manager",
  "отмена": "cancel",
  "Конструктор собирает A2UI-блоки и передаёт черновик app-manager. Устанавливает приложение только app-manager после проверки и подтверждения.": "The builder assembles A2UI blocks and hands the draft to app-manager. Only app-manager installs the application after verification and confirmation.",
  "Заголовок": "Heading",
  "Текст": "Text",
  "Показатель": "Metric",
  "Таблица": "Table",
  "Список": "List",
  "Форма": "Form",
  "Кнопка": "Button",
  "Прогресс": "Progress",
  "Изображение": "Image",
  "Разделитель": "Divider",
  "Блоков пока нет — добавьте из палитры": "No blocks yet — add one from the palette",
  "выше": "up",
  "ниже": "down",
  "Выберите блок для настройки": "Select a block to edit",
  "Колонки (через запятую)": "Columns (comma-separated)",
  "Строки (по одной в строке, ячейки через запятую)": "Rows (one per line, cells comma-separated)",
  "Пункты (по одному в строке)": "Items (one per line)",
  "Подпись поля": "Field label",
  "Placeholder поля": "Field placeholder",
  "Текст кнопки": "Button text",
  "Действие (action)": "Action",
  "Требует подтверждения": "Requires approval",
  "Максимум": "Maximum",
  "URL (https:// или data:image/)": "URL (https:// or data:image/)",
  "Альтернативный текст": "Alt text",
  "Разделитель не имеет свойств": "The divider has no properties",
  "Окно": "Window",
  "не требуются": "none required",
  "У приложения нет blueprint — можно изменить окно и описание, UI-блоки появятся после обновления через app-manager": "This application has no blueprint — you can edit the window and description; UI blocks will appear after updating via app-manager",
  "Не удалось загрузить приложение: ": "Could not load application: ",
  "Имя приложения должно быть lowercase латиницей: notes-board": "Application name must be lowercase Latin: notes-board",
  "Опишите цель приложения (минимум 8 символов)": "Describe the application goal (at least 8 characters)",
  "Окно app-manager не найдено": "app-manager window not found",
  "app-manager занят — дождитесь завершения текущего хода": "app-manager is busy — wait for the current turn to finish",
  "Подпись": "Label",
  "Значение": "Value",
  "Режим загрузки": "Load mode",
  "Разрешённые инструменты": "Allowed tools",
  "capability: что агенту разрешено; в промпт попадает только Pinned и загруженное": "capability: what the agent may use; the prompt shows only Pinned and loaded tools",
  "Группы": "Groups",
  "Pinned — всегда видны модели": "Pinned — always visible to the model",
  "сбросить к глобальному": "reset to global",
  "MCP серверы": "MCP servers",
  "Установленные в системе MCP-серверы и инструменты; отмеченные инструменты добавляются в capability агента.": "System-installed MCP servers and tools; checked tools are added to the agent capability.",
  "все MCP (mcp.*)": "all MCP (mcp.*)",
  "Подключить установленные MCP": "Connect installed MCP",
  "Отключить все MCP": "Disconnect all MCP",
  "MCP не установлены": "no MCP servers installed",
  "не установлен": "not installed",
  "инструментов: ": "tools: ",
  "подключено серверов: ": "connected servers: ",
  "Глобальный pinned: ": "Global pinned: ",
  "Персональный pinned (заменяет глобальный): ": "Per-agent pinned (replaces global): ",
  "MCP недоступны: ": "MCP unavailable: ",
  "Дополнительные пожелания/контекст для создания или редактирования приложения; это не промпт модели приложения": "Additional preferences/context for creating or editing the application; this is not the application model prompt",
  "Пустой виджет": "Empty widget",
  "Что должно делать приложение": "What the application should do",
  "действие отклонено": "action rejected",
  "MCP-серверы": "MCP servers",
  "Двойной клик — открыть каталог": "Double-click to open the catalog",
  "Каталог MCP-серверов": "MCP server catalog",
  "Установленные в системе MCP-серверы и их инструменты, доступные агентам-приложениям ОС.": "System-installed MCP servers and their tools available to OS agent applications.",
  "серверов: ": "servers: ",
  "Свернуть группу": "Collapse group",
  "Развернуть группу": "Expand group",
  " · всегда видны для роли: ": " · always visible for role: ",
  " с": " s",
  " с · pid ": " s · pid ",
  ". Начните с чата — опишите задачу, агент покажет план и попросит подтверждение на опасные шаги.": ". Start with a chat — describe the task; the agent will show a plan and ask for approval on risky steps.",
  ". Откройте диагностику.": ". Open diagnostics.",
  ". Публичный ключ передаётся при установке (--ssh-key-file); приватные ключи не показываются.": ". The public key is supplied during installation (--ssh-key-file); private keys are never shown.",
  "Audit hash-chain BROKEN": "Audit hash-chain BROKEN",
  "Audit hash-chain OK": "Audit hash-chain OK",
  "Egress": "Egress",
  "Egress ограничен: глобальный allow_net пуст, облачные профили требуют явного разрешения.": "Egress is restricted: global allow_net is empty; cloud profiles require explicit permission.",
  "OK": "OK",
  "SSH: ": "SSH: ",
  "Trust roots: ": "Trust roots: ",
  "Trust status недоступен: ": "Trust status unavailable: ",
  "digest: ": "digest: ",
  "harnessd ещё не готов": "harnessd is not ready yet",
  "harnessd не готов": "harnessd is not ready",
  "hash-chain OK": "hash-chain OK",
  "hash-chain ОШИБКА": "hash-chain BROKEN",
  "health, audit и подсказки": "health, audit and hints",
  "loading…": "loading…",
  "trust status недоступен: ": "trust status unavailable: ",
  "trust: ": "trust: ",
  "uptime ": "uptime ",
  "Активный профиль разрешает сеть.": "The active profile allows network egress.",
  "Аудит повреждён": "Audit is corrupted",
  "Введите токен доступа, чтобы открыть Mission Control.": "Enter the access token to open Mission Control.",
  "Включить полный доступ": "Enable full access",
  "Войти": "Sign in",
  "Вход в HarnessOS": "Sign in to HarnessOS",
  "Где взять токен: в гостевой консоли выполните": "Where to get the token: in the guest console run",
  "Действие применяется к текущей сессии. Подтверждение записывается в audit. Вы сможете вернуть «Только чтение» или «Рабочая область» в любой момент.": "The change applies to the current session. The confirmation is recorded in audit. You can return to Read-only or Workspace at any time.",
  "Диагностика": "Diagnostics",
  "Доверие и подписи": "Trust and signatures",
  "Запрос расписания": "Schedule prompt",
  "Запущено сервисов: ": "Services running: ",
  "Запущено.": "Started.",
  "Имя расписания": "Schedule name",
  "Интервал, минут": "Interval, minutes",
  "Командный режим": "Team mode",
  "Локальный профиль без внешней сети.": "Local profile without external network.",
  "Модель ещё не готова": "The model is not ready yet",
  "Модель не готова": "Model is not ready",
  "Начать чат": "Start chat",
  "Начните с чата — опишите задачу, агент покажет план и попросит подтверждение на опасные шаги.": "Start with a chat — describe the task; the agent will show a plan and ask for approval on risky steps.",
  "Не работают: ": "Not running: ",
  "Обновление: ": "Update: ",
  "Откат: ": "Rollback: ",
  "Отмена": "Cancel",
  "Ошибка модели: ": "Model error: ",
  "Пакетов не найдено.": "No packages found.",
  "Пакеты": "Packages",
  "Пакеты недоступны: ": "Packages unavailable: ",
  "Первый запуск": "First run",
  "Проверка системы…": "Checking the system…",
  "Проверка: ": "Verify: ",
  "Проверьте System → Models и Runtime. Чат станет доступен после загрузки модели.": "Check System → Models and Runtime. Chat becomes available once the model is loaded.",
  "Проверяем harnessd, сервисы и модель.": "Checking harnessd, services and the model.",
  "Проверяем hash-chain…": "Checking hash-chain…",
  "Разрешённые направления: ": "Allowed destinations: ",
  "Расписание создано.": "Schedule created.",
  "Расписаний нет.": "No schedules.",
  "Расписания": "Schedules",
  "Расписания недоступны: ": "Schedules unavailable: ",
  "Сервисов запущено: ": "Services running: ",
  "Сервисов приложений нет.": "No application services.",
  "Сервисы недоступны: ": "Services unavailable: ",
  "Сервисы приложений": "Application services",
  "Сеть и egress": "Network and egress",
  "Система запускается. Дождитесь готовности сервисов или откройте диагностику.": "The system is starting. Wait for services or open diagnostics.",
  "Системная информация": "System information",
  "Событий: ": "Events: ",
  "Состояние системы": "System status",
  "Тема: тёмная; контраст и уменьшение движения следуют системным настройкам.": "Theme: dark; contrast and reduced motion follow system preferences.",
  "Токен доступа": "Access token",
  "Токен хранится только в HttpOnly cookie и не записывается в localStorage.": "The token is stored only in an HttpOnly cookie and never in localStorage.",
  "Убрать цель": "Clear goal",
  "Удаление: ": "Removal: ",
  "Укажите имя и запрос.": "Enter a name and a prompt.",
  "Усилие reasoning": "Reasoning effort",
  "Установка: ": "Install: ",
  "Цель сессии": "Session goal",
  "Часть сервисов не запущена": "Some services are not running",
  "Что должно быть сделано": "What needs to be done",
  "Что изменится:": "What will change:",
  "Я понимаю риск и подтверждаю полный доступ для этой сессии": "I understand the risk and confirm full access for this session",
  "Язык и доступность": "Language and accessibility",
  "Язык интерфейса": "Interface language",
  "агент сможет выполнять инструменты, изменяющие файлы и запускающие команды, без отдельного подтверждения. Sandbox, пути и политика egress на сервере сохраняются.": "the agent will be able to run tools that modify files and execute commands without separate confirmation. Server-side sandbox, paths and egress policy are preserved.",
  "агент: ": "agent: ",
  "версия: ": "version: ",
  "включено": "enabled",
  "включить": "enable",
  "выключено": "disabled",
  "выключить": "disable",
  "данные получены": "data received",
  "запустить сейчас": "run now",
  "или откройте ссылку": "or open the link",
  "имя": "name",
  "логи": "logs",
  "мин": "min",
  "модель: ": "model: ",
  "нет данных": "no data",
  "обновлено: ": "updated: ",
  "остановлено": "stopped",
  "отозван": "revoked",
  "пакеты и доверие": "packages and trust",
  "пауза": "pause",
  "подпись OK": "signature OK",
  "подтвердить удаление": "confirm removal",
  "последний: ": "last: ",
  "проверить audit": "verify audit",
  "проверка не пройдена": "verification failed",
  "проверка…": "checking…",
  "профиль: ": "profile: ",
  "расписания работают без открытого UI": "schedules run without the UI open",
  "результат: ": "result: ",
  "следующий: ": "next: ",
  "создать": "create",
  "статус недоступен": "status unavailable",
  "токен из /run/harness/ui.token": "token from /run/harness/ui.token",
  "установлен": "installed",
  "файл: ": "file: ",
  "что делать по расписанию": "what to do on schedule",
  "Токен неверный или устарел.": "The token is invalid or expired.",
  "Возьмите токен в гостевой консоли: cat /run/harness/ui.token": "Get the token in the guest console: cat /run/harness/ui.token",
  "ошибка проверки": "verification error",
  "Авторизованные публичные ключи:": "Authorized public keys:",
  "Ключи не настроены.": "No keys configured.",
  "Публичный ключ передаётся при установке (--ssh-key-file); приватные ключи не показываются.": "The public key is supplied during installation (--ssh-key-file); private keys are never shown.",
  "Выйти": "Sign out",
  "Выход": "Sign out",
  "Выйти из HarnessOS?": "Sign out of HarnessOS?",
  "Сеанс будет завершён. Для входа снова понадобится токен доступа.": "The session will end. You will need the access token to sign in again.",
  "Размер системного шрифта": "System font size",
  "Требуется вход в систему.": "Sign-in is required.",
  "Нужно подтвердить полный доступ.": "Full access must be confirmed.",
  "Подпись пакета отсутствует или не проверена.": "The package signature is missing or not verified.",
  "Ключ подписи не найден в trust store.": "The signing key is not in the trust store.",
  "Ключ подписи отозван.": "The signing key has been revoked.",
  "Digest пакета не совпадает.": "The package digest does not match.",
  "Управление сервисами доступно только для чтения.": "Service lifecycle is read-only.",
  "желаемое состояние: остановлен": "desired state: stopped",
  "перезапусков: ": "restarts: ",
  "health: ": "health: ",
  "выход: ": "exit: ",
  "Укажите путь к пакету.": "Enter the package path.",
  "Путь к пакету": "Package path",
  "Тип пакета": "Package kind",
  "Стоп": "Stop",
  "Сеть агента": "Agent network",
  "Разрешите конкретные ресурсы в формате ": "Allow specific resources as ",
  " через запятую или отметьте «все» для доступа к любым хостам и портам. Настройка действует для этого агента и учитывает глобальный ": " separated by commas, or tick “all” for any hosts and ports. The setting applies to this agent and respects the global ",
  "; bash-песочница остаётся без сети.": "; the bash sandbox stays offline.",
  " все хосты и порты (*)": " all hosts and ports (*)",
  "применить сеть": "apply network",
  "Разрешённые сетевые ресурсы": "Allowed network resources",
  "источник: ": "source: ",
  " · глобальный allow_net: ": " · global allow_net: ",
  "Не удалось загрузить сеть: ": "Failed to load network: ",
  "Сеть сохранена: ": "Network saved: ",
  "доступ закрыт": "access denied",
  " · перезапустите агента для применения": " · restart the agent to apply",
  "Ошибка сети: ": "Network error: ",
  " · ": " · ",
  "Разрешите конкретные ресурсы в формате": "Allow specific resources as",
  "все хосты и порты (*)": "all hosts and ports (*)",
  "через запятую или отметьте «все» для доступа к любым хостам и портам. Настройка действует для этого агента и учитывает глобальный": "separated by commas, or tick “all” for any hosts and ports. The setting applies to this agent and respects the global",
  "Подтверждение отправлено, агент выполняет действие…": "Confirmation sent; the agent is executing the action…",
  "Отказ отправлен, агент продолжает…": "Denial sent; the agent continues…",
  "Встроенный или пакетный агент подписан release-ключом. Поля манифеста (цель, пути, лимиты, окно и т.д.) доступны только для чтения. Можно менять модель по умолчанию, обычные инструменты, pinned и сеть агента.": "The built-in or packaged agent is signed with a release key. Manifest fields (goal, paths, limits, window, etc.) are read-only. You can change the default model, regular tools, pinned tools and the agent network.",
  "* — все хосты и порты (снимите галочку, чтобы задать конкретные)": "* — all hosts and ports (uncheck to set specific resources)",
  "Маршрут": "route",
  "сохранить инструменты": "save tools",
  "Агент подписан release-ключом. Поля манифеста (цель, пути, лимиты, доступ, окно) доступны только для чтения. Можно менять модель по умолчанию, обычные инструменты, pinned и сеть агента.": "The agent is signed with a release key. Manifest fields (goal, paths, limits, access, window) are read-only. You can change the default model, regular tools, pinned tools and the agent network.",
  "Агент подписан release-ключом. Его манифест доступен только для чтения. Можно менять модель по умолчанию и сеть агента.": "The agent is signed with a release key. Its manifest is read-only. You can change the default model and the agent network.",
  "Агент подписан release-ключом. Манифест остаётся подписанным; изменения сохраняются как operator override в state и применяются после перезапуска. Критические инструменты, identity и trust не меняются.": "The agent is signed with a release key. The manifest remains signed; changes are stored as an operator override in state and applied after restart. Critical tools, identity and trust are never changed.",
  "Агент подписан release-ключом. Манифест остаётся подписанным; изменения сохраняются как operator override в state и применяются после перезапуска. Identity и trust не меняются.": "The agent is signed with a release key. The manifest remains signed; changes are stored as an operator override in state and applied after restart. Identity and trust are never changed.",
  "сохранить настройки": "save settings",
  "Запрос из приложения требует подтверждения оператора.": "The application request requires operator approval.",
  "Модель не поддерживает уровни effort": "This model has no reasoning-effort levels",
  "Агент выполняет действие…": "The agent is executing the action…",
  "Агент продолжает…": "The agent is continuing…",
  "Остановлено.": "Stopped.",
  "Подтверждение принято. Агент выполняет действие…": "Confirmation accepted. The agent is executing the action…",
  "Отказ принят. Агент продолжает…": "Denial accepted. The agent is continuing…",
  "Работа агента": "Agent activity",
  "Анализ запроса": "Analyzing request",
  "Выполняю ": "Running ",
  "Навыки агента": "Agent skills",
  "Отметьте навыки, которые агент может загрузить. Навыки — это только инструкции: они не выдают новые инструменты, сеть или capabilities.": "Select skills the agent may load. Skills are instructions only: they never grant new tools, network or capabilities.",
  "все навыки (*)": "all skills (*)",
  "применить навыки": "apply skills",
  "Навыки не найдены.": "No skills found.",
  "Не удалось загрузить навыки: ": "Failed to load skills: ",
  "Навыки сохранены: ": "Skills saved: ",
  "нет навыков": "no skills",
  "Ошибка навыков: ": "Skills error: ",
  " · перезапущен": " · restarted",
  "Разработка": "Developer",
  "Явная операторская политика. Полный доступ снимает подтверждения, но не выдаёт эти права автоматически.": "Explicit operator policy. Full access removes prompts but never grants these rights automatically.",
  "сборка (build)": "build",
  "сервисы приложений": "app services",
  "установка:": "install:",
  "подпись:": "sign:",
  "MCP-серверы (через запятую, пусто = каталог запрещён)": "MCP servers (comma separated, empty = catalog denied)",
  "применить политику": "apply policy",
  "операторская политика": "operator policy",
  "Не удалось загрузить политику: ": "Failed to load policy: ",
  "Политика сохранена.": "Policy saved.",
  "Ошибка политики: ": "Policy error: ",
  "Навыки": "Skills",
  "пользовательские навыки в /var/lib/harness/skills": "user skills in /var/lib/harness/skills",
  "имя навыка": "skill name",
  "инструкции навыка (Markdown)": "skill instructions (Markdown)",
  "сохранить навык": "save skill",
  "редактировать": "edit",
  "каталог навыков": "skill catalog",
  "нужны имя и содержимое": "name and content are required",
  "Навык сохранён.": "Skill saved.",
  "Ошибка навыка: ": "Skill error: ",
  "удаление…": "deleting…",
  "Имя навыка": "Skill name",
  "Описание навыка": "Skill description",
  "Содержимое навыка": "Skill content",
  "Full Access · Developer": "Full Access · Developer",
  "сборка, подпись и установка пакетов (audit)": "build, sign and install events (audit)",
  "Событий сборки пока нет.": "No build events yet.",
  "ok": "ok",
  "события разработки": "developer events",
  "Журнал разработки недоступен: ": "Developer log unavailable: ",
  "Журнал агента": "Agent journal",
  "Журнал агента пуст.": "Agent journal is empty.",
  "событий: ": "events: ",
  "Журнал агента недоступен: ": "Agent journal unavailable: "

};

  // Semantic keys that are not source strings (time units, states).
  const RU_KEYS = {
    'time.just_now': 'только что',
    'time.minutes': '{n} мин',
    'time.hours': '{n} ч',
    'time.days': '{n} д',
    'sessions.untitled': 'Диалог',
    'sessions.empty': 'Диалогов пока нет — начните чат выше.',
    'agents.empty': 'Нет запущенных агентов',
    'state.running': 'выполняется',
    'state.waiting': 'ожидание',
    'state.suspended': 'приостановлен',
    'state.failed': 'ошибка',
    'state.terminated': 'остановлен',
    'state.created': 'создан',
    'state.admitted': 'допущен',
    'state.ready': 'готов',
    'state.unknown': 'неизвестно',
    'lang.switch': 'Переключить на английский'
  };
  const EN_KEYS = {
    'time.just_now': 'just now',
    'time.minutes': '{n}m',
    'time.hours': '{n}h',
    'time.days': '{n}d',
    'sessions.untitled': 'Conversation',
    'sessions.empty': 'No conversations yet — start a chat above.',
    'agents.empty': 'No running agents',
    'state.running': 'running',
    'state.waiting': 'waiting',
    'state.suspended': 'suspended',
    'state.failed': 'failed',
    'state.terminated': 'stopped',
    'state.created': 'created',
    'state.admitted': 'admitted',
    'state.ready': 'ready',
    'state.unknown': 'unknown',
    'lang.switch': 'Switch to Russian'
  };

  const STORAGE_KEY = 'harnessui.lang';
  const SUPPORTED = ['ru', 'en'];

  function normalizeLang(value) {
    const short = String(value || '').slice(0, 2).toLowerCase();
    return SUPPORTED.includes(short) ? short : null;
  }

  function detectLang() {
    let fromQuery = null;
    try {
      fromQuery = normalizeLang(new URLSearchParams(window.location.search).get('lang'));
    } catch (_) { /* no URLSearchParams */ }
    if (fromQuery) return fromQuery;
    try {
      const stored = normalizeLang(window.localStorage.getItem(STORAGE_KEY));
      if (stored) return stored;
    } catch (_) { /* storage disabled */ }
    return normalizeLang(navigator.language) || 'ru';
  }

  let lang = detectLang();

  function interpolate(text, vars) {
    if (!vars) return text;
    return String(text).replace(/\{([a-zA-Z0-9_]+)\}/g, (match, name) =>
      Object.prototype.hasOwnProperty.call(vars, name) ? String(vars[name]) : match
    );
  }

  function lookup(key) {
    if (lang === 'en') {
      if (Object.prototype.hasOwnProperty.call(EN, key)) return EN[key];
      if (Object.prototype.hasOwnProperty.call(EN_KEYS, key)) return EN_KEYS[key];
      return key;
    }
    if (Object.prototype.hasOwnProperty.call(RU_KEYS, key)) return RU_KEYS[key];
    return key;
  }

  function t(key, vars) {
    return interpolate(lookup(key), vars);
  }

  // Plural forms: {one, few, many, other}; {n} is substituted.
  function plural(n, forms) {
    const number = Number(n) || 0;
    const rule = new Intl.PluralRules(lang).select(number);
    return interpolate(forms[rule] || forms.other || '', { n: number });
  }

  // ---- static markup -------------------------------------------------------

  const SKIP_TAGS = new Set(['SCRIPT', 'STYLE', 'TEXTAREA', 'PRE', 'CODE']);
  const ATTRS = ['placeholder', 'title', 'aria-label', 'alt'];

  function translatedCore(raw) {
    const match = /^(\s*)([\s\S]*?)(\s*)$/.exec(raw);
    if (!match) return null;
    const core = match[2];
    if (!core) return null;
    if (Object.prototype.hasOwnProperty.call(EN, core)) return match[1] + EN[core] + match[3];
    if (Object.prototype.hasOwnProperty.call(EN_KEYS, core)) return match[1] + EN_KEYS[core] + match[3];
    return null;
  }

  function skipNode(node) {
    const parent = node.parentElement;
    if (!parent) return true;
    if (SKIP_TAGS.has(parent.tagName)) return true;
    return !!parent.closest('[data-no-i18n]');
  }

  function translateText(node) {
    if (skipNode(node)) return;
    if (typeof node.__i18nRu === 'undefined') {
      const translated = translatedCore(node.nodeValue || '');
      if (translated === null) return;
      node.__i18nRu = node.nodeValue;
      node.nodeValue = translated;
      return;
    }
    if (lang === 'en') {
      const translated = translatedCore(node.__i18nRu || '');
      if (translated !== null) node.nodeValue = translated;
    }
  }

  function translateAttrs(element) {
    if (element.closest('[data-no-i18n]')) return;
    ATTRS.forEach((attr) => {
      const current = element.getAttribute(attr);
      if (!current) return;
      const storeKey = '__i18nRu_' + attr;
      if (typeof element[storeKey] === 'undefined') {
        const translated = translatedCore(current);
        if (translated === null) return;
        element[storeKey] = current;
        element.setAttribute(attr, translated);
        return;
      }
      const translated = translatedCore(element[storeKey]);
      if (translated !== null) element.setAttribute(attr, translated);
    });
  }

  function apply(root) {
    const scope = root || document;
    if (!scope) return;
    if (scope.nodeType === Node.TEXT_NODE) {
      translateText(scope);
      return;
    }
    const walker = document.createTreeWalker(scope, NodeFilter.SHOW_TEXT);
    const nodes = [];
    while (walker.nextNode()) nodes.push(walker.currentNode);
    nodes.forEach(translateText);
    if (scope.querySelectorAll) {
      scope.querySelectorAll('*').forEach(translateAttrs);
      if (scope.hasAttribute && scope.hasAttribute('title')) translateAttrs(scope);
    }
  }

  function restoreRu(root) {
    const scope = root || document;
    const walker = document.createTreeWalker(scope, NodeFilter.SHOW_TEXT);
    while (walker.nextNode()) {
      const node = walker.currentNode;
      if (typeof node.__i18nRu !== 'undefined') node.nodeValue = node.__i18nRu;
    }
    if (scope.querySelectorAll) {
      scope.querySelectorAll('*').forEach((element) => {
        ATTRS.forEach((attr) => {
          const stored = element['__i18nRu_' + attr];
          if (typeof stored !== 'undefined') element.setAttribute(attr, stored);
        });
      });
    }
  }

  function updateToggle() {
    const next = lang === 'ru' ? 'en' : 'ru';
    for (const id of ['langToggle', 'loginLangToggle']) {
      const button = document.getElementById(id);
      if (!button) continue;
      button.textContent = next.toUpperCase();
      button.title = t('lang.switch');
      // WCAG 2.5.3: the accessible name must contain the visible label ("EN"/"RU").
      button.setAttribute('aria-label', next.toUpperCase() + ' — ' + t('lang.switch'));
      button.dataset.lang = lang;
    }
  }

  function renderStatic() {
    document.documentElement.lang = lang;
    document.documentElement.dataset.lang = lang;
    if (lang === 'ru') restoreRu(document);
    else apply(document);
    updateToggle();
  }

  function setLang(next) {
    const normalized = normalizeLang(next);
    if (!normalized || normalized === lang) return;
    try { window.localStorage.setItem(STORAGE_KEY, normalized); } catch (_) { /* ignore */ }
    try {
      const url = new URL(window.location.href);
      if (url.searchParams.has('lang')) {
        url.searchParams.set('lang', normalized);
        window.history.replaceState(null, '', url.toString());
      }
    } catch (_) { /* ignore */ }
    lang = normalized;
    window.location.reload();
  }

  window.I18N = { t, plural, apply, setLang, getLang: () => lang };

  function boot() {
    renderStatic();
    const button = document.getElementById('langToggle');
    if (button) {
      button.addEventListener('click', () => setLang(lang === 'ru' ? 'en' : 'ru'));
    }
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', boot, { once: true });
  } else {
    boot();
  }
})();
