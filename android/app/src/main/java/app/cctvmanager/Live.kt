package app.cctvmanager

import android.app.Activity
import android.content.pm.ActivityInfo
import android.content.res.Configuration
import android.graphics.SurfaceTexture
import android.view.TextureView
import android.view.WindowManager
import android.view.accessibility.AccessibilityManager
import androidx.activity.compose.LocalActivity
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.Image
import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.rememberTransformableState
import androidx.compose.foundation.gestures.transformable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.automirrored.rounded.VolumeOff
import androidx.compose.material.icons.automirrored.rounded.VolumeUp
import androidx.compose.material.icons.rounded.GridView
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.PhotoCamera
import androidx.compose.material.icons.rounded.ScreenRotation
import androidx.compose.material.icons.rounded.Tune
import androidx.compose.material.icons.rounded.Videocam
import androidx.compose.material.icons.rounded.VideocamOff
import androidx.compose.material.icons.rounded.WifiOff
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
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
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.isSpecified
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalAccessibilityManager
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.compose.LifecycleStartEffect
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Shows a player. It plays only while it is on screen. */
@Composable
fun Video(player: Player, modifier: Modifier = Modifier) = key(player) {
    AndroidView({ c ->
        TextureView(c).apply {
            isOpaque = false
            surfaceTextureListener = object : TextureView.SurfaceTextureListener {
                override fun onSurfaceTextureAvailable(t: SurfaceTexture, w: Int, h: Int) = player.attach(this@apply, t)
                override fun onSurfaceTextureSizeChanged(t: SurfaceTexture, w: Int, h: Int) {}
                override fun onSurfaceTextureUpdated(t: SurfaceTexture) {}
                override fun onSurfaceTextureDestroyed(t: SurfaceTexture): Boolean { player.detach(t); return false }
            }
        }
    }, modifier)
    LifecycleStartEffect(player) { player.resume(); onStopOrDispose { player.pause() } }
    LaunchedEffect(player) { Model.thumb(player.source.thumb) }
    // Still pictures for the home page.
    LaunchedEffect(player, player.state) { if (player.state == Player.Phase.Playing && player.source.from == null) { delay(1500); while (true) { player.keepStill(); delay(20_000) } } }
    // Start again right away when the phone joins another network.
    val first = remember { Model.network }
    LaunchedEffect(Model.network) { if (Model.network != first && player.state != Player.Phase.Playing) player.again() }
}

/** A wide picture, but never more than half of the screen, so the controls stay visible when the phone is held sideways. */
@Composable
fun videoHeight() = LocalConfiguration.current.let { minOf(it.screenWidthDp * 9 / 16, it.screenHeightDp / 2) }.dp

/** The last picture, a sign of life or a problem. It fades away when the video starts. With [small], one short line and no button: a tap opens the camera, where the rest fits. */
@Composable
fun BoxScope.Cover(player: Player, small: Boolean = false, onLogin: () -> Unit) {
    val playing = player.state == Player.Phase.Playing
    // Read only while drawing, so that a fade does not build everything again for each frame.
    val seen = animateFloatAsState(if (playing) 0f else 1f, tween(if (playing) Motion.SLOW else Motion.FAST), label = "cover")
    val gone by remember { derivedStateOf { seen.value == 0f } }
    if (gone) return
    val login = player.state == Player.Phase.Login
    val guest = player.source.device.guest
    val changed = Model.refused[player.source.device.id] == "changed"
    val away = Model.up[player.source.device.id] == false
    val waiting = player.state == Player.Phase.Connecting && !away
    var slow by remember(player) { mutableStateOf(false) }
    LaunchedEffect(player, player.state) { slow = false; if (player.state == Player.Phase.Connecting) { delay(8000); slow = true } }
    Box(Modifier.matchParentSize().graphicsLayer { alpha = seen.value }, Alignment.Center) {
        // Not for old video: it would show the camera as it looks today.
        if (player.source.from == null) Model.thumbs[player.source.thumb]?.let { b -> Image(remember(b) { b.asImageBitmap() }, null, Modifier.matchParentSize(), contentScale = ContentScale.Fit, alpha = if (waiting || playing) .55f else .25f) }
        if (waiting) Box(Modifier.matchParentSize().shimmer())
        val short = when {
            !small || playing -> null
            login -> if (changed) "Another device?" else if (guest) "Invite ended" else "Password needed"
            player.state == Player.Phase.Failed -> "No video"
            away -> "Not answering"
            else -> null
        }
        if (short != null) Column(Modifier.padding(horizontal = 8.dp).padding(bottom = 14.dp), horizontalAlignment = Alignment.CenterHorizontally) {
            Icon(if (login) Icons.Rounded.Lock else if (away) Icons.Rounded.WifiOff else Icons.Rounded.VideocamOff, null, Modifier.size(22.dp), Soft)
            Text(short, Modifier.padding(top = 4.dp), style = MaterialTheme.typography.labelMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
        } else Column(Modifier.padding(16.dp), horizontalAlignment = Alignment.CenterHorizontally) {
            when {
                playing -> {}
                login -> {
                    Text(if (changed) "This does not look like the same device" else if (guest) "This invite does not work any more" else "The password was not accepted", style = MaterialTheme.typography.bodyMedium, textAlign = TextAlign.Center)
                    Spacer(Modifier.height(10.dp)); Big(if (guest) "What now?" else if (changed) "Look into it" else "Sign in", onClick = onLogin)
                }
                player.state == Player.Phase.Failed -> {
                    Text(player.message, style = MaterialTheme.typography.bodyMedium, textAlign = TextAlign.Center)
                    TextButton({ player.again() }) { Text("Try again") }
                }
                player.state == Player.Phase.Ended -> Text("End of the recording", style = MaterialTheme.typography.bodyMedium)
                away -> { Icon(Icons.Rounded.WifiOff, null, Modifier.size(26.dp), Soft); Spacer(Modifier.height(8.dp)); Text("Not answering", style = MaterialTheme.typography.bodyMedium) }
                else -> {
                    CircularProgressIndicator(Modifier.size(26.dp), Accent, 2.5.dp)
                    if (!small) AnimatedVisibility(slow) { Text(player.message.ifEmpty { "Still trying to reach this camera" } + if (player.source.hd && player.source.from == null && player.source.device.channels[player.source.channel].streams.size > 1) " Tap HD for a smaller picture." else "", Modifier.padding(top = 10.dp), style = MaterialTheme.typography.bodyMedium, textAlign = TextAlign.Center) }
                }
            }
        }
    }
}

private const val GAP = 10

/** [side] is extra room left and right. With [bigFirst] the first camera takes a whole row. */
class Fit(val columns: Int, val side: Float, val bigFirst: Boolean)

/**
 * Shows all cameras at once and as big as possible. Tiles may get a little narrower for that.
 * When there are too many, they stay big enough to see something, and the page scrolls.
 */
fun bestFit(count: Int, width: Float, height: Float): Fit {
    fun rows(c: Int) = (count + c - 1) / c
    fun full(c: Int) = (width - GAP * (c - 1)) / c
    fun tile(c: Int) = minOf(full(c), (height - GAP * (rows(c) - 1)) / rows(c) * 16 / 9)
    val fits = (1..minOf(count, 5)).filter { tile(it) >= 150 }
    val c = fits.firstOrNull { tile(it) >= full(it) * .85f } ?: fits.maxByOrNull { tile(it) }
        ?: return Fit((1..5).lastOrNull { full(it) >= 160 } ?: 1, 0f, false)
    val big = c == 2 && count % 2 == 1 && width * 9 / 16 + (rows(c) - 1) * (full(c) * 9 / 16 + GAP) <= height
    return Fit(c, if (big) 0f else (width - tile(c) * c - GAP * (c - 1)) / 2, big)
}

@Composable
fun LiveScreen(onWatch: (Device, Int) -> Unit, onAdd: () -> Unit, onHelp: () -> Unit) {
    val tiles = Model.devices.filter { it.live }.flatMap { d -> d.channels.indices.map { d to it } }
    val away = Model.devices.isNotEmpty() && Model.devices.all { Model.up[it.id] == false }
    var menu by remember { mutableStateOf(false) }
    Column(Modifier.fillMaxSize().statusBarsPadding()) {
        Title("Live") {
            if (tiles.size > 1) Box {
                IconButton({ menu = true }) { Icon(Icons.Rounded.GridView, "Layout", tint = Soft) }
                DropdownMenu(menu, { menu = false }, containerColor = Card, shape = RoundedCornerShape(14.dp)) {
                    listOf("Best fit", "1 column", "2 columns", "3 columns").forEachIndexed { i, name ->
                        DropdownMenuItem({ Text(name, style = MaterialTheme.typography.bodyLarge) }, { Model.columns = i; Model.save(); menu = false }, trailingIcon = { if (Model.columns == i) Tick() })
                    }
                }
            }
        }
        if (tiles.isEmpty()) Empty(Icons.Rounded.Videocam, "No cameras yet", "Connect your phone to the same Wi-Fi as your cameras. The app finds them for you.", "Find my cameras", onAdd)
        else BoxWithConstraints(Modifier.fillMaxSize()) {
            val fit = if (Model.columns == 0) bestFit(tiles.size, maxWidth.value - 24, maxHeight.value - 12) else Fit(Model.columns, 0f, false)
            LazyVerticalGrid(GridCells.Fixed(fit.columns), Modifier.fillMaxSize(), contentPadding = PaddingValues(start = (12 + fit.side).dp, end = (12 + fit.side).dp, bottom = 12.dp),
                verticalArrangement = Arrangement.spacedBy(GAP.dp), horizontalArrangement = Arrangement.spacedBy(GAP.dp)) {
                if (away) item(span = { GridItemSpan(maxLineSpan) }) { Trouble(Modifier.animateItem(), onHelp) }
                items(tiles, { (d, c) -> "${d.id}-$c-${d.channels[c].streams.hashCode()}-${d.pass.hashCode()}" }, { GridItemSpan(if (fit.bigFirst && it == tiles.first()) maxLineSpan else 1) }) { (d, c) -> Box(Modifier.animateItem()) { Night { Tile(d, c) { onWatch(d, c) } } } }
            }
        }
    }
}

@Composable
private fun Tile(d: Device, channel: Int, onWatch: () -> Unit) {
    val app = LocalContext.current.applicationContext
    val player = remember(d.id, d.pass, d.ip, channel) { Player(app, Source(d, channel, hd = false)) }
    val dot by animateColorAsState(if (player.state == Player.Phase.Playing) Good else Soft, label = "dot")
    val touch = remember { MutableInteractionSource() }
    Box(Modifier.bounce(touch).fillMaxWidth().aspectRatio(16 / 9f).clip(RoundedCornerShape(16.dp)).background(Card).clickable(touch, LocalIndication.current, onClickLabel = "Open ${d.title(channel)}", onClick = onWatch)) {
        Video(player, Modifier.matchParentSize())
        Cover(player, small = true) {}
        Row(Modifier.align(Alignment.BottomStart).fillMaxWidth().background(Brush.verticalGradient(listOf(Color.Transparent, Color(0xB3000000)))).padding(start = 14.dp, end = 14.dp, top = 26.dp, bottom = 10.dp), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.size(8.dp).clip(CircleShape).background(dot))
            Spacer(Modifier.width(8.dp))
            Text(d.title(channel), color = Color.White, style = MaterialTheme.typography.labelLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
}

/** A picture that can be zoomed with two fingers or a double tap. */
@Composable
fun Zoom(player: Player, modifier: Modifier = Modifier, onTap: () -> Unit) {
    var zoom by remember(player) { mutableFloatStateOf(1f) }
    var move by remember(player) { mutableStateOf(Offset.Zero) }
    var box by remember { mutableStateOf(IntSize.Zero) }
    var picture by remember { mutableStateOf(IntSize.Zero) }
    val scope = rememberCoroutineScope()
    var glide by remember { mutableStateOf<Job?>(null) }
    /** The picture never leaves the screen, and it moves only where it is bigger than the screen. */
    fun keep(o: Offset, z: Float): Offset {
        val x = ((picture.width * z - box.width) / 2).coerceAtLeast(0f)
        val y = ((picture.height * z - box.height) / 2).coerceAtLeast(0f)
        return Offset(o.x.coerceIn(-x, x), o.y.coerceIn(-y, y))
    }
    val state = rememberTransformableState { middle, z, pan, _ ->
        glide?.cancel()
        val to = (zoom * z).coerceIn(1f, 8f)
        val k = to / zoom
        // What lies under the fingers stays under them.
        val c = if (middle.isSpecified) middle - Offset(box.width / 2f, box.height / 2f) else Offset.Zero
        move = keep(move * k + c * (1 - k) + pan, to)
        zoom = to
    }
    // The picture gets another size when the phone is turned.
    LaunchedEffect(box, picture) { move = keep(move, zoom) }
    // The touch code below starts once and stays, so it must always find the newest answer to a tap.
    val tap by rememberUpdatedState(onTap)
    Box(
        modifier.clip(RoundedCornerShape(0.dp)).onSizeChanged { box = it }.transformable(state, canPan = { zoom > 1f }).pointerInput(player) {
            detectTapGestures(onTap = { tap() }, onDoubleTap = { p ->
                val (z0, m0) = zoom to move
                val z1 = if (z0 > 1f) 1f else 3f
                val m1 = if (z1 == 1f) Offset.Zero else keep(Offset(box.width / 2 - p.x, box.height / 2 - p.y) * 2f, z1)
                glide?.cancel()
                glide = scope.launch { animate(0f, 1f, animationSpec = tween(Motion.NORMAL, easing = FastOutSlowInEasing)) { t, _ -> zoom = z0 + (z1 - z0) * t; move = m0 + (m1 - m0) * t }; zoom = z1; move = m1 }
            })
        },
        Alignment.Center,
    ) {
        Video(player, Modifier.aspectRatio(player.source.shape).onSizeChanged { picture = it }.graphicsLayer { scaleX = zoom; scaleY = zoom; translationX = move.x; translationY = move.y })
    }
}

@Composable
fun WatchScreen(d: Device, channel: Int, onBack: () -> Unit, onSettings: () -> Unit) {
    val app = LocalContext.current.applicationContext
    val activity = LocalActivity.current
    val scope = rememberCoroutineScope()
    // Away from home the internet of the house or the phone is often too slow for the big picture.
    var hd by remember { mutableStateOf(Model.near[d.id] != false) }
    var signIn by remember { mutableStateOf(false) }
    var loud by remember { mutableStateOf(false) }
    var bars by remember { mutableStateOf(true) }
    var touched by remember { mutableIntStateOf(0) }
    val player = remember(d.id, d.pass, d.ip, channel, hd) { Player(app, Source(d, channel, hd, sound = true)) }
    val wide = LocalConfiguration.current.orientation == Configuration.ORIENTATION_LANDSCAPE
    player.loud = loud
    AwakeAndFull(activity, wide)
    // Some people need more time to reach a button. Their phone says how much.
    val stay = LocalAccessibilityManager.current?.calculateRecommendedTimeoutMillis(4000L, containsIcons = true, containsText = true, containsControls = true) ?: 4000L
    // While it records, the way to stop it stays on screen. Somebody who cannot see the picture needs the buttons all the time.
    val reader = app.getSystemService(AccessibilityManager::class.java).isTouchExplorationEnabled
    LaunchedEffect(bars, touched, wide, player.state, player.recording) {
        if (player.recording || reader) bars = true
        else if (bars && wide && player.state == Player.Phase.Playing) { delay(stay); bars = false }
    }
    fun tap() { if (wide) bars = !bars; touched++ }

    val flash = remember { Animatable(0f) }
    val buzz = LocalHapticFeedback.current
    fun photo() {
        val b = player.picture() ?: run { Model.message = "The photo could not be taken. Please try again."; return }
        buzz.performHapticFeedback(HapticFeedbackType.LongPress)
        scope.launch { flash.snapTo(.3f); flash.animateTo(0f, tween(Motion.NORMAL)) }
        scope.launch { Model.message = withContext(Dispatchers.IO) { savePhoto(app, player.source, b) } }
    }

    val streams = d.channels[channel].streams
    val controls: @Composable (Modifier) -> Unit = { m ->
        Row(m.fillMaxWidth(), Arrangement.SpaceEvenly, Alignment.CenterVertically) {
            RoundIcon(if (loud) Icons.AutoMirrored.Rounded.VolumeUp else Icons.AutoMirrored.Rounded.VolumeOff, if (loud) "Turn sound off" else "Turn sound on", player.hasSound, loud) { loud = !loud; touched++ }
            RoundIcon(Icons.Rounded.PhotoCamera, "Take a photo", player.state == Player.Phase.Playing) { photo(); touched++ }
            RecordButton(player.recording, player.state == Player.Phase.Playing) { buzz.performHapticFeedback(HapticFeedbackType.LongPress); player.record(!player.recording); touched++ }
            val touch = remember { MutableInteractionSource() }
            val choice = streams.size > 1 && !player.recording
            val fill by animateColorAsState(if (hd && choice) Amber else Raised, label = "button")
            Box(Modifier.bounce(touch, .9f).size(52.dp).clip(CircleShape).background(fill).toggleable(hd, touch, LocalIndication.current, choice, Role.Switch) { hd = it; touched++ }.semantics { contentDescription = "Best quality" }, Alignment.Center) {
                Text("HD", color = if (!choice) Color(0xFF6A727B) else if (hd) OnAmber else Ink, style = MaterialTheme.typography.labelLarge)
            }
            RoundIcon(Icons.Rounded.ScreenRotation, "Turn the picture") {
                activity?.requestedOrientation = if (wide) ActivityInfo.SCREEN_ORIENTATION_PORTRAIT else ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
            }
        }
    }
    val top: @Composable (Modifier) -> Unit = { m ->
        Row(m.fillMaxWidth().padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton(onBack) { Icon(Icons.AutoMirrored.Rounded.ArrowBack, "Back", tint = Color.White) }
            Column(Modifier.weight(1f).padding(start = 4.dp)) {
                Text(d.title(channel), color = Color.White, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(if (player.recording) "Recording" else when (player.state) { Player.Phase.Playing -> "Live · ${player.w} × ${player.h}"; Player.Phase.Connecting -> "Connecting"; else -> "No video" }, color = if (player.recording) Bad else Soft, style = MaterialTheme.typography.labelMedium)
            }
            if (!d.guest) IconButton(onSettings) { Icon(Icons.Rounded.Tune, "Camera settings", tint = Color.White) }
        }
    }

    // One layout for both directions, so the video keeps playing when the phone turns.
    Box(Modifier.fillMaxSize().background(Color.Black)) {
        Zoom(player, Modifier.fillMaxSize().semantics { if (wide) onClick("Show or hide the buttons") { tap(); true } }) { tap() }
        Cover(player) { signIn = true }
        Box(Modifier.fillMaxSize().graphicsLayer { alpha = flash.value }.background(Color.White))
        AnimatedVisibility(bars || !wide, Modifier.align(Alignment.TopCenter), fadeIn(), fadeOut()) {
            top(Modifier.background(Brush.verticalGradient(listOf(Color(0xB3000000), Color.Transparent))).windowInsetsPadding(WindowInsets.safeDrawing).padding(bottom = 16.dp))
        }
        AnimatedVisibility(bars || !wide, Modifier.align(Alignment.BottomCenter), fadeIn(), fadeOut()) {
            controls(Modifier.background(Brush.verticalGradient(listOf(Color.Transparent, Color(0xB3000000)))).windowInsetsPadding(WindowInsets.safeDrawing).padding(top = 20.dp, bottom = 14.dp))
        }
    }
    if (signIn) SignIn(d.ip, d.xaddr, d.model, emptyList(), d) { signIn = false }
}

/** The whole screen is video, so the clock and battery must be white. */
var onVideo by mutableStateOf(false)

/** Keeps the screen on, hides the phone's bars when it is held sideways, and puts everything back at the end. */
@Composable
private fun AwakeAndFull(activity: Activity?, wide: Boolean) {
    val w = activity?.window ?: return
    DisposableEffect(wide) {
        val c = WindowCompat.getInsetsController(w, w.decorView)
        c.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        if (wide) c.hide(WindowInsetsCompat.Type.systemBars()) else c.show(WindowInsetsCompat.Type.systemBars())
        onDispose { c.show(WindowInsetsCompat.Type.systemBars()) }
    }
    Awake()
    DisposableEffect(Unit) {
        onVideo = true
        onDispose {
            onVideo = false
            activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
        }
    }
}

/** The screen does not go dark while somebody watches. */
@Composable
fun Awake() {
    val w = LocalActivity.current?.window ?: return
    DisposableEffect(w) {
        w.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        onDispose { w.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON) }
    }
}

@Composable
fun RoundIcon(icon: ImageVector, label: String, enabled: Boolean = true, on: Boolean = false, onClick: () -> Unit) {
    val touch = remember { MutableInteractionSource() }
    val fill by animateColorAsState(if (on) Amber else Raised, label = "button")
    Box(Modifier.bounce(touch, .9f).size(52.dp).clip(CircleShape).background(fill).clickable(touch, LocalIndication.current, enabled, onClick = onClick), Alignment.Center) {
        Icon(icon, label, Modifier.size(24.dp), if (on) OnAmber else if (enabled) Ink else Color(0xFF6A727B))
    }
}

@Composable
private fun RecordButton(on: Boolean, enabled: Boolean, onClick: () -> Unit) {
    val touch = remember { MutableInteractionSource() }
    val size by animateDpAsState(if (on) 24.dp else 48.dp, spring(.7f, 500f), label = "record")
    val round by animateDpAsState(if (on) 6.dp else 24.dp, label = "record")
    Box(Modifier.bounce(touch, .92f).size(68.dp).clip(CircleShape).background(Color.White).clickable(touch, null, enabled, onClick = onClick).semantics { contentDescription = if (on) "Stop recording" else "Record" }, Alignment.Center) {
        Box(Modifier.size(60.dp).clip(CircleShape).background(Color(0xFF16181B)), Alignment.Center) {
            Box(Modifier.size(size).clip(RoundedCornerShape(round)).background(if (enabled) Color(0xFFF0483E) else Color(0xFF6A727B)))
        }
    }
}
