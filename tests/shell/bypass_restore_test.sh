#!/bin/sh
set -eu

ROOT="$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)"
TMP="${TMPDIR:-/tmp}/hannibomb-bypass-test.$$"
DATADIR="$TMP/data"
MOCKBIN="$TMP/bin"
MOCK_SETTINGS_DIR="$TMP/settings"
NODE="$TMP/mock_bypass_node"

mkdir -p "$DATADIR" "$MOCKBIN" "$MOCK_SETTINGS_DIR"
trap 'rm -rf "$TMP"' EXIT INT TERM

fail() {
    echo "FAIL: $*" >&2
    exit 1
}

assert_value() {
    file="$1"
    expected="$2"
    actual="$(cat "$file" 2>/dev/null || true)"
    [ "$actual" = "$expected" ] || fail "$file expected '$expected', got '$actual'"
}

cat >"$MOCKBIN/settings" <<'MOCK'
#!/bin/sh
case "$1:$2:$3" in
    get:system:bypass_charge_state|get:system:pass_through)
        file="$MOCK_SETTINGS_DIR/$3"
        [ -f "$file" ] && cat "$file" || echo null
        ;;
    put:system:bypass_charge_state|put:system:pass_through)
        printf '%s\n' "$4" >"$MOCK_SETTINGS_DIR/$3"
        ;;
    *)
        exit 2
        ;;
esac
MOCK
chmod 755 "$MOCKBIN/settings"
PATH="$MOCKBIN:$PATH"
export PATH MOCK_SETTINGS_DIR

. "$ROOT/module/battery_engine/bin/lib/current_bypass.sh"
. "$ROOT/module/battery_engine/bin/lib/bypass_oplus.sh"

QSC_BYPASS_ON_VAL=1
QSC_BYPASS_NODE="$NODE"

echo "TEST: hardware bypass repeated ON preserves original value"
printf '0\n' >"$NODE"
qsc_bypass_hw_on "$NODE" || fail "hardware ON pertama gagal"
assert_value "$DATADIR/bypass_node_prev" 0
qsc_bypass_hw_on "$NODE" || fail "hardware ON kedua gagal"
assert_value "$DATADIR/bypass_node_prev" 0
qsc_bypass_hw_off || fail "hardware restore gagal"
assert_value "$NODE" 0
qsc_bypass_hw_off || fail "hardware restore kedua gagal"
assert_value "$NODE" 0

echo "TEST: hardware OFF without marker does not touch node"
rm -f "$DATADIR"/bypass_node_*
printf '1\n' >"$NODE"
qsc_bypass_hw_off || fail "hardware OFF tanpa marker gagal"
assert_value "$NODE" 1

echo "TEST: incomplete hardware marker does not guess previous value"
printf '%s\n' "$NODE" >"$DATADIR/bypass_node_path"
printf '1\n' >"$NODE"
if qsc_bypass_hw_off; then
    fail "hardware restore menerima marker tidak lengkap"
fi
assert_value "$NODE" 1
[ -f "$DATADIR/bypass_node_path" ] || fail "marker tidak lengkap terhapus"
rm -f "$DATADIR"/bypass_node_*

echo "TEST: OPLUS repeated ON preserves original value"
QSC_OPLUS_BYPASS_KEY=bypass_charge_state
printf '0\n' >"$MOCK_SETTINGS_DIR/bypass_charge_state"
qsc_bypass_oplus_on || fail "OPLUS ON pertama gagal"
assert_value "$DATADIR/bypass_oplus_prev" 0
qsc_bypass_oplus_on || fail "OPLUS ON kedua gagal"
assert_value "$DATADIR/bypass_oplus_prev" 0
qsc_bypass_oplus_off || fail "OPLUS restore gagal"
assert_value "$MOCK_SETTINGS_DIR/bypass_charge_state" 0
qsc_bypass_oplus_off || fail "OPLUS restore kedua gagal"
assert_value "$MOCK_SETTINGS_DIR/bypass_charge_state" 0

echo "TEST: OPLUS OFF without marker does not write settings"
rm -f "$DATADIR"/bypass_oplus_*
printf '1\n' >"$MOCK_SETTINGS_DIR/bypass_charge_state"
qsc_bypass_oplus_off || fail "OPLUS OFF tanpa marker gagal"
assert_value "$MOCK_SETTINGS_DIR/bypass_charge_state" 1

echo "TEST: incomplete OPLUS marker does not guess previous value"
printf '%s\n' bypass_charge_state >"$DATADIR/bypass_oplus_key"
printf '1\n' >"$MOCK_SETTINGS_DIR/bypass_charge_state"
if qsc_bypass_oplus_off; then
    fail "OPLUS restore menerima marker tidak lengkap"
fi
assert_value "$MOCK_SETTINGS_DIR/bypass_charge_state" 1
[ -f "$DATADIR/bypass_oplus_key" ] || fail "marker OPLUS tidak lengkap terhapus"

echo "PASS: bypass hardware and OPLUS restore safety"
