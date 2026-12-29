package app.cctvmanager

import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject

/** Loads something from the camera and shows it, or says why it could not. What was there before stays until the new answer comes, so the page does not jump. */
@Composable
private fun <T> Loaded(vararg keys: Any?, load: suspend () -> T, show: @Composable (T) -> Unit) {
    var value by remember { mutableStateOf<Result<T>?>(null) }
    LaunchedEffect(*keys) { value = try { Result.success(load()) } catch (e: Exception) { Result.failure(CoreError("other", plain(e))) } }
    val v = value
    when {
        v == null -> Box(Modifier.fillMaxWidth().padding(24.dp), Alignment.Center) { CircularProgressIndicator(Modifier.size(26.dp), Accent, 2.5.dp) }
        v.isSuccess -> show(v.getOrThrow())
        else -> Note(v.exceptionOrNull()?.message ?: "This could not be loaded.", color = Bad)
    }
}

@Composable
fun SettingsScreen(d: Device, first: Int = 0, onBack: () -> Unit) {
    val app = LocalContext.current.applicationContext
    var tab by remember { mutableIntStateOf(if (d.guest) 2 else 0) }
    var chosen by remember { mutableIntStateOf(first) }
    val channel = chosen.coerceIn(0, (d.channels.size - 1).coerceAtLeast(0)) // a new sign-in may bring fewer cameras
    var signIn by remember { mutableStateOf(false) }
    val near = Model.near[d.id] == true && !d.guest
    val refused = Model.refused[d.id]
    val player = remember(d.id, d.pass, d.ip, channel) { if (d.channels.isEmpty()) null else Player(app, Source(d, channel, hd = false)) }

    Column(Modifier.fillMaxSize().statusBarsPadding().imePadding()) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton(onBack) { Icon(Icons.AutoMirrored.Rounded.ArrowBack, "Back") }
            Text(d.name, Modifier.weight(1f).padding(horizontal = 4.dp), style = MaterialTheme.typography.titleLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        if (player != null && tab < 2) Night { Box(Modifier.fillMaxWidth().height(videoHeight()).background(Color.Black), Alignment.Center) {
            Video(player, Modifier.aspectRatio(player.source.shape))
            Cover(player) { signIn = true }
        } }
        if (!d.guest) Choices(listOf("Picture", "Quality", "Device"), tab, Modifier.padding(16.dp)) { tab = it }
        if (d.channels.size > 1 && tab < 2) Row(Modifier.horizontalScroll(rememberScrollState()).padding(start = 16.dp, end = 16.dp, bottom = 12.dp), Arrangement.spacedBy(8.dp)) {
            d.channels.indices.forEach { Chip(d.title(it), it == channel) { chosen = it } }
        }
        Column(Modifier.navigationBarsPadding().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp).padding(bottom = 24.dp), Arrangement.spacedBy(20.dp)) {
            val open = near && refused == null
            if (refused == "login" && d.guest) Note("This invite does not work any more. Tap to see what you can do.", color = Bad, icon = Icons.Rounded.Lock) { signIn = true }
            else if (refused == "changed") Note("This does not look like the same device any more. Tap to look into it.", color = Bad, icon = Icons.Rounded.Lock) { signIn = true }
            else if (refused != null) Note("The camera did not accept the saved password. Tap to sign in again.", color = Bad, icon = Icons.Rounded.Lock) { signIn = true }
            else if (d.guest) Note("These cameras were shared with you. You can watch, but only the owner can change settings.")
            else if (!near) Note("You can watch from anywhere, but settings open only on the camera's own network. Join its Wi-Fi to change them.", icon = Icons.Rounded.Lock)
            when (tab) {
                0 -> if (open) key(channel) { Picture(d, d.channels[channel]) }
                1 -> if (open) key(channel) { QualityTab(d, d.channels[channel]) }
                else -> DeviceTab(d, open, { signIn = true }, onBack)
            }
        }
    }
    if (signIn) SignIn(d.ip, d.xaddr, d.model, emptyList(), d) { signIn = false }
}

private val LABELS = mapOf("Brightness" to "Brightness", "Contrast" to "Contrast", "ColorSaturation" to "Colour", "Sharpness" to "Sharpness")

@Composable
private fun Picture(d: Device, c: Channel) {
    val scope = rememberCoroutineScope()
    var round by remember { mutableIntStateOf(0) }
    var first by remember { mutableStateOf<JSONObject?>(null) }
    var changed by remember { mutableStateOf(false) }

    fun send(set: JSONObject, reload: Boolean = false) = scope.launch {
        changed = !reload
        try { Model.ask(d, "set_picture", "source" to c.source, "set" to set) } catch (e: Exception) { Model.message = plain(e); round++ }
        if (reload) round++
    }

    Loaded(round, load = { (Model.ask(d, "picture", "source" to c.source) as JSONObject).also { if (first == null) first = it } }) { now ->
        Column(verticalArrangement = Arrangement.spacedBy(20.dp)) {
            if (now.length() == 0) Note("This device has no picture settings.")
            now.optJSONObject("IrCutFilter")?.let { o ->
                val modes = o.getJSONArray("modes").strings().filter { it in listOf("AUTO", "ON", "OFF") }.sortedBy { listOf("AUTO", "ON", "OFF").indexOf(it) }
                var mode by remember(o) { mutableStateOf(o.getString("value")) }
                Group("Day and night") {
                    Choices(modes.map { mapOf("AUTO" to "Automatic", "ON" to "Day", "OFF" to "Night")[it]!! }, modes.indexOf(mode), Modifier.padding(12.dp)) { mode = modes[it]; send(JSONObject().put("IrCutFilter", mode)) }
                }
            }
            val sliders = LABELS.filter { now.has(it.key) }
            if (sliders.isNotEmpty()) Group("Picture") {
                sliders.forEach { (k, label) -> Level(label, now.getJSONObject(k)) { send(JSONObject().put(k, it)) } }
            }
            val switches = listOf("WideDynamicRange" to "Balance bright and dark areas", "BacklightCompensation" to "Correct light from behind").filter { now.has(it.first) }
            if (switches.isNotEmpty()) Group("Difficult light") {
                switches.forEach { (k, label) ->
                    val o = now.getJSONObject(k)
                    var on by remember(o) { mutableStateOf(o.getBoolean("on")) }
                    val level = o.optJSONObject("level")
                    fun set(l: Int? = null) = send(JSONObject().put(k, JSONObject().put("on", on).apply { if (l != null) put("level", l) }))
                    SwitchLine(label, on = on) { on = it; set() }
                    if (on && level != null) Level("Strength", level) { set(it) }
                }
            }
            if (changed) Big("Undo changes", Modifier.fillMaxWidth(), quiet = true) {
                val f = first!!
                send(JSONObject().apply {
                    LABELS.keys.filter { f.has(it) }.forEach { put(it, f.getJSONObject(it).getDouble("value")) }
                    f.optJSONObject("IrCutFilter")?.let { put("IrCutFilter", it.getString("value")) }
                    listOf("WideDynamicRange", "BacklightCompensation").forEach { k -> f.optJSONObject(k)?.let { o -> put(k, JSONObject().put("on", o.getBoolean("on")).apply { o.optJSONObject("level")?.let { put("level", it.getDouble("value")) } }) } }
                }, reload = true)
            }
        }
    }
}

@Composable
private fun Level(label: String, o: JSONObject, onDone: (Int) -> Unit) {
    val (min, max) = o.getDouble("min").toFloat() to o.getDouble("max").toFloat()
    if (!(max > min)) return
    var v by remember(o) { mutableFloatStateOf(o.getDouble("value").toFloat().coerceIn(min, max)) }
    Column(Modifier.padding(start = 16.dp, end = 16.dp, top = 12.dp, bottom = 4.dp)) {
        Row { Text(label, Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge); Text("${v.roundToInt()}", color = Soft, style = MaterialTheme.typography.bodyLarge) }
        Slider(v, { v = it }, valueRange = min..max, onValueChangeFinished = { onDone(v.roundToInt()) })
    }
}

@Composable
private fun QualityTab(d: Device, c: Channel) {
    c.streams.filter { it.encoder.isNotEmpty() }.distinctBy { it.encoder }.take(2).forEachIndexed { i, q -> Encoder(d, q, if (i == 0) "Full view and recordings" else "Small pictures and slow internet") }
    Sound(d, c)
    if (c.vsc.isNotEmpty()) Texts(d, c)
}

/** The camera's microphone. Many cameras have none; then nothing shows here. */
@Composable
private fun Sound(d: Device, c: Channel) {
    val scope = rememberCoroutineScope()
    var mic by remember { mutableStateOf<JSONObject?>(null) }
    LaunchedEffect(Unit) { mic = try { Model.ask(d, "mic", "channel" to c.number) as JSONObject } catch (e: Exception) { plain(e); null } }
    val m = mic ?: return
    var on by remember(m) { mutableStateOf(m.getBoolean("on")) }
    var volume by remember(m) { mutableFloatStateOf(m.optDouble("volume", 0.0).toFloat()) }
    fun send(what: String, value: Any) = scope.launch {
        try { Model.ask(d, "set_mic", "channel" to c.number, what to value) } catch (e: Exception) {
            Model.message = plain(e)
            mic = JSONObject(m.toString()) // show again what the camera really has
        }
    }
    Group("Sound") {
        SwitchLine("Microphone", "In live video and recordings", on = on) { on = it; send("on", it) }
        if (!m.isNull("volume") && on) Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = 10.dp), verticalAlignment = Alignment.CenterVertically) {
            Text("Volume")
            Slider(volume, { volume = it }, Modifier.weight(1f).padding(start = 16.dp), valueRange = 0f..100f, onValueChangeFinished = { send("volume", volume) })
        }
    }
}

@Composable
private fun Encoder(d: Device, q: Quality, title: String) {
    val scope = rememberCoroutineScope()
    var round by remember { mutableIntStateOf(0) }
    var busy by remember { mutableStateOf(false) }
    Loaded(round, load = { Model.ask(d, "encoder", "id" to q.encoder) as JSONObject }) { now ->
        val options = now.getJSONArray("options").objects()
        var codec by remember(now) { mutableStateOf(now.getString("codec")) }
        var size by remember(now) { mutableStateOf(now.getInt("w") to now.getInt("h")) }
        var fps by remember(now) { mutableFloatStateOf(now.getDouble("fps").toFloat()) }
        var rate by remember(now) { mutableFloatStateOf(now.getDouble("rate").toFloat()) }
        val o = options.firstOrNull { it.getString("codec") == codec }
        val sizes = o?.getJSONArray("sizes")?.let { a -> (0 until a.length()).map { a.getJSONArray(it).let { s -> s.getInt(0) to s.getInt(1) } } }.orEmpty().sortedByDescending { it.first * it.second }
        val top = o?.getJSONArray("fps")?.let { a -> (0 until a.length()).maxOfOrNull { a.getInt(it) } }?.coerceAtLeast(1) ?: 25
        val dirty = codec != now.getString("codec") || size != now.getInt("w") to now.getInt("h") || fps.roundToInt() != now.getInt("fps") || rate.roundToInt() != now.getInt("rate")
        Group(title) {
            Column(Modifier.padding(14.dp), Arrangement.spacedBy(14.dp)) {
                if (options.size > 1) Choices(options.map { it.getString("codec").replace("H26", "H.26") }, options.indexOf(o)) { i ->
                    codec = options[i].getString("codec")
                }
                Row(Modifier.horizontalScroll(rememberScrollState()), Arrangement.spacedBy(8.dp)) { sizes.forEach { s -> Chip("${s.first} × ${s.second}", s == size) { size = s } } }
                Column {
                    Row { Text("Pictures per second", Modifier.weight(1f)); Text("${fps.roundToInt()}", color = Soft) }
                    Slider(fps.coerceIn(1f, top.toFloat()), { fps = it }, valueRange = 1f..top.toFloat().coerceAtLeast(2f))
                    val (a, b) = (o?.optDouble("min", 64.0) ?: 64.0).toFloat().coerceAtLeast(16f) to (o?.optDouble("max", 8192.0) ?: 8192.0).toFloat()
                    if (b > a) {
                        Row { Text("Data", Modifier.weight(1f)); Text("${rate.roundToInt()} kbit/s", color = Soft) }
                        Slider(rate.coerceIn(a, b), { rate = ((it / 64).roundToInt() * 64f).coerceIn(a, b) }, valueRange = a..b)
                    }
                }
                if (dirty) Text("This changes the camera itself, also what the recorder saves.", color = Soft, style = MaterialTheme.typography.bodyMedium)
                if (dirty) Big("Save", Modifier.fillMaxWidth(), size in sizes || sizes.isEmpty(), busy) {
                    busy = true
                    scope.launch {
                        try {
                            Model.ask(d, "set_encoder", "id" to q.encoder, "codec" to codec, "w" to size.first, "h" to size.second, "fps" to fps.roundToInt(), "rate" to rate.roundToInt())
                            Model.message = "Saved"
                        } catch (e: Exception) { Model.message = plain(e) }
                        busy = false
                        round++
                    }
                }
                if (dirty && size !in sizes && sizes.isNotEmpty()) Text("Choose a picture size for this format.", color = Soft, style = MaterialTheme.typography.bodyMedium)
            }
        }
    }
}

@Composable
private fun Texts(d: Device, c: Channel) {
    val scope = rememberCoroutineScope()
    var round by remember { mutableIntStateOf(0) }
    Loaded(round, load = { (Model.ask(d, "texts", "vsc" to c.vsc) as JSONArray).strings() }) { texts ->
        if (texts.isNotEmpty()) Group("Text on the video") {
            texts.forEachIndexed { i, old ->
                var t by remember(texts) { mutableStateOf(old) }
                Row(Modifier.padding(14.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
                    OutlinedTextField(t, { t = it.take(60) }, Modifier.weight(1f), singleLine = true)
                    if (t != old) TextButton({
                        scope.launch {
                            try { Model.ask(d, "set_text", "vsc" to c.vsc, "index" to i, "text" to t); Model.message = "Saved" } catch (e: Exception) { Model.message = plain(e) }
                            round++
                        }
                    }) { Text("Save") }
                }
            }
        }
    }
}

@Composable
private fun DeviceTab(d: Device, open: Boolean, onSignIn: () -> Unit, onGone: () -> Unit) {
    var name by remember(d.id) { mutableStateOf(d.name) }
    var remove by remember { mutableStateOf(false) }
    Group("In this app") {
        OutlinedTextField(name, { name = it.take(40); if (name.isNotBlank()) Model.change(d.copy(name = name.trim())) }, Modifier.fillMaxWidth().padding(14.dp), label = { Text("Name") }, singleLine = true)
        SwitchLine("Show in Live", if (d.recorder) "Turn on if some cameras can only be seen through this recorder" else null, on = d.live) { Model.change(d.copy(live = it)) }
        if (!d.guest) RowLine("Change saved login", "Signed in as ${d.user}", onClick = onSignIn)
    }
    if (d.channels.size > 1) Names(d)
    if (open) {
        Clock(d)
        Net(d)
    }
    Group("Device") {
        if (d.model.isNotEmpty() && !d.guest) RowLine("Model", d.model)
        if (d.firmware.isNotEmpty()) RowLine("Software", d.firmware)
        RowLine("Address", d.ip)
        if (open) Restart(d)
        RowLine("Remove from this app", "The camera itself keeps working", onClick = { remove = true })
    }
    if (remove) Ask("Remove ${d.name}?", if (d.guest) "You can join again later with a new invite." else "You can add it again later with its password.", "Remove", true, { remove = false }) { Model.remove(d); onGone() }
}

/** What each camera on a recorder is called, in this app. */
@Composable
fun Names(d: Device) = Group("Camera names") {
    Column(Modifier.padding(14.dp), Arrangement.spacedBy(10.dp)) {
        d.channels.indices.forEach { i ->
            var name by remember(d.id) { mutableStateOf(d.title(i)) }
            OutlinedTextField(name, { t ->
                name = t.take(30)
                Model.devices.firstOrNull { it.id == d.id }?.let { now -> Model.change(now.copy(channels = now.channels.mapIndexed { n, c -> if (n == i) c.copy(name = name.trim()) else c })) }
            }, Modifier.fillMaxWidth(), label = { Text("Camera ${i + 1}") }, singleLine = true)
        }
    }
}

@Composable
private fun Restart(d: Device) {
    val scope = rememberCoroutineScope()
    var ask by remember { mutableStateOf(false) }
    RowLine("Restart", "Takes about a minute", onClick = { ask = true })
    if (ask) Ask("Restart ${d.name}?", "It stops recording and showing video for about a minute.", "Restart", false, { ask = false }) {
        scope.launch { Model.message = try { Model.ask(d, "restart"); "Restarting" } catch (e: Exception) { plain(e) } }
    }
}

@Composable
private fun Clock(d: Device) {
    val scope = rememberCoroutineScope()
    var round by remember { mutableIntStateOf(0) }
    Loaded(d.id, round, load = { Model.ask(d, "clock") as JSONObject }) { k ->
        val gap = if (k.isNull("gap")) null else k.getInt("gap")
        fun set(auto: Boolean) = scope.launch {
            Model.message = try { Model.ask(d, "set_clock", "auto" to auto, "server" to k.getString("server")); "Saved" } catch (e: Exception) { plain(e) }
            round++
        }
        Group("Date and time") {
            val auto = k.getBoolean("auto")
            val byHand = if (auto) ". Setting it by hand turns the automatic time off." else ""
            RowLine("Clock", when { gap == null -> "Unknown"; abs(gap) <= 3 -> "Correct"; gap > 0 -> "${length(gap)} ahead$byHand"; else -> "${length(-gap)} behind$byHand" }) {
                if (gap == null || abs(gap) > 3) TextButton({ set(false) }) { Text("Set to phone time") } else Tick()
            }
            SwitchLine("Set by itself from the internet", if (auto) "From ${k.getString("server")}" else "Only works if the camera has internet", on = auto) { set(it) }
        }
    }
}

@Composable
private fun Net(d: Device) {
    val scope = rememberCoroutineScope()
    var round by remember { mutableIntStateOf(0) }
    Loaded(d.id, round, load = { Model.ask(d, "network") as JSONObject }) { n ->
        val dns = remember(n) { n.getJSONArray("dns").strings() }
        var dhcp by remember(n) { mutableStateOf(n.getBoolean("dhcp")) }
        var ip by remember(n) { mutableStateOf(n.getString("ip")) }
        var mask by remember(n) { mutableStateOf(n.getString("mask")) }
        var gateway by remember(n) { mutableStateOf(n.getString("gateway")) }
        var ask by remember { mutableStateOf(false) }
        var busy by remember { mutableStateOf(false) }
        val dirty = dhcp != n.getBoolean("dhcp") || !dhcp && (ip != n.getString("ip") || mask != n.getString("mask") || gateway != n.getString("gateway"))
        Group("Network") {
            SwitchLine("Address from the router", if (dhcp) "The address can change by itself" else "The address always stays the same", on = dhcp) { dhcp = it }
            Column(Modifier.padding(horizontal = 14.dp).padding(bottom = 14.dp), Arrangement.spacedBy(10.dp)) {
                if (!dhcp) listOf<Triple<String, String, (String) -> Unit>>(Triple("IP address", ip) { ip = it }, Triple("Subnet mask", mask) { mask = it }, Triple("Router address", gateway) { gateway = it }).forEach { (l, v, set) ->
                    OutlinedTextField(v, set, Modifier.fillMaxWidth(), label = { Text(l) }, singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri))
                }
                if (dirty) Big("Save network", Modifier.fillMaxWidth(), busy = busy) { ask = true }
            }
        }
        if (ask) Ask("Change the network?", if (dhcp) "The camera may get a new address. If it disappears, open Settings, tap \"Add a camera or recorder\" and search again." else "The camera moves to $ip. With a wrong address it can become unreachable.", "Change", true, { ask = false }) {
            busy = true
            scope.launch {
                try {
                    val r = Model.ask(d, "set_network", "dhcp" to dhcp, "ip" to ip, "mask" to mask, "gateway" to gateway, "dns" to JSONArray(dns)) as JSONObject
                    // Until it has restarted, it still answers at the old address.
                    if (!dhcp && ip.trim() != d.ip && !r.getBoolean("restart")) Model.moved(d, ip.trim())
                    Model.message = if (r.getBoolean("restart")) "Saved. Restart the camera to use it." else "Saved"
                } catch (e: Exception) { Model.message = plain(e); round++ }
                busy = false
            }
        }
    }
}
