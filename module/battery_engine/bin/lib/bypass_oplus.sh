#!/system/bin/sh
# 一加/OPPO/ColorOS 系统旁路：settings put system bypass_charge_state|pass_through
# 不改温控文件；失败由调用方回落 sim。

QSC_OPLUS_BYPASS_KEYS="bypass_charge_state pass_through"

qsc_bypass_oplus_settings_bin() {
	if command -v settings >/dev/null 2>&1; then
		command -v settings
		return 0
	fi
	[ -x /system/bin/settings ] && {
		echo /system/bin/settings
		return 0
	}
	return 1
}

# 探测本机是否响应已知 key（读得到非空即视为可用）
qsc_bypass_oplus_probe() {
	local bin key val
	bin="$(qsc_bypass_oplus_settings_bin)" || return 1
	for key in $QSC_OPLUS_BYPASS_KEYS; do
		val="$("$bin" get system "$key" 2>/dev/null | tr -d ' \r\n')"
		# null / 空 = 键不存在；数字则可用
		case "$val" in
			""|null|NULL) ;;
			*)
				QSC_OPLUS_BYPASS_KEY="$key"
				return 0
				;;
		esac
	done
	return 1
}

qsc_bypass_oplus_on() {
    local bin key val prev saved_key saved_prev

    bin="$(qsc_bypass_oplus_settings_bin)" || return 1
    key="$QSC_OPLUS_BYPASS_KEY"

    if [ -z "$key" ]; then
        qsc_bypass_oplus_probe || return 1
        key="$QSC_OPLUS_BYPASS_KEY"
    fi

    case " $QSC_OPLUS_BYPASS_KEYS " in
        *" $key "*) ;;
        *) return 1 ;;
    esac

    # Repeated ON must not replace the saved original value with 1.
    if [ -f "$DATADIR/bypass_oplus_key" ] || [ -f "$DATADIR/bypass_oplus_prev" ]; then
        saved_key="$(cat "$DATADIR/bypass_oplus_key" 2>/dev/null | tr -d ' \r\n')"
        saved_prev="$(cat "$DATADIR/bypass_oplus_prev" 2>/dev/null | tr -d ' \r\n')"

        if [ "$saved_key" = "$key" ] && [ -n "$saved_prev" ] \
            && [ "$saved_prev" != null ] && [ "$saved_prev" != NULL ]; then
            "$bin" put system "$key" 1 >/dev/null 2>&1 || return 1
            val="$("$bin" get system "$key" 2>/dev/null | tr -d ' \r\n')"
            [ "$val" = "1" ]
            return $?
        fi

        qsc_bypass_oplus_off || return 1
    fi

    prev="$("$bin" get system "$key" 2>/dev/null | tr -d ' \r\n')"
    case "$prev" in
        ""|null|NULL) prev=0 ;;
    esac
    [ -n "$prev" ] || return 1

    printf '%s\n' "$key" >"$DATADIR/bypass_oplus_key" 2>/dev/null || return 1

    if ! printf '%s\n' "$prev" >"$DATADIR/bypass_oplus_prev" 2>/dev/null; then
        rm -f "$DATADIR/bypass_oplus_key"
        return 1
    fi

    "$bin" put system "$key" 1 >/dev/null 2>&1 || return 1

    val="$("$bin" get system "$key" 2>/dev/null | tr -d ' \r\n')"
    [ "$val" = "1" ]
}

qsc_bypass_oplus_off() {
    local bin key prev val

    key="$(cat "$DATADIR/bypass_oplus_key" 2>/dev/null | tr -d ' \r\n')"
    prev="$(cat "$DATADIR/bypass_oplus_prev" 2>/dev/null | tr -d ' \r\n')"

    # No recorded key means there is no owned OPLUS session.
    # Never use QSC_OPLUS_BYPASS_KEY as a restore fallback.
    if [ -z "$key" ]; then
        rm -f "$DATADIR/bypass_oplus_prev"
        return 0
    fi

    case " $QSC_OPLUS_BYPASS_KEYS " in
        *" $key "*) ;;
        *) return 1 ;;
    esac

    # An incomplete marker must never cause a guessed settings write.
    case "$prev" in
        ""|null|NULL) return 1 ;;
    esac

    bin="$(qsc_bypass_oplus_settings_bin)" || return 1

    "$bin" put system "$key" "$prev" >/dev/null 2>&1 || return 1

    val="$("$bin" get system "$key" 2>/dev/null | tr -d ' \r\n')"
    [ "$val" = "$prev" ] || return 1

    rm -f "$DATADIR/bypass_oplus_key" "$DATADIR/bypass_oplus_prev"
    return 0
}

qsc_bypass_oplus_status() {
	local bin key val
	bin="$(qsc_bypass_oplus_settings_bin)" || {
		echo off
		return 1
	}
	key="$(cat "$DATADIR/bypass_oplus_key" 2>/dev/null | tr -d ' \r\n')"
	[ -z "$key" ] && key="$QSC_OPLUS_BYPASS_KEY"
	if [ -z "$key" ]; then
		qsc_bypass_oplus_probe || {
			echo unavailable
			return 1
		}
		key="$QSC_OPLUS_BYPASS_KEY"
	fi
	val="$("$bin" get system "$key" 2>/dev/null | tr -d ' \r\n')"
	case "$val" in
		1) echo on ;;
		0) echo off ;;
		*) echo "$val" ;;
	esac
}
