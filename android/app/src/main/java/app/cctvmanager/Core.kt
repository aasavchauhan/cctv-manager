package app.cctvmanager

import java.nio.ByteBuffer
import kotlin.coroutines.cancellation.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject

/** The camera code, written in Rust. */
object Core {
    init { System.loadLibrary("camcore_android") }

    @JvmStatic private external fun call(op: String, args: String): String

    /** Waits for the next picture. Gives its size, or -1 at the end and -2 when it does not fit. */
    @JvmStatic external fun next(stream: Long, buf: ByteBuffer, meta: LongArray): Int

    fun now(op: String, vararg args: Pair<String, Any?>): Any = try {
        send(op, *args)
    } catch (e: JSONException) {
        throw CoreError("other", ODD)
    }

    private fun send(op: String, vararg args: Pair<String, Any?>): Any {
        val r = JSONObject(call(op, JSONObject().apply { args.forEach { put(it.first, it.second ?: JSONObject.NULL) } }.toString()))
        if (r.has("ok")) return r.get("ok")
        throw CoreError(r.getString("kind"), r.getString("error"))
    }

    suspend fun ask(op: String, vararg args: Pair<String, Any?>): Any = withContext(Dispatchers.IO) { now(op, *args) }
}

/** [kind] is login, changed, offline, unsupported or other. */
class CoreError(val kind: String, message: String) : Exception(message)

private const val ODD = "Something went wrong. Please try again."

/** What to tell the user about a problem. Details go to the log and never to the screen. */
fun plain(e: Throwable): String {
    if (e is CancellationException) throw e
    if (e is CoreError) return e.message ?: ODD
    Model.note("unexpected: $e at ${e.stackTrace.firstOrNull { "cctvmanager" in it.className }}")
    return ODD
}

fun JSONArray.objects() = (0 until length()).map { getJSONObject(it) }
fun JSONArray.strings() = (0 until length()).map { getString(it) }
