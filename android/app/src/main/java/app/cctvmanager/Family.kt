package app.cctvmanager

import android.app.Activity
import android.app.KeyguardManager
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.hardware.biometrics.BiometricManager.Authenticators
import android.hardware.biometrics.BiometricPrompt
import android.os.Build
import android.os.CancellationSignal
import android.os.PersistableBundle
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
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
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Group
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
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
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

private data class Member(val user: String, val name: String, val owner: Boolean, val invited: Person?)
data class Account(val user: String, val memo: String, val owner: Boolean)

/** The recorder keeps the accounts. The phone keeps a copy, so that the page is there at once. */
object People {
    private val all = mutableStateMapOf<String, List<Account>>()
    private val busy = ConcurrentHashMap<String, Mutex>()

    /** Nothing until the recorder has answered once. */
    fun of(d: Device): List<Account>? = all[d.id]

    private fun file(d: Device) = Model.cache("${d.id}-people.json")

    private fun set(d: Device, l: List<Account>) {
        if (Model.devices.any { it.id == d.id }) all[d.id] = l
    }

    suspend fun refresh(d: Device) = busy.getOrPut(d.id) { Mutex() }.withLock {
        if (all[d.id] == null) withContext(Dispatchers.IO) {
            runCatching { JSONObject(file(d).readText()).getJSONArray("accounts").objects().map { Account(it.getString("user"), it.getString("memo"), it.getBoolean("owner")) } }.getOrNull()
        }?.let { set(d, it) }
        val list = (Model.ask(d, "members") as JSONArray).objects().map { Account(it.getString("name"), it.getString("memo"), it.getBoolean("admin")) }
        set(d, list)
        withContext(Dispatchers.IO) {
            runCatching { file(d).writeText(JSONObject().put("accounts", JSONArray(list.map { JSONObject().put("user", it.user).put("memo", it.memo).put("owner", it.owner) })).toString()) }
        }
    }
}

private fun members(d: Device, accounts: List<Account>) = accounts.map { a ->
    val p = Model.people.firstOrNull { it.device == d.id && it.user == a.user }
    val me = Model.myName.takeIf { a.user == d.user && it.isNotBlank() }
    Member(a.user, me ?: p?.name ?: a.memo.takeIf { a.user.startsWith("cm_") && it.isNotBlank() } ?: a.user, a.owner, p)
}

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
    var problem by remember { mutableStateOf<String?>(null) }
    var loading by remember { mutableStateOf(false) }
    var inviting by remember { mutableStateOf(false) }
    var open by remember { mutableStateOf<Member?>(null) }
    val near = Model.near[d.id] == true
    LaunchedEffect(d.id, d.pass, round, Model.network) {
        loading = true
        try { People.refresh(d); problem = null } catch (e: Exception) { problem = plain(e) }
        loading = false
    }
    val accounts = People.of(d)
    val members = members(d, accounts.orEmpty())
    LazyColumn(Modifier.fillMaxSize().statusBarsPadding(), contentPadding = PaddingValues(bottom = 24.dp)) {
        item {
            Title("Family") {
                if (loading) CircularProgressIndicator(Modifier.padding(12.dp).size(22.dp), Accent, 2.5.dp) else IconButton({ round++ }) { Icon(Icons.Rounded.Refresh, "Refresh", tint = Soft) }
            }
        }
        problem?.let { item { Note(it, Modifier.padding(horizontal = 16.dp).padding(bottom = 16.dp), Bad) } }
        if (accounts == null && loading) item {
            Group(modifier = Modifier.padding(horizontal = 16.dp)) { repeat(2) { Box(Modifier.padding(16.dp).fillMaxWidth().height(44.dp).clip(RoundedCornerShape(12.dp)).background(Raised).shimmer()) } }
        }
        if (accounts != null) {
            val guests = members.filter { !it.owner }
            item {
                Group(modifier = Modifier.padding(horizontal = 16.dp)) {
                    (members.filter { it.owner } + guests).forEach { m -> PersonRow(m) { open = m } }
                }
            }
            item {
                Column(Modifier.padding(16.dp), Arrangement.spacedBy(10.dp)) {
                    Big("Invite someone", Modifier.fillMaxWidth(), near) { inviting = true }
                    if (!near) Text("You can invite people when you are on the home Wi-Fi.", color = Soft, style = MaterialTheme.typography.bodyMedium)
                    else if (guests.isEmpty()) Text("Each person gets a login of their own. It can watch, but not change anything, and you can take it back at any time.", color = Soft, style = MaterialTheme.typography.bodyMedium)
                }
            }
        }
    }
    if (inviting) InviteSheet(d, null) { inviting = false; round++ }
    open?.let { m -> MemberSheet(d, m, near) { open = null; round++ } }
}

private fun color(user: String, owner: Boolean) = if (owner) SHADES[0] else SHADES[1 + Math.floorMod(user.hashCode(), SHADES.size - 1)]

@Composable
private fun PersonRow(m: Member, onClick: () -> Unit) = Row(Modifier.fillMaxWidth().clickable(onClick = onClick).heightIn(min = 68.dp).padding(horizontal = 16.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
    Avatar(m.name, color(m.user, m.owner))
    Column(Modifier.weight(1f).padding(start = 14.dp)) {
        Text(if (m.owner) "${m.name} (owner)" else m.name, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(if (m.owner) "Can change everything" else "Can only watch", color = Soft, style = MaterialTheme.typography.bodyMedium)
    }
}

@Composable
private fun MemberSheet(d: Device, m: Member, near: Boolean, onDone: () -> Unit) {
    val scope = rememberCoroutineScope()
    var again by remember { mutableStateOf(false) }
    var ask by remember { mutableStateOf(false) }
    if (again && m.invited != null) return InviteSheet(d, m.invited, onDone)
    ModalBottomSheet(onDone, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = Card) {
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).navigationBarsPadding().padding(horizontal = 22.dp).padding(bottom = 18.dp), Arrangement.spacedBy(10.dp)) {
            Text(m.name, style = MaterialTheme.typography.titleLarge)
            Text(if (m.owner) "Can watch and change everything" else "Can only watch", color = Soft)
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
    // While it works, the sheet stays: the invite is shown here.
    val sheet = rememberModalBottomSheetState(skipPartiallyExpanded = true, confirmValueChange = { it != SheetValue.Hidden || !busy })
    ModalBottomSheet({ if (busy) scope.launch { sheet.show() } else onDone() }, sheetState = sheet, containerColor = Card) {
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).imePadding().navigationBarsPadding().padding(horizontal = 22.dp).padding(bottom = 18.dp), Arrangement.spacedBy(14.dp), Alignment.CenterHorizontally) {
            val p = person
            if (p == null) {
                Text("Invite someone", Modifier.fillMaxWidth(), style = MaterialTheme.typography.titleLarge)
                Text("They can watch live and old video. They cannot change or delete anything.\n\nIt works on your home Wi-Fi. From anywhere else, their phone needs a VPN to your home.", Modifier.fillMaxWidth(), color = Soft)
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
                        Text("${code.take(4)} ${code.drop(4)}", style = MaterialTheme.typography.headlineMedium.copy(letterSpacing = 3.sp))
                        Text("${p.name} needs this code too. Send it another way than the link, such as in an SMS or a call.", color = Soft, style = MaterialTheme.typography.bodyMedium, textAlign = TextAlign.Center)
                    }
                    Big("Send the link", Modifier.fillMaxWidth()) {
                        context.open(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, "Watch our cameras with CCTV Manager. This invite is only for ${p.name}. I will send you the code another way. Open this link:\n$link"), "Send the invite"))
                    }
                    var copied by remember { mutableStateOf(false) }
                    if (copied) LaunchedEffect(Unit) { delay(2500); copied = false }
                    Big(if (copied) "Copied" else "Copy the code", Modifier.fillMaxWidth(), quiet = true) {
                        val clip = ClipData.newPlainText("Code", code)
                        // Android then hides it in the little preview of the clipboard.
                        clip.description.extras = PersistableBundle().apply { putBoolean("android.content.extra.IS_SENSITIVE", true) }
                        context.getSystemService(ClipboardManager::class.java).setPrimaryClip(clip)
                        copied = true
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
    val q = remember(text) { runCatching { Core.now("qr", "text" to text) as JSONObject }.getOrNull() } ?: return Note("This invite is too long for a QR code. Send the link instead.")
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
        if (on || a.getSystemService(KeyguardManager::class.java).isDeviceSecure) unlock(a) { Model.locked = on; Model.save() }
        if (!on && !a.getSystemService(KeyguardManager::class.java).isDeviceSecure) { Model.locked = false; Model.save() }
    }
    if (Model.devices.isNotEmpty()) Group("Security") {
        SwitchLine("Lock this app", "Asks for your fingerprint, face or screen lock", Icons.Rounded.Lock, Model.locked) { set(it) }
    }
}

@Composable
fun LockScreen(onOpen: () -> Unit) {
    val a = LocalActivity.current ?: return
    // Without a screen lock on the phone nobody could ever open the app again.
    fun go() = if (a.getSystemService(KeyguardManager::class.java).isDeviceSecure) unlock(a, onOpen) else { Model.locked = false; Model.save(); Model.message = "The app lock is off now, because your phone has no screen lock."; onOpen() }
    LaunchedEffect(Unit) { go() }
    Column(Modifier.fillMaxSize(), Arrangement.Center, Alignment.CenterHorizontally) {
        Icon(Icons.Rounded.Lock, null, Modifier.size(44.dp), Accent)
        Spacer(Modifier.height(18.dp))
        Text("CCTV Manager is locked", style = MaterialTheme.typography.titleLarge)
        Spacer(Modifier.height(24.dp))
        Big("Unlock") { go() }
    }
}
