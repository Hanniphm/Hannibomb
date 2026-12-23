package dev.hannibomb.app.ui.config.panes

import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.CloudDownload
import androidx.compose.material.icons.outlined.CloudUpload
import androidx.compose.material.icons.outlined.Dns
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.hannibomb.app.R
import dev.hannibomb.app.data.NetworkControlRepository
import dev.hannibomb.app.data.RootShell
import dev.hannibomb.app.data.WifiConfigBackup
import dev.hannibomb.app.ui.components.SettingsSubsection
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
fun NetworkConfigPane() {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var status by remember { mutableStateOf<NetworkControlRepository.NetworkStatus?>(null) }
    var linkTest by remember { mutableStateOf<NetworkControlRepository.LinkTest?>(null) }
    var working by remember { mutableStateOf(false) }
    var selectedDns by remember { mutableStateOf(NetworkControlRepository.SYSTEM_DNS) }
    var customDns by remember { mutableStateOf("") }
    var selectedTcp by remember { mutableStateOf("") }
    var dnsMenu by remember { mutableStateOf(false) }
    var tcpMenu by remember { mutableStateOf(false) }
    var pendingWifiXml by remember { mutableStateOf<ByteArray?>(null) }
    var showWifiRestoreDialog by remember { mutableStateOf(false) }

    fun notify(message: String) = Toast.makeText(context, message, Toast.LENGTH_LONG).show()

    fun refreshStatus(requestRoot: Boolean = false) {
        scope.launch {
            working = true
            val current = withContext(Dispatchers.IO) {
                val hasRoot = if (requestRoot) RootShell.hasRoot() else RootShell.hasCachedRoot()
                if (hasRoot) NetworkControlRepository.status() else null
            }
            status = current
            if (current != null) {
                selectedTcp = current.tcpCurrent.ifBlank { current.tcpAvailable.firstOrNull().orEmpty() }
                if (current.privateDnsMode == "hostname" && NetworkControlRepository.isValidDnsHost(current.privateDnsHost)) {
                    val known = NetworkControlRepository.dnsProviders.firstOrNull { it.second == current.privateDnsHost }
                    if (known != null) selectedDns = known.second else {
                        selectedDns = "@custom"
                        customDns = current.privateDnsHost
                    }
                } else {
                    selectedDns = NetworkControlRepository.SYSTEM_DNS
                }
            }
            working = false
        }
    }

    val exportWifiLauncher = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.CreateDocument("application/xml"),
    ) { uri ->
        if (uri != null) scope.launch {
            working = true
            val result = withContext(Dispatchers.IO) { WifiConfigBackup.exportTo(context, uri) }
            working = false
            notify(result.message)
        }
    }

    val importWifiLauncher = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.OpenDocument(),
    ) { uri ->
        if (uri != null) scope.launch {
            working = true
            val imported = withContext(Dispatchers.IO) { WifiConfigBackup.readImport(context, uri) }
            working = false
            if (imported == null) {
                notify(context.getString(R.string.net_invalid_wifi_xml))
            } else {
                pendingWifiXml = imported
                showWifiRestoreDialog = true
            }
        }
    }

    LaunchedEffect(Unit) { refreshStatus(requestRoot = false) }

    val currentTcpLabel = status?.tcpCurrent?.takeIf { it.isNotBlank() }
        ?: context.getString(if (status == null) R.string.net_not_checked else R.string.net_unknown)
    val selectedDnsLabel = when (selectedDns) {
        NetworkControlRepository.SYSTEM_DNS -> stringResource(R.string.net_system_default)
        "@custom" -> stringResource(R.string.net_custom_hostname)
        else -> NetworkControlRepository.dnsProviders.firstOrNull { it.second == selectedDns }?.first
            ?: stringResource(R.string.net_system_default)
    }

    if (showWifiRestoreDialog && pendingWifiXml != null) {
        AlertDialog(
            onDismissRequest = {
                showWifiRestoreDialog = false
                pendingWifiXml = null
            },
            title = { Text(stringResource(R.string.net_restore_wifi_title)) },
            text = {
                Text(stringResource(R.string.net_restore_wifi_message))
            },
            confirmButton = {
                TextButton(
                    enabled = !working,
                    onClick = {
                        val xml = pendingWifiXml ?: return@TextButton
                        showWifiRestoreDialog = false
                        scope.launch {
                            working = true
                            val result = withContext(Dispatchers.IO) { WifiConfigBackup.restore(context, xml) }
                            pendingWifiXml = null
                            working = false
                            notify(result.message)
                            refreshStatus(requestRoot = false)
                        }
                    },
                ) { Text(stringResource(R.string.net_restore)) }
            },
            dismissButton = {
                TextButton(
                    onClick = {
                        showWifiRestoreDialog = false
                        pendingWifiXml = null
                    },
                ) { Text(stringResource(R.string.net_cancel)) }
            },
        )
    }

    Column(verticalArrangement = Arrangement.spacedBy(18.dp)) {
        SettingsSubsection(title = stringResource(R.string.net_status_title)) {
            Surface(
                color = MaterialTheme.colorScheme.surfaceContainerHigh,
                shape = RoundedCornerShape(24.dp),
            ) {
                Column(
                    modifier = Modifier.fillMaxWidth().padding(16.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    NetworkInfoRow(stringResource(R.string.net_default_interface), status?.interfaceName ?: stringResource(R.string.net_root_required))
                    NetworkInfoRow(
                        stringResource(R.string.net_private_dns),
                        when {
                            status == null -> context.getString(R.string.net_not_checked)
                            status?.privateDnsMode == "hostname" -> status?.privateDnsHost.orEmpty()
                            else -> status?.privateDnsMode ?: context.getString(R.string.net_unknown)
                        },
                    )
                    NetworkInfoRow(stringResource(R.string.net_tcp_congestion), currentTcpLabel)
                    NetworkInfoRow(
                        stringResource(R.string.net_ipv6),
                        when (status?.ipv6Enabled) {
                            true -> context.getString(R.string.net_enabled)
                            false -> context.getString(R.string.net_disabled)
                            null -> context.getString(R.string.net_unknown_unsupported)
                        },
                    )
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                        Button(
                            onClick = { refreshStatus(requestRoot = true) },
                            enabled = !working,
                        ) {
                            if (working) CircularProgressIndicator(strokeWidth = 2.dp, modifier = Modifier.width(16.dp).height(16.dp))
                            else Text(stringResource(R.string.net_refresh))
                        }
                        OutlinedButton(
                            onClick = {
                                scope.launch {
                                    working = true
                                    val test = withContext(Dispatchers.IO) {
                                        if (RootShell.hasRoot()) NetworkControlRepository.testLink() else null
                                    }
                                    linkTest = test
                                    working = false
                                    if (test == null) notify(context.getString(R.string.net_root_test_required))
                                }
                            },
                            enabled = !working,
                        ) { Text(stringResource(R.string.net_test_latency)) }
                    }
                    linkTest?.let { result ->
                        Surface(
                            color = MaterialTheme.colorScheme.secondaryContainer,
                            shape = RoundedCornerShape(16.dp),
                        ) {
                            Column(Modifier.fillMaxWidth().padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                Text(
                                    if (result.reachable) stringResource(R.string.net_connection_reachable) else stringResource(R.string.net_connection_failed),
                                    fontWeight = FontWeight.Bold,
                                    color = MaterialTheme.colorScheme.onSecondaryContainer,
                                )
                                Text(
                                    "${context.getString(R.string.net_average_rtt, result.averageRttMs?.let { String.format("%.1f ms", it) } ?: "—")}  ·  " +
                                        context.getString(R.string.net_packet_loss, result.packetLossPercent?.let { "$it%" } ?: "—"),
                                    color = MaterialTheme.colorScheme.onSecondaryContainer,
                                    style = MaterialTheme.typography.bodySmall,
                                )
                            }
                        }
                    }
                }
            }
        }

        SettingsSubsection(title = stringResource(R.string.net_dns_section)) {
            Surface(color = MaterialTheme.colorScheme.surfaceContainerHigh, shape = RoundedCornerShape(24.dp)) {
                Column(Modifier.fillMaxWidth().padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(stringResource(R.string.net_dns_description), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    OutlinedButton(onClick = { dnsMenu = true }, modifier = Modifier.fillMaxWidth()) {
                        Text(selectedDnsLabel)
                    }
                    DropdownMenu(expanded = dnsMenu, onDismissRequest = { dnsMenu = false }) {
                        NetworkControlRepository.dnsProviders.forEach { (label, host) ->
                            val displayLabel = if (host == NetworkControlRepository.SYSTEM_DNS) {
                                context.getString(R.string.net_system_default)
                            } else {
                                label
                            }
                            DropdownMenuItem(text = { Text(displayLabel) }, onClick = { selectedDns = host; dnsMenu = false })
                        }
                        DropdownMenuItem(text = { Text(stringResource(R.string.net_custom_hostname)) }, onClick = { selectedDns = "@custom"; dnsMenu = false })
                    }
                    if (selectedDns == "@custom") {
                        OutlinedTextField(
                            value = customDns,
                            onValueChange = { customDns = it },
                            modifier = Modifier.fillMaxWidth(),
                            singleLine = true,
                            label = { Text(stringResource(R.string.net_dns_hostname_label)) },
                            placeholder = { Text("dns.example.com") },
                        )
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(
                            onClick = {
                                val host = when (selectedDns) {
                                    "@custom" -> customDns
                                    else -> selectedDns
                                }
                                scope.launch {
                                    working = true
                                    val ok = withContext(Dispatchers.IO) { NetworkControlRepository.applyPrivateDns(context, host) }
                                    working = false
                                    notify(if (ok) "Private DNS applied" else "Could not apply Private DNS; check root access and hostname")
                                    refreshStatus(false)
                                }
                            },
                            enabled = !working && (selectedDns != "@custom" || NetworkControlRepository.isValidDnsHost(customDns.trim())),
                        ) { Text(stringResource(R.string.net_apply_dns)) }
                        OutlinedButton(
                            onClick = {
                                scope.launch {
                                    working = true
                                    val ok = withContext(Dispatchers.IO) { NetworkControlRepository.restorePrivateDns(context) }
                                    working = false
                                    notify(if (ok) "Original Private DNS restored" else "Could not restore original Private DNS")
                                    refreshStatus(false)
                                }
                            },
                            enabled = !working,
                        ) { Text(stringResource(R.string.net_restore_original)) }
                    }
                }
            }
        }

        SettingsSubsection(title = stringResource(R.string.net_tcp_section)) {
            Surface(color = MaterialTheme.colorScheme.surfaceContainerHigh, shape = RoundedCornerShape(24.dp)) {
                Column(Modifier.fillMaxWidth().padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(stringResource(R.string.net_tcp_description), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    OutlinedButton(onClick = { tcpMenu = true }, modifier = Modifier.fillMaxWidth(), enabled = !status?.tcpAvailable.isNullOrEmpty()) {
                        Text(selectedTcp.ifBlank { stringResource(R.string.net_no_algorithms) })
                    }
                    DropdownMenu(expanded = tcpMenu, onDismissRequest = { tcpMenu = false }) {
                        status?.tcpAvailable.orEmpty().forEach { algorithm ->
                            DropdownMenuItem(text = { Text(algorithm) }, onClick = { selectedTcp = algorithm; tcpMenu = false })
                        }
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(
                            onClick = {
                                scope.launch {
                                    working = true
                                    val ok = withContext(Dispatchers.IO) { NetworkControlRepository.applyTcpCongestion(context, selectedTcp) }
                                    working = false
                                    notify(if (ok) "TCP congestion control set to $selectedTcp" else "Kernel rejected the selected TCP algorithm")
                                    refreshStatus(false)
                                }
                            },
                            enabled = !working && selectedTcp.isNotBlank() && selectedTcp in status?.tcpAvailable.orEmpty(),
                        ) { Text(stringResource(R.string.net_apply)) }
                        OutlinedButton(
                            onClick = {
                                scope.launch {
                                    working = true
                                    val ok = withContext(Dispatchers.IO) { NetworkControlRepository.restoreTcpCongestion(context) }
                                    working = false
                                    notify(if (ok) "Original TCP algorithm restored" else "Could not restore the original TCP algorithm")
                                    refreshStatus(false)
                                }
                            },
                            enabled = !working,
                        ) { Text(stringResource(R.string.net_restore_original)) }
                    }
                }
            }
        }

        SettingsSubsection(title = stringResource(R.string.net_wifi_backup_section)) {
            Surface(color = MaterialTheme.colorScheme.surfaceContainerHigh, shape = RoundedCornerShape(24.dp)) {
                Column(Modifier.fillMaxWidth().padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(
                        stringResource(R.string.net_wifi_backup_description),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    // Keep both Wi-Fi actions readable on narrow phones. A side-by-side
                    // Row can measure the first button at its full intrinsic width and
                    // squeeze the restore button until its label wraps one character wide.
                    BoxWithConstraints(modifier = Modifier.fillMaxWidth()) {
                        if (maxWidth < 420.dp) {
                            Column(
                                modifier = Modifier.fillMaxWidth(),
                                verticalArrangement = Arrangement.spacedBy(10.dp),
                            ) {
                                Button(
                                    modifier = Modifier.fillMaxWidth(),
                                    onClick = { exportWifiLauncher.launch("hannibomb-wifi-backup.xml") },
                                    enabled = !working,
                                ) {
                                    androidx.compose.material3.Icon(Icons.Outlined.CloudDownload, contentDescription = null)
                                    Spacer(Modifier.width(8.dp))
                                    Text(stringResource(R.string.net_backup_xml), maxLines = 1, softWrap = false)
                                }
                                OutlinedButton(
                                    modifier = Modifier.fillMaxWidth(),
                                    onClick = { importWifiLauncher.launch(arrayOf("text/xml", "application/xml", "text/*", "application/octet-stream")) },
                                    enabled = !working,
                                ) {
                                    androidx.compose.material3.Icon(Icons.Outlined.CloudUpload, contentDescription = null)
                                    Spacer(Modifier.width(8.dp))
                                    Text(stringResource(R.string.net_restore_xml), maxLines = 1, softWrap = false)
                                }
                            }
                        } else {
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                Button(
                                    modifier = Modifier.weight(1f),
                                    onClick = { exportWifiLauncher.launch("hannibomb-wifi-backup.xml") },
                                    enabled = !working,
                                ) {
                                    androidx.compose.material3.Icon(Icons.Outlined.CloudDownload, contentDescription = null)
                                    Spacer(Modifier.width(8.dp))
                                    Text(stringResource(R.string.net_backup_xml), maxLines = 1, softWrap = false)
                                }
                                OutlinedButton(
                                    modifier = Modifier.weight(1f),
                                    onClick = { importWifiLauncher.launch(arrayOf("text/xml", "application/xml", "text/*", "application/octet-stream")) },
                                    enabled = !working,
                                ) {
                                    androidx.compose.material3.Icon(Icons.Outlined.CloudUpload, contentDescription = null)
                                    Spacer(Modifier.width(8.dp))
                                    Text(stringResource(R.string.net_restore_xml), maxLines = 1, softWrap = false)
                                }
                            }
                        }
                    }

                }
            }
        }

        Text(
            stringResource(R.string.net_footer),
            modifier = Modifier.padding(horizontal = 8.dp),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

@Composable
private fun NetworkInfoRow(label: String, value: String) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Text(label, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium)
        Spacer(Modifier.width(12.dp))
        Text(value, color = MaterialTheme.colorScheme.onSurface, fontWeight = FontWeight.SemiBold, style = MaterialTheme.typography.bodyMedium)
    }
}
