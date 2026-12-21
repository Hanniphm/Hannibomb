#!/system/bin/sh
# Restore hardware states owned by the internal HanniBomb charging engine.
ENGINE_DIR="${HANNIBOMB_BATTERY_ENGINE_DIR:-${0%/*}}"
QSC_CONFIG_DIR="${HANNIBOMB_BATTERY_CONFIG_DIR:-/data/adb/.config/hannibomb/battery/config}"
QSC_DATA_DIR="${HANNIBOMB_BATTERY_DATA_DIR:-/data/adb/hannibomb/battery/data}"
QSC_ASSET_DIR="$ENGINE_DIR/assets"
export MODDIR="$ENGINE_DIR" QSC_CONFIG_DIR QSC_DATA_DIR QSC_ASSET_DIR

BINDIR="$ENGINE_DIR/bin"
[ -f "$BINDIR/common.sh" ] || exit 0
. "$BINDIR/common.sh" 2>/dev/null || exit 0

pid="$(cat "$DATADIR/service_pid" 2>/dev/null | tr -d ' \r\n')"
case "$pid" in
    ''|*[!0-9]*) ;;
    *)
        [ "$pid" = "$$" ] || kill -TERM "$pid" 2>/dev/null || true
        for _ in 1 2 3 4 5; do
            kill -0 "$pid" 2>/dev/null || break
            sleep 1
        done
        kill -KILL "$pid" 2>/dev/null || true
        ;;
esac

# Turn off any hardware/system bypass mode using the previous values saved by
# the engine.  Restore Auto-Cut's selected charge-switch path when it is latched.
type qsc_bypass_hw_off >/dev/null 2>&1 && qsc_bypass_hw_off || true
type qsc_bypass_oplus_off >/dev/null 2>&1 && qsc_bypass_oplus_off || true
if [ -f "$DATADIR/power_switch" ]; then
    qsc_restore_switches_from_list >/dev/null 2>&1 || true
    qsc_restore_mca_charge >/dev/null 2>&1 || true
fi
rm -f "$DATADIR/service_pid" "$DATADIR/service.lock" 2>/dev/null
rm -rf "$DATADIR/service.lock.d" 2>/dev/null
exit 0
