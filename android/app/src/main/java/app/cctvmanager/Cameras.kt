package app.cctvmanager

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.Dns
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Videocam
import androidx.compose.material.icons.rounded.Visibility
import androidx.compose.material.icons.rounded.VisibilityOff
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch

/** Finds what is on this Wi-Fi and signs in to it. */
@Composable
fun AddScreen(onBack: () -> Unit) {
    val scope = rememberCoroutineScope()
    var adding by remember { mutableStateOf<Found?>(null) }
    val fresh = Model.found.filter { f -> Model.devices.none { it.ip == f.ip } }
    LaunchedEffect(Model.network) { Model.search() }

    Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding()) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton(onBack) { Icon(Icons.AutoMirrored.Rounded.ArrowBack, "Back") }
            Text("Add a camera", Modifier.weight(1f).padding(start = 4.dp), style = MaterialTheme.typography.titleLarge)
            if (Model.searching) CircularProgressIndicator(Modifier.padding(12.dp).size(22.dp), Accent, 2.5.dp)
            else IconButton({ scope.launch { Model.search() } }) { Icon(Icons.Rounded.Refresh, "Search again", tint = Soft) }
        }
        LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(vertical = 10.dp)) {
            item {
                when {
                    fresh.isNotEmpty() -> Group("Found on this Wi-Fi", Modifier.padding(horizontal = 16.dp)) {
                        fresh.forEach { f ->
                            RowLine(f.label, f.ip, if (f.recorder) Icons.Rounded.Dns else Icons.Rounded.Videocam, Soft, { adding = f }) { Text("Add", color = Accent, style = MaterialTheme.typography.labelLarge) }
                        }
                    }
                    Model.searching -> Empty(Icons.Rounded.Videocam, "Looking for cameras", "This takes a few seconds.")
                    else -> Empty(Icons.Rounded.Videocam, if (Model.devices.isEmpty()) "No cameras found" else "No other cameras here", "Join the same Wi-Fi as your cameras, then search again.", "Search again") { scope.launch { Model.search() } }
                }
                if (fresh.isNotEmpty() && Model.devices.any { it.recorder }) Text("Your recorder already shows its cameras. Add one here only if you want to change its settings.", Modifier.padding(horizontal = 20.dp, vertical = 14.dp), color = Soft, style = MaterialTheme.typography.bodyMedium)
            }
        }
        // Always in the same place, so it does not jump away from a finger while the list changes.
        TextButton({ adding = Found("", "", "", "") }, Modifier.padding(horizontal = 10.dp, vertical = 6.dp)) { Icon(Icons.Rounded.Add, null, Modifier.size(20.dp)); Text("  Type the address myself") }
    }
    adding?.let { f -> SignIn(f.ip, f.xaddr, if (f.ip.isEmpty()) "" else f.label, fresh.filter { it != f }, null) { adding = null } }
}

@Composable
fun SignIn(ip: String, xaddr: String, model: String, others: List<Found>, old: Device?, onDone: () -> Unit) {
    if (old != null && Model.refused[old.id] == "changed") return Ask("Is this still ${old.name}?",
        "Its digital ID is not the one from your first sign-in, so the app has not sent your password. This is normal after an update, a reset or a replacement. If none of that happened, choose Cancel and check your network.",
        "Yes, it is mine", danger = true, onNo = onDone) { Model.scope.launch { Model.accept(old) }; onDone() }
    var busy by remember { mutableStateOf(false) }
    ModalBottomSheet({ if (!busy) onDone() }, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = Card) {
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).imePadding().navigationBarsPadding().padding(horizontal = 22.dp).padding(bottom = 18.dp), Arrangement.spacedBy(12.dp)) {
            Text(if (old != null) "Sign in to ${old.name}" else if (model.isEmpty()) "Add a camera" else "Add $model", style = MaterialTheme.typography.titleLarge)
            LoginForm(ip, xaddr, model, others, old, { busy = it }, onDone)
        }
    }
}

/** Asks for a login. The password goes only to the camera, and is kept locked on this phone. */
@Composable
fun LoginForm(ip: String, xaddr: String, model: String, others: List<Found>, old: Device?, onBusy: (Boolean) -> Unit = {}, onDone: () -> Unit) {
    var address by remember { mutableStateOf(ip) }
    var user by remember { mutableStateOf(old?.user ?: "admin") }
    var pass by remember { mutableStateOf("") }
    var show by remember { mutableStateOf(false) }
    var all by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<String?>(null) }
    var wrong by remember { mutableIntStateOf(0) }

    fun go() {
        if (busy || pass.isEmpty() || user.isBlank() || address.isBlank()) return
        busy = true
        onBusy(true)
        problem = null
        // Not tied to this sheet, so closing it does not stop the other cameras halfway.
        Model.scope.launch {
            try {
                Model.signIn(address.trim(), xaddr, user.trim(), pass, old)
                // One try each. More could lock a camera.
                val bad = if (all) others.filter { f -> runCatching { Model.signIn(f.ip, f.xaddr, user.trim(), pass) }.isFailure } else emptyList()
                Model.message = if (old != null) "Signed in" else if (bad.isEmpty()) if (all) "All added" else "Added" else "Added. ${bad.size} need another password."
                onDone()
            } catch (e: Exception) {
                Model.note("sign in to $model: ${e.message}")
                if ((e as? CoreError)?.kind == "login") wrong++
                problem = plain(e) + if (wrong >= 2) " Please stop and check it first. Most devices lock themselves for about half an hour after a few wrong tries." else ""
            }
            busy = false
            onBusy(false)
        }
    }
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        if (ip.isEmpty()) OutlinedTextField(address, { address = it }, Modifier.fillMaxWidth(), label = { Text("Address, like 192.168.0.100") }, singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, imeAction = ImeAction.Next))
        OutlinedTextField(user, { user = it }, Modifier.fillMaxWidth(), label = { Text("User name") }, singleLine = true, keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, imeAction = ImeAction.Next))
        OutlinedTextField(pass, { pass = it }, Modifier.fillMaxWidth(), label = { Text(if (old?.recorder == true || Found("", "", model, "").recorder) "Recorder password" else if (ip.isEmpty()) "Password" else "Camera password") }, singleLine = true,
            visualTransformation = if (show) VisualTransformation.None else PasswordVisualTransformation(),
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, imeAction = ImeAction.Done), keyboardActions = KeyboardActions(onDone = { go() }),
            trailingIcon = { IconButton({ show = !show }) { Icon(if (show) Icons.Rounded.VisibilityOff else Icons.Rounded.Visibility, if (show) "Hide password" else "Show password", tint = Soft) } })
        if (others.isNotEmpty() && old == null) Row(verticalAlignment = Alignment.CenterVertically) {
            Checkbox(all, { all = it })
            Text(if (others.size == 1) "Use this login for the other device too" else "Use this login for the other ${others.size} devices too", style = MaterialTheme.typography.bodyMedium)
        }
        problem?.let { Note(it, color = Bad) }
        Spacer(Modifier.height(2.dp))
        Big(if (busy) "Connecting" else if (old != null) "Sign in" else "Add", Modifier.fillMaxWidth(), pass.isNotEmpty() && user.isNotBlank() && address.isNotBlank(), busy) { go() }
    }
}
