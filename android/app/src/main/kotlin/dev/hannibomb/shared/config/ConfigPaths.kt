package dev.hannibomb.shared.config

/**
 * Filesystem paths shared between the Rust daemon and the Android app.
 *
 * These constants are the single source of truth on the Kotlin side,
 * and the Rust daemon mirrors them in `src/core/config/mod.rs`.
 */
object ConfigPaths {
    const val CONFIG_DIR: String = "/data/adb/.config/hannibomb"

    const val SETTINGS_FILE: String = "$CONFIG_DIR/settings.toml"
    const val GAMELIST_FILE: String = "$CONFIG_DIR/gamelist.toml"
    const val COLOR_DISPLAY_FILE: String = "$CONFIG_DIR/color_display.conf"
    const val BATTERY_CONTROL_SCRIPT: String = "/data/adb/modules/hannibomb/bin/battery_control.sh"

    const val HANNIBOMBCTL_BIN: String = "/data/adb/modules/hannibomb/system/bin/hannibombctl"
    const val SOCKET_PATH: String = "/dev/socket/hannibomb.sock"
}
