#!/system/bin/sh
# HanniBomb dedicated SouthChip SC89890H backend.
# Detection and telemetry only. No sysfs writes in this stage.

QSC_SC8989X_PSY="/sys/class/power_supply/sc-charger"
QSC_SC8989X_UEVENT="$QSC_SC8989X_PSY/device/uevent"

qsc_sc8989x_detect() {
    [ -r "$QSC_SC8989X_UEVENT" ] || return 1

    grep -qx 'DRIVER=sc8989x' "$QSC_SC8989X_UEVENT" &&
    grep -qx 'OF_COMPATIBLE_0=southchip,sc89890h' "$QSC_SC8989X_UEVENT" &&
    [ -r "$QSC_SC8989X_PSY/constant_charge_current" ] &&
    [ -r "$QSC_SC8989X_PSY/input_current_limit" ]
}

qsc_sc8989x_read_value() {
    local node="$1" value
    [ -r "$QSC_SC8989X_PSY/$node" ] || return 1
    value="$(cat "$QSC_SC8989X_PSY/$node" 2>/dev/null)" || return 1
    case "$value" in
        ""|*[!0-9]*) return 1 ;;
    esac
    printf '%s\n' "$value"
}

qsc_sc8989x_status() {
    qsc_sc8989x_detect || return 1

    printf 'backend=SC89890H\n'
    printf 'driver=sc8989x\n'
    printf 'charge_current_ua=%s\n' \
        "$(qsc_sc8989x_read_value constant_charge_current)" || return 1
    printf 'input_current_limit_ua=%s\n' \
        "$(qsc_sc8989x_read_value input_current_limit)" || return 1
    printf 'write_enabled=0\n'
}

# Intentionally no current-setting function until device-safe limits
# and driver interaction have been validated.
