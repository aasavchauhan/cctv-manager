package app.cctvmanager

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.DirectionsRun
import androidx.compose.material.icons.automirrored.rounded.VolumeOff
import androidx.compose.material.icons.automirrored.rounded.VolumeUp
import androidx.compose.material.icons.rounded.Forward30
import androidx.compose.material.icons.rounded.History
import androidx.compose.material.icons.rounded.PhotoCamera
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.Replay30
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.dp
import java.time.LocalDate
import java.time.LocalTime
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray

private const val DAY = 86_400f

/** Saved video, in seconds since midnight. */
private data class Piece(val start: Int, val end: Int, val motion: Boolean)

private fun clock(s: Float) = s.toInt().coerceIn(0, 86_399).let { "%02d:%02d:%02d".format(it / 3600, it % 3600 / 60, it % 60) }

@Composable
fun RecordingsScreen(onAdd: () -> Unit) {
    val recorders = Model.devices.filter { it.recorder }
    val d = recorders.firstOrNull()
    Column(Modifier.fillMaxSize().statusBarsPadding()) {
        Title("Recordings")
        if (d == null || d.channels.isEmpty()) Empty(Icons.Rounded.History, "Add your recorder", "The recorder box keeps the old video of all cameras. Add it once, and pick any day and time here.", "Find my recorder", onAdd)
        else Recordings(d)
    }
}

@Composable
private fun Recordings(d: Device) {
    val app = LocalContext.current.applicationContext
    val scope = rememberCoroutineScope()
    var channel by remember(d.id, d.channels.size) { mutableIntStateOf(0) }
    var day by remember { mutableStateOf(LocalDate.now()) }
    var pieces by remember { mutableStateOf<List<Piece>?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    var at by remember { mutableFloatStateOf(0f) }
    var moving by remember { mutableStateOf(false) }
    var loud by remember { mutableStateOf(false) }
    var player by remember { mutableStateOf<Player?>(null) }
    var from by remember { mutableFloatStateOf(0f) }

    fun play(s: Float) {
        val list = pieces ?: return
        // In a gap, go to the next saved video.
        val p = list.firstOrNull { it.end > s + 1 } ?: list.lastOrNull() ?: return
        val t = if (p.end <= s + 1) (p.end - 30f).coerceAtLeast(p.start.toFloat()) else s.coerceAtLeast(p.start.toFloat())
        at = t
        from = t
        player = Player(app, Source(d, channel, hd = true, sound = true, from = "$day ${clock(t)}"))
    }

    LaunchedEffect(d.id, d.pass, channel, day, Model.network) {
        pieces = null; problem = null; player = null
        try {
            val r = Model.ask(d, "recordings", "channel" to d.channels[channel].number, "day" to day.toString()) as JSONArray
            fun sec(s: String) = LocalTime.parse(s.substring(11)).toSecondOfDay().let { if (s.startsWith(day.toString())) it else if (s < day.toString()) 0 else 86_400 }
            pieces = r.objects().map { Piece(sec(it.getString("start")), sec(it.getString("end")), it.getBoolean("motion")) }
            at = pieces!!.lastOrNull()?.let { (it.end - 60f).coerceAtLeast(it.start.toFloat()) } ?: 43_200f
        } catch (e: Exception) {
            problem = plain(e)
        }
    }
    val p = player
    p?.loud = loud
    LaunchedEffect(p?.position) { if (p != null && !moving && p.state == Player.Phase.Playing) at = (from + p.position / 1000f).coerceAtMost(DAY - 1) }

    if (d.channels.size > 1) Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp), Arrangement.spacedBy(8.dp)) {
        d.channels.indices.forEach { Chip(d.title(it), it == channel) { channel = it } }
    }
    Night {
        Box(Modifier.padding(top = 12.dp).fillMaxWidth().height(videoHeight()).background(Color.Black), Alignment.Center) {
            if (p != null) {
                Zoom(p, Modifier.fillMaxSize()) {}
                Cover(p) {}
            } else when {
                problem != null -> Text(problem!!, Modifier.padding(24.dp), color = Soft)
                pieces == null -> CircularProgressIndicator(Modifier.size(28.dp), Accent, 2.5.dp)
                pieces!!.isEmpty() -> Text("Nothing was saved on this day", color = Soft)
                else -> Box(Modifier.size(68.dp).clip(CircleShape).background(Amber).clickable { play(at) }, Alignment.Center) { Icon(Icons.Rounded.PlayArrow, "Play", Modifier.size(38.dp), OnAmber) }
            }
        }
    }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 20.dp)) {
        item {
            Timeline(pieces.orEmpty(), at, { at = it; moving = true }) { moving = false; play(at) }
            Row(Modifier.fillMaxWidth().padding(horizontal = 24.dp), Arrangement.SpaceBetween) {
                val on = p?.state == Player.Phase.Playing
                RoundIcon(Icons.Rounded.Replay30, "Back 30 seconds", p != null) { play((at - 30).coerceAtLeast(0f)) }
                RoundIcon(Icons.Rounded.Forward30, "Forward 30 seconds", p != null) { play(at + 30) }
                RoundIcon(Icons.Rounded.PhotoCamera, "Save a photo", on) { p?.picture()?.let { b -> scope.launch { Model.message = withContext(Dispatchers.IO) { savePhoto(app, p.source, b) } } } }
                RoundIcon(if (loud) Icons.AutoMirrored.Rounded.VolumeUp else Icons.AutoMirrored.Rounded.VolumeOff, if (loud) "Turn sound off" else "Turn sound on", p?.hasSound == true, loud) { loud = !loud }
            }
            LazyRow(Modifier.padding(top = 20.dp), contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                items((0L..60L).toList()) { back ->
                    val x = LocalDate.now().minusDays(back)
                    Chip(when (back) { 0L -> "Today"; 1L -> "Yesterday"; else -> x.format(DateTimeFormatter.ofPattern("EEE d MMM", Locale.getDefault())) }, x == day) { day = x }
                }
            }
        }
        val motion = pieces.orEmpty().filter { it.motion }.reversed()
        if (motion.isNotEmpty()) {
            item { Text("Movement", Modifier.padding(start = 20.dp, top = 24.dp, bottom = 4.dp), color = Soft, style = MaterialTheme.typography.labelMedium) }
            items(motion) { m -> RowLine(clock(m.start.toFloat()), length(m.end - m.start), Icons.AutoMirrored.Rounded.DirectionsRun, Accent, { play(m.start.toFloat()) }) }
        }
    }
}

/** The day as a ruler. Drag it under the needle, or pinch to see more or less of the day. */
@Composable
private fun Timeline(pieces: List<Piece>, at: Float, onMove: (Float) -> Unit, onDone: () -> Unit) {
    var hour by remember { mutableFloatStateOf(110f) } // width of one hour, in dp
    val now by rememberUpdatedState(at)
    val move by rememberUpdatedState(onMove)
    val done by rememberUpdatedState(onDone)
    val measure = rememberTextMeasurer()
    val (raised, line, ink, accent) = listOf(Raised, Line, Ink, Accent)
    val small = MaterialTheme.typography.labelMedium.copy(color = Soft)
    Column(Modifier.padding(vertical = 14.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Text(clock(at), style = MaterialTheme.typography.titleLarge.copy(fontFeatureSettings = "tnum"))
        Canvas(Modifier.padding(top = 8.dp).fillMaxWidth().height(76.dp).background(Card).semantics { contentDescription = "Time ruler, now at ${clock(at)}" }.pointerInput(Unit) {
            awaitEachGesture {
                awaitFirstDown()
                var pos = now
                var moved = false
                while (true) {
                    val e = awaitPointerEvent()
                    if (e.changes.none { it.pressed }) break
                    val (zoom, pan) = e.calculateZoom() to e.calculatePan()
                    if (zoom != 1f) hour = (hour * zoom).coerceIn(24f, 1500f)
                    if (pan.x != 0f && (moved || kotlin.math.abs(pan.x) > .5f)) {
                        moved = true
                        pos = (pos - pan.x / (hour * density) * 3600).coerceIn(0f, DAY - 1)
                        move(pos)
                        e.changes.forEach { if (it.positionChanged()) it.consume() }
                    }
                }
                if (moved) done()
            }
        }) {
            val perSecond = hour * density / 3600
            fun x(s: Float) = size.width / 2 + (s - at) * perSecond
            val (top, tall) = 30.dp.toPx() to 30.dp.toPx()
            drawRect(raised, Offset(x(0f).coerceAtLeast(0f), top), Size((x(DAY).coerceAtMost(size.width) - x(0f).coerceAtLeast(0f)).coerceAtLeast(0f), tall))
            pieces.sortedBy { it.motion }.forEach {
                val (a, b) = x(it.start.toFloat()).coerceAtLeast(0f) to x(it.end.toFloat()).coerceAtMost(size.width)
                if (b > a) drawRect(if (it.motion) accent else Color(0xFF6C8FAA), Offset(a, top), Size((b - a).coerceAtLeast(2f), tall))
            }
            val step = when { hour > 900 -> 300; hour > 300 -> 900; hour > 150 -> 1800; hour > 60 -> 3600; else -> 10_800 }
            for (s in 0..86_400 step step) {
                val at1 = x(s.toFloat())
                if (at1 < -80 || at1 > size.width + 80) continue
                drawLine(line, Offset(at1, top - 6.dp.toPx()), Offset(at1, top), 1.dp.toPx())
                val t = measure.measure("%02d:%02d".format(s / 3600 % 24, s % 3600 / 60), small)
                drawText(t, topLeft = Offset(at1 - t.size.width / 2, 4.dp.toPx()))
            }
            drawRoundRect(ink, Offset(size.width / 2 - 1.5.dp.toPx(), 22.dp.toPx()), Size(3.dp.toPx(), 48.dp.toPx()), CornerRadius(2.dp.toPx()))
        }
    }
}
