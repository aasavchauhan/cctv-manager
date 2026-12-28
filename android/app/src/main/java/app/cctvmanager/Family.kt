package app.cctvmanager

import android.app.Activity
import android.app.KeyguardManager
import android.content.Intent
import android.hardware.biometrics.BiometricManager.Authenticators
import android.hardware.biometrics.BiometricPrompt
import android.os.Build
import android.os.CancellationSignal
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.clickable
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Group
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.PersonAdd
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.time.LocalDate
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject

private data class Member(val user: String, val name: String, val owner: Boolean, val online: Boolean?, val invited: Person?)
private data class Visit(val user: String, val time: String)
private data class Everyone(val members: List<Member>, val visits: List<Visit>?)

/** "today 21:14". The recorder writes its own local time. */
private fun ago(time: String): String {
    val day = runCatching { LocalDate.parse(time.take(10)) }.getOrNull() ?: return time
    if (time.length < 16) return time
    val clock = time.substring(11, 16)
    return when (day) {
        LocalDate.now() -> "today $clock"
        LocalDate.now().minusDays(1) -> "yesterday $clock"
        else -> day.format(DateTimeFormatter.ofPattern("d MMM", Locale.getDefault())) + " $clock"
    }
}

private suspend fun everyone(d: Device): Everyone = coroutineScope {
    val visits = async {
        try {
            (Model.ask(d, "logins", "from" to "${LocalDate.now().minusDays(30)} 00:00:00", "to" to "${LocalDate.now().plusDays(1)} 00:00:00") as JSONArray).objects().map { Visit(it.getString("user"), it.getString("time")) }
        } catch (e: Exception) { plain(e); null }
    }
    val members = (Model.ask(d, "members") as JSONArray).objects().map { m ->
        val user = m.getString("name")
        val p = Model.people.firstOrNull { it.device == d.id && it.user == user }
        val owner = m.getBoolean("admin")
        val me = Model.myName.takeIf { user == d.user && it.isNotBlank() }
        Member(user, me ?: p?.name ?: m.getString("memo").takeIf { user.startsWith("cm_") && it.isNotBlank() } ?: user, owner, if (m.isNull("online")) null else m.getBoolean("online"), p)
    }
    Everyone(members, visits.await())
}

/** For the home page: who else watched last. */
suspend fun lastVisitor(d: Device): String? = try {
    val e = everyone(d)
    e.visits?.firstOrNull { v -> v.user != d.user && e.members.any { it.user == v.user } }?.let { v -> "${e.members.first { it.user == v.user }.name} watched ${ago(v.time)}" }
} catch (e: Exception) { plain(e); null }

@Composable
fun FamilyScreen(onAdd: () -> Unit) {
    val d = Model.devices.firstOrNull { it.recorder && !it.guest }
    if (d == null) Column(Modifier.fillMaxSize().statusBarsPadding()) {
        Title("Family")
        if (Model.devices.any { it.guest }) Empty(Icons.Rounded.Group, "Shared with you", "Only the owner of the recorder can invite people.")
        else Empty(Icons.Rounded.Group, "Share with your family", "Add your recorder first. Then everyone gets a login of their own that can only watch.", "Find my recorder", onAdd)
    } else Family(d)
}

@Composable
private fun Family(d: Device) {
    var round by remember { mutableIntStateOf(0) }
    var all by remember { mutableStateOf<Everyone?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    var loading by remember { mutableStateOf(false) }
    var inviting by remember { mutableStateOf(false) }
    var open by remember { mutableStateOf<Member?>(null) }
    val near = Model.near[d.id] == true
    LaunchedEffect(d.id, d.pass, round, Model.network) {
        loading = true
        try { all = everyone(d); problem = null } catch (e: Exception) { problem = plain(e) }
        loading = false
    }
    val e = all
    LazyColumn(Modifier.fillMaxSize().statusBarsPadding(), contentPadding = PaddingValues(bottom = 24.dp)) {
        item {
            Title("Family") {
                if (loading) CircularProgressIndicator(Modifier.padding(12.dp).size(22.dp), Accent, 2.5.dp) else IconButton({ round++ }) { Icon(Icons.Rounded.Refresh, "Refresh", tint = Soft) }
            }
        }
        problem?.let { item { Note(it, Modifier.padding(horizontal = 16.dp).padding(bottom = 16.dp), Bad) } }
        if (e != null) {
            val guests = e.members.filter { !it.owner }
            item {
                Group(modifier = Modifier.padding(horizontal = 16.dp)) {
                    (e.members.filter { it.owner } + guests).forEach { m ->
                        val last = e.visits?.firstOrNull { it.user == m.user }
                        PersonRow(m, when {
                            m.online == true -> "Watching now"
                            last != null -> "Last seen ${ago(last.time)}"
                            e.visits == null -> if (m.owner) "Owner" else "Can watch"
                            m.invited != null -> "Has not joined yet"
                            else -> "Not seen in the last 30 days"
                        }) { open = m }
                    }
                }
            }
            item {
                Column(Modifier.padding(16.dp), Arrangement.spacedBy(10.dp)) {
                    Big("Invite someone", Modifier.fillMaxWidth(), near) { inviting = true }
                    if (!near) Text("You can invite people when you are on the home Wi-Fi.", color = Soft, style = MaterialTheme.typography.bodyMedium)
                    else if (guests.isEmpty()) Text("Each person gets a login of their own. It can watch, but not change anything, and you can take it back at any time.", color = Soft, style = MaterialTheme.typography.bodyMedium)
                }
            }
            if (e.visits == null) item { Text("This recorder does not share its login history.", Modifier.padding(horizontal = 20.dp), color = Soft, style = MaterialTheme.typography.bodyMedium) }
            else if (e.visits.isNotEmpty()) {
                item { Text("Activity in the last 30 days", Modifier.padding(start = 20.dp, top = 10.dp, bottom = 4.dp), color = Soft, style = MaterialTheme.typography.labelMedium) }
                items(e.visits.take(60)) { v ->
                    val m = e.members.firstOrNull { it.user == v.user }
                    Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 9.dp), verticalAlignment = Alignment.CenterVertically) {
                        Box(Modifier.size(9.dp).clip(CircleShape).background(color(v.user, m?.owner == true)))
                        Text(m?.name ?: "${v.user} (removed)", Modifier.weight(1f).padding(start = 14.dp), maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text(ago(v.time), color = Soft, style = MaterialTheme.typography.bodyMedium)
                    }
                }
            }
        }
    }
    if (inviting) InviteSheet(d, null) { inviting = false; round++ }
    open?.let { m -> MemberSheet(d, m, all?.visits.orEmpty().filter { it.user == m.user }, near) { open = null; round++ } }
}

private fun color(user: String, owner: Boolean) = if (owner) SHADES[0] else SHADES[1 + Math.floorMod(user.hashCode(), SHADES.size - 1)]

@Composable
private fun PersonRow(m: Member, state: String, onClick: () -> Unit) = Row(Modifier.fillMaxWidth().clickable(onClick = onClick).heightIn(min = 68.dp).padding(horizontal = 16.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
    Avatar(m.name, color(m.user, m.owner))
    Column(Modifier.weight(1f).padding(start = 14.dp)) {
        Text(if (m.owner) "${m.name} (owner)" else m.name, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(state, color = if (m.online == true) Good else Soft, style = MaterialTheme.typography.bodyMedium)
    }
    if (m.online == true) Box(Modifier.size(10.dp).clip(CircleShape).background(Good))
}

@Composable
private fun MemberSheet(d: Device, m: Member, visits: List<Visit>, near: Boolean, onDone: () -> Unit) {
    val scope = rememberCoroutineScope()
    var again by remember { mutableStateOf(false) }
    var ask by remember { mutableStateOf(false) }
    if (again && m.invited != null) return InviteSheet(d, m.invited, onDone)
    ModalBottomSheet(onDone, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = Card) {
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).navigationBarsPadding().padding(horizontal = 22.dp).padding(bottom = 18.dp), Arrangement.spacedBy(10.dp)) {
            Text(m.name, style = MaterialTheme.typography.titleLarge)
            Text(if (m.owner) "Can watch and change everything" else "Can only watch", color = Soft)
            Spacer(Modifier.height(4.dp))
            if (visits.isEmpty()) Text("No visits in the last 30 days")
            visits.take(12).forEach { Text(ago(it.time).replaceFirstChar { c -> c.uppercase() }) }
            if (visits.size > 12) Text("and ${visits.size - 12} more", color = Soft)
            Spacer(Modifier.height(8.dp))
            if (m.invited != null) Big("Show the invite again", Modifier.fillMaxWidth(), quiet = true) { again = true }
            if (!m.owner) Big("Remove", Modifier.fillMaxWidth(), near, quiet = true) { ask = true }
            if (!m.owner && !near) Text("You can remove people when you are on the home Wi-Fi.", color = Soft, style = MaterialTheme.typography.bodyMedium)
        }
    }
    if (ask) Ask("Remove ${m.name}?", "Their login stops working. You can invite them again later.", "Remove", true, { ask = false }) {
        scope.launch {
            Model.message = try { Model.uninvite(d, m.user); "${m.name} was removed" } catch (e: Exception) { plain(e) }
            onDone()
        }
    }
}

@Composable
private fun InviteSheet(d: Device, old: Person?, onDone: () -> Unit) {
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    var name by remember { mutableStateOf("") }
    var person by remember { mutableStateOf(old) }
    var busy by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<String?>(null) }
    ModalBottomSheet({ if (!busy) onDone() }, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = Card) {
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).imePadding().navigationBarsPadding().padding(horizontal = 22.dp).padding(bottom = 18.dp), Arrangement.spacedBy(14.dp), Alignment.CenterHorizontally) {
            val p = person
            if (p == null) {
                Text("Invite someone", Modifier.fillMaxWidth(), style = MaterialTheme.typography.titleLarge)
                Text("They can watch live and old video. They cannot change or delete anything.", Modifier.fillMaxWidth(), color = Soft)
                OutlinedTextField(name, { name = it.take(30) }, Modifier.fillMaxWidth(), label = { Text("Name, like Mom") }, singleLine = true)
                problem?.let { Note(it, color = Bad) }
                Big(if (busy) "Making the invite" else "Make the invite", Modifier.fillMaxWidth(), name.isNotBlank(), busy) {
                    busy = true
                    problem = null
                    scope.launch {
                        try { person = Model.invite(d, name.trim()) } catch (e: Exception) { problem = if ((e as? CoreError)?.kind == "unsupported") "This recorder does not let the app add people." else plain(e) }
                        busy = false
                    }
                }
            } else {
                var made by remember(p) { mutableStateOf<Result<Pair<String, String>>?>(null) }
                LaunchedEffect(p) { made = runCatching { Model.link(d, p) } }
                Text("Invite for ${p.name}", style = MaterialTheme.typography.titleLarge)
                val ready = made?.getOrNull()
                if (made == null) CircularProgressIndicator(Modifier.padding(40.dp).size(28.dp), Accent, 2.5.dp)
                else if (ready == null) Note("This invite cannot be shown any more. Remove ${p.name} and invite them again.", color = Bad)
                else {
                    val (link, code) = ready
                    Qr(link)
                    Text("Let ${p.name} point their phone's camera at this picture, or send the link.", color = Soft, textAlign = TextAlign.Center)
                    Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(Raised).padding(14.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                        Text("${code.take(3)} ${code.drop(3)}", style = MaterialTheme.typography.headlineMedium.copy(letterSpacing = 3.sp))
                        Text("Tell ${p.name} this code yourself. The invite opens only with it.", color = Soft, style = MaterialTheme.typography.bodyMedium, textAlign = TextAlign.Center)
                    }
                    Big("Send the link", Modifier.fillMaxWidth()) {
                        context.open(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, "Watch our cameras with CCTV Manager. This invite is only for ${p.name}. Ask me for the code:\n$link"), "Send the invite"))
                    }
                    Note("Whoever has the link and the code can watch until you remove ${p.name} here.", icon = Icons.Rounded.Lock)
                }
                Big("Done", Modifier.fillMaxWidth(), quiet = true, onClick = onDone)
            }
        }
    }
}

@Composable
private fun Qr(text: String) {
    val q = remember(text) { Core.now("qr", "text" to text) as JSONObject }
    val n = q.getInt("size")
    val dots = q.getString("dots")
    Box(Modifier.size(264.dp).clip(RoundedCornerShape(16.dp)).background(Color.White).padding(18.dp).semantics { contentDescription = "QR code with the invite" }) {
        Canvas(Modifier.fillMaxSize()) {
            val s = size.width / n
            for (i in dots.indices) if (dots[i] == '1') drawRect(Color.Black, Offset(i % n * s, i / n * s), Size(s + .6f, s + .6f))
        }
    }
}

// ---- lock ----

private fun unlock(a: Activity, onOk: () -> Unit) {
    val b = BiometricPrompt.Builder(a).setTitle("Open CCTV Manager")
    if (Build.VERSION.SDK_INT >= 30) b.setAllowedAuthenticators(Authenticators.BIOMETRIC_WEAK or Authenticators.DEVICE_CREDENTIAL)
    else @Suppress("DEPRECATION") b.setDeviceCredentialAllowed(true)
    runCatching { b.build().authenticate(CancellationSignal(), a.mainExecutor, object : BiometricPrompt.AuthenticationCallback() {
        override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) = onOk()
    }) }.onFailure { Model.note("unlock: $it") }
}

@Composable
fun LockRow() {
    val a = LocalActivity.current ?: return
    fun set(on: Boolean) {
        if (on && !a.getSystemService(KeyguardManager::class.java).isDeviceSecure) { Model.message = "Set a screen lock on your phone first."; return }
        unlock(a) { Model.locked = on; Model.save() }
        if (!on && !a.getSystemService(KeyguardManager::class.java).isDeviceSecure) { Model.locked = false; Model.save() }
    }
    if (Model.devices.isNotEmpty()) Group("Security") {
        RowLine("Lock this app", "Asks for your fingerprint, face or screen lock", Icons.Rounded.Lock, onClick = { set(!Model.locked) }) { Switch(Model.locked, { set(it) }) }
    }
}

@Composable
fun LockScreen(onOpen: () -> Unit) {
    val a = LocalActivity.current ?: return
    // Without a screen lock on the phone nobody could ever open the app again.
    fun go() = if (a.getSystemService(KeyguardManager::class.java).isDeviceSecure) unlock(a, onOpen) else { Model.locked = false; Model.save(); onOpen() }
    LaunchedEffect(Unit) { go() }
    Column(Modifier.fillMaxSize(), Arrangement.Center, Alignment.CenterHorizontally) {
        Icon(Icons.Rounded.Lock, null, Modifier.size(44.dp), Accent)
        Spacer(Modifier.height(18.dp))
        Text("CCTV Manager is locked", style = MaterialTheme.typography.titleLarge)
        Spacer(Modifier.height(24.dp))
        Big("Unlock") { go() }
    }
}
