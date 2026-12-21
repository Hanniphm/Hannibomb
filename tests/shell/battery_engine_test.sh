#!/system/bin/sh
# Host/Termux-compatible test for the standalone HanniBomb charging engine.
set -eu
ROOT="$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)"
ENGINE_SOURCE="${ENGINE_SOURCE:-$ROOT/payload/battery_engine}"
CONTROL="${CONTROL_SCRIPT:-$ROOT/payload/bin/battery_control.sh}"
TMP="${TMPDIR:-/tmp}/hannibomb-battery-engine-test.$$"
ENGINE="$TMP/battery_engine"
CONFIG="$TMP/config"
DATA="$TMP/data"
STATE="$TMP/state"
mkdir -p "$TMP" "$CONFIG" "$DATA" "$STATE"
trap 'rm -rf "$TMP"' EXIT INT TERM
cp -R "$ENGINE_SOURCE" "$ENGINE"
cp "$ENGINE/config/"* "$CONFIG/"
sed 's/"bypass_mode": "sim"/"bypass_mode": "auto"/' "$CONFIG/current.json" > "$CONFIG/current.json.tmp"
mv "$CONFIG/current.json.tmp" "$CONFIG/current.json"
# A non-empty mock node list represents a current node discovered by the engine.
printf '%s\n' '/mock/sys/class/power_supply/battery/constant_charge_current_max::1::5000000' > "$DATA/ch_curr_ctrl_files"
printf '%s\n' "$$" > "$DATA/service_pid"

fail() { echo "FAIL: $*" >&2; exit 1; }
assert_line() { grep -Fqx "$2" "$1" || fail "expected '$2' in $1"; }
assert_json() {
  key="$1" expected="$2"
  actual="$(awk -v k="\"$key\"" 'index($0,k) {sub(/^[^:]*:[[:space:]]*/,""); sub(/,[[:space:]]*(\/\/.*)?$/," "); gsub(/[[:space:]\"]/,""); print; exit}' "$CONFIG/current.json")"
  [ "$actual" = "$expected" ] || fail "$key expected $expected, got $actual"
}
run() {
  HANNIBOMB_BATTERY_ENGINE_ROOT="$ENGINE" \
  HANNIBOMB_BATTERY_CONFIG_DIR="$CONFIG" \
  HANNIBOMB_BATTERY_DATA_DIR="$DATA" \
  HANNIBOMB_BATTERY_STATE_DIR="$STATE" \
    sh "$CONTROL" "$@"
}

status="$(run probe)"
printf '%s\n' "$status" | grep -Fqx 'engine_installed=1' || fail 'internal engine not detected'
printf '%s\n' "$status" | grep -Fqx 'engine_enabled=1' || fail 'running engine not detected'
printf '%s\n' "$status" | grep -Fqx 'current_available=1' || fail 'embedded current component not detected'
printf '%s\n' "$status" | grep -Fqx 'current_nodes_detected=1' || fail 'mock current nodes not detected'

# The bypass strategy can be selected from the HanniBomb UI and is persisted in JSONC.
run set-bypass-mode auto >/dev/null
assert_json bypass_mode auto
run set-bypass-mode oplus >/dev/null
assert_json bypass_mode oplus
run set-bypass-mode sim >/dev/null
assert_json bypass_mode sim
run set-bypass-mode auto >/dev/null
assert_json bypass_mode auto
if run set-bypass-mode invalid >/dev/null 2>&1; then fail 'invalid bypass strategy was accepted'; fi
assert_json bypass_mode auto

# Auto-Cut changes the internal engine config.
run set-autocut 1 85 80 >/dev/null
assert_line "$CONFIG/config.conf" 'power_stop=85'
assert_line "$CONFIG/config.conf" 'power_start=80'

# Bypass disables Auto-Cut and enables the same current master the engine expects.
run set-bypass 1 90 >/dev/null
assert_line "$CONFIG/config.conf" 'power_stop=110'
assert_line "$CONFIG/config.conf" 'power_start=80'
assert_json current_control 1
assert_json bypass_enable 1
assert_json battery_stop 90
assert_json bypass_mode auto

# Turning bypass off restores the previous Auto-Cut and current-control state.
run set-bypass 0 90 >/dev/null
assert_line "$CONFIG/config.conf" 'power_stop=85'
assert_line "$CONFIG/config.conf" 'power_start=80'
assert_json current_control 0
assert_json bypass_enable 0

# Charging Speed Control writes a bounded target in microamps.
run set-current 1 3200 >/dev/null
run set-bypass-mode auto >/dev/null
assert_json bypass_mode auto
assert_json current_control 1
assert_json default_current_max 3200000
if run set-current 1 6000 >/dev/null 2>&1; then fail 'current above the 5 A UI limit was accepted'; fi
assert_json default_current_max 3200000

# Pre-existing speed-control state is retained across a bypass round trip.
run set-bypass 1 91 >/dev/null
run set-bypass 0 91 >/dev/null
assert_json current_control 1
assert_json bypass_enable 0

# Enabling Auto-Cut while bypass is active exits bypass and retains the speed-control master.
run set-bypass 1 92 >/dev/null
run set-autocut 1 88 82 >/dev/null
assert_json bypass_enable 0
assert_json current_control 1
assert_line "$CONFIG/config.conf" 'power_stop=88'
assert_line "$CONFIG/config.conf" 'power_start=82'

# Explicitly switching current-control off while bypass is active exits bypass too.
run set-bypass 1 93 >/dev/null
run set-current 0 3200 >/dev/null
assert_json bypass_enable 0
assert_json current_control 0

# Disabling Auto-Cut while bypass remains active must not resurrect the old
# cutoff threshold when bypass is later switched off.
run set-autocut 1 87 82 >/dev/null
run set-bypass 1 94 >/dev/null
run set-autocut 0 87 82 >/dev/null
assert_line "$CONFIG/config.conf" 'power_stop=110'
run set-bypass 0 94 >/dev/null
assert_line "$CONFIG/config.conf" 'power_stop=110'
assert_line "$CONFIG/config.conf" 'power_start=82'

# Restore reverts only values still owned by HanniBomb.
run restore >/dev/null
assert_line "$CONFIG/config.conf" 'power_stop=110'
assert_line "$CONFIG/config.conf" 'power_start=80'
assert_json current_control 0
assert_json bypass_enable 0
assert_json battery_stop 110
assert_json default_current_max 1500000
assert_json bypass_mode auto
assert_json bypass_mode auto

# Changes made outside HanniBomb are preserved by restore.
rm -rf "$STATE" && mkdir -p "$STATE"
run set-autocut 1 86 81 >/dev/null
sed 's/^power_stop=.*/power_stop=93/' "$CONFIG/config.conf" > "$CONFIG/config.conf.tmp"
mv "$CONFIG/config.conf.tmp" "$CONFIG/config.conf"
run restore >/dev/null
assert_line "$CONFIG/config.conf" 'power_stop=93'

echo 'PASS: embedded Auto-Cut, bypass, current control, mode preservation, bounds, and restore'
