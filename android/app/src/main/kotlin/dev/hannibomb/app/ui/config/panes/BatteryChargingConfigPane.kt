package dev.hannibomb.app.ui.config.panes

import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.BatteryFull
import androidx.compose.material.icons.outlined.PowerSettingsNew
import androidx.compose.material.icons.outlined.Speed
import androidx.compose.material.icons.outlined.Tune
import dev.hannibomb.app.R
import dev.hannibomb.app.ui.components.InfoSettingItem
import dev.hannibomb.app.ui.components.SettingsSubsection
import dev.hannibomb.app.ui.components.SegmentedSettingItem
import dev.hannibomb.app.ui.components.SliderSettingItem
import dev.hannibomb.app.ui.components.SwitchSettingItem
import dev.hannibomb.app.ui.components.itemShapeFor
import dev.hannibomb.app.ui.config.components.PopupInfoCard
import dev.hannibomb.app.viewmodel.BatteryEngineStatus
import androidx.compose.ui.res.stringResource
import kotlin.math.roundToInt

fun LazyListScope.batteryChargingConfigPane(
    status: BatteryEngineStatus,
    onAutoCutChange: (Boolean, Int, Int) -> Unit,
    onCurrentControlChange: (Boolean, Int) -> Unit,
    onCurrentLimitChange: (Int) -> Unit,
    onBypassChange: (Boolean, Int) -> Unit,
    onBypassLevelChange: (Int) -> Unit,
    onBypassModeChange: (String) -> Unit,
) {
    val engineReady = status.engineInstalled && status.engineRunning
    val currentReady = engineReady && status.currentAvailable && status.currentNodesDetected
    val currentRows = if (status.currentControlEnabled) 3 else 2

    item(key = "battery_engine_info", contentType = "info_card") {
        PopupInfoCard(
            icon = Icons.Outlined.BatteryFull,
            title = stringResource(R.string.battery_engine_info_title),
            description = stringResource(R.string.battery_engine_info_desc),
        )
    }

    item(key = "battery_engine_status", contentType = "settings_group") {
        SettingsSubsection(title = stringResource(R.string.battery_engine_status_title)) {
            InfoSettingItem(
                title = stringResource(R.string.battery_engine_installed),
                subtitle = stringResource(R.string.battery_engine_installed_desc),
                valueText = when {
                    !status.engineInstalled -> stringResource(R.string.battery_engine_not_installed)
                    !status.engineRunning -> stringResource(R.string.battery_engine_stopped)
                    else -> stringResource(R.string.battery_engine_running)
                },
                icon = Icons.Outlined.BatteryFull,
                shape = itemShapeFor(0, 3),
                enabled = engineReady,
                valueBadge = true,
            )
            InfoSettingItem(
                title = stringResource(R.string.battery_engine_current_engine),
                subtitle = stringResource(R.string.battery_engine_current_engine_desc),
                valueText = if (status.currentAvailable) {
                    stringResource(R.string.battery_engine_available)
                } else {
                    stringResource(R.string.battery_engine_unavailable)
                },
                icon = Icons.Outlined.Speed,
                shape = itemShapeFor(1, 3),
                enabled = currentReady,
                valueBadge = true,
            )
            InfoSettingItem(
                title = stringResource(R.string.battery_engine_nodes),
                subtitle = stringResource(R.string.battery_engine_nodes_desc),
                valueText = when {
                    !status.currentAvailable -> stringResource(R.string.battery_engine_not_applicable)
                    status.currentNodesDetected -> stringResource(R.string.battery_engine_detected)
                    else -> stringResource(R.string.battery_engine_pending)
                },
                icon = Icons.Outlined.Tune,
                shape = itemShapeFor(2, 3),
                enabled = currentReady,
                valueBadge = true,
            )
        }
    }

    item(key = "battery_charger_telemetry", contentType = "settings_group") {
        SettingsSubsection(
            title = stringResource(R.string.battery_charger_telemetry_title)
        ) {
            InfoSettingItem(
                title = stringResource(R.string.battery_charger_backend),
                subtitle = "Detected charger hardware",
                valueText = status.chargerBackend
                    ?: stringResource(R.string.battery_engine_unavailable),
                icon = Icons.Outlined.BatteryFull,
                shape = itemShapeFor(0, 4),
                valueBadge = true,
            )
            InfoSettingItem(
                title = stringResource(R.string.battery_charger_driver),
                subtitle = "Kernel driver",
                valueText = status.chargerDriver
                    ?: stringResource(R.string.battery_engine_unavailable),
                icon = Icons.Outlined.Tune,
                shape = itemShapeFor(1, 4),
                valueBadge = true,
            )
            InfoSettingItem(
                title = stringResource(R.string.battery_charger_fcc),
                subtitle = "Read-only kernel telemetry",
                valueText = status.chargerChargeCurrentUa?.let {
                    String.format(java.util.Locale.US, "%.2f A", it / 1_000_000.0)
                } ?: stringResource(R.string.battery_engine_unavailable),
                icon = Icons.Outlined.Speed,
                shape = itemShapeFor(2, 4),
                valueBadge = true,
            )
            InfoSettingItem(
                title = stringResource(R.string.battery_charger_icl),
                subtitle = "Read-only kernel telemetry",
                valueText = status.chargerInputCurrentLimitUa?.let {
                    String.format(java.util.Locale.US, "%.2f A", it / 1_000_000.0)
                } ?: stringResource(R.string.battery_engine_unavailable),
                icon = Icons.Outlined.PowerSettingsNew,
                shape = itemShapeFor(3, 4),
                valueBadge = true,
            )
        }
    }

    item(key = "battery_engine_autocut", contentType = "settings_group") {
        SettingsSubsection(title = stringResource(R.string.battery_engine_autocut_section)) {
            varCutoffCard(
                status = status,
                enabled = engineReady,
                onAutoCutChange = onAutoCutChange,
            )
        }
    }

    item(key = "battery_engine_bypass_strategy", contentType = "settings_group") {
        SettingsSubsection(title = stringResource(R.string.battery_engine_bypass_section)) {
            val strategies = listOf("SIM", "AUTO", "OPLUS")
            val selected = when (status.bypassMode) {
                "auto" -> 1
                "oplus" -> 2
                else -> 0
            }
            SegmentedSettingItem(
                title = stringResource(R.string.battery_engine_bypass_strategy),
                subtitle = stringResource(R.string.battery_engine_bypass_strategy_desc),
                icon = Icons.Outlined.BatteryFull,
                items = strategies,
                selectedIndex = selected,
                onItemSelected = { index ->
                    onBypassModeChange(listOf("sim", "auto", "oplus")[index])
                },
                shape = itemShapeFor(0, 1),
                enabled = currentReady,
            )
        }
    }

    item(key = "battery_engine_current", contentType = "settings_group") {
        SettingsSubsection(title = stringResource(R.string.battery_engine_current_section)) {
            SwitchSettingItem(
                title = stringResource(R.string.battery_engine_current_control),
                subtitle = stringResource(R.string.battery_engine_current_control_desc),
                checked = status.currentControlEnabled,
                onCheckedChange = { onCurrentControlChange(it, status.currentLimitMa) },
                icon = Icons.Outlined.Speed,
                shape = itemShapeFor(0, currentRows),
                enabled = currentReady,
            )
            if (status.currentControlEnabled) {
                var currentValue by remember(status.currentLimitMa) {
                    mutableIntStateOf(status.currentLimitMa.coerceIn(100, 5000))
                }
                SliderSettingItem(
                    title = stringResource(R.string.battery_engine_current_limit),
                    description = stringResource(R.string.battery_engine_current_limit_desc),
                    icon = Icons.Outlined.Tune,
                    value = currentValue.toFloat(),
                    onValueChange = { currentValue = it.roundToInt() },
                    onValueChangeFinished = { onCurrentLimitChange(currentValue) },
                    valueRange = 100f..5000f,
                    steps = 48,
                    displayValueFormatter = { "${it.roundToInt()} mA" },
                    shape = itemShapeFor(1, currentRows),
                    enabled = currentReady,
                )
            }
            SwitchSettingItem(
                title = stringResource(R.string.battery_engine_bypass),
                subtitle = "${stringResource(R.string.battery_engine_bypass_desc)} · ${stringResource(R.string.battery_engine_mode)}: ${status.bypassMode.uppercase()}",
                checked = status.bypassEnabled,
                onCheckedChange = { onBypassChange(it, status.bypassLevel) },
                icon = Icons.Outlined.BatteryFull,
                shape = itemShapeFor(if (status.currentControlEnabled) 2 else 1, currentRows),
                enabled = currentReady,
            )
        }
    }

    if (status.bypassEnabled && currentReady) {
        item(key = "battery_engine_bypass_level", contentType = "settings_group") {
            SettingsSubsection(title = stringResource(R.string.battery_engine_bypass_section)) {
                var bypassLevel by remember(status.bypassLevel) {
                    mutableIntStateOf(status.bypassLevel.coerceIn(1, 100))
                }
                SliderSettingItem(
                    title = stringResource(R.string.battery_engine_bypass_level),
                    description = stringResource(R.string.battery_engine_bypass_level_desc),
                    icon = Icons.Outlined.BatteryFull,
                    value = bypassLevel.toFloat(),
                    onValueChange = { bypassLevel = it.roundToInt() },
                    onValueChangeFinished = { onBypassLevelChange(bypassLevel) },
                    valueRange = 1f..100f,
                    steps = 48,
                    displayValueFormatter = { "${it.roundToInt()}%" },
                    shape = itemShapeFor(0, 1),
                    enabled = currentReady,
                )
            }
        }
    }
}

@androidx.compose.runtime.Composable
private fun varCutoffCard(
    status: BatteryEngineStatus,
    enabled: Boolean,
    onAutoCutChange: (Boolean, Int, Int) -> Unit,
) {
    var cutoff by androidx.compose.runtime.remember(status.cutoffLevel) {
        androidx.compose.runtime.mutableIntStateOf(status.cutoffLevel.coerceIn(50, 100))
    }
    var resume by androidx.compose.runtime.remember(status.resumeLevel, status.cutoffLevel) {
        androidx.compose.runtime.mutableIntStateOf(status.resumeLevel.coerceIn(1, (status.cutoffLevel - 1).coerceAtLeast(1)))
    }

    SwitchSettingItem(
        title = stringResource(R.string.battery_engine_autocut),
        subtitle = stringResource(R.string.battery_engine_autocut_desc),
        checked = status.autoCutEnabled,
        onCheckedChange = { onAutoCutChange(it, cutoff, resume) },
        icon = Icons.Outlined.PowerSettingsNew,
        shape = itemShapeFor(0, 3),
        enabled = enabled,
    )
    SliderSettingItem(
        title = stringResource(R.string.battery_engine_cutoff),
        description = stringResource(R.string.battery_engine_cutoff_desc),
        icon = Icons.Outlined.BatteryFull,
        value = cutoff.toFloat(),
        onValueChange = { cutoff = it.roundToInt(); if (resume >= cutoff) resume = cutoff - 1 },
        onValueChangeFinished = { onAutoCutChange(status.autoCutEnabled, cutoff, resume) },
        valueRange = 50f..100f,
        steps = 49,
        displayValueFormatter = { "${it.roundToInt()}%" },
        shape = itemShapeFor(1, 3),
        enabled = enabled,
    )
    SliderSettingItem(
        title = stringResource(R.string.battery_engine_resume),
        description = stringResource(R.string.battery_engine_resume_desc),
        icon = Icons.Outlined.BatteryFull,
        value = resume.toFloat(),
        onValueChange = { resume = it.roundToInt().coerceAtMost(cutoff - 1) },
        onValueChangeFinished = { onAutoCutChange(status.autoCutEnabled, cutoff, resume) },
        valueRange = 1f..99f,
        steps = 97,
        displayValueFormatter = { "${it.roundToInt()}%" },
        shape = itemShapeFor(2, 3),
        enabled = enabled,
    )
}
