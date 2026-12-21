#!/system/bin/sh
# current: hardware bypass
qsc_bypass_probe_node() {
	local node cur
	QSC_BYPASS_NODE=""
	QSC_BYPASS_ON_VAL=1
	for node in $QSC_BYPASS_NODE_CANDIDATES; do
		[ -f "$node" ] || continue
		cur="$(cat "$node" 2>/dev/null | tr -d ' \r\n')"
		case "$cur" in
			0|1) QSC_BYPASS_NODE="$node"; QSC_BYPASS_ON_VAL=1; return 0 ;;
		esac
	done
	for node in $QSC_BYPASS_INV_CANDIDATES; do
		[ -f "$node" ] || continue
		cur="$(cat "$node" 2>/dev/null | tr -d ' \r\n')"
		case "$cur" in
			0|1) QSC_BYPASS_NODE="$node"; QSC_BYPASS_ON_VAL=0; return 0 ;;
		esac
	done
	return 1
}

qsc_bypass_hw_on() {
    local node="$1"
    local prev cur saved_node saved_prev

    [ -n "$node" ] && [ -f "$node" ] || return 1

    case "${QSC_BYPASS_ON_VAL:-1}" in
        0|1) ;;
        *) QSC_BYPASS_ON_VAL=1 ;;
    esac

    # A repeated ON must preserve the original pre-bypass value.
    if [ -f "$DATADIR/bypass_node_path" ] || [ -f "$DATADIR/bypass_node_prev" ]; then
        saved_node="$(cat "$DATADIR/bypass_node_path" 2>/dev/null | tr -d ' \r\n')"
        saved_prev="$(cat "$DATADIR/bypass_node_prev" 2>/dev/null | tr -d ' \r\n')"

        if [ "$saved_node" = "$node" ]; then
            case "$saved_prev" in
                0|1)
                    chmod 0644 "$node" 2>/dev/null || true
                    printf '%s\n' "$QSC_BYPASS_ON_VAL" >"$node" 2>/dev/null || return 1
                    cur="$(cat "$node" 2>/dev/null | tr -d ' \r\n')"
                    [ "$cur" = "$QSC_BYPASS_ON_VAL" ]
                    return $?
                    ;;
            esac
        fi

        # A different or incomplete session must be resolved first.
        qsc_bypass_hw_off || return 1
    fi

    prev="$(cat "$node" 2>/dev/null | tr -d ' \r\n')"
    case "$prev" in
        0|1) ;;
        *) return 1 ;;
    esac

    printf '%s\n' "$prev" >"$DATADIR/bypass_node_prev" 2>/dev/null || return 1

    if ! printf '%s\n' "$node" >"$DATADIR/bypass_node_path" 2>/dev/null; then
        rm -f "$DATADIR/bypass_node_prev"
        return 1
    fi

    if ! printf '%s\n' "$QSC_BYPASS_ON_VAL" >"$DATADIR/bypass_node_onval" 2>/dev/null; then
        rm -f "$DATADIR/bypass_node_path" "$DATADIR/bypass_node_prev"
        return 1
    fi

    chmod 0644 "$node" 2>/dev/null || true
    printf '%s\n' "$QSC_BYPASS_ON_VAL" >"$node" 2>/dev/null || return 1

    cur="$(cat "$node" 2>/dev/null | tr -d ' \r\n')"
    [ "$cur" = "$QSC_BYPASS_ON_VAL" ]
}

qsc_bypass_hw_off() {
    local node prev cur

    node="$(cat "$DATADIR/bypass_node_path" 2>/dev/null | tr -d ' \r\n')"
    prev="$(cat "$DATADIR/bypass_node_prev" 2>/dev/null | tr -d ' \r\n')"

    # No recorded session: never fall back to a probed hardware node.
    if [ -z "$node" ]; then
        rm -f "$DATADIR/bypass_node_prev" "$DATADIR/bypass_node_onval"
        return 0
    fi

    case "$node" in
        /*) ;;
        *) return 1 ;;
    esac

    # Missing or invalid original state: do not guess.
    case "$prev" in
        0|1) ;;
        *) return 1 ;;
    esac

    # Keep markers if the node is temporarily unavailable.
    [ -f "$node" ] || return 1

    chmod 0644 "$node" 2>/dev/null || true
    printf '%s\n' "$prev" >"$node" 2>/dev/null || return 1

    cur="$(cat "$node" 2>/dev/null | tr -d ' \r\n')"
    [ "$cur" = "$prev" ] || return 1

    rm -f "$DATADIR/bypass_node_path" \
          "$DATADIR/bypass_node_prev" \
          "$DATADIR/bypass_node_onval"
    return 0
}

# 是否需要强制重申 / 可否整轮跳过写节点
# $1=目标 µA
# 副作用：QSC_CW_FORCE / QSC_CW_FORCE_REASON / QSC_CW_NOW_UA / QSC_CW_OVER / QSC_CW_SKIP_IO
