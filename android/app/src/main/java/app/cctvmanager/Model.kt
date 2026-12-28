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
import java.security.SecureRandom
import java.time.LocalDateTime
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.SecretKeyFactory
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.PBEKeySpec
import javax.crypto.spec.SecretKeySpec
import kotlinx.coroutines.CoroutineExceptionHandler
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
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

/** What an invite holds. It is a link, so it needs no server. */
data class Invite(val name: String, val ip: String, val port: Int, val tls: Boolean, val rtsp: Int, val user: String,
    /** The password, locked with the code that the owner tells the person. */
    val sealed: String, val channels: List<String>, val sizes: List<Pair<Int, Int>>, val to: String, val numbers: List<Int>) {
    val link get() = PAGE + Base64.encodeToString(JSONObject().put("v", 1).put("n", name).put("h", ip).put("p", port).put("t", tls).put("r", rtsp).put("u", user).put("w", sealed).put("m", to).put("k", JSONArray(numbers))
        .put("c", JSONArray(channels)).put("s", JSONArray(sizes.map { JSONArray(listOf(it.first, it.second)) })).toString().toByteArray(), Base64.URL_SAFE or Base64.NO_WRAP or Base64.NO_PADDING)

    /** Gives the password, or nothing when the code is wrong. */
    fun open(code: String): String? = runCatching {
        val b = Base64.decode(sealed, Base64.URL_SAFE)
        String(Cipher.getInstance("AES/GCM/NoPadding").apply { init(Cipher.DECRYPT_MODE, key(code, b.copyOf(16)), GCMParameterSpec(128, b, 16, 12)) }.doFinal(b, 28, b.size - 28))
    }.getOrNull()

    companion object {
        /** Slow on purpose, so that trying all codes takes long. */
        private fun key(code: String, salt: ByteArray) =
            SecretKeySpec(SecretKeyFactory.getInstance("PBKDF2WithHmacSHA256").generateSecret(PBEKeySpec(code.toCharArray(), salt, 300_000, 256)).encoded, "AES")

        fun seal(pass: String, code: String): String {
            val salt = ByteArray(16).also { SecureRandom().nextBytes(it) }
            val c = Cipher.getInstance("AES/GCM/NoPadding").apply { init(Cipher.ENCRYPT_MODE, key(code, salt)) }
            return Base64.encodeToString(salt + c.iv + c.doFinal(pass.toByteArray()), Base64.URL_SAFE or Base64.NO_WRAP or Base64.NO_PADDING)
        }

        /** The part after # never leaves the phone that opens the link, so the web page does not see it. */
        const val PAGE = "https://jason-bourne-gg.github.io/cctv-manager/join/#"

        fun read(text: String): Invite? = runCatching {
            val o = JSONObject(String(Base64.decode(Regex("(?:#|d=)([A-Za-z0-9_-]{20,})").find(text)!!.groupValues[1], Base64.URL_SAFE)))
            val names = o.getJSONArray("c").strings().also { check(it.isNotEmpty()) }
            val s = o.getJSONArray("s")
            Invite(o.getString("n"), o.getString("h"), o.getInt("p"), o.getBoolean("t"), o.getInt("r"), o.getString("u"), o.getString("w"), names, names.indices.map { i -> s.getJSONArray(i).let { it.getInt(0) to it.getInt(1) } }, o.optString("m"), o.getJSONArray("k").let { k -> names.indices.map(k::getInt) })
        }.getOrNull()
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
    /** The device refused the saved login. It is not tried again until the user types a new one, because devices lock after a few tries. */
    val refused = mutableStateMapOf<String, Boolean>()
    val found = mutableStateListOf<Found>()
    var searching by mutableStateOf(false)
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
                devices += Device(d.getString("id"), d.getString("ip"), d.getString("xaddr"), d.getString("name"), d.getString("model"), d.optString("firmware"), d.optString("serial"),
                    d.getString("user"), d.getString("pass"), d.getBoolean("recorder"), d.getBoolean("live"),
                    d.getJSONArray("channels").objects().map { c ->
                        Channel(c.getString("source"), c.getString("vsc"), c.optString("name"), c.getJSONArray("streams").objects().map { s -> Quality(s.getString("profile"), s.getString("encoder"), s.getInt("w"), s.getInt("h")) }, c.optInt("number"))
                    }.mapIndexed { i, c -> if (c.number == 0) c.copy(number = i + 1) else c }, d.optBoolean("guest"), d.optInt("port", 443), d.optBoolean("tls", true))
            }
        }.onFailure {
            // Keep the damaged file, so that saving does not wipe out what is still in it.
            note("saved cameras: $it")
            file.renameTo(File(app.filesDir, "cameras.damaged"))
            message = "Some saved cameras could not be read. Please add them again."
        }
    }

    fun save() {
        val all = JSONObject().put("layout", columns).put("locked", locked).put("look", look).put("name", myName.trim()).put("shade", myShade)
            .put("people", JSONArray(people.map { JSONObject().put("device", it.device).put("user", it.user).put("name", it.name).put("pass", it.pass) })).put("devices", JSONArray(devices.map { d ->
            JSONObject().put("id", d.id).put("ip", d.ip).put("xaddr", d.xaddr).put("name", d.name).put("model", d.model).put("firmware", d.firmware).put("serial", d.serial)
                .put("user", d.user).put("pass", d.pass).put("recorder", d.recorder).put("live", d.live).put("guest", d.guest).put("port", d.port).put("tls", d.tls)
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
        handles.remove(d.id)
        change(d.copy(ip = ip, xaddr = d.xaddr.replace(d.ip, ip)))
    }

    fun remove(d: Device) {
        devices.removeAll { it.id == d.id }
        people.removeAll { it.device == d.id }
        handles.remove(d.id)?.let { h -> scope.launch { runCatching { Core.ask("disconnect", "cam" to h) } } }
        thumbs.keys.filter { it.startsWith(d.id) }.forEach { thumbs.remove(it); File(app.cacheDir, "$it.jpg").delete() }
        save()
    }

    /** Forgets everything on this phone except its look. */
    fun signOut() {
        devices.toList().forEach { remove(it) }
        people.clear()
        myName = ""
        myShade = 0
        locked = false
        save()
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

    /** Signs in when needed, and gives the number the camera code uses for this device. */
    suspend fun connect(d: Device): Long = locks.getOrPut(d.id) { Mutex() }.withLock {
        handles[d.id]?.let { return it }
        if (refused[d.id] == true) throw CoreError("login", "The camera refused this login.")
        try {
            val pass = runCatching { unlock(d.pass) }.getOrElse { throw CoreError("login", "Please type the password again.") }
            (if (d.guest) Core.ask("join", "ip" to d.ip, "port" to d.port, "tls" to d.tls, "user" to d.user, "pass" to pass, "profile" to d.channels.first().streams.first().profile) as JSONObject
            else Core.ask("connect", "ip" to host(d.ip), "xaddr" to d.xaddr, "user" to d.user, "pass" to pass) as JSONObject).getLong("cam").also { handles[d.id] = it }
        } catch (e: CoreError) {
            failed(d, e)
            throw e
        }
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
        if (e.kind == "login") {
            refused[d.id] = true
            handles.remove(d.id)
        }
    }

    private fun host(ip: String) = ip.substringBefore(':')

    /** Sign in to a new device, or to a saved one with a new login. */
    suspend fun signIn(ip: String, xaddr: String, user: String, pass: String, old: Device? = null): Device {
        val at = xaddr.ifEmpty { if (':' in ip) "https://$ip/onvif/device_service" else "" }
        val r = Core.ask("connect", "ip" to host(ip), "xaddr" to at, "user" to user, "pass" to pass) as JSONObject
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
            old?.live ?: devices.none { it.recorder != recorder }, channels.map { c -> old?.channels?.firstOrNull { it.number == c.number }?.name?.ifEmpty { null }?.let { c.copy(name = it) } ?: c })
        handles[d.id] = cam
        refused.remove(d.id)
        up[d.id] = true
        near[d.id] = r.getBoolean("near")
        if (old == null) { devices += d; save() } else change(d)
        return d
    }

    // ---- family ----

    /** Makes a login for one person on the recorder. It can watch, but not change anything. */
    suspend fun invite(d: Device, name: String): Person {
        val user = "cm_" + name.lowercase().filter { it in 'a'..'z' }.take(10).ifEmpty { "family" } + (10..99).random()
        val letters = "abcdefghijkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ"
        val random = SecureRandom()
        val pass = (1..12).map { letters[random.nextInt(letters.length)] }.joinToString("") + (100 + random.nextInt(900))
        val r = ask(d, "invite", "user" to user, "pass" to pass, "memo" to name, "profile" to d.channels.first().streams.first().profile) as JSONObject
        change(devices.first { it.id == d.id }.copy(port = r.getInt("port"), tls = r.getBoolean("tls")))
        val p = Person(d.id, user, name, withContext(Dispatchers.IO) { lock("$pass ${r.getInt("rtsp")} ${"%06d".format(java.util.Locale.ROOT, random.nextInt(1_000_000))}") })
        people += p
        save()
        return p
    }

    /** The link and the code that opens it. */
    suspend fun link(d: Device, p: Person): Pair<String, String> = withContext(Dispatchers.Default) {
        val (pass, port, code) = unlock(p.pass).split(' ')
        Invite(d.name, host(d.ip), d.port, d.tls, port.toInt(), p.user, Invite.seal(pass, code), d.channels.indices.map { d.title(it) }, d.channels.map { it.streams.first().w to it.streams.first().h }, p.name, d.channels.map { it.number }).link to code
    }

    suspend fun uninvite(d: Device, user: String) {
        ask(d, "uninvite", "user" to user)
        people.removeAll { it.device == d.id && it.user == user }
        save()
    }

    /** Saves an invite. The cameras may be out of reach right now, so a missing answer is fine; only a refused login is not. */
    suspend fun join(i: Invite, code: String) {
        val pass = withContext(Dispatchers.Default) { i.open(code) } ?: throw CoreError("code", "This code does not fit the invite. Please check it.")
        val id = UUID.randomUUID().toString().take(8)
        val d = Device(id, i.ip, "", i.name, "Shared with you", "", "", i.user, withContext(Dispatchers.IO) { lock(pass) }, recorder = true, live = true, guest = true, port = i.port, tls = i.tls,
            channels = i.channels.mapIndexed { n, name -> Channel("", "", name, listOf(0, 1).map { s -> Quality("path:${i.rtsp}:/cam/realmonitor?channel=${i.numbers[n]}&subtype=$s", "", if (s == 0) i.sizes[n].first else 704, if (s == 0) i.sizes[n].second else 576) }, i.numbers[n]) })
        try {
            connect(d)
            up[id] = true
        } catch (e: CoreError) {
            if (e.kind == "login") { refused.remove(id); throw CoreError("login", "This invite does not work any more. Ask for a new one.") }
        }
        devices += d
        if (myName.isEmpty() && devices.size == 1) myName = i.to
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

    /** A saved device that is gone, while something just like it answers at another address. Routers hand out new ones now and then. */
    fun newAddress(d: Device): String? {
        if (up[d.id] != false || ':' in d.ip || d.guest) return null
        return found.filter { f -> devices.none { it.ip == f.ip } && (f.model == d.model || f.model.isEmpty() && f.recorder == d.recorder) }.singleOrNull()?.ip
    }

    private var searchedOn = -1

    suspend fun search() {
        if (searching) return
        searching = true
        // Phones ignore these answers to save power unless an app asks for them.
        val lock = app.getSystemService(WifiManager::class.java).createMulticastLock("find cameras")
        try {
            lock.acquire()
            // A weak Wi-Fi loses an answer now and then, so look twice when no recorder shows up, and keep what was here a minute ago.
            for (round in 1..2) {
                val now = (Core.ask("search", "deep" to true) as JSONArray).objects().map { Found(it.getString("ip"), it.getString("brand"), it.getString("model"), it.getString("xaddr"), it.optBoolean("recorder")) }
                val before = if (searchedOn == network) found.filter { o -> now.none { it.ip == o.ip } } else emptyList()
                searchedOn = network
                found.clear()
                found += (now + before).sortedBy { it.ip.substringAfterLast('.').toIntOrNull() ?: 0 }
                if (found.any { it.recorder }) break
            }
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
