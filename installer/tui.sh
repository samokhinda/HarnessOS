#!/bin/bash
# HarnessOS installer TUI (dialog). Phase 3: disk, hostname, SSH, network
# notice, local model download/offline, cloud provider + encrypted key.
set -euo pipefail
TITLE="HarnessOS installer"
BACKTITLE="HarnessOS — AIOS для ПК"
if [ -n "${HARNESS_INSTALL:-}" ]; then INSTALL="$HARNESS_INSTALL"
elif [ -x "target/release/harness-install" ]; then INSTALL="target/release/harness-install"
else INSTALL="harness-install"; fi
ARTIFACTS="${ARTIFACTS:-image/out}"
LLMGW_DEFAULT="${LLMGW_DEFAULT:-image/llmgw/default.json}"
MODELS_CATALOG="${MODELS_CATALOG:-$ARTIFACTS/models.tsv}"
if [ ! -f "$MODELS_CATALOG" ] && [ -f "installer/models.tsv" ]; then
    MODELS_CATALOG="installer/models.tsv"
fi
GRUB_CFG="${GRUB_CFG:-}"
if [ -z "$GRUB_CFG" ]; then
    if [ -f "$ARTIFACTS/grub.cfg" ]; then
        GRUB_CFG="$ARTIFACTS/grub.cfg"
    else
        GRUB_CFG="image/grub/grub.cfg"
    fi
fi
if [ ! -f "$GRUB_CFG" ]; then
    echo "tui: grub config not found: $GRUB_CFG" >&2
    exit 1
fi
SELF_TEST=0
[ "${1:-}" = "--self-test" ] && SELF_TEST=1

list_disks() {
    if command -v lsblk >/dev/null 2>&1; then
        lsblk -dn -o NAME,SIZE,TYPE,MODEL | awk '$3=="disk"{print "/dev/"$1, $2" "$4" "$5}'
    else
        for dev in /sys/block/*; do
            name=$(basename "$dev")
            case "$name" in loop*|ram*|sr*) continue ;; esac
            [ -f "$dev/size" ] || continue
            [ "$(cat "$dev/ro" 2>/dev/null || echo 0)" = "1" ] && continue
            is_usb_block "$name" && continue
            sectors=$(cat "$dev/size")
            echo "/dev/$name $((sectors / 2048))M"
        done
    fi
}

is_usb_block() {
    local name="$1" link
    link=$(readlink -f "/sys/block/$name/device" 2>/dev/null || true)
    case "$link" in *usb*) return 0 ;; esac
    [ "$(cat "/sys/block/$name/removable" 2>/dev/null || echo 0)" = "1" ]
}

mount_media_all() {
    mkdir -p /media 2>/dev/null || return 1
    local idx=0 dev dir fs base
    for dev in /dev/sd*[0-9]* /dev/vd*[0-9]* /dev/nvme*n*p[0-9]*; do
        [ -b "$dev" ] || continue
        case "$dev" in "$disk"*) continue ;; esac
        grep -q "^$dev " /proc/mounts 2>/dev/null && continue
        dir="/media/usb$idx"
        mkdir -p "$dir" 2>/dev/null || continue
        for fs in vfat exfat ext4; do
            if mount -t "$fs" -o ro "$dev" "$dir" 2>/dev/null; then
                idx=$((idx + 1))
                break
            fi
        done
    done
    # Data CD/DVD with a pre-downloaded model.
    for dev in /dev/sr*; do
        [ -b "$dev" ] || continue
        grep -q "^$dev " /proc/mounts 2>/dev/null && continue
        dir="/media/cd$idx"
        mkdir -p "$dir" 2>/dev/null || continue
        if mount -t iso9660 -o ro "$dev" "$dir" 2>/dev/null; then
            idx=$((idx + 1))
        fi
    done
    return 0
}

browse_gguf() {
    local root="$1" current="$1" choice entry path i
    while :; do
        local item_tags=() item_paths=() item_labels=()
        local n=1
        if [ "$current" != "$root" ]; then
            item_tags+=("0"); item_paths+=("__parent__"); item_labels+=("[..] Parent directory")
        fi
        # Directories and .gguf first; other files after.
        for entry in "$current"/*; do
            [ -e "$entry" ] || continue
            if [ -d "$entry" ]; then
                item_tags+=("$n"); item_paths+=("$entry"); item_labels+=("[DIR]  $(basename "$entry")/")
                n=$((n + 1))
            else
                case "$entry" in
                    *.gguf|*.GGUF)
                        item_tags+=("$n"); item_paths+=("$entry")
                        item_labels+=("[GGUF] $(basename "$entry") ($(du -h "$entry" 2>/dev/null | cut -f1))")
                        n=$((n + 1))
                        ;;
                esac
            fi
        done
        for entry in "$current"/*; do
            [ -f "$entry" ] || continue
            case "$entry" in
                *.gguf|*.GGUF) ;;
                *)
                    item_tags+=("$n"); item_paths+=("$entry")
                    item_labels+=("[FILE] $(basename "$entry")")
                    n=$((n + 1))
                    ;;
            esac
        done
        if [ ${#item_tags[@]} -eq 0 ]; then
            dialog --backtitle "$BACKTITLE" --title "Файл модели" \
                --msgbox "В $current нет файлов или папок." 10 70
            return 1
        fi
        local menu=()
        for i in "${!item_tags[@]}"; do
            menu+=("${item_tags[$i]}" "${item_labels[$i]}")
        done
        choice=$(dialog --backtitle "$BACKTITLE" --title "Выбор GGUF" \
            --menu "Содержимое $current" 24 100 14 "${menu[@]}" 2>&1 >&3) || return 1
        [ -n "$choice" ] || return 1
        if [ "$choice" = "0" ]; then
            current=$(dirname "$current")
            continue
        fi
        path=""
        for i in "${!item_tags[@]}"; do
            [ "${item_tags[$i]}" = "$choice" ] && path="${item_paths[$i]}"
        done
        [ -n "$path" ] || return 1
        if [ -d "$path" ]; then
            current="$path"
            continue
        fi
        case "$path" in
            *.gguf|*.GGUF) echo "$path"; return 0 ;;
            *) dialog --backtitle "$BACKTITLE" --title "Не GGUF" --msgbox "Выберите файл .gguf" 8 50 ;;
        esac
    done
}

pick_model_file() {
    local model_file media_choice media_dir media_args media_paths n dir dev size attempt
    for attempt in 1 2 3 4 5; do
        mount_media_all || true
        media_args=(); media_paths=(); n=0
        for dir in /media/usb* /media/cd*; do
            [ -d "$dir" ] || continue
            dev=$(awk -v d="$dir" '$2==d {print $1; exit}' /proc/mounts)
            [ -n "$dev" ] || continue
            size=$(df -h "$dir" 2>/dev/null | awk 'NR==2 {print $2}')
            n=$((n + 1)); media_args+=("$n" "$dev  ${size:-?}  $dir"); media_paths+=("$dir")
        done
        [ ${#media_paths[@]} -gt 0 ] && break
        sleep 2
    done
    if [ ${#media_paths[@]} -eq 0 ]; then
        dialog --backtitle "$BACKTITLE" --title "Носитель не найден" --msgbox             "Не найдено смонтированных носителей с .gguf." 8 60
        return 1
    fi
    media_choice=$(dialog --backtitle "$BACKTITLE" --title "Носители с моделями" \
        --menu "Выберите диск/раздел:" 20 100 10 "${media_args[@]}" 2>&1 >&3) || return 1
    [ -n "$media_choice" ] || return 1
    media_dir="${media_paths[$((media_choice - 1))]}"
    model_file=$(browse_gguf "$media_dir") || return 1
    [ -f "$model_file" ] || return 1
    printf '%s\n' "$model_file"
}

if [ "$SELF_TEST" = 1 ]; then
    fail=0
    for tool in dialog "$INSTALL"; do
        command -v "$tool" >/dev/null 2>&1 || { echo "tui: missing $tool"; fail=1; }
    done
    [ -f installer/models.tsv ] || { echo "tui: missing installer/models.tsv"; fail=1; }
    [ "$fail" = 0 ] && echo "tui: PASS (dialog, harness-install, model catalog)"
    exit "$fail"
fi
command -v dialog >/dev/null 2>&1 || { echo "tui: dialog is required" >&2; exit 1; }

cancel_install() {
    dialog --backtitle "$BACKTITLE" --title "Отмена" \
        --msgbox "Установка отменена. VM будет выключена." 8 58 2>/dev/null || true
    poweroff -f
    exit 1
}

exec 3>&1
disk=$(
    dialog --backtitle "$BACKTITLE" --title "Диск" \
        --menu "Выберите целевой диск (будет полностью стёрт):" 20 78 10 \
        $(list_disks | while read -r dev info; do
            printf '%s %s\n' "$dev" "$info"
        done) 2>&1 >&3
)
[ -n "$disk" ] || cancel_install

hostname=$(dialog --backtitle "$BACKTITLE" --title "Имя системы" --inputbox "Hostname:" 10 60 "harnessos" 2>&1 >&3)
[ -n "$hostname" ] || cancel_install

ssh_key=""
if dialog --backtitle "$BACKTITLE" --title "SSH" --defaultno --yesno "Включить SSH (key-only)? По умолчанию выключен." 10 60; then
    ssh_key=$(dialog --backtitle "$BACKTITLE" --title "SSH ключ" --inputbox "Публичный ключ (ssh-ed25519 ...):" 10 78 2>&1 >&3)
    if [ -z "$ssh_key" ]; then
        dialog --msgbox "SSH отключён: ключ не введён." 8 50
        ssh_key=""
    fi
fi

# Network notice: target uses DHCP; installer can test connectivity.
if command -v ip >/dev/null 2>&1 && ip route | grep -q '^default'; then
    net_status="сеть есть (DHCP/маршрут по умолчанию)"
else
    net_status="сеть не обнаружена (установка без сети возможна)"
fi
net_info=""
if command -v ip >/dev/null 2>&1; then
    for iface in /sys/class/net/*; do
        name=$(basename "$iface")
        [ "$name" = "lo" ] && continue
        addr=$(ip -4 -o addr show dev "$name" 2>/dev/null | awk '{print $4}' | head -1)
        [ -n "$addr" ] && net_info="$net_info $name=$addr"
    done
fi
[ -n "$net_info" ] && net_status="$net_status
Интерфейсы:$net_info"
dialog --backtitle "$BACKTITLE" --title "Сеть" --msgbox "$net_status\n\nЦелевая система использует DHCP. Статическая настройка — Phase 3+." 10 70

# Local models: bundled Qwen3-0.6B and/or several GGUF files from CD/USB.
model_args=()
include_bundled=0
local_models=()
if [ ! -f "$MODELS_CATALOG" ]; then
    dialog --backtitle "$BACKTITLE" --title "Модели" --msgbox "Каталог моделей не найден: $MODELS_CATALOG" 10 70
    cancel_install
fi
model_choice=$(dialog --backtitle "$BACKTITLE" --title "Локальные модели" --menu \
    "Что установить локально? (можно несколько)" 16 88 6 \
    "bundled" "Qwen3-0.6B Q4 (в образе)" \
    "usb-gguf" "GGUF с USB/CD" 2>&1 >&3) || cancel_install
[ -n "$model_choice" ] || cancel_install
case "$model_choice" in
    bundled) include_bundled=1; model_label="Qwen3-0.6B Q4 (в образе)" ;;
    usb-gguf)
        first=$(pick_model_file) || cancel_install
        local_models+=("$first")
        model_label="USB: $(basename "$first")"
        ;;
    *) cancel_install ;;
esac
while dialog --backtitle "$BACKTITLE" --title "Локальные модели" --defaultno --yesno \
    "Добавить ещё локальную модель с USB/CD?" 9 60; do
    extra=$(pick_model_file) || break
    duplicate=0
    for existing in "${local_models[@]}"; do
        [ "$existing" = "$extra" ] && duplicate=1
    done
    [ "$duplicate" = 1 ] || local_models+=("$extra")
done
if [ ${#local_models[@]} -eq 0 ] && [ "$include_bundled" = 0 ]; then
    include_bundled=1
fi
model_args=()
[ "$include_bundled" = 1 ] && model_args+=(--include-bundled)
for f in "${local_models[@]}"; do
    model_args+=(--local-model "$f")
done
if [ "$include_bundled" = 1 ]; then
    default_local_name="qwen3-0.6b-local"
    default_local_path="/models/model.gguf"
    # The system prompt with tools/apps is >4k tokens; 4096 can never fit a
    # chat turn. Match the ARM64 rootfs default and give ARM64 its RAM budget.
    default_ctx=8192
    default_mem=2048
else
    first="${local_models[0]}"
    base=$(basename "$first")
    default_local_name="${base%.gguf}"
    default_local_path="/models/$base"
    default_ctx=8192
    default_mem=4096
fi
model_args+=(--model-name "$default_local_name" --model-path "$default_local_path" \
    --model-ctx "$default_ctx" --model-mem-mb "$default_mem" --model-threads 2)
if [ "$include_bundled" = 1 ] && [ ${#local_models[@]} -gt 0 ]; then
    model_label="Qwen3-0.6B + ${#local_models[@]} GGUF"
fi

# Optional cloud profiles (multiple). The user picks a protocol and enters the
# connection parameters; the OS ships no vendor presets.
provider_names=()
provider_args=()
tmp_files=()
keyfile=""; passfile=""; keyfile_ssh=""
cleanup_tmp() { rm -f "${tmp_files[@]}" "$keyfile_ssh" 2>/dev/null || true; }
trap cleanup_tmp EXIT
while dialog --backtitle "$BACKTITLE" --title "Облачные модели" --defaultno --yesno \
    "Добавить профиль облачной модели (протокол + параметры подключения)?" 10 76; do
    prot=$(dialog --backtitle "$BACKTITLE" --title "Протокол" --menu "Какой API использует провайдер?" 12 70 4 \
        1 "OpenAI-совместимый (openai)" 2 "Anthropic / Claude (anthropic)" 3 "Google Gemini (gemini)" 2>&1 >&3) || prot=""
    [ -n "$prot" ] || break
    case "$prot" in
        1) protocol=openai ;;
        2) protocol=anthropic ;;
        3) protocol=gemini ;;
    esac
    pname=$(dialog --backtitle "$BACKTITLE" --title "Имя профиля" --inputbox "Идентификатор [A-Za-z0-9._-]:" 8 60 "" 2>&1 >&3) || pname=""
    plabel=$(dialog --backtitle "$BACKTITLE" --title "Провайдер" --inputbox "Название провайдера (подпись):" 8 60 "" 2>&1 >&3) || plabel=""
    base=$(dialog --backtitle "$BACKTITLE" --title "Base URL" --inputbox "Base URL (https://.../v1):" 8 78 "" 2>&1 >&3) || base=""
    pmodel=$(dialog --backtitle "$BACKTITLE" --title "Модель" --inputbox "Имя модели:" 8 60 "" 2>&1 >&3) || pmodel=""
    key=$(dialog --backtitle "$BACKTITLE" --title "API key" --inputbox "API key (отображается):" 8 60 "" 2>&1 >&3) || key=""
    pass=$(dialog --backtitle "$BACKTITLE" --title "Passphrase" --inputbox "Passphrase для ключа (отображается):" 8 60 "" 2>&1 >&3) || pass=""
    if [ -z "$pname" ] || [ -z "$base" ] || [ -z "$pmodel" ] || [ -z "$key" ] || [ -z "$pass" ]; then
        dialog --msgbox "Профиль не добавлен: нужны имя, Base URL, модель, API key и passphrase." 9 74
        break
    fi
    keyfile=$(mktemp); passfile=$(mktemp); tmp_files+=("$keyfile" "$passfile")
    printf '%s\n' "$key" > "$keyfile"; printf '%s\n' "$pass" > "$passfile"; chmod 600 "$keyfile" "$passfile"
    provider_args+=(--provider "$pname" --provider-protocol "$protocol" --provider-label "$plabel" --provider-key-file "$keyfile" --passphrase-file "$passfile" --provider-model "$pmodel" --provider-base-url "$base")
    provider_names+=("$pname")
done

# Choose the default model/profile used after reboot.
# A beta state layer may already contain a provisioned DeepSeek key; offer it
# without asking the user to paste the key again.
beta_cloud=0
if [ -f "$ARTIFACTS/state-stage/llm/deepseek.key" ] && grep -q '"deepseek"' "$LLMGW_DEFAULT"; then
    beta_cloud=1
fi
default_profile="local"
default_label="Локальная: $model_label"
dialog_args=("local" "Локальная: $model_label")
if [ "$beta_cloud" = 1 ]; then
    default_profile="deepseek"
    default_label="Облачная: DeepSeek (beta)"
    dialog_args+=("deepseek" "Облачная: DeepSeek (beta)")
fi
for pname in "${provider_names[@]}"; do
    [ "$pname" = "deepseek" ] && [ "$beta_cloud" = 1 ] && continue
    dialog_args+=("$pname" "Облачная: $pname")
done
if [ ${#dialog_args[@]} -gt 2 ]; then
    default_profile=$(dialog --backtitle "$BACKTITLE" --title "Модель по умолчанию" \
        --menu "Какую модель использовать после перезагрузки?" 16 90 6 \
        "${dialog_args[@]}" 2>&1 >&3)
    [ -n "$default_profile" ] || default_profile="local"
    [ "$default_profile" = "local" ] && default_label="Локальная: $model_label" || default_label="Облачная: $default_profile"
fi

advanced=0
dialog --backtitle "$BACKTITLE" --title "Дополнительно" --defaultno --yesno "Изменить размеры разделов?" 10 60 && advanced=1
esp=64; slot=256; state=128; work=512; luks_image=""
if [ "$advanced" = 1 ]; then
    esp=$(dialog --backtitle "$BACKTITLE" --title "ESP" --inputbox "ESP, MiB:" 8 40 "64" 2>&1 >&3) || esp=""
    slot=$(dialog --backtitle "$BACKTITLE" --title "Слот" --inputbox "Слот A/B, MiB:" 8 40 "256" 2>&1 >&3) || slot=""
    state=$(dialog --backtitle "$BACKTITLE" --title "State" --inputbox "State, MiB:" 8 40 "128" 2>&1 >&3) || state=""
    work=$(dialog --backtitle "$BACKTITLE" --title "Work" --inputbox "Work, MiB:" 8 40 "512" 2>&1 >&3) || work=""
    [ -n "$esp" ] || esp=64
    [ -n "$slot" ] || slot=256
    [ -n "$state" ] || state=128
    [ -n "$work" ] || work=512
    if dialog --backtitle "$BACKTITLE" --title "LUKS" --defaultno --yesno \
        "Использовать зашифрованный state (LUKS2) из файла state.luks?" 10 60; then
        luks_image=$(dialog --backtitle "$BACKTITLE" --title "LUKS state" \
            --inputbox "Путь к state.luks:" 8 60 "" 2>&1 >&3) || luks_image=""
        if [ -z "$luks_image" ] || [ ! -f "$luks_image" ]; then
            dialog --backtitle "$BACKTITLE" --title "LUKS" \
                --msgbox "Файл state.luks не найден: $luks_image" 8 60
            cancel_install
        fi
    fi
fi

dialog --backtitle "$BACKTITLE" --title "Подтверждение" --yesno \
    "Диск: $disk\nHostname: $hostname\nSSH: $([ -n "$ssh_key" ] && echo on || echo off)\nМодель: $model_label\nПо умолчанию: $default_label\nПровайдеры: ${provider_names[*]:-none}\nWork: ${work} MiB\nLUKS state: $([ -n "$luks_image" ] && echo "$luks_image" || echo off)\n\nВСЕ ДАННЫЕ НА ДИСКЕ БУДУТ УНИЧТОЖЕНЫ." 20 82 || cancel_install

keyfile_ssh=""
[ -n "$ssh_key" ] && { keyfile_ssh=$(mktemp); printf '%s\n' "$ssh_key" > "$keyfile_ssh"; }
args=(--target "$disk" --hostname "$hostname" --yes --force --artifacts "$ARTIFACTS" --llmgw-default "$LLMGW_DEFAULT" --grub-cfg "$GRUB_CFG" --console tty0 --default-profile "$default_profile" --esp-mb "$esp" --slot-mb "$slot" --state-mb "$state" --work-mb "$work" "${model_args[@]}")
[ -n "$keyfile_ssh" ] && args+=(--ssh-key-file "$keyfile_ssh")
[ -n "$luks_image" ] && args+=(--state-luks-image "$luks_image")
LOG=/tmp/harness-install.log
set +e
"$INSTALL" "${args[@]}" "${provider_args[@]}" 2>&1 | tee "$LOG" | dialog --backtitle "$BACKTITLE" --title "Установка" --programbox 20 78
status=${PIPESTATUS[0]}
set -e
if [ "$status" -eq 0 ]; then
    dialog --backtitle "$BACKTITLE" --title "Готово" --msgbox \
        "HarnessOS установлена.\n\n1. В UTM извлеките ISO (Drives/CD → Eject).\n2. Нажмите OK — виртуальная машина выключится.\n3. Запустите VM снова: загрузка должна идти с диска (не с ISO).\n4. В консоли: harnessctl health, harnessctl chat.\n\nЕсли cloud: harnessctl llm unlock, затем llm use <provider>." 18 82
    poweroff -f
else
    dialog --backtitle "$BACKTITLE" --title "Ошибка установки (код $status)" --textbox "$LOG" 25 100
    dialog --backtitle "$BACKTITLE" --title "Диагностика" --msgbox \
        "VM останется включённой для диагностики.\nПосле OK откроется rescue-shell на этом экране.\nЛог: $LOG" 12 78
    exit 1
fi
