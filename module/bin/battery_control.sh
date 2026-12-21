#!/system/bin/sh
# HanniBomb Battery & Charging control API.
# The charging state machine is bundled inside the single HanniBomb module.
# This UI helper only edits the engine configuration; the internal battery
# service is the sole owner of charging sysfs operations.

ENGINE_ROOT="${HANNIBOMB_BATTERY_ENGINE_ROOT:-/data/adb/modules/hannibomb/battery_engine}"
MODULE_ROOT="${HANNIBOMB_MODULE_DIR:-${ENGINE_ROOT%/*}}"
ENGINE_CONFIG="${HANNIBOMB_BATTERY_CONFIG_DIR:-/data/adb/.config/hannibomb/battery/config}"
ENGINE_CONF="$ENGINE_CONFIG/config.conf"
ENGINE_CURRENT="$ENGINE_CONFIG/current.json"
ENGINE_DATA="${HANNIBOMB_BATTERY_DATA_DIR:-/data/adb/hannibomb/battery/data}"
STATE_DIR="${HANNIBOMB_BATTERY_STATE_DIR:-/data/adb/hannibomb/battery/ui_state}"

fail() { printf 'ERROR: %s\n' "$*" >&2; exit 1; }

read_conf() {
    local key
    key="$1"
    [ -f "$ENGINE_CONF" ] || return 1
    sed -n "s/^${key}=//p" "$ENGINE_CONF" 2>/dev/null | head -n 1 | tr -d '\r\n'
}

# HanniBomb current.json is JSONC (comments and trailing commas). Its relevant
# scalar properties are single-line; this parser intentionally reads only
# those scalar fields and never rewrites the rest of the document.
read_jsonc() {
    local key
    key="$1"
    [ -f "$ENGINE_CURRENT" ] || return 1
    awk -v key="$key" '
        BEGIN { re = "^[[:space:]]*\"" key "\"[[:space:]]*:" }
        $0 ~ re {
            line=$0
            sub(/^[^:]*:[[:space:]]*/, "", line)
            sub(/[[:space:]]*,[[:space:]]*(\/\/.*)?$/, "", line)
            sub(/[[:space:]]*\/\/.*$/, "", line)
            gsub(/^[[:space:]\"]+|[[:space:]\"]+$/, "", line)
            print line
            exit
        }
    ' "$ENGINE_CURRENT" 2>/dev/null
}

engine_config_set() {
    local key value
    key="$1"; value="$2"
    [ -f "$ENGINE_ROOT/bin/qsc.sh" ] || fail "internal battery engine CLI is missing"
    MODDIR="$ENGINE_ROOT" HANNIBOMB_MODULE_DIR="$MODULE_ROOT" QSC_CONFIG_DIR="$ENGINE_CONFIG" QSC_DATA_DIR="$ENGINE_DATA" QSC_ASSET_DIR="$ENGINE_ROOT/assets" \
        sh "$ENGINE_ROOT/bin/qsc.sh" config set "$key" "$value" >/dev/null 2>&1 || fail "HanniBomb battery engine rejected $key=$value"
}

save_original() {
    local scope key value file
    scope="$1"; key="$2"; value="$3"
    mkdir -p "$STATE_DIR" || fail "cannot create bridge state"
    file="$STATE_DIR/${scope}_${key}.original"
    [ -f "$file" ] || printf '%s\n' "$value" > "$file" || fail "cannot save original $scope/$key"
}

save_last() {
    local scope key value
    scope="$1"; key="$2"; value="$3"
    mkdir -p "$STATE_DIR" || fail "cannot create bridge state"
    printf '%s\n' "$value" > "$STATE_DIR/${scope}_${key}.last" || fail "cannot save applied $scope/$key"
}

save_preference() {
    local key value
    key="$1"; value="$2"
    mkdir -p "$STATE_DIR" || fail "cannot create bridge state"
    printf '%s\n' "$value" > "$STATE_DIR/ui_${key}" || fail "cannot save UI preference $key"
}

read_preference() {
    local key fallback value
    key="$1"; fallback="$2"
    value="$(cat "$STATE_DIR/ui_${key}" 2>/dev/null | tr -d '\r\n')"
    case "$value" in ''|*[!0-9]*) value="$fallback";; esac
    printf '%s\n' "$value"
}

clear_bypass_snapshot() {
    rm -f "$STATE_DIR/ui_bypass_previous_stop" "$STATE_DIR/ui_bypass_previous_start" \
        "$STATE_DIR/ui_bypass_previous_current_control"
}

jsonc_set() {
    local file key value tmp
    file="$1"; key="$2"; value="$3"
    tmp="$file.hannibomb.$$"
    awk -v key="$key" -v value="$value" '
        BEGIN { re = "^[[:space:]]*\"" key "\"[[:space:]]*:"; count=0 }
        {
            if ($0 ~ re) {
                colon=index($0, ":")
                if (colon < 1) { print; next }
                prefix=substr($0, 1, colon)
                rest=substr($0, colon+1)
                match(rest, /^[[:space:]]*/)
                ws=substr(rest, 1, RLENGTH)
                rest=substr(rest, RLENGTH+1)
                if (substr(rest,1,1) == "\"") match(rest, /^"[^"]*"/)
                else match(rest, /^[^,}[:space:]]+/)
                if (RLENGTH < 1) { print; next }
                suffix=substr(rest, RLENGTH+1)
                print prefix ws value suffix
                count++
            } else print
        }
        END { if (count != 1) exit 42 }
    ' "$file" > "$tmp" || { rm -f "$tmp"; return 1; }
    chmod 0644 "$tmp" 2>/dev/null || true
    chown 0:0 "$tmp" 2>/dev/null || true
    mv -f "$tmp" "$file" || { rm -f "$tmp"; return 1; }
}

set_current_values() {
    local key value old
    [ -f "$ENGINE_CURRENT" ] || fail "internal current-control component is missing"
    while [ "$#" -gt 0 ]; do
        [ "$#" -ge 2 ] || fail "invalid current settings pair"
        key="$1"; value="$2"; shift 2
        case "$key" in
            current_control|bypass_enable|battery_stop|default_current_max) ;;
            *) fail "unsupported HanniBomb current key: $key" ;;
        esac
        case "$key" in
            current_control|bypass_enable)
                case "$value" in 0|1) ;; *) fail "invalid value for $key";; esac
                ;;
            battery_stop)
                case "$value" in ''|*[!0-9]*) fail "invalid battery_stop";; esac
                [ "$value" -ge 1 ] && [ "$value" -le 110 ] || fail "battery_stop must be 1..110"
                ;;
            default_current_max)
                case "$value" in ''|*[!0-9]*) fail "invalid default_current_max";; esac
                [ "$value" -ge 100000 ] && [ "$value" -le 5000000 ] || fail "default_current_max must be 100000..5000000 uA"
                ;;
        esac
        old="$(read_jsonc "$key")"
        [ -n "$old" ] || fail "internal current.json key missing: $key"
        save_original current "$key" "$old"
        jsonc_set "$ENGINE_CURRENT" "$key" "$value" || fail "cannot update HanniBomb current.json key: $key"
        save_last current "$key" "$value"
    done
    mkdir -p "$ENGINE_DATA" 2>/dev/null || true
    touch "$ENGINE_DATA/conf_reload_req" 2>/dev/null || true
}

internal_current_component_available() {
    [ -f "$ENGINE_CURRENT" ] \
        && [ -f "$ENGINE_ROOT/bin/lib/current.sh" ] \
        && [ -f "$ENGINE_ROOT/bin/lib/current_limits.sh" ] \
        && [ -f "$ENGINE_ROOT/bin/lib/current_bypass.sh" ] \
        && [ -f "$ENGINE_ROOT/bin/lib/current_apply.sh" ]
}

engine_status() {
    local installed enabled current_available current_nodes power_stop power_start
    local current_control bypass_enable battery_stop bypass_mode current_limit_ua current_limit_ma
    local cutoff_display bypass_display
    installed=0; enabled=0; current_available=0; current_nodes=0
    [ -d "$ENGINE_ROOT" ] && [ -f "$ENGINE_CONF" ] && [ -f "$ENGINE_ROOT/bin/qsc.sh" ] && installed=1
    engine_pid="$(cat "$ENGINE_DATA/service_pid" 2>/dev/null | tr -d ' \r\n')"
    case "$engine_pid" in ''|*[!0-9]*) engine_pid="" ;; esac
    if [ "$installed" = 1 ] && [ -n "$engine_pid" ] && kill -0 "$engine_pid" 2>/dev/null \
        && [ ! -f "$ENGINE_DATA/module_off" ] && [ ! -f "$MODULE_ROOT/disable" ] && [ ! -f "$MODULE_ROOT/remove" ]; then enabled=1; fi
    if [ "$installed" = 1 ] && internal_current_component_available; then current_available=1; fi
    if [ -s "$ENGINE_DATA/ch_curr_ctrl_files" ] || [ -s "$ENGINE_DATA/list_charge_current" ]; then current_nodes=1; fi

    power_stop="$(read_conf power_stop)"; power_start="$(read_conf power_start)"
    case "$power_stop" in ''|*[!0-9]*) power_stop=110;; esac
    case "$power_start" in ''|*[!0-9]*) power_start=80;; esac

    current_control=0; bypass_enable=0; battery_stop=110; bypass_mode=sim; current_limit_ua=1500000
    if [ "$current_available" = 1 ]; then
        current_control="$(read_jsonc current_control)"; bypass_enable="$(read_jsonc bypass_enable)"
        battery_stop="$(read_jsonc battery_stop)"; bypass_mode="$(read_jsonc bypass_mode)"
        current_limit_ua="$(read_jsonc default_current_max)"
        [ "$current_control" = 1 ] || current_control=0
        [ "$bypass_enable" = 1 ] || bypass_enable=0
        case "$battery_stop" in ''|*[!0-9]*) battery_stop=110;; esac
        case "$bypass_mode" in sim|auto|oplus) ;; *) bypass_mode=sim;; esac
        case "$current_limit_ua" in ''|*[!0-9]*) current_limit_ua=1500000;; esac
    fi
    current_limit_ma=$((current_limit_ua / 1000))
    cutoff_display="$power_stop"
    if [ "$power_stop" -lt 50 ] || [ "$power_stop" -gt 100 ]; then
        cutoff_display="$(read_preference cutoff_level 85)"
    else
        save_preference cutoff_level "$power_stop"
    fi
    bypass_display="$battery_stop"
    if [ "$battery_stop" -lt 1 ] || [ "$battery_stop" -gt 100 ]; then
        bypass_display="$(read_preference bypass_level 85)"
    else
        save_preference bypass_level "$battery_stop"
    fi

    printf 'engine_installed=%s\nengine_enabled=%s\ncurrent_available=%s\ncurrent_nodes_detected=%s\n' \
        "$installed" "$enabled" "$current_available" "$current_nodes"
    printf 'auto_cut_enabled=%s\ncutoff_level=%s\nresume_level=%s\n' \
        "$([ "$power_stop" -le 100 ] 2>/dev/null && echo 1 || echo 0)" "$cutoff_display" "$power_start"
    printf 'current_control_enabled=%s\nbypass_enabled=%s\nbypass_level=%s\nbypass_mode=%s\ncurrent_limit_ma=%s\n' \
        "$current_control" "$bypass_enable" "$bypass_display" "$bypass_mode" "$current_limit_ma"

    # Read-only SC89890H telemetry.
    if [ -f "$ENGINE_ROOT/bin/qsc_status.sh" ]; then
        sh "$ENGINE_ROOT/bin/qsc_status.sh" 2>/dev/null | awk -F= '
            $0 == "__QSC_CHARGER_BACKEND__" { capture=1; next }
            capture && /^__/ { exit }
            capture && $1 == "backend" { print "charger_backend=" $2 }
            capture && $1 == "driver" { print "charger_driver=" $2 }
            capture && $1 == "charge_current_ua" { print "charger_charge_current_ua=" $2 }
            capture && $1 == "input_current_limit_ua" { print "charger_input_current_limit_ua=" $2 }
        '
    fi
}

require_engine() {
    [ -d "$ENGINE_ROOT" ] && [ -f "$ENGINE_CONF" ] && [ -f "$ENGINE_ROOT/bin/qsc.sh" ] || fail "HanniBomb battery engine is not installed"
    [ ! -f "$MODULE_ROOT/disable" ] && [ ! -f "$MODULE_ROOT/remove" ] && [ ! -f "$ENGINE_DATA/module_off" ] || fail "HanniBomb battery engine is disabled"
}

require_current_component() {
    internal_current_component_available || fail "HanniBomb current-control support is unavailable"
}

set_autocut() {
    local enabled cutoff resume old_stop old_start bypass_level
    enabled="$1"; cutoff="$2"; resume="$3"
    case "$enabled" in 0|1) ;; *) fail "enabled must be 0 or 1";; esac
    case "$cutoff:$resume" in *[!0-9:]*|:*) fail "invalid cutoff/resume";; esac
    [ "$cutoff" -ge 50 ] && [ "$cutoff" -le 100 ] || fail "cutoff must be 50..100"
    [ "$resume" -ge 1 ] && [ "$resume" -lt "$cutoff" ] || fail "resume must be below cutoff"
    require_engine
    save_preference cutoff_level "$cutoff"
    save_preference resume_level "$resume"

    old_stop="$(read_conf power_stop)"; old_start="$(read_conf power_start)"
    [ -n "$old_stop" ] || old_stop=110; [ -n "$old_start" ] || old_start=80
    save_original config power_stop "$old_stop"
    save_original config power_start "$old_start"

    if [ "$enabled" = 1 ]; then
        # HanniBomb switch_apply.sh deliberately skips current/bypass while a
        # power_switch stop latch exists, so these modes are made exclusive.
        if internal_current_component_available && [ "$(read_jsonc bypass_enable)" = 1 ]; then
            bypass_level="$(read_jsonc battery_stop)"
            case "$bypass_level" in ''|*[!0-9]*) bypass_level=85;; esac
            # Use the same exit path as an explicit bypass-off action so HanniBomb's
            # prior Auto-Cut and current-control master state are restored.
            set_bypass 0 "$bypass_level" >/dev/null
        fi
        engine_config_set power_start "$resume"
        engine_config_set power_stop "$cutoff"
        save_last config power_start "$resume"
        save_last config power_stop "$cutoff"
    else
        # If Auto-Cut is switched off while bypass is active, update the saved
        # pre-bypass state too. Otherwise disabling bypass later would resurrect
        # the old cutoff threshold unexpectedly.
        if [ "$(read_jsonc bypass_enable)" = 1 ]; then
            save_preference bypass_previous_stop 110
            save_preference bypass_previous_start "$resume"
        fi
        engine_config_set power_start "$resume"
        engine_config_set power_stop 110
        save_last config power_start "$resume"
        save_last config power_stop 110
    fi
    # Enabling Auto-Cut exits bypass and supersedes the prior bypass snapshot.
    # Disabling Auto-Cut while bypass is already active must NOT erase the
    # saved pre-bypass state; the later bypass-off action still needs it.
    [ "$enabled" = 1 ] && clear_bypass_snapshot
    printf 'OK: HanniBomb Auto-Cut configured (%s; stop=%s%%, resume=%s%%)\n' "$([ "$enabled" = 1 ] && echo enabled || echo disabled)" "$cutoff" "$resume"
}

set_current_control() {
    local enabled ma bypass ua auto_stop level
    enabled="$1"; ma="$2"
    case "$enabled" in 0|1) ;; *) fail "enabled must be 0 or 1";; esac
    case "$ma" in ''|*[!0-9]*) fail "invalid current limit";; esac
    [ "$ma" -ge 100 ] && [ "$ma" -le 5000 ] || fail "current limit must be 100..5000 mA"
    require_engine; require_current_component
    bypass="$(read_jsonc bypass_enable)"; [ "$bypass" = 1 ] || bypass=0
    auto_stop="$(read_conf power_stop)"
    case "$auto_stop" in ''|*[!0-9]*) auto_stop=110;; esac
    # When HanniBomb Auto-Cut is configured, keep bypass child disabled while still
    # allowing HanniBomb's ordinary current target to operate during charging.
    [ "$auto_stop" -le 100 ] 2>/dev/null && bypass=0
    if [ "$enabled" = 0 ] && [ "$bypass" = 1 ]; then
        level="$(read_jsonc battery_stop)"
        case "$level" in ''|*[!0-9]*) level=85;; esac
        # Bypass depends on the current-control master. Turn bypass off through
        # the same path so a prior Auto-Cut setting can be restored safely.
        set_bypass 0 "$level"
        bypass=0
    fi
    [ "$enabled" = 1 ] || bypass=0
    ua=$((ma * 1000))
    set_current_values current_control "$enabled" bypass_enable "$bypass" default_current_max "$ua"
    printf 'OK: HanniBomb charging-speed control %s (%s mA max)\n' "$([ "$enabled" = 1 ] && echo enabled || echo disabled)" "$ma"
}

set_bypass_mode() {
    local mode old
    mode="$1"
    case "$mode" in sim|auto|oplus) ;; *) fail "bypass mode must be sim, auto, or oplus";; esac
    require_engine; require_current_component
    old="$(read_jsonc bypass_mode)"
    case "$old" in sim|auto|oplus) ;; *) old=sim;; esac
    save_original current bypass_mode "$old"
    jsonc_set "$ENGINE_CURRENT" bypass_mode "\"$mode\"" || fail "cannot update bypass mode"
    save_last current bypass_mode "$mode"
    mkdir -p "$ENGINE_DATA" 2>/dev/null || true
    touch "$ENGINE_DATA/conf_reload_req" 2>/dev/null || true
    printf 'OK: HanniBomb bypass strategy set to %s\n' "$mode"
}

set_bypass() {
    local enabled level old_stop old_start old_bypass old_current current_stop last_stop previous_stop previous_start current_start last_start current_control last_current previous_current
    enabled="$1"; level="$2"
    case "$enabled" in 0|1) ;; *) fail "enabled must be 0 or 1";; esac
    case "$level" in ''|*[!0-9]*) fail "invalid bypass threshold";; esac
    [ "$level" -ge 1 ] && [ "$level" -le 100 ] || fail "bypass threshold must be 1..100"
    require_engine; require_current_component
    save_preference bypass_level "$level"
    if [ "$enabled" = 1 ]; then
        old_bypass="$(read_jsonc bypass_enable)"
        old_current="$(read_jsonc current_control)"
        case "$old_current" in 0|1) ;; *) old_current=0;; esac
        old_stop="$(read_conf power_stop)"; old_start="$(read_conf power_start)"
        case "$old_stop" in ''|*[!0-9]*) old_stop=110;; esac
        case "$old_start" in ''|*[!0-9]*) old_start=80;; esac
        if [ "$old_bypass" != 1 ]; then
            # Retain the pre-bypass Auto-Cut state so turning bypass back off
            # returns to the configuration that was active beforehand.
            save_preference bypass_previous_stop "$old_stop"
            save_preference bypass_previous_start "$old_start"
            save_preference bypass_previous_current_control "$old_current"
        fi
        if [ "$old_stop" -ge 50 ] && [ "$old_stop" -le 100 ]; then
            save_preference cutoff_level "$old_stop"
        fi
        save_original config power_stop "$old_stop"
        save_original config power_start "$old_start"
        engine_config_set power_stop 110
        save_last config power_stop 110
        save_last config power_start "$old_start"
        set_current_values current_control 1 bypass_enable 1 battery_stop "$level"
    else
        set_current_values bypass_enable 0 battery_stop "$level"
        # Restore the previous Auto-Cut switch only if HanniBomb's current value is
        # still the value HanniBomb wrote. External HanniBomb edits always win.
        previous_stop="$(cat "$STATE_DIR/ui_bypass_previous_stop" 2>/dev/null | tr -d '\r\n')"
        previous_start="$(cat "$STATE_DIR/ui_bypass_previous_start" 2>/dev/null | tr -d '\r\n')"
        current_stop="$(read_conf power_stop)"
        last_stop="$(cat "$STATE_DIR/config_power_stop.last" 2>/dev/null | tr -d '\r\n')"
        current_start="$(read_conf power_start)"
        last_start="$(cat "$STATE_DIR/config_power_start.last" 2>/dev/null | tr -d '\r\n')"
        previous_current="$(cat "$STATE_DIR/ui_bypass_previous_current_control" 2>/dev/null | tr -d '\r\n')"
        current_control="$(read_jsonc current_control)"
        last_current="$(cat "$STATE_DIR/current_current_control.last" 2>/dev/null | tr -d '\r\n')"
        case "$previous_stop" in ''|*[!0-9]*) previous_stop="";; esac
        case "$previous_start" in ''|*[!0-9]*) previous_start="";; esac
        case "$previous_current" in 0|1) ;; *) previous_current="";; esac
        if [ -n "$previous_stop" ] && [ "$current_stop" = "$last_stop" ] && [ "$last_stop" = 110 ]; then
            engine_config_set power_stop "$previous_stop"
            save_last config power_stop "$previous_stop"
        fi
        if [ -n "$previous_start" ] && [ "$current_start" = "$last_start" ]; then
            engine_config_set power_start "$previous_start"
            save_last config power_start "$previous_start"
        fi
        # Bypass requires current_control=1. Return that master switch to its
        # pre-bypass state only when it still matches HanniBomb's own write.
        if [ -n "$previous_current" ] && [ "$current_control" = "$last_current" ] && [ "$last_current" = 1 ]; then
            set_current_values current_control "$previous_current"
        fi
        clear_bypass_snapshot
    fi
    printf 'OK: HanniBomb bypass %s; mode=%s; threshold=%s%%\n' \
        "$([ "$enabled" = 1 ] && echo enabled || echo disabled)" "$(read_jsonc bypass_mode)" "$level"
}

restore_managed() {
    local key orig_file last_file orig last cur
    # Never overwrite HanniBomb edits made after HanniBomb's last write.
    if [ -f "$ENGINE_CONF" ] && [ -f "$ENGINE_ROOT/bin/qsc.sh" ]; then
        for key in power_stop power_start; do
            orig_file="$STATE_DIR/config_${key}.original"; last_file="$STATE_DIR/config_${key}.last"
            [ -f "$orig_file" ] && [ -f "$last_file" ] || continue
            orig="$(cat "$orig_file")"; last="$(cat "$last_file")"; cur="$(read_conf "$key")"
            if [ "$cur" = "$last" ]; then
                # Do not use engine_config_set here: it exits the whole bridge on
                # an error, which would prevent the remaining JSON keys from
                # being restored. Call HanniBomb's own CLI directly and continue.
                MODDIR="$ENGINE_ROOT" HANNIBOMB_MODULE_DIR="$MODULE_ROOT" QSC_CONFIG_DIR="$ENGINE_CONFIG" QSC_DATA_DIR="$ENGINE_DATA" QSC_ASSET_DIR="$ENGINE_ROOT/assets" \
                    sh "$ENGINE_ROOT/bin/qsc.sh" config set "$key" "$orig" >/dev/null 2>&1 || true
            fi
            rm -f "$orig_file" "$last_file"
        done
    fi
    if [ -f "$ENGINE_CURRENT" ]; then
        for key in current_control bypass_enable battery_stop default_current_max bypass_mode; do
            orig_file="$STATE_DIR/current_${key}.original"; last_file="$STATE_DIR/current_${key}.last"
            [ -f "$orig_file" ] && [ -f "$last_file" ] || continue
            orig="$(cat "$orig_file")"; last="$(cat "$last_file")"; cur="$(read_jsonc "$key")"
            [ "$cur" = "$last" ] && jsonc_set "$ENGINE_CURRENT" "$key" "$orig" || true
            rm -f "$orig_file" "$last_file"
        done
        touch "$ENGINE_DATA/conf_reload_req" 2>/dev/null || true
    fi
    clear_bypass_snapshot
    echo "OK: restored managed HanniBomb settings where unchanged"
}

case "${1:-probe}" in
    probe|status) engine_status ;;
    set-autocut) [ "$#" -eq 4 ] || fail "Usage: $0 set-autocut <0|1> <cutoff> <resume>"; set_autocut "$2" "$3" "$4" ;;
    set-current) [ "$#" -eq 3 ] || fail "Usage: $0 set-current <0|1> <mA>"; set_current_control "$2" "$3" ;;
    set-bypass) [ "$#" -eq 3 ] || fail "Usage: $0 set-bypass <0|1> <level>"; set_bypass "$2" "$3" ;;
    set-bypass-mode) [ "$#" -eq 2 ] || fail "Usage: $0 set-bypass-mode <sim|auto|oplus>"; set_bypass_mode "$2" ;;
    restore) restore_managed ;;
    *) fail "Usage: $0 {probe|set-autocut|set-current|set-bypass|set-bypass-mode|restore}" ;;
esac
