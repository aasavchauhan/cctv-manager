package app.cctvmanager

import android.content.Intent
import android.provider.Settings
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.rounded.Dns
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.MoneyOff
import androidx.compose.material.icons.rounded.Videocam
import androidx.compose.material.icons.rounded.VpnKey
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch

private const val HELLO = 0
private const val FIND = 1
private const val PASSWORD = 2
private const val READY = 3
private const val INVITED = 4

/** The first minutes with the app: find the recorder, type one password, watch. */
@Composable
fun Welcome(step: Int, onStep: (Int) -> Unit, onFamily: () -> Unit, onHelp: () -> Unit, onDone: () -> Unit) {
    var chosen by remember { mutableStateOf(Found("", "", "", "")) }
    fun back() = onStep(if (step == PASSWORD) FIND else HELLO)
    BackHandler(step in listOf(FIND, PASSWORD, INVITED)) { back() }

    Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding().imePadding()) {
        Row(Modifier.fillMaxWidth().height(56.dp).padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            if (step in listOf(FIND, PASSWORD, INVITED)) IconButton(::back) { Icon(Icons.AutoMirrored.Rounded.ArrowBack, "Back") }
            Spacer(Modifier.weight(1f))
            if (step in FIND..READY) Row(Modifier.padding(end = 20.dp), Arrangement.spacedBy(6.dp)) {
                for (i in FIND..READY) Box(Modifier.width(animateDpAsState(if (i == step) 28.dp else 10.dp, label = "step").value).height(6.dp).clip(RoundedCornerShape(3.dp)).background(if (i <= step) Amber else Line))
            }
        }
        AnimatedContent(step, Modifier.weight(1f), { val way = if (targetState > initialState) 1 else -1; (slideInHorizontally(tween(Motion.NORMAL)) { way * it / 6 } + fadeIn(tween(Motion.NORMAL))) togetherWith fadeOut(tween(Motion.FAST)) }, label = "step") { s ->
            when (s) {
                HELLO -> Hello({ onStep(FIND) }, { onStep(INVITED) })
                FIND -> Find(onHelp) { chosen = it; onStep(PASSWORD) }
                PASSWORD -> Password(chosen) { onStep(READY) }
                READY -> Ready(onFamily, onDone)
                else -> Step("Join with an invite", "Tap the link you got, or point your phone's camera at the QR code. You can also paste the link here.", buttons = {}) { PasteInvite { Model.invite = it } }
            }
        }
    }
}

/** Text that scrolls when the phone is small, and buttons that always stay in reach. */
@Composable
private fun Step(title: String, text: String, buttons: @Composable ColumnScope.() -> Unit, content: @Composable ColumnScope.() -> Unit) = Column(Modifier.fillMaxSize().padding(horizontal = 24.dp)) {
    Column(Modifier.weight(1f).verticalScroll(rememberScrollState())) {
        Spacer(Modifier.height(8.dp))
        Text(title, style = MaterialTheme.typography.headlineMedium)
        Spacer(Modifier.height(10.dp))
        Text(text, color = Soft, style = MaterialTheme.typography.bodyLarge)
        Spacer(Modifier.height(24.dp))
        content()
    }
    Column(Modifier.fillMaxWidth().padding(vertical = 14.dp), Arrangement.spacedBy(8.dp), content = buttons)
}

/** The camera from the icon. While the app searches, it looks around and sends out rings. */
@Composable
private fun Lens(moving: Boolean, modifier: Modifier = Modifier) {
    val t by rememberInfiniteTransition(label = "rings").animateFloat(0f, 1f, infiniteRepeatable(tween(5200, easing = LinearEasing)), label = "rings")
    val (back, ink) = listOf(Back, Ink)
    Canvas(modifier) {
        val r = size.minDimension / 2
        for (i in 0..2) {
            val k = if (moving) (t * 2 + i / 3f) % 1f else (i + 1) / 3f
            drawCircle(Amber.copy(alpha = (1 - k) * .4f), r * (.5f + .5f * k), style = Stroke(1.5.dp.toPx()))
        }
        drawCircle(back, r * .5f)
        val u = r / 62f // the icon is drawn on a grid of 108
        val mid = center - Offset(0f, u)
        fun at(x: Float, y: Float) = mid + Offset((x - 54) * u, (y - 51.2f) * u)
        drawRoundRect(ink, at(31f, 36f), Size(46 * u, 8.5f * u), CornerRadius(4.25f * u))
        drawArc(ink, 0f, 180f, true, at(35f, 28.5f), Size(38 * u, 38 * u))
        val look = if (moving) kotlin.math.sin(t * 2 * Math.PI).toFloat() * 6.5f else 0f
        drawCircle(Amber, 7.2f * u, at(54 + look, 55f))
        drawCircle(ink, 3.3f * u, at(54 + look * 1.12f, 55f))
        drawCircle(Color.White, 1.1f * u, at(55.4f + look * 1.12f, 53.6f))
    }
}

@Composable
private fun Hello(onStart: () -> Unit, onInvite: () -> Unit) = Column(Modifier.fillMaxSize().padding(horizontal = 24.dp)) {
    Column(Modifier.weight(1f).verticalScroll(rememberScrollState()), horizontalAlignment = Alignment.CenterHorizontally) {
        Lens(true, Modifier.padding(vertical = 12.dp).size(230.dp))
        Text("Your cameras.\nOnly yours.", style = MaterialTheme.typography.headlineMedium.copy(fontSize = MaterialTheme.typography.headlineMedium.fontSize * 1.2f, lineHeight = MaterialTheme.typography.headlineMedium.lineHeight * 1.2f), textAlign = TextAlign.Center)
        Spacer(Modifier.height(26.dp))
        Column(verticalArrangement = Arrangement.spacedBy(18.dp)) {
            Point(Icons.Rounded.VpnKey, "One password", "Sign in to your recorder once and see every camera.")
            Point(Icons.Rounded.Lock, "Private", "No cloud. Your password stays on this phone.")
            Point(Icons.Rounded.MoneyOff, "Free", "No ads, no subscription. Anyone can check how it is made.")
        }
        Spacer(Modifier.height(20.dp))
    }
    Column(Modifier.padding(vertical = 14.dp), Arrangement.spacedBy(8.dp)) {
        Big("Set up my cameras", Modifier.fillMaxWidth(), onClick = onStart)
        Big("I have an invite", Modifier.fillMaxWidth(), quiet = true, onClick = onInvite)
    }
}

@Composable
private fun Point(icon: ImageVector, title: String, text: String) = Row(Modifier.fillMaxWidth()) {
    Icon(icon, null, Modifier.padding(top = 2.dp).size(24.dp), Accent)
    Spacer(Modifier.width(16.dp))
    Column { Text(title, style = MaterialTheme.typography.titleMedium); Text(text, color = Soft, style = MaterialTheme.typography.bodyMedium) }
}

@Composable
private fun Find(onHelp: () -> Unit, onChoose: (Found) -> Unit) {
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    var cameras by remember { mutableStateOf(false) }
    LaunchedEffect(Model.network) { Model.search() }
    val recorders = Model.found.filter { it.recorder }
    val single = Model.found.filter { !it.recorder }
    val searching = Model.searching && Model.found.isEmpty()
    Step(
        when { searching -> "Looking for your cameras"; recorders.isNotEmpty() -> "Found your recorder"; single.isNotEmpty() -> "Found your cameras"; !Model.onWifi && !Model.onVpn -> "Join your Wi-Fi first"; else -> "Nothing found yet" },
        when {
            searching -> "This takes a few seconds. Your phone must be on the same Wi-Fi as the cameras."
            recorders.isNotEmpty() -> "The recorder is the box that all your cameras are connected to. Sign in to it, and you have them all."
            single.isNotEmpty() -> "Choose one to sign in. You can use the same login for the others."
            !Model.onWifi && !Model.onVpn -> "Your phone is not on Wi-Fi right now. Join the one that your cameras use."
            Model.onVpn -> "A VPN is on, and it can hide your cameras. Turn it off for now and search again, or type the address."
            else -> "Is your phone on the same Wi-Fi as the cameras? Is the recorder switched on?"
        },
        buttons = {
            if (!searching && Model.found.isEmpty()) {
                Big("Search again", Modifier.fillMaxWidth(), busy = Model.searching) { scope.launch { Model.search() } }
                Big("Open Wi-Fi settings", Modifier.fillMaxWidth(), quiet = true) { context.open(Intent(Settings.ACTION_WIFI_SETTINGS)) }
            }
            Row(Modifier.fillMaxWidth(), Arrangement.SpaceEvenly) {
                TextButton(onHelp) { Text("Help") }
                TextButton({ onChoose(Found("", "", "", "")) }) { Text("Type the address") }
            }
        },
    ) {
        if (Model.found.isEmpty()) Lens(Model.searching, Modifier.align(Alignment.CenterHorizontally).padding(top = 10.dp).size(240.dp))
        if (recorders.isNotEmpty()) Group { recorders.forEach { Device(it, onChoose) } }
        if (single.isNotEmpty() && (recorders.isEmpty() || cameras)) { if (recorders.isNotEmpty()) Spacer(Modifier.height(16.dp)); Group { single.forEach { Device(it, onChoose) } } }
        else if (single.isNotEmpty()) TextButton({ cameras = true }, Modifier.padding(top = 8.dp)) { Text("Use a single camera instead", color = Soft) }
    }
}

@Composable
private fun Device(f: Found, onChoose: (Found) -> Unit) = RowLine(f.label, f.ip, if (f.recorder) Icons.Rounded.Dns else Icons.Rounded.Videocam, Accent, { onChoose(f) }) { Text("Sign in", color = Accent, style = MaterialTheme.typography.labelLarge) }

@Composable
private fun Password(f: Found, onDone: () -> Unit) = Step(
    if (f.recorder) "One password for everything" else "Sign in",
    if (f.ip.isEmpty()) "Type the address of your recorder and its login." else "This is the password of the ${if (f.recorder) "recorder" else "camera"} itself, not of your Wi-Fi. The person who installed it usually chose it.",
    buttons = {},
) {
    LoginForm(f.ip, f.xaddr, if (f.ip.isEmpty()) "" else f.label, if (f.recorder || f.ip.isEmpty()) emptyList() else Model.found.filter { it != f && !it.recorder }, null) { onDone() }
    Spacer(Modifier.height(18.dp))
    Text("After several wrong tries the device locks itself for a while. If you are not sure, ask the installer first.", color = Soft, style = MaterialTheme.typography.bodyMedium)
}

@Composable
private fun Ready(onFamily: () -> Unit, onDone: () -> Unit) {
    val app = LocalContext.current.applicationContext
    val d = Model.devices.firstOrNull { it.recorder } ?: Model.devices.firstOrNull() ?: return
    val guest = d.guest
    Step(
        "You're all set", if (d.channels.size > 1) "${d.channels.size} cameras are ready. Give them names you like." else "Your camera is ready.",
        buttons = {
            Big("Done", Modifier.fillMaxWidth(), onClick = onDone)
            if (d.recorder && !guest) Big("Invite my family", Modifier.fillMaxWidth(), quiet = true, onClick = onFamily)
        },
    ) {
        // Not all at once: a recorder with 16 cameras would send 16 videos to this one page.
        d.channels.indices.take(4).chunked(2).forEach { pair ->
            Row(Modifier.padding(bottom = 10.dp), Arrangement.spacedBy(10.dp)) {
                pair.forEach { i ->
                    val player = remember(d.id, i) { Player(app, Source(d, i, hd = false)) }
                    Night { Box(Modifier.weight(1f).aspectRatio(16 / 9f).clip(RoundedCornerShape(12.dp)).background(Card)) { Video(player, Modifier.matchParentSize()); Cover(player, small = true) {} } }
                }
                if (pair.size == 1 && d.channels.size > 1) Spacer(Modifier.weight(1f))
            }
        }
        if (d.channels.size > 4) Text("and ${d.channels.size - 4} more in Live", color = Soft, style = MaterialTheme.typography.bodyMedium)
        Spacer(Modifier.height(10.dp))
        if (d.channels.size > 1) Names(d)
        Spacer(Modifier.height(10.dp))
    }
}

/** For people who got the link in a place where a tap does not open the app. */
@Composable
fun PasteInvite(onRead: (Invite) -> Unit) = Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
    var text by remember { mutableStateOf("") }
    var bad by remember { mutableStateOf(false) }
    OutlinedTextField(text, { text = it; bad = false }, Modifier.fillMaxWidth(), label = { Text("Invite link") }, maxLines = 4)
    if (bad) Note("This is not a complete invite link. Copy the whole message and try again.", color = Bad)
    Big("Continue", Modifier.fillMaxWidth(), text.isNotBlank()) { Invite.read(text)?.let(onRead) ?: run { bad = true } }
}

/** Someone opened an invite. */
@Composable
fun Join(i: Invite, onDone: () -> Unit, onCancel: () -> Unit) {
    var busy by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<String?>(null) }
    var code by remember { mutableStateOf("") }
    val known = Model.devices.firstOrNull { it.guest && it.user == i.user && it.ip == i.ip && Model.refused[it.id] == null }
    // The names in the link come from whoever made it, so nothing of it is shown before the code fits.
    BackHandler { if (!busy) onCancel() }
    Box(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding().imePadding()) {
        Step("You have an invite", if (known != null) "You have already joined ${known.name}." else "Someone shared their cameras with you. Type the code that they told you.", buttons = {
            if (known != null) Big("Watch", Modifier.fillMaxWidth(), onClick = onDone)
            else {
                Big(if (busy) "Joining" else "Join", Modifier.fillMaxWidth(), code.length == i.length, busy) {
                    busy = true
                    problem = null
                    Model.scope.launch {
                        try {
                            Model.join(i, code)
                            Model.message = (if (i.to.isEmpty()) "Welcome! " else "Welcome, ${i.to}! ") + "You can watch ${if (i.cameras.size == 1) "1 camera" else "${i.cameras.size} cameras"}."
                            onDone()
                        } catch (e: Exception) { problem = plain(e) }
                        busy = false
                    }
                }
                Big("Not now", Modifier.fillMaxWidth(), !busy, quiet = true, onClick = onCancel)
            }
        }) {
            if (known == null) {
                // Up to 8 also for old links with 6 digits: people who got a new code for an old link must see what is wrong.
                OutlinedTextField(code, { t -> code = t.filter { it.isLetterOrDigit() }.uppercase().take(8); problem = null }, Modifier.fillMaxWidth(), label = { Text(if (i.length == 6) "Code with 6 digits" else "Code with 8 letters and digits") }, singleLine = true,
                    supportingText = { Text("The person who invited you can see it in their app.") }, keyboardOptions = KeyboardOptions(KeyboardCapitalization.Characters, autoCorrectEnabled = false))
                if (i.length == 6 && (code.length > 6 || code.any { it.isLetter() })) Note("This is an old link, and its code has 6 digits. Your code belongs to a newer link. Ask for the link again and open that one.", Modifier.padding(top = 12.dp), Bad)
                problem?.let { Note(it, Modifier.padding(top = 12.dp), Bad) }
                Spacer(Modifier.height(26.dp))
            }
            Column(verticalArrangement = Arrangement.spacedBy(18.dp)) {
                Point(Icons.Rounded.Videocam, "Watch only", "Live and old video. You cannot change or delete anything.")
                Point(Icons.Rounded.Lock, "Only for you", "The login in this invite is yours. The owner can take it back at any time.")
                Point(Icons.Rounded.VpnKey, "At home, or with their VPN", "The cameras answer only on their own Wi-Fi, or through a VPN to it.")
            }
        }
    }
}
