package app.cctvmanager

import android.content.ContentValues
import android.content.Context
import android.graphics.Bitmap
import android.graphics.SurfaceTexture
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaCodecList
import android.media.MediaFormat
import android.media.MediaMuxer
import android.net.Uri
import android.os.Environment
import android.provider.MediaStore
import android.util.Base64
import android.view.Surface
import android.view.TextureView
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.nio.ByteBuffer
import java.time.LocalDateTime
import java.time.format.DateTimeFormatter
import kotlin.concurrent.thread
import kotlinx.coroutines.runBlocking
import org.json.JSONObject

/** What to play. [from] is a moment on the recorder, such as "2026-12-28 10:15:30"; without it the video is live. */
data class Source(val device: Device, val channel: Int, val hd: Boolean, val sound: Boolean = false, val from: String? = null) {
    val quality get() = device.channels[channel].streams.let { s -> if (hd) s.first() else s.getOrElse(1) { s.first() } }
    /** Width divided by height. Small streams are often squeezed, such as 704 x 576 for a wide scene; the biggest one has the true shape. */
    val shape get() = device.channels[channel].streams.first().let { if (it.h == 0) 16 / 9f else it.w.toFloat() / it.h }.coerceIn(.4f, 3f)
    val thumb get() = "${device.id}-$channel"
}

/** Plays one camera on the phone's video chip, takes photos and records. */
class Player(private val app: Context, val source: Source) {
    enum class Phase { Connecting, Playing, Login, Failed, Ended }

    var state by mutableStateOf(Phase.Connecting)
        private set
    var message by mutableStateOf("")
        private set
    var w by mutableIntStateOf(source.quality.w)
        private set
    var h by mutableIntStateOf(source.quality.h)
        private set
    /** Time since the start of the video, in milliseconds. */
    var position by mutableLongStateOf(0)
        private set
    var hasSound by mutableStateOf(false)
        private set
    var recording by mutableStateOf(false)
        private set

    @Volatile var loud = false
    @Volatile private var wantRecording = false

    private var view: TextureView? = null
    private var texture: SurfaceTexture? = null
    private var active = false
    private var run: Run? = null
    private var last: Run? = null

    fun attach(v: TextureView, t: SurfaceTexture) {
        view = v
        texture = t
        update()
    }

    fun detach(t: SurfaceTexture) {
        val r = run ?: last
        texture = null
        view = null
        update()
        if (r == null || r.texture !== t || !r.releaseAtEnd()) t.release()
    }

    fun resume() {
        active = true
        update()
    }

    fun pause() {
        if (source.from == null) keepStill()
        active = false
        update()
    }

    /** Remembers what is on screen now, for the home page and for the next start. */
    fun keepStill() {
        if (state == Phase.Playing) runCatching { view?.takeIf { it.isAvailable }?.getBitmap(640, (640 / source.shape).toInt())?.let { Model.keepThumb(source.thumb, it) } }
    }

    fun again() {
        Model.tryAgain(source.device)
        run?.end()
        last = run
        run = null
        update()
    }

    private fun update() {
        val t = texture
        if (active && t != null) {
            if (run == null) run = Run(t, last).also { state = Phase.Connecting; it.start() }
        } else {
            run?.let { it.end(); last = it }
            run = null
        }
    }

    fun record(on: Boolean) {
        wantRecording = on
    }

    /** The picture on screen, in full size. */
    fun picture(): Bitmap? = if (state != Phase.Playing) null else try { view?.getBitmap((h * source.shape).toInt().coerceAtLeast(w), h) } catch (e: OutOfMemoryError) { null }

    private inner class Run(val texture: SurfaceTexture, private var before: Run?) {
        private val worker = Thread({ work() }, "video")
        @Volatile private var ended = false
        @Volatile private var stream = 0L
        private val nap = Object()
        private var done = false
        private var release = false

        /** False when this run is already over. */
        @Synchronized fun releaseAtEnd(): Boolean {
            if (!done) release = true
            return !done
        }

        fun end() {
            ended = true
            stopStream()
            synchronized(nap) { nap.notifyAll() }
        }

        private fun stopStream() {
            val s = stream
            if (s != 0L) runCatching { Core.now("stop", "stream" to s) }
        }

        fun start() = worker.start()

        private fun work() {
            before?.worker?.join() // two decoders cannot share one screen
            before = null
            val surface = Surface(texture)
            var wait = 1000L
            while (!ended) {
                var played = false
                try {
                    play(surface) { played = true }
                    if (source.from != null && !ended) { state = Phase.Ended; break }
                } catch (e: CoreError) {
                    if (ended) break
                    Model.failed(source.device, e)
                    message = e.message ?: ""
                    if (e.kind == "login" || e.kind == "changed") { state = Phase.Login; break }
                    // "cut": the line broke after the login was sent. Trying again by itself could lock the account.
                    if (e.kind == "unsupported" || e.kind == "cut" || source.from != null) { state = Phase.Failed; break }
                } catch (e: Throwable) { // also when the phone runs out of memory
                    if (ended) break
                    Model.note("video: ${why(e)}")
                    message = "Your phone could not show this video. It may be busy with too many pictures."
                }
                if (ended) break
                state = Phase.Connecting
                if (played) wait = 1000
                synchronized(nap) { if (!ended) nap.wait(wait) }
                wait = (wait * 2).coerceAtMost(15_000)
            }
            surface.release()
            synchronized(this) {
                done = true
                if (release) texture.release()
            }
        }

        /** Phones can decode only a few videos in hardware, some just four. More cameras than that are decoded in software. */
        private fun decoder(mime: String, format: MediaFormat, surface: Surface): MediaCodec {
            fun ready(c: MediaCodec) = try { c.configure(format, surface, null, 0); c.start(); c } catch (e: Throwable) { c.release(); throw e }
            try {
                return ready(MediaCodec.createDecoderByType(mime))
            } catch (e: Exception) {
                val others = MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.filter { i -> !i.isEncoder && i.isSoftwareOnly && i.supportedTypes.any { it.equals(mime, true) } }
                for (i in others) runCatching { return ready(MediaCodec.createByCodecName(i.name)) }
                throw e
            }
        }

        private fun why(e: Throwable) = if (e is MediaCodec.CodecException) "decoder error ${e.errorCode}, ${e.diagnosticInfo}" else "$e"

        private fun play(surface: Surface, onPicture: () -> Unit) {
            val cam = runBlocking { Model.connect(source.device) }
            val info = Core.now("play", "cam" to cam, "profile" to source.quality.profile, "sound" to source.sound, "from" to source.from, "channel" to source.device.channels[source.channel].number) as JSONObject
            Model.looks(source.device, info)
            stream = info.getLong("stream")
            var recorder: Recorder? = null
            var speaker: Speaker? = null
            var codec: MediaCodec? = null
            var output: Thread? = null
            broken = false
            try {
                if (ended) return
                val video = info.getJSONObject("video")
                val format = videoFormat(video, w, h)
                val c = decoder(video.getString("mime"), format, surface).also { codec = it }
                val sound = info.optJSONObject("sound")
                hasSound = sound != null
                speaker = sound?.let { runCatching { Speaker(it) }.getOrNull() }
                output = thread(name = "screen") {
                    try {
                        show(c, onPicture)
                    } catch (e: Throwable) {
                        if (!ended) Model.note("screen: ${why(e)}")
                        broken = true
                        stopStream()
                    }
                }
                val buf = ByteBuffer.allocateDirect(3 shl 20)
                val meta = LongArray(3)
                var started = false
                while (!ended && !broken) {
                    val asked = System.nanoTime()
                    val n = Core.next(stream, buf, meta)
                    if (System.nanoTime() - asked > 5_000_000) waited = System.nanoTime()
                    if (n == -2) continue
                    if (n < 0) break
                    val (time, isVideo, key) = meta
                    if (wantRecording && recorder == null && state == Phase.Playing) {
                        recorder = runCatching { Recorder(app, source, videoFormat(video, w, h), sound) }.onFailure { Model.note("recording: $it"); Model.message = "Recording could not start. Is your phone full?"; wantRecording = false }.getOrNull()
                        recording = recorder != null
                    } else if (recorder != null && (!wantRecording || recorder!!.failed)) {
                        wantRecording = false
                        Model.message = recorder!!.finish()
                        recorder = null
                        recording = false
                    }
                    buf.clear().limit(n)
                    if (isVideo == 1L) {
                        if (!started && key == 0L) continue // the picture can only start at a complete one
                        started = true
                        recorder?.video(buf, n, time, key == 1L)
                        while (!ended && !broken) {
                            val i = c.dequeueInputBuffer(50_000)
                            if (i < 0) continue
                            buf.clear().limit(n)
                            c.getInputBuffer(i)!!.apply { clear(); put(buf) }
                            c.queueInputBuffer(i, 0, n, time, 0)
                            break
                        }
                    } else {
                        speaker?.play(buf, n, loud)
                        buf.clear().limit(n)
                        recorder?.sound(buf, n, time, speaker?.pcm)
                    }
                }
            } finally {
                stopStream()
                stream = 0
                finished = true
                output?.join()
                finished = false
                runCatching { codec?.stop() }
                codec?.release()
                speaker?.release()
                recorder?.let { Model.message = it.finish() }
                recording = false
                wantRecording = false
            }
        }

        @Volatile private var finished = false
        @Volatile private var broken = false
        /** When the app last had to wait for the camera. Live video that comes without any waiting is old: it stood in line. */
        @Volatile private var waited = System.nanoTime()

        /** Puts decoded pictures on screen at an even pace. */
        private fun show(c: MediaCodec, onPicture: () -> Unit) {
            val info = MediaCodec.BufferInfo()
            var base = 0L
            var hurry = false
            while (!ended && !finished) {
                val i = c.dequeueOutputBuffer(info, 20_000)
                if (i == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) {
                    val f = c.outputFormat
                    val crop = f.containsKey("crop-right") && f.containsKey("crop-bottom")
                    w = if (crop) f.getInteger("crop-right") - f.getInteger("crop-left") + 1 else f.getInteger(MediaFormat.KEY_WIDTH)
                    h = if (crop) f.getInteger("crop-bottom") - f.getInteger("crop-top") + 1 else f.getInteger(MediaFormat.KEY_HEIGHT)
                }
                if (i == MediaCodec.INFO_TRY_AGAIN_LATER && hurry) { hurry = false; base = 0 }
                if (i < 0) continue
                val now = System.nanoTime()
                val time = info.presentationTimeUs * 1000
                // After a break in the Wi-Fi, old pictures stand in line. Show them quickly until none is left, then the video is live again.
                if (source.from == null && now - waited > 400_000_000) hurry = true
                // A short waiting line hides uneven Wi-Fi. Start a new one after a jump.
                if (base == 0L || base + time < now - 150_000_000 || base + time > now + 400_000_000) base = now + 80_000_000 - time
                val early = (base + time - now) / 1_000_000
                if (early > 0 && !hurry) Thread.sleep(early)
                c.releaseOutputBuffer(i, true)
                if (state != Phase.Playing) { state = Phase.Playing; message = "" }
                val ms = info.presentationTimeUs / 1000
                if (ms - position > 250 || ms < position) position = ms
                onPicture()
            }
        }
    }
}

private fun videoFormat(v: JSONObject, w: Int, h: Int): MediaFormat {
    val mime = v.getString("mime")
    val setup = Base64.decode(v.getString("setup"), Base64.DEFAULT)
    return MediaFormat.createVideoFormat(mime, w.coerceAtLeast(16), h.coerceAtLeast(16)).apply {
        setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, 3 shl 20)
        setInteger("low-latency", 1)
        if (mime == MediaFormat.MIMETYPE_VIDEO_AVC) {
            // H.264 wants its two parts apart, H.265 wants all in one.
            val second = (4 until setup.size - 3).firstOrNull { setup[it].toInt() == 0 && setup[it + 1].toInt() == 0 && setup[it + 2].toInt() == 0 && setup[it + 3].toInt() == 1 } ?: setup.size
            setByteBuffer("csd-0", ByteBuffer.wrap(setup.copyOfRange(0, second)))
            if (second < setup.size) setByteBuffer("csd-1", ByteBuffer.wrap(setup.copyOfRange(second, setup.size)))
        } else {
            setByteBuffer("csd-0", ByteBuffer.wrap(setup))
        }
    }
}

private fun aacFormat(rate: Int, channels: Int, setup: ByteArray) = MediaFormat.createAudioFormat(MediaFormat.MIMETYPE_AUDIO_AAC, rate, channels).apply { setByteBuffer("csd-0", ByteBuffer.wrap(setup)) }

/** Turns the camera's sound into plain samples and plays them. */
private class Speaker(info: JSONObject) {
    private val mime = info.getString("mime")
    private val rate = info.getInt("clock")
    private val channels = info.getInt("channels").coerceIn(1, 2)
    private val aac = if (mime == MediaFormat.MIMETYPE_AUDIO_AAC) MediaCodec.createDecoderByType(mime).apply { configure(aacFormat(rate, channels, Base64.decode(info.getString("setup"), Base64.DEFAULT)), null, null, 0); start() } else null
    private var track: AudioTrack? = null
    /** The newest samples, for a recording that needs them. */
    var pcm: ShortArray? = null
        private set

    fun play(buf: ByteBuffer, n: Int, loud: Boolean) {
        val s = if (aac == null) ShortArray(n) { if (mime.endsWith("alaw")) alaw(buf.get(it).toInt() and 255) else ulaw(buf.get(it).toInt() and 255) } else decode(aac, buf, n)
        pcm = if (aac == null) s else null
        if (!loud) { track?.let { it.pause(); it.flush() }; return }
        val t = track ?: AudioTrack.Builder()
            .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build())
            .setAudioFormat(AudioFormat.Builder().setEncoding(AudioFormat.ENCODING_PCM_16BIT).setSampleRate(rate).setChannelMask(if (channels == 2) AudioFormat.CHANNEL_OUT_STEREO else AudioFormat.CHANNEL_OUT_MONO).build())
            .setBufferSizeInBytes(rate * channels / 2).build().also { track = it }
        if (t.playState != AudioTrack.PLAYSTATE_PLAYING) t.play()
        t.write(s, 0, s.size, AudioTrack.WRITE_NON_BLOCKING)
    }

    private fun decode(c: MediaCodec, buf: ByteBuffer, n: Int): ShortArray {
        val i = c.dequeueInputBuffer(5_000)
        if (i >= 0) { c.getInputBuffer(i)!!.apply { clear(); put(buf) }; c.queueInputBuffer(i, 0, n, 0, 0) }
        var out = ShortArray(0)
        val info = MediaCodec.BufferInfo()
        while (true) {
            val o = c.dequeueOutputBuffer(info, 0)
            if (o == MediaCodec.INFO_TRY_AGAIN_LATER) return out
            if (o < 0) continue
            val b = c.getOutputBuffer(o)!!.order(java.nio.ByteOrder.nativeOrder()).asShortBuffer()
            out += ShortArray(info.size / 2).also { b.get(it) }
            c.releaseOutputBuffer(o, false)
        }
    }

    fun release() {
        track?.release()
        runCatching { aac?.stop() }
        aac?.release()
    }

    private fun alaw(b: Int): Short {
        val a = b xor 0x55
        val seg = a and 0x70 shr 4
        val t = (a and 15 shl 4) + if (seg == 0) 8 else 0x108
        val v = if (seg > 1) t shl seg - 1 else t
        return (if (a and 0x80 != 0) v else -v).toShort()
    }

    private fun ulaw(b: Int): Short {
        val u = b.inv() and 255
        val t = (u and 15 shl 3) + 0x84 shl (u and 0x70 shr 4)
        return (if (u and 0x80 != 0) 0x84 - t else t - 0x84).toShort()
    }
}

private fun fileName(s: Source) = "${s.device.title(s.channel).replace(Regex("[^\\p{L}\\p{N} _-]"), "_")} ${LocalDateTime.now().format(DateTimeFormatter.ofPattern("yyyy-MM-dd HH-mm-ss"))}"

private fun newFile(app: Context, name: String, mime: String): Uri {
    val video = mime.startsWith("video")
    val v = ContentValues().apply {
        put(MediaStore.MediaColumns.DISPLAY_NAME, name)
        put(MediaStore.MediaColumns.MIME_TYPE, mime)
        put(MediaStore.MediaColumns.RELATIVE_PATH, (if (video) Environment.DIRECTORY_MOVIES else Environment.DIRECTORY_PICTURES) + "/CCTV Manager")
        put(MediaStore.MediaColumns.IS_PENDING, 1)
    }
    return app.contentResolver.insert(if (video) MediaStore.Video.Media.EXTERNAL_CONTENT_URI else MediaStore.Images.Media.EXTERNAL_CONTENT_URI, v) ?: error("no storage")
}

private fun ready(app: Context, uri: Uri) = app.contentResolver.update(uri, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null)

/** Saves a photo in the gallery. Gives the message for the user. */
fun savePhoto(app: Context, s: Source, b: Bitmap): String = runCatching {
    val uri = newFile(app, fileName(s) + ".jpg", "image/jpeg")
    app.contentResolver.openOutputStream(uri)!!.use { check(b.compress(Bitmap.CompressFormat.JPEG, 95, it)) }
    ready(app, uri)
    "Photo saved in your gallery"
}.getOrElse { Model.note("photo: $it"); "The photo could not be saved. Is your phone full?" }

/** Writes the camera's own video to a file, without losing quality. */
private class Recorder(private val app: Context, source: Source, video: MediaFormat, sound: JSONObject?) {
    private val uri = newFile(app, fileName(source) + ".mp4", "video/mp4")
    private val fd = app.contentResolver.openFileDescriptor(uri, "rw")!!
    private val muxer = MediaMuxer(fd.fileDescriptor, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
    private val videoTrack = muxer.addTrack(video)
    private var soundTrack = -1
    private var encoder: MediaCodec? = null
    private val info = MediaCodec.BufferInfo()
    private var start = -1L
    private var lastVideo = -1L
    private var lastSound = -1L
    private var samples = 0L
    /** The phone is full, or the file is gone. */
    var failed = false
        private set

    init {
        if (sound != null) {
            val rate = sound.getInt("clock")
            if (sound.getString("mime") == MediaFormat.MIMETYPE_AUDIO_AAC) {
                soundTrack = muxer.addTrack(aacFormat(rate, sound.getInt("channels").coerceIn(1, 2), Base64.decode(sound.getString("setup"), Base64.DEFAULT)))
            } else if (rate == 8000) {
                // MP4 files cannot hold phone-style sound, so turn it into AAC. These two bytes say: AAC-LC, 8000 Hz, one channel.
                encoder = runCatching {
                    MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_AUDIO_AAC).apply {
                        configure(MediaFormat.createAudioFormat(MediaFormat.MIMETYPE_AUDIO_AAC, rate, 1).apply {
                            setInteger(MediaFormat.KEY_BIT_RATE, 24_000)
                            setInteger(MediaFormat.KEY_AAC_PROFILE, MediaCodecInfo.CodecProfileLevel.AACObjectLC)
                        }, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
                        start()
                    }
                }.getOrNull()
                if (encoder != null) soundTrack = muxer.addTrack(aacFormat(rate, 1, byteArrayOf(0x15, 0x88.toByte())))
            }
        }
        muxer.start()
    }

    private fun write(track: Int, buf: ByteBuffer, at: Int, n: Int, time: Long, key: Boolean) {
        if (failed) return
        info.set(at, n, time, if (key) MediaCodec.BUFFER_FLAG_KEY_FRAME else 0)
        runCatching { muxer.writeSampleData(track, buf, info) }.onFailure { failed = true; Model.note("recording: $it") }
    }

    fun video(buf: ByteBuffer, n: Int, time: Long, key: Boolean) {
        if (start < 0) { if (!key) return; start = time }
        if (time - start <= lastVideo) return
        lastVideo = time - start
        write(videoTrack, buf, 0, n, lastVideo, key)
    }

    fun sound(buf: ByteBuffer, n: Int, time: Long, pcm: ShortArray?) {
        if (start < 0 || soundTrack < 0) return
        val c = encoder
        if (c == null) {
            if (time - start <= lastSound || time < start) return
            lastSound = time - start
            write(soundTrack, buf, 0, n, lastSound, true)
            return
        }
        val i = if (pcm == null) -1 else c.dequeueInputBuffer(5_000)
        if (i >= 0) {
            c.getInputBuffer(i)!!.apply { clear(); order(java.nio.ByteOrder.nativeOrder()); asShortBuffer().put(pcm!!) }
            c.queueInputBuffer(i, 0, pcm!!.size * 2, samples * 1_000_000 / 8000, 0)
            samples += pcm.size
        }
        val b = MediaCodec.BufferInfo()
        while (true) {
            val o = c.dequeueOutputBuffer(b, 0)
            if (o == MediaCodec.INFO_TRY_AGAIN_LATER) return
            if (o < 0) continue
            if (b.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG == 0 && b.size > 0 && b.presentationTimeUs > lastSound) {
                lastSound = b.presentationTimeUs
                write(soundTrack, c.getOutputBuffer(o)!!, b.offset, b.size, lastSound, true)
            }
            c.releaseOutputBuffer(o, false)
        }
    }

    /** Gives the message for the user. */
    fun finish(): String {
        runCatching { encoder?.stop() }
        encoder?.release()
        val ok = lastVideo > 0 && runCatching { muxer.stop() }.isSuccess
        runCatching { muxer.release() }
        runCatching { fd.close() }
        runCatching { if (ok) ready(app, uri) else app.contentResolver.delete(uri, null, null) }
        return if (ok && !failed) "Video saved in your gallery" else if (ok) "Your phone may be full. The first part of the video is in your gallery." else "Nothing was recorded. Please try again."
    }
}
