#!/system/bin/sh
# HanniBomb's internal QSC-derived charging engine; no second module/service.
ENGINE_DIR="${HANNIBOMB_BATTERY_ENGINE_DIR:-${0%/*}}"
MODULE_DIR="${HANNIBOMB_MODULE_DIR:-/data/adb/modules/hannibomb}"
QSC_CONFIG_DIR="${HANNIBOMB_BATTERY_CONFIG_DIR:-/data/adb/.config/hannibomb/battery/config}"
QSC_DATA_DIR="${HANNIBOMB_BATTERY_DATA_DIR:-/data/adb/hannibomb/battery/data}"
QSC_ASSET_DIR="$ENGINE_DIR/assets"

export MODDIR="$ENGINE_DIR" QSC_CONFIG_DIR QSC_DATA_DIR QSC_ASSET_DIR
BINDIR="$ENGINE_DIR/bin"
[ -f "$BINDIR/common.sh" ] || exit 1
. "$BINDIR/common.sh" || exit 1
mkdir -p "$CONFDIR" "$DATADIR" "$ASSETDIR" || exit 1
chmod 0755 "$CONFDIR" "$DATADIR" "$ASSETDIR" 2>/dev/null || true

restore_battery_hardware() {
    # QSC's own recovery functions remain the sole sysfs state owner.
    type qsc_bypass_hw_off >/dev/null 2>&1 && qsc_bypass_hw_off >/dev/null 2>&1 || true
    type qsc_bypass_oplus_off >/dev/null 2>&1 && qsc_bypass_oplus_off >/dev/null 2>&1 || true
    if [ -f "$DATADIR/power_switch" ]; then
        type qsc_restore_switches_from_list >/dev/null 2>&1 && qsc_restore_switches_from_list >/dev/null 2>&1 || true
        type qsc_restore_mca_charge >/dev/null 2>&1 && qsc_restore_mca_charge >/dev/null 2>&1 || true
    fi
    [ -f /sys/power/wake_unlock ] && echo "qsc_stop_chg" > /sys/power/wake_unlock 2>/dev/null || true
    rm -f "$DATADIR/wakelock_held" 2>/dev/null || true
}

# Use QSC's full controller loop for its charging decisions, thermal guards,
# unplug recovery, current-node discovery, hysteresis and idle scheduling.
# QSC-specific self-update and optional device reporting are disabled in the
# embedded service_boot.sh; HanniBomb remains the only module/update owner.
. "$LIBDIR/service_boot.sh" || exit 1
. "$LIBDIR/service_loop.sh" || exit 1

while :; do
    if [ -f "$MODULE_DIR/disable" ] || [ -f "$MODULE_DIR/remove" ] || [ -f "$MODULE_OFF_FLAG" ]; then
        restore_battery_hardware
        exit 0
    fi
    qsc_service_loop_once
 done
