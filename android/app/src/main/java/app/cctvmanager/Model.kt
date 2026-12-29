package app.cctvmanager

import android.app.Application
import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.net.wifi.WifiManager
import android.os.SystemClock
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.io.File
import java.security.KeyStore
import java.time.LocalDateTime
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import kotlinx.coroutines.CoroutineExceptionHandler
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

class App : Application() {
    override fun onCreate() {
        super.onCreate()
        Model.start(this)
        val before = Thread.getDefaultUncaughtExceptionHandler()
        Thread.setDefaultUncaughtExceptionHandler { t, e -> Model.crashed(e); before?.uncaughtException(t, e) }
    }
}

data class Quality(val profile: String, val encoder: String, val w: Int, val h: Int)

/** [number] is its place on the recorder, from 1. Places without a camera are left out of the list. */
data class Channel(val source: String, val vsc: String, val name: String, val streams: List<Quality>, val number: Int = 1)

data class Device(
    val id: String, val ip: String, val xaddr: String, val name: String, val model: String, val firmware: String, val serial: String,
    val user: String, val pass: String, val recorder: Boolean, val live: Boolean, val channels: List<Channel>,
    /** Joined with an invite: may watch, but not change anything. */
    val guest: Boolean = false, val port: Int = 443, val tls: Boolean = true,
) {
    fun title(channel: Int) = if (channels.size < 2) name else channels[channel].name.ifEmpty { "Camera ${channels[channel].number}" }
}

data class Found(val ip: String, val brand: String, val model: String, val xaddr: String, val guess: Boolean = false) {
    val label get() = model.ifEmpty { if (guess) "Recorder" else brand.ifEmpty { "Camera" } }
    val recorder get() = guess || Regex("RECORDER|NVR|DVR|XVR|UNR|UVR|UAR|HCVR", RegexOption.IGNORE_CASE).containsMatchIn(model)
}

/** Someone this phone has invited. The login is kept, so that the invite can be sent again. */
data class Person(val device: String, val user: String, val name: String, val pass: String)

/** An invite link that somebody opened. The camera code reads and writes these, so that the phone and Windows agree. */
class Invite(val link: String, private val data: JSONObject) {
    val name: String get() = data.getString("name")
    val ip: String get() = data.getString("ip")
    val port get() = data.getInt("port")
    val tls get() = data.getBoolean("tls")
    val user: String get() = data.getString("user")
    val to: String get() = data.getString("to")
    val trust: String get() = data.getString("trust")
    /** How long the code is. Those of the first version had only 6 digits. */
    val length get() = data.getInt("digits")
    val cameras = data.getJSONArray("cameras").objects().map { c ->
        Channel("", "", c.getString("name"), listOf(Quality(c.getString("main"), "", c.getInt("w"), c.getInt("h")), Quality(c.getString("small"), "", 704, 576)), c.getInt("number"))
    }

    companion object {
        fun read(text: String): Invite? = runCatching { Invite(text, Core.now("read_link", "link" to text) as JSONObject) }.getOrNull()
    }
}

/** Everything the screens share. */
object Model {
    private lateinit var app: Context
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate + CoroutineExceptionHandler { _, e -> message = plain(e) })

    val devices = mutableStateListOf<Device>()
    /** Answering right now. No entry: not checked yet. */
    val up = mutableStateMapOf<String, Boolean>()
    /** On the same network as the phone. Settings are only open then. */
    val near = mutableStateMapOf<String, Boolean>()
    /** Devices that are left alone until the user has looked. "login": it refused the password, and devices lock after a few tries.
     *  "changed": it does not look like the same device any more, so it must not get the password. */
    val refused = mutableStateMapOf<String, String>()
    /** How each device looked at the first sign-in. The camera code writes and reads this. */
    private val trust = ConcurrentHashMap<String, String>()
    val found = mutableStateListOf<Found>()
    var searching by mutableStateOf(false)
    /** The user asked to look for a missing camera again. */
    var retrying by mutableStateOf(false)
        private set
    /** Goes up each time the phone changes networks. */
    var network by mutableIntStateOf(0)
    /** On Wi-Fi or a cable, and with a VPN on. */
    var onWifi by mutableStateOf(true)
    var onVpn by mutableStateOf(false)
    /** Columns in the live view. 0: as many as fit best. */
    var columns by mutableIntStateOf(0)
    var message by mutableStateOf<String?>(null)
    val people = mutableStateListOf<Person>()
    /** An invite link that was just opened. */
    var invite by mutableStateOf<Invite?>(null)
    /** Ask for a fingerprint, face or screen lock when the app opens. */
    var locked by mutableStateOf(false)
    /** 0: like the phone, 1: light, 2: dark. */
    var look by mutableIntStateOf(0)
    /** Only on this phone. */
    var myName by mutableStateOf("")
    var myShade by mutableIntStateOf(0)

    private val handles = ConcurrentHashMap<String, Long>()
    private val locks = ConcurrentHashMap<String, Mutex>()
    val thumbs = mutableStateMapOf<String, Bitmap>()
    val thumbTimes = mutableStateMapOf<String, Long>()

    fun start(context: Context) {
        app = context
        load()
        // Tells the user after a short while that nothing is connected; the answer is not there at once.
        scope.launch { delay(1500); if (network == 0) onWifi = false }
        runCatching { watchNetwork() }.onFailure { note("network: $it") }
        val sorry = File(app.filesDir, "crashed")
        if (sorry.delete()) message = "Sorry, the app closed by itself last time. You can send a problem report in Settings."
    }

    // ---- saved devices ----

    private val file get() = File(app.filesDir, "cameras.json")

    private fun load() {
        if (!file.exists()) return
        runCatching {
            val all = JSONObject(file.readText())
            columns = all.optInt("layout").coerceIn(0, 4)
            locked = all.optBoolean("locked")
            look = all.optInt("look")
            myName = all.optString("name")
            myShade = all.optInt("shade").coerceIn(SHADES.indices)
            all.optJSONArray("people")?.objects()?.forEach { people += Person(it.getString("device"), it.getString("user"), it.getString("name"), it.getString("pass")) }
            all.getJSONArray("devices").objects().forEach { d ->
                trust[d.getString("id")] = d.optString("trust")
                if (d.optBoolean("refused")) refused[d.getString("id")] = "login"
                devices += Device(d.getString("id"), d.getString("ip"), d.getString("xaddr"), d.getString("name"), d.getString("model"), d.optString("firmware"), d.optString("serial"),
                    d.getString("user"), d.getString("pass"), d.getBoolean("recorder"), d.getBoolean("live"),
                    d.getJSONArray("channels").objects().map { c ->
                        Channel(c.getString("source"), c.getString("vsc"), c.optString("name"), c.getJSONArray("streams").objects().map { s -> Quality(s.getString("profile"), s.getString("encoder"), s.getInt("w"), s.getInt("h")) }, c.optInt("number"))
                    }.mapIndexed { i, c -> if (c.number == 0) c.copy(number = i + 1) else c }, d.optBoolean("guest"), d.optInt("port", 443), d.optBoolean("tls", true))
            }
        }.onFailure {
            // Keep the damaged file, so that saving does not wipe out what is still in it.
            note("saved cameras: ${it.javaClass.simpleName}") // the text could hold a piece of the file
            file.renameTo(File(app.filesDir, "cameras.damaged"))
            message = "Some saved cameras could not be read. Please add them again."
        }
    }

    fun save() {
        val all = JSONObject().put("layout", columns).put("locked", locked).put("look", look).put("name", myName.trim()).put("shade", myShade)
            .put("people", JSONArray(people.map { JSONObject().put("device", it.device).put("user", it.user).put("name", it.name).put("pass", it.pass) })).put("devices", JSONArray(devices.map { d ->
            JSONObject().put("id", d.id).put("ip", d.ip).put("xaddr", d.xaddr).put("name", d.name).put("model", d.model).put("firmware", d.firmware).put("serial", d.serial)
                .put("user", d.user).put("pass", d.pass).put("recorder", d.recorder).put("live", d.live).put("guest", d.guest).put("port", d.port).put("tls", d.tls).put("trust", trust[d.id] ?: "")
                // Every try with a wrong password counts on the device, so the app must not start over each time it is opened.
                .put("refused", !d.guest && refused[d.id] == "login")
                .put("channels", JSONArray(d.channels.map { c ->
                    JSONObject().put("source", c.source).put("vsc", c.vsc).put("name", c.name).put("number", c.number).put("streams", JSONArray(c.streams.map { JSONObject().put("profile", it.profile).put("encoder", it.encoder).put("w", it.w).put("h", it.h) }))
                }))
        }))
        // Write next to it first, so a sudden stop never leaves half a file.
        runCatching {
            val new = File(app.filesDir, "cameras.new")
            new.writeText(all.toString())
            check(new.renameTo(file))
        }.onFailure { note("save: $it"); message = "This could not be saved. Is your phone full?" }
    }

    fun change(d: Device) {
        val i = devices.indexOfFirst { it.id == d.id }
        if (i >= 0) devices[i] = d
        save()
    }

    /** The device has a new address now. */
    fun moved(d: Device, ip: String) {
        drop(d.id)
        if (refused[d.id] == "changed") refused.remove(d.id)
        movedTo.remove(d.id)
        change(d.copy(ip = ip, xaddr = d.xaddr.replace(d.ip, ip)))
    }

    fun remove(d: Device) {
        devices.removeAll { it.id == d.id }
        people.removeAll { it.device == d.id }
        drop(d.id)
        trust.remove(d.id)
        refused.remove(d.id)
        movedTo.remove(d.id)
        thumbs.keys.filter { it.startsWith("${d.id}-") }.forEach { thumbs.remove(it) }
        app.cacheDir.listFiles { f -> f.name.startsWith("${d.id}-") }?.forEach { it.delete() }
        save()
    }

    /** Lets go of the signed-in connection. The next question signs in again. */
    private fun drop(id: String) {
        handles.remove(id)?.let { h -> scope.launch { runCatching { Core.ask("disconnect", "cam" to h) } } }
    }

    /** A file that may disappear at any time. */
    fun cache(name: String) = File(app.cacheDir, name)

    /** Forgets everything on this phone except its look. */
    fun signOut() {
        devices.toList().forEach { remove(it) }
        people.clear()
        myName = ""
        myShade = 0
        locked = false
        save()
        app.cacheDir.listFiles()?.forEach { if (it.isFile) it.delete() }
        listOf(log, File(app.filesDir, "cameras.damaged"), File(app.filesDir, "crashed")).forEach { it.delete() }
    }

    // ---- passwords, locked with a key that never leaves the phone's secure chip ----

    private fun key(): SecretKey {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey("logins", null) as? SecretKey)?.let { return it }
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").run {
            init(KeyGenParameterSpec.Builder("logins", KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM).setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE).build())
            generateKey()
        }
    }

    private fun lock(text: String): String {
        val c = Cipher.getInstance("AES/GCM/NoPadding").apply { init(Cipher.ENCRYPT_MODE, key()) }
        return Base64.encodeToString(c.iv + c.doFinal(text.toByteArray()), Base64.NO_WRAP)
    }

    private fun unlock(text: String): String {
        val b = Base64.decode(text, Base64.NO_WRAP)
        val c = Cipher.getInstance("AES/GCM/NoPadding").apply { init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, b, 0, 12)) }
        return String(c.doFinal(b, 12, b.size - 12))
    }

    // ---- talking to devices ----

    /** When a device broke off a sign-in. All its cameras ask at once, and each try could count as a wrong password, so one is enough for all. */
    private val cuts = ConcurrentHashMap<String, Pair<Long, CoreError>>()

    /** The user pressed "Try again". */
    fun tryAgain(d: Device) { cuts.remove(d.id) }

    /** Signs in when needed, and gives the number the camera code uses for this device. */
    suspend fun connect(shown: Device): Long = locks.getOrPut(shown.id) { Mutex() }.withLock {
        // The address or the password may have changed since the screen that asks was drawn.
        val d = devices.firstOrNull { it.id == shown.id } ?: shown
        handles[d.id]?.let { return it }
        refused[d.id]?.let { throw CoreError(it, if (it == "login") "The camera refused this login." else "This does not look like the same device any more.") }
        cuts[d.id]?.let { (at, e) -> if (SystemClock.elapsedRealtime() - at < 20_000) throw e }
        try {
            val pass = runCatching { unlock(d.pass) }.getOrElse { throw CoreError("login", "Please type the password again.") }
            val r = (if (d.guest) Core.ask("join", "ip" to d.ip, "port" to d.port, "tls" to d.tls, "user" to d.user, "pass" to pass, "profile" to d.channels.first().streams.first().profile, "trust" to trust[d.id])
            else Core.ask("connect", "ip" to host(d.ip), "xaddr" to d.xaddr, "user" to d.user, "pass" to pass, "trust" to trust[d.id])) as JSONObject
            looks(d, r)
            r.getLong("cam").also { handles[d.id] = it }
        } catch (e: CoreError) {
            if (e.kind == "cut") cuts[d.id] = SystemClock.elapsedRealtime() to e
            failed(d, e)
            throw e
        }
    }

    /** Remember how the device looks. Another one at its address is noticed then. */
    fun looks(d: Device, answer: JSONObject) {
        val now = answer.optString("trust")
        if (now.isNotEmpty() && trust.put(d.id, now) != now) scope.launch { save() }
    }

    /** The user says that a device that looks different is fine, for example after an update or a repair. */
    suspend fun accept(d: Device) {
        trust.remove(d.id)
        refused.remove(d.id)
        // The same password, locked again: every screen that watches this device starts over.
        val again = withContext(Dispatchers.IO) { runCatching { lock(unlock(d.pass)) }.getOrNull() }
        change(devices.firstOrNull { it.id == d.id }?.copy(pass = again ?: d.pass) ?: return)
    }

    /** Ask a device something. */
    suspend fun ask(d: Device, op: String, vararg args: Pair<String, Any?>): Any {
        val cam = connect(d)
        try {
            return Core.ask(op, "cam" to cam, *args)
        } catch (e: CoreError) {
            failed(d, e)
            throw e
        }
    }

    fun failed(d: Device, e: CoreError) {
        note("${d.model}: ${e.message}")
        if (e.kind == "login" || e.kind == "changed") {
            val new = refused.put(d.id, e.kind) != e.kind
            handles.remove(d.id)
            if (new && e.kind == "login" && !d.guest) scope.launch { save() }
        }
    }

    private fun host(ip: String) = ip.substringBefore(':')

    /** Sign in to a new device, or to a saved one with a new login. [typed] may be copied from a browser. */
    suspend fun signIn(typed: String, xaddr: String, user: String, pass: String, old: Device? = null): Device {
        val ip = typed.trim().substringAfter("://").substringBefore('/')
        val at = xaddr.ifEmpty { if (':' in ip) "https://$ip/onvif/device_service" else "" }
        val r = Core.ask("connect", "ip" to host(ip), "xaddr" to at, "user" to user, "pass" to pass, "trust" to old?.let { trust[it.id] }) as JSONObject
        val cam = r.getLong("cam")
        val recorder = r.getBoolean("recorder")
        val names = if (recorder) runCatching { (Core.ask("names", "cam" to cam) as JSONArray).strings() }.getOrDefault(emptyList()) else emptyList()
        val channels = r.getJSONArray("channels").objects().mapIndexed { i, c ->
            Channel(c.getString("source"), c.getString("vsc"), names.getOrElse(i) { "" }, c.getJSONArray("streams").objects().map { Quality(it.getString("profile"), it.getString("encoder"), it.getInt("w"), it.getInt("h")) }, i + 1)
        }
            .filter { it.streams.isNotEmpty() }
        if (channels.isEmpty()) throw CoreError("unsupported", "The login works, but this device has no video to show.")
        val model = r.getString("model")
        val name = old?.name ?: if (recorder) "Recorder" else "Camera ${devices.count { !it.recorder } + 1}"
        val d = Device(old?.id ?: UUID.randomUUID().toString().take(8), ip, at, name, model, r.getString("firmware"), r.getString("serial"), user, withContext(Dispatchers.IO) { lock(pass) }, recorder,
            // A recorder shows its cameras already. A recorder that comes later must show up, even if one of its cameras is then there twice.
            old?.live ?: (recorder || devices.none { it.recorder }), channels.map { c -> old?.channels?.firstOrNull { it.number == c.number }?.name?.ifEmpty { null }?.let { c.copy(name = it) } ?: c })
        drop(d.id)
        handles[d.id] = cam
        looks(d, r)
        refused.remove(d.id)
        up[d.id] = true
        near[d.id] = r.getBoolean("near")
        if (old == null) { devices += d; save() } else change(d)
        return d
    }

    // ---- family ----

    /** Makes a login for one person on the recorder. It can watch, but not change anything. */
    suspend fun invite(d: Device, name: String): Person {
        val r = ask(d, "invite", "name" to name, "profile" to d.channels.first().streams.first().profile) as JSONObject
        change(devices.first { it.id == d.id }.copy(port = r.getInt("port"), tls = r.getBoolean("tls")))
        val p = Person(d.id, r.getString("user"), name, withContext(Dispatchers.IO) { lock("${r.getString("pass")} ${r.getInt("rtsp")} -") })
        people += p
        save()
        return p
    }

    /** The link and the code that opens it. */
    suspend fun link(d: Device, p: Person): Pair<String, String> {
        val (pass, port, code) = withContext(Dispatchers.IO) { unlock(p.pass) }.split(' ')
        val r = Core.ask("make_link", "name" to d.name, "ip" to host(d.ip), "port" to d.port, "tls" to d.tls, "rtsp" to port.toInt(), "user" to p.user, "pass" to pass, "code" to code, "to" to p.name, "trust" to trust[d.id],
            "cameras" to JSONArray(d.channels.mapIndexed { i, c -> JSONObject().put("number", c.number).put("name", d.title(i)).put("w", c.streams.first().w).put("h", c.streams.first().h) })) as JSONObject
        val now = r.getString("code")
        if (now != code) {
            val locked = withContext(Dispatchers.IO) { lock("$pass $port $now") }
            people.indexOfFirst { it.device == p.device && it.user == p.user }.takeIf { it >= 0 }?.let { people[it] = people[it].copy(pass = locked); save() }
        }
        return r.getString("link") to now
    }

    suspend fun uninvite(d: Device, user: String) {
        ask(d, "uninvite", "user" to user)
        people.removeAll { it.device == d.id && it.user == user }
        save()
    }

    /** Saves an invite. The cameras may be out of reach right now, so a missing answer is fine; only a refused login is not. */
    suspend fun join(i: Invite, code: String) {
        val pass = Core.ask("open_link", "link" to i.link, "code" to code) as String
        val id = UUID.randomUUID().toString().take(8)
        val d = Device(id, i.ip, "", i.name, "Shared with you", "", "", i.user, withContext(Dispatchers.IO) { lock(pass) }, recorder = true, live = true, guest = true, port = i.port, tls = i.tls, channels = i.cameras)
        trust[id] = i.trust
        try {
            connect(d)
            up[id] = true
        } catch (e: CoreError) {
            if (e.kind == "login" || e.kind == "changed") { refused.remove(id); trust.remove(id); throw CoreError(e.kind, "This invite does not work any more. Ask for a new one.") }
        }
        devices += d
        if (myName.isEmpty() && devices.size == 1) myName = i.to
        // The same invite with the recorder's new address, or a new one after the old one ended. Only when this one really works.
        if (up[id] == true) devices.filter { it.guest && it.id != id && (it.user == i.user || it.ip == i.ip && refused[it.id] == "login") }.forEach { remove(it) }
        save()
    }

    /** See which devices answer. */
    suspend fun check() {
        val all = devices.toList()
        if (all.isEmpty()) return
        val r = runCatching { Core.ask("answering", "ips" to JSONArray(all.map { if (it.guest) "${it.ip}:${it.port}" else it.ip })) as JSONArray }.getOrNull() ?: return
        r.objects().forEachIndexed { i, o ->
            up[all[i].id] = o.getBoolean("up")
            near[all[i].id] = o.getBoolean("near")
        }
    }

    /** Asks the missing cameras again, right now, and says how it went. */
    fun retry() {
        if (retrying) return
        retrying = true
        scope.launch {
            try {
                val seen = launch { delay(800) } // long enough to notice that something happens
                check()
                seen.join()
                val lost = devices.filter { up[it.id] == false }
                message = when {
                    lost.isEmpty() -> "Everything answers again"
                    lost.size == 1 -> "${lost[0].name} still does not answer. Check its power and its cable."
                    else -> "${lost.size} devices still do not answer. Check the Wi-Fi and their power."
                }
            } finally { retrying = false }
        }
    }

    /** Saved devices that are gone, but answer at another address. Routers hand out new ones now and then. */
    val movedTo = mutableStateMapOf<String, String>()

    /** Only the digital ID from the first sign-in counts, so a stranger's device is never offered. This sends no login. */
    private suspend fun lookForMoved() {
        movedTo.clear()
        val others = found.filter { f -> devices.none { it.ip == f.ip } }.take(24)
        for (d in devices.filter { up[it.id] == false && ':' !in it.ip }) {
            val same = coroutineScope { others.map { f -> async { f.ip.takeIf { runCatching { Core.ask("same", "ip" to f.ip, "trust" to trust[d.id]) as Boolean }.getOrDefault(false) } } }.awaitAll() }.filterNotNull()
            same.singleOrNull()?.let { movedTo[d.id] = it }
        }
    }

    private var searchedOn = -1
    private var job: Job? = null

    /** One search for all who ask. It goes on when the page that started it is closed, so its result is not lost. */
    suspend fun search() {
        val on = network
        suspend fun join() = (job?.takeIf { it.isActive } ?: scope.launch { searchNow() }.also { job = it }).join()
        join()
        if (searchedOn != on && on == network) join() // that one still looked at the network from before
    }

    private suspend fun searchNow() {
        searching = true
        val again = searchedOn == network
        searchedOn = network
        // Phones ignore these answers to save power unless an app asks for them.
        val lock = app.getSystemService(WifiManager::class.java).createMulticastLock("find cameras")
        try {
            lock.acquire()
            // A weak Wi-Fi loses an answer now and then, so look twice when no recorder shows up, and keep what was here a minute ago.
            for (round in 1..2) {
                val now = (Core.ask("search", "deep" to true) as JSONArray).objects().map { Found(it.getString("ip"), it.getString("brand"), it.getString("model"), it.getString("xaddr"), it.optBoolean("recorder")) }
                val before = if (again || round == 2) found.filter { o -> now.none { it.ip == o.ip } } else emptyList()
                found.clear()
                found += (now + before).sortedBy { it.ip.substringAfterLast('.').toIntOrNull() ?: 0 }
                if (found.any { it.recorder }) break
            }
            lookForMoved()
        } catch (e: Exception) {
            message = plain(e)
        } finally {
            lock.release()
            searching = false
        }
    }

    // ---- network ----

    /** Camera Wi-Fi often has no internet. Android then sends apps over mobile data, where no camera is. Stay on the Wi-Fi, unless a VPN is on. */
    private fun watchNetwork() {
        val m = app.getSystemService(ConnectivityManager::class.java)
        val wifi = LinkedHashSet<Network>()
        val vpn = HashSet<Network>()
        fun update() {
            m.bindProcessToNetwork(if (vpn.isEmpty()) wifi.lastOrNull() else null)
            onWifi = wifi.isNotEmpty()
            onVpn = vpn.isNotEmpty()
            // On another Wi-Fi another device can have the same address. The next connection looks again, before it sends a login.
            refused.filterValues { it == "changed" }.keys.toList().forEach { refused.remove(it) }
            cuts.clear()
            network++
        }
        fun watch(set: MutableSet<Network>, vararg kinds: Int, isVpn: Boolean = false) {
            val b = NetworkRequest.Builder().removeCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
            if (isVpn) b.removeCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)
            kinds.forEach { b.addTransportType(it) }
            m.registerNetworkCallback(b.build(), object : ConnectivityManager.NetworkCallback() {
                override fun onAvailable(n: Network) { scope.launch { set += n; update() } }
                override fun onLost(n: Network) { scope.launch { set -= n; update() } }
            })
        }
        watch(wifi, NetworkCapabilities.TRANSPORT_WIFI)
        watch(wifi, NetworkCapabilities.TRANSPORT_ETHERNET)
        watch(vpn, NetworkCapabilities.TRANSPORT_VPN, isVpn = true)
    }

    // ---- last pictures, shown while a camera connects ----

    fun thumb(key: String) {
        if (key !in thumbs) scope.launch {
            val f = File(app.cacheDir, "$key.jpg")
            withContext(Dispatchers.IO) { BitmapFactory.decodeFile(f.path) }?.let { if (key !in thumbs) { thumbs[key] = it; thumbTimes[key] = f.lastModified() } }
        }
    }

    fun keepThumb(key: String, b: Bitmap) {
        thumbs[key] = b
        thumbTimes[key] = System.currentTimeMillis()
        scope.launch(Dispatchers.IO) { runCatching { File(app.cacheDir, "$key.jpg").outputStream().use { b.compress(Bitmap.CompressFormat.JPEG, 80, it) } } }
    }

    // ---- problem log, without logins ----

    val log get() = File(app.filesDir, "log.txt")

    /** The app is about to close. Write down why, right now. */
    fun crashed(e: Throwable) {
        runCatching {
            log.appendText("${LocalDateTime.now().withNano(0)} CLOSED ${e.stackTraceToString().take(4000)}\n")
            File(app.filesDir, "crashed").createNewFile()
        }
    }

    fun note(line: String) {
        scope.launch(Dispatchers.IO) {
            synchronized(this@Model) {
                val more = runCatching { (Core.now("log") as JSONArray).strings() }.getOrDefault(emptyList())
                runCatching {
                    if (log.length() > 200_000) log.writeText("")
                    (more + line).forEach { log.appendText("${LocalDateTime.now().withNano(0)} $it\n") }
                }
            }
        }
    }
}
