# QEMU-тесты

`image/build/smoke.sh` — обязательный минимум недели 0:

1. собирает (идемпотентно) ядро, rootfs и `harnessos.img`;
2. грузит образ в QEMU с `init=/init` и `harnessos.smoke=1`;
3. ждёт в логе маркеры:
   - `HARNESSOS_PID1: mounts=ok net=ok cgroup2=ok model=ok` — pid1 смонтировал ФС, cgroup2 и слой модели, поднял loopback;
   - `HARNESSOS_SMOKE: harnessd=ready llm=ready` — harnessd поднялся, llama-server прошёл health-check и self-test;
   - `HARNESSOS_READY`;
4. проверяет, что гость аккуратно выключился (`poweroff`, qemu status 0).
5. Лог: `image/out/smoke.log`.

Запуск:

```bash
make bootstrap && make docker-smoke     # macOS / не-Linux
make smoke                              # Linux с установленным тулчейном
```

Переменные: `SMOKE_TIMEOUT` (по умолчанию 600 с), `SMOKE_RETRIES` (по умолчанию 2:
TCG-загрузка изредка падает на раннем IOAPIC-пути, повтор стабилизирует CI), `ACCEL=auto|kvm|tcg`, `MACHINE=pc|q35` (default `pc`),
`TCG_CPU=qemu64` (default; `max` на q35 склонен к панике ядра под TCG),
`FORCE=1` для пересборки артефактов.

A/B-слоты:

```bash
make slots                 # harnessos-a.img, harnessos-b.img, state.img
SLOT=b make smoke          # smoke конкретного слота
make ab-deploy SLOT=b      # health-check + переключение (откат при провале)
make rollback              # вернуться на предыдущий слот
```

Общее состояние (`/var/lib/harness`: сессии, аудит, инструменты) живёт на
`state.img` и переживает переключение слотов.

Дальнейшие уровни (этапы 3–6):

- `integration/` — boot → harnessd → LLM готовность → tool call → ответ;
- `persistence/` — reboot сохраняет сессию в SQLite и hash-chain журнала;
- `ab-update/` — переключение слота, провал health-check, откат;
- `kill-switch/` — `harnessctl stop --all` укладывается в 2 секунды.

Все они используют один и тот же образ и отличаются только сценарием внутри
гостя (через `-append` и файлы в overlay).
